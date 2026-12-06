# CHALPACK v3 Binary Format Specification

This document specifies the immutable binary storage formats produced by `challenger-archive`. All multi-byte integers are **little-endian** unless otherwise noted (XRPL canonical headers and `STObject` blobs remain big-endian per XRPL protocol rules).

---

## 1. Ledger Pack (`ledgers_v3/{base:09}.cpack`)

Each pack stores up to `count` (default `1000`) sequential ledgers covering `[base_seq, base_seq + count)`.

```text
+---------------------------------------------------------------+
| Compressed Ledger Blob 0                                      |
| Compressed Ledger Blob 1                                      |
| ...                                                           |
| Compressed Ledger Blob K-1                                    |
+---------------------------------------------------------------+
| Directory: `count` entries × 12 bytes                         |
|   slot[i] = (u64 offset, u32 length)                          |
|   Missing ledger slots are encoded as (offset = 0, len = 0).  |
+---------------------------------------------------------------+
| Trailer: 20 bytes                                             |
|   [0..8]   magic    = "CHALPACK" (8 ASCII bytes)              |
|   [8..12]  version  = u32 (1 = zstd, 2 = gzip, 3 = zstd+dict) |
|   [12..16] base_seq = u32 (first ledger sequence in pack)     |
|   [16..20] count    = u32 (number of directory slots)         |
+---------------------------------------------------------------+
```

### Single-Ledger Random Access (HTTP Range Read)
1. Read the fixed footer: last `count * 12 + 20` bytes (for `count = 1000`, `12,020` bytes — cacheable per pack).
2. Validate `magic == "CHALPACK"` and locate `slot = slots[seq - base_seq]`.
3. Issue a single HTTP Range request `bytes={offset}-{offset + length - 1}`.
4. Decompress using the codec indicated by `version` (`3` = zstd with `dicts/xrpl-v1.zdict`).

---

## 2. Binary Ledger Payload (`BinaryLedger`)

Inside each compressed slot of a binary pack (`--binary`, `--from-xrpla`, or `--tail`), the uncompressed payload is:

```text
[u32 seq]
[u32 header_len][header_bytes (118B canonical XRPL header)]
[u32 tx_count]
for each transaction in 0..tx_count:
  [u32 tx_blob_len][tx_blob_bytes]
  [u32 meta_blob_len][meta_blob_bytes]
```

### Cryptographic Verification
- **Ledger Hash**: `SHA-512-Half("LWR\0" || header_bytes[0..118])`
- **Parent Linkage**: `header_bytes[12..44]` (`parent_hash`) must equal the computed hash of `seq - 1`.
- **Transaction Hash**: `SHA-512-Half("TXN\0" || tx_blob_bytes)`

---

## 3. RoaringBitmap Account Index (`acct_idx_v3/{base:09}.roar.zst`)

Each 1,000-ledger pack has a companion zstd-compressed account index shard. Uncompressed layout (`CHALROAR`):

```text
[8B magic = "CHALROAR"]
[u32 account_count]
for each account (sorted ascending by 20-byte AccountID):
  [20B account_id]
  [u32 bitmap_len]
  [serialized RoaringBitmap<u32> of ledger sequences in this pack]
```

Accounts are extracted by walking every `tx_blob` and `meta_blob` in the pack and collecting every `STI_ACCOUNT` (`type_code = 8`, 20-byte `AccountID`) field, including inside nested `STObject`s, `STArray`s, and `XChainBridge` values.

---

## 4. Transaction Fingerprint Index (`tx_idx_v3/{base:09}.txfp.zst`)

Each pack has a companion zstd-compressed transaction fingerprint shard containing sorted 12-byte entries:

```text
for each transaction in pack (sorted ascending by prefix8):
  [8B prefix8 = first 8 bytes of SHA-512-Half("TXN\0" || tx_blob)]
  [u32 ledger_seq]
```

Readers binary-search `prefix8` to identify the candidate `ledger_seq`, then fetch and verify the full 32-byte transaction hash from the corresponding `CHALPACK` slot.
