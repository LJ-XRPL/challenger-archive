//! Zero-dependency XRPL binary `STObject` scanner for extracting 20-byte `AccountID` fields.
//!
//! Walks XRPL's canonical binary serialization format (`SField.h` wire type codes) directly
//! without requiring a static field-name table, so future XRPL amendments with new field IDs
//! continue to parse cleanly.

use std::collections::BTreeSet;

const MAX_DEPTH: usize = 32;

/// Extracts every 20-byte `AccountID` (`STI_ACCOUNT = 8`) from a binary XRPL `STObject`
/// (such as a `tx_blob` or `meta_blob`), recursing into nested `STObject`s and `STArray`s.
pub fn extract_accounts_from_stobject(
    bytes: &[u8],
    out: &mut BTreeSet<[u8; 20]>,
) -> Result<(), &'static str> {
    let mut input = bytes;
    scan_object(&mut input, false, 0, out)
}

fn scan_object(
    input: &mut &[u8],
    expect_terminator: bool,
    depth: usize,
    out: &mut BTreeSet<[u8; 20]>,
) -> Result<(), &'static str> {
    if depth > MAX_DEPTH {
        return Err("max STObject nesting depth exceeded");
    }
    while !input.is_empty() {
        let (type_code, field_code) = decode_header(input)?;
        // 0xE1 = EndOfObject (type 14, field 1)
        if type_code == 14 && field_code == 1 {
            return if expect_terminator {
                Ok(())
            } else {
                Err("unexpected EndOfObject terminator")
            };
        }
        // 0xF1 = EndOfArray (type 15, field 1)
        if type_code == 15 && field_code == 1 {
            return Err("unexpected EndOfArray terminator inside STObject");
        }
        scan_value(type_code, input, depth + 1, out)?;
    }
    if expect_terminator {
        return Err("missing EndOfObject terminator");
    }
    Ok(())
}

fn scan_array(
    input: &mut &[u8],
    depth: usize,
    out: &mut BTreeSet<[u8; 20]>,
) -> Result<(), &'static str> {
    if depth > MAX_DEPTH {
        return Err("max STArray nesting depth exceeded");
    }
    while !input.is_empty() {
        let (type_code, field_code) = decode_header(input)?;
        // 0xF1 = EndOfArray
        if type_code == 15 && field_code == 1 {
            return Ok(());
        }
        if type_code != 14 || field_code == 1 {
            return Err("expected STObject element inside STArray");
        }
        scan_object(input, true, depth + 1, out)?;
    }
    Err("missing EndOfArray terminator")
}

fn scan_value(
    type_code: u8,
    input: &mut &[u8],
    depth: usize,
    out: &mut BTreeSet<[u8; 20]>,
) -> Result<(), &'static str> {
    match type_code {
        1 => skip_n(input, 2),   // UInt16
        2 => skip_n(input, 4),   // UInt32
        3 => skip_n(input, 8),   // UInt64
        4 => skip_n(input, 16),  // Hash128
        5 => skip_n(input, 32),  // Hash256
        6 => skip_amount(input), // Amount (XRP 8B / IOU 48B / MPT 33B)
        7 => {
            let _ = read_vl(input)?; // Blob / VL
            Ok(())
        }
        8 => {
            // AccountID (VL-prefixed 20-byte AccountID, or 0 bytes for empty)
            let slice = read_vl(input)?;
            if slice.len() == 20 {
                let mut acct = [0u8; 20];
                acct.copy_from_slice(slice);
                out.insert(acct);
            } else if !slice.is_empty() {
                return Err("invalid AccountID length");
            }
            Ok(())
        }
        9 => skip_n(input, 12), // Number (8B mantissa + 4B exponent)
        10 => skip_n(input, 4), // Int32
        14 => scan_object(input, true, depth, out), // Nested STObject
        15 => scan_array(input, depth, out), // STArray
        16 => skip_n(input, 1), // UInt8
        17 => skip_n(input, 20), // Hash160
        18 => skip_pathset(input), // PathSet
        19 => {
            let _ = read_vl(input)?; // Vector256
            Ok(())
        }
        20 => skip_n(input, 12), // UInt96
        21 => skip_n(input, 24), // UInt192
        22 => skip_n(input, 48), // UInt384
        23 => skip_n(input, 64), // UInt512
        24 => skip_issue(input), // Issue (20B XRP / 40B IOU / 44B MPT)
        25 => {
            // XChainBridge: LockingChainDoor (Account), LockingChainIssue (Issue),
            // IssuingChainDoor (Account), IssuingChainIssue (Issue)
            for _ in 0..2 {
                let slice = read_vl(input)?;
                if slice.len() == 20 {
                    let mut acct = [0u8; 20];
                    acct.copy_from_slice(slice);
                    out.insert(acct);
                }
                skip_issue(input)?;
            }
            Ok(())
        }
        26 => skip_n(input, 20), // Currency
        _ => Err("unknown XRPL STType code"),
    }
}

fn decode_header(input: &mut &[u8]) -> Result<(u8, u8), &'static str> {
    let b0 = read_u8(input)?;
    let hi = b0 >> 4;
    let lo = b0 & 0x0F;
    let type_code = if hi == 0 { read_u8(input)? } else { hi };
    let field_code = if lo == 0 { read_u8(input)? } else { lo };
    Ok((type_code, field_code))
}

fn read_u8(input: &mut &[u8]) -> Result<u8, &'static str> {
    let (&b, rest) = input.split_first().ok_or("unexpected EOF")?;
    *input = rest;
    Ok(b)
}

fn skip_n(input: &mut &[u8], n: usize) -> Result<(), &'static str> {
    if input.len() < n {
        return Err("unexpected EOF");
    }
    *input = &input[n..];
    Ok(())
}

fn read_vl<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], &'static str> {
    let b1 = read_u8(input)? as usize;
    let len = if b1 <= 192 {
        b1
    } else if b1 <= 240 {
        let b2 = read_u8(input)? as usize;
        193 + ((b1 - 193) * 256) + b2
    } else if b1 <= 254 {
        let b2 = read_u8(input)? as usize;
        let b3 = read_u8(input)? as usize;
        12481 + ((b1 - 241) * 65536) + (b2 * 256) + b3
    } else {
        return Err("invalid VL length prefix");
    };
    if input.len() < len {
        return Err("unexpected EOF in VL field");
    }
    let (head, rest) = input.split_at(len);
    *input = rest;
    Ok(head)
}

fn skip_amount(input: &mut &[u8]) -> Result<(), &'static str> {
    let first = *input.first().ok_or("unexpected EOF in Amount")?;
    if (first & 0x80) != 0 {
        // IOU: 8B value + 20B currency + 20B issuer = 48 bytes
        skip_n(input, 48)
    } else if (first & 0x20) != 0 {
        // MPT: 1B flags + 8B u64 + 24B MPTID = 33 bytes
        skip_n(input, 33)
    } else {
        // Native XRP: 8 bytes
        skip_n(input, 8)
    }
}

fn skip_issue(input: &mut &[u8]) -> Result<(), &'static str> {
    if input.len() < 20 {
        return Err("unexpected EOF in Issue");
    }
    let is_xrp = input[..20].iter().all(|&b| b == 0);
    if is_xrp {
        skip_n(input, 20)
    } else {
        // IOU issue = 20B currency + 20B issuer
        skip_n(input, 40)
    }
}

fn skip_pathset(input: &mut &[u8]) -> Result<(), &'static str> {
    loop {
        let tag = read_u8(input)?;
        if tag == 0x00 {
            return Ok(());
        }
        if tag == 0xFF {
            continue;
        }
        if (tag & 0x01) != 0 {
            skip_n(input, 20)?; // account
        }
        if (tag & 0x10) != 0 {
            skip_n(input, 20)?; // currency
        }
        if (tag & 0x20) != 0 {
            skip_n(input, 20)?; // issuer
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_top_level_and_nested_accounts() {
        let acct1 = [0x11u8; 20];
        let acct2 = [0x22u8; 20];
        let mut blob = Vec::new();
        // TransactionType (type 1, field 2 -> 0x12) = Payment (0x0000)
        blob.extend_from_slice(&[0x12, 0x00, 0x00]);
        // Amount (type 6, field 1 -> 0x61) = 1 XRP (0x40000000000F4240)
        blob.extend_from_slice(&[0x61, 0x40, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x42, 0x40]);
        // Account (type 8, field 1 -> 0x81), VL len 20, acct1
        blob.push(0x81);
        blob.push(20);
        blob.extend_from_slice(&acct1);
        // Nested STArray (type 15, field 8 -> 0xF8) containing STObject (type 14, field 10 -> 0xEA)
        // with Destination (type 8, field 3 -> 0x83), VL len 20, acct2, EndOfObject (0xE1), EndOfArray (0xF1)
        blob.extend_from_slice(&[0xF8, 0xEA, 0x83, 20]);
        blob.extend_from_slice(&acct2);
        blob.extend_from_slice(&[0xE1, 0xF1]);

        let mut out = BTreeSet::new();
        extract_accounts_from_stobject(&blob, &mut out).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out.contains(&acct1));
        assert!(out.contains(&acct2));
    }
}
