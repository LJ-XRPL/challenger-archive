# Challenger Archive (`challenger-archive`)

[![CI](https://github.com/LJ-XRPL/challenger-archive/actions/workflows/ci.yml/badge.svg)](https://github.com/LJ-XRPL/challenger-archive/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**Immutable Rust + Cloudflare R2 full-history XRPL archive engine (`CHALPACK v3`).**

`challenger-archive` compresses 13+ years of XRPL Mainnet history (Genesis `#32,570` Jan 2013 → live tip `#108.8M+`, `5.34B+` transactions) from ~25–30 TB (`rippled` NuDB) down to **~1.92 TB** (`CHALPACK v3` packs + pack indexes) — or **~2.08 TB** with full historical state (`CHALSTATE v1` + `CHALBLOOM v1` + `CHALTXG1`) in the [Challenger monorepo](https://github.com/LJ-XRPL/challenger/tree/main/crates/challenger-archive) — on zero-egress S3/R2 object storage.

- **Public Archive & Integration Guide:** [https://archive.lukejudges.com](https://archive.lukejudges.com)
- **Live Public RPC / WebSocket (29/29 Clio parity):** `https://mesh.lukejudges.com/rpc` · `wss://mesh.lukejudges.com`
- **Full Lakehouse v3 Crate (`CHALSTATE v1` + `CHALBLOOM v1` + `CHALTXG1`):** [`LJ-XRPL/challenger/crates/challenger-archive`](https://github.com/LJ-XRPL/challenger/tree/main/crates/challenger-archive)

---

## Key Features

- **Immutable `CHALPACK v3` Ledger Packs (`ledgers_v3/{base:09}.cpack`)**: 1,000 sequential ledgers per object. Each ledger (`118 B` canonical header + binary `(tx_blob, meta_blob)` pairs) is compressed independently with **zstd + a 112 KB trained XRPL dictionary** (`~2.94×` over raw binary / `~8.5×` over JSON) and indexed by a fixed **12 KB footer** for single-hop HTTP Range reads.
- **RoaringBitmap Account Index (`acct_idx_v3/{base:09}.roar.zst`)**: Zero-dependency binary `STObject` scanner extracts every 20-byte `AccountID` (including nested `STObject`s and `STArray`s) into compressed `RoaringBitmap` postings (`CHALROAR`).
- **12-Byte Transaction Fingerprint Index (`tx_idx_v3/{base:09}.txfp.zst`)**: Sorted `(8B SHA-512-Half tx prefix, 4B ledger_seq)` entries (~64 GB total for 5.34B transactions) for fast transaction-hash lookup across full history.
- **Zero-Trust Verification & Peer-to-Peer Backfill**: Independently computes `SHA-512-Half("LWR\0" || header_118B)` and checks `parent_hash` linkage across every sequential ledger. Bootstrap a new archive from **either** `xrpla` bundles (`--from-xrpla`), an existing public Challenger Archive (`--from-archive <BASE_URL>`), or full-history JSON-RPC (`--rpc`).
- **Live Tip Tailing (`--tail`)**: Continuously follows validated XRPL ledgers from one or more RPC endpoints, sealing immutable packs and updating `live-manifest.json` as each 1,000-ledger window closes.
- **Pure Standalone Rust**: Compiles directly from crates.io with zero external workspace dependencies.

---

## Architecture

See [docs/CHALPACK_V3.md](docs/CHALPACK_V3.md) for the complete byte-level binary specification.

```text
XRPL Full History (existing Challenger Archive, xrpla bundles, or JSON-RPC)
        │
        ▼
┌──────────────────────────────────────────────────────────┐
│                   challenger-archive                     │
│  • SHA512Half("LWR\0" || header) parent_hash chain check │
│  • Binary STObject AccountID extraction (zero-dep)       │
│  • Parallel zstd-dict compression (rayon)                │
│  • RoaringBitmap account index + 12B tx fingerprint idx  │
└──────────────────────────────────────────────────────────┘
        │  S3 SigV4 PUT (Cloudflare R2 or --local-dir)
        ▼
  bucket/
   ├── manifest_v3.json
   ├── dicts/xrpl-v1.zdict
   ├── ledgers_v3/000032000.cpack ... 108800000.cpack   (~1.92 TB)
   ├── acct_idx_v3/000032000.roar.zst ...               (~12 GB)
   ├── tx_idx_v3/000032000.txfp.zst ...                 (~52 GB)
   │
   │  (Full Lakehouse v3 layers built via LJ-XRPL/challenger):
   ├── state_v3/manifest.json + {seq:09}.cstate         (109 CPs, ~65 GB)
   ├── state_v3/{win:09}.bloom.zst                      (109 blooms, ~40 MB)
   └── tx_global/00.idx ... ff.idx                      (256 shards, ~64 GB)
```

---

## Installation

```bash
git clone https://github.com/LJ-XRPL/challenger-archive.git
cd challenger-archive
cargo build --release
```

The binary is built at `target/release/challenger-archive`.

---

## Quick Start

### 1. Configure Storage (Cloudflare R2 or Local Directory)

For Cloudflare R2 (or any S3-compatible endpoint), export:

```bash
export R2_ENDPOINT="https://<account_id>.r2.cloudflarestorage.com"
export R2_BUCKET="your-xrpl-archive-bucket"
export R2_ACCESS_KEY_ID="..."
export R2_SECRET_ACCESS_KEY="..."
```

Or pass `--local-dir ./archive-out` to write packs to local disk for testing.

### 2. Train a 112 KB XRPL Zstd Dictionary

```bash
challenger-archive --train-dict ./xrpl-v1.zdict
```

### 3. Backfill Full History (from an Existing Challenger Archive or `xrpla`)

**Option A — Zero-trust mirror from an existing public Challenger Archive (`--from-archive`):**

Downloads `dicts/xrpl-v1.zdict` and `ledgers_v3/*.cpack` directly over HTTP, decompresses every ledger, independently verifies the `LWR\0` / `parent_hash` chain, and rebuilds `CHALROAR` + `txfp` indices into your own R2 bucket (or `--local-dir`):

```bash
challenger-archive \
  --from-archive https://archive.lukejudges.com \
  --from 32570 --to 108800000 \
  --pack-size 1000 \
  --workers 10
```

**Option B — Stream & verify from `xrpla` bundles (`--from-xrpla`):**

```bash
challenger-archive \
  --from-xrpla \
  --from 32570 --to 108800000 \
  --dict ./xrpl-v1.zdict \
  --zstd-level 6 \
  --pack-size 1000 \
  --workers 10
```

### 4. Tail the Live XRPL Mainnet Tip

```bash
challenger-archive \
  --tail \
  --from 108800000 \
  --rpc https://s2.ripple.com:51234 \
  --rpc https://xrplcluster.com \
  --dict ./xrpl-v1.zdict \
  --zstd-level 6 \
  --pack-size 1000 \
  --state-dir ./tail-state \
  --progress-file ./live-manifest.json
```

### 5. Verify a Random-Access Ledger Read

```bash
challenger-archive \
  --pack-size 1000 \
  --binary \
  --dict ./xrpl-v1.zdict \
  --verify-read 108749000
```

---

## CLI Reference

| Flag | Description |
| --- | --- |
| `--from <SEQ>` | Start ledger sequence (inclusive) |
| `--to <SEQ>` | End ledger sequence (inclusive) |
| `--pack-size <N>` | Ledgers per `CHALPACK` (default `1000`) |
| `--workers <N>` | Parallel fetch/pack workers (default `16`) |
| `--zstd-level <1..19>` | Zstd compression level (default `3`, recommended `6` with dict) |
| `--dict <PATH>` | Path to trained zstd dictionary (enables `CHALPACK v3`) |
| `--train-dict <PATH>` | Train a 112 KB zstd dictionary from live ledgers and upload |
| `--binary` | Encode compact binary ledgers instead of JSON |
| `--codec <zstd\|gzip>` | Compression codec when not using `--dict` |
| `--from-xrpla` | Stream & cryptographically verify history from `xrpla` bundles |
| `--xrpla-mirror <URL>` | Custom `xrpla` mirror URL |
| `--from-archive <URL>` | Zero-trust mirror & verify from an existing public Challenger Archive URL |
| `--tail` | Continuously follow live closed ledgers from `--rpc` endpoints |
| `--rpc <URL>` | XRPL JSON-RPC endpoint (repeatable for failover) |
| `--state-dir <DIR>` | Local checkpoint directory for `--tail` mode |
| `--progress-file <PATH>` | Write JSON progress / live manifest file |
| `--local-dir <DIR>` | Write packs locally instead of uploading to R2 |
| `--r2-endpoint <URL>` | S3/R2 endpoint URL (or `R2_ENDPOINT` env) |
| `--r2-bucket <NAME>` | S3/R2 bucket name (or `R2_BUCKET` env) |
| `--overwrite` | Re-upload packs even if they already exist in the store |
| `--verify-read <SEQ>` | Range-read and verify a single ledger from the store |

---

## Related Projects

- [LJ-XRPL/challenger](https://github.com/LJ-XRPL/challenger) — Challenger Rust XRPL validator, Bonneville flat-state DB, `xrpl-light-relay` (29/29 Clio historical RPC parity + optional 65 GB NVMe hot-tier), and full Lakehouse v3 state/bloom/tx-global builders (`crates/challenger-archive`).
- [archive.lukejudges.com](https://archive.lukejudges.com) — Live public XRPL Mainnet CHALPACK v3 + CHALSTATE v1 archive & developer integration portal.

## License

MIT — see [LICENSE](LICENSE).
