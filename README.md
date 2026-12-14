# stellar-price-guard

Median oracle price guard for Stellar Soroban (Protocol 30 Bell). Brief Factory built this for lending and DeFi apps that should not rely on a single BTC/USD quote.

## What it does

The `price_guard` contract reads several BTC/USD feeds on testnet, normalizes them to 14 decimal fixed point, drops stale quotes, drops outliers against the working median, and returns:

- the guarded median price
- per-feed status (`Used`, `Rejected` with stale or outlier reason, or `Unavailable`)

The `health_check` contract calls `price_guard.median_price` and checks whether collateral covers debt at a minimum collateral ratio.

Feeds wired in the demo deployment:

| Label | Source | Testnet contract |
| --- | --- | --- |
| `reflector_cex` | Reflector SEP-40 pulse (live) | `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63` |
| `redstone` | RedStone adapter (live, XOXNO testnet address) | `CBIHT4HVRIT5OMVLSXZ44J2ZAXYBDDGOSCN3LTN2DOC6SWHDS5IP6BK3` |
| `chainlink_stand` | This repo's `mock_feed` stand-in for Chainlink | `CBC4EIRBV5LSNNUNGCAHXODYATQJI447POXXGPBCFYEWJJWEWAIQ44LF` |

Chainlink's testnet Data Feeds proxy (`CBUF6IADAWPWIDWRTHJNINKXHG2UTIQ6TU2F2HRAXWAI7OT3KJPKK6O4`) uses feed-specific `data_id` values. We could not call a BTC/USD round on testnet with the documented CLI args, so Brief Factory deploys `mock_feed` and labels it `chainlink_stand` in reports.

## Who it is for

Teams building Soroban lending, vaults, or liquidation flows that need a median price with an audit trail of which feeds counted.

## Prerequisites

- Rust 1.91.0 (`rust-toolchain.toml`)
- [Stellar CLI](https://developers.stellar.org/docs/tools/cli) 30.0.1
- `jq` for deploy scripts
- A funded Stellar testnet account (do not commit keys)

Environment variables (no secrets in the repo):

| Variable | Purpose | Default |
| --- | --- | --- |
| `SOURCE` | Stellar CLI identity alias | `default` |
| `NETWORK` | Stellar CLI network name | `testnet` |
| `STELLAR_RPC_URL` | Optional RPC override | testnet public RPC |

## Build

```bash
./scripts/build-contracts.sh
```

## Test

```bash
cargo test
```

Unit tests cover median edge cases, staleness boundaries, and outlier rejection. Property tests cover median correctness and staleness windows. Contract tests cover an end-to-end quote with three mock feeds.

## Demo on testnet

After you fund a testnet key (`stellar keys generate` and friendbot), deploy and run:

```bash
./scripts/deploy-testnet.sh
./scripts/demo.sh
```

`deploy-testnet.sh` writes `deploy/state.json` locally (gitignored). The README lists the contract IDs Brief Factory deployed for judging.

### Deployed contract IDs (testnet)

| Contract | ID |
| --- | --- |
| `price_guard` | `CBMOUK2JP64NMLYGHPNXWINOD7ZMCZ77SPCXDDMOPWWC3P2VRVZSGOFW` |
| `health_check` | `CCH6KNQRZMOJ4CNBHEKEMQJ6645QTJY22GYUGKAPJXPVS7OF6QPODZMY` |
| `chainlink_stand` (`mock_feed`) | `CBC4EIRBV5LSNNUNGCAHXODYATQJI447POXXGPBCFYEWJJWEWAIQ44LF` |

### Example transaction hashes

| Action | Hash |
| --- | --- |
| Deploy `price_guard` | `216ce33dc911173a10d3281f6cfdffb91a4f7523ed6e3f4251b2f89aa2ba840f` |
| `price_guard.quote` (submitted) | `614e9b4c93a89e3c195ab5d30b4e40047a31e3a492cafe7ae7da4c8bd2f01626` |
| Deploy `health_check` | `739bd781d3a6b9814bed8f3ca47e7159c40436026ce369d55293b5bee680d669` |
| `health_check.check_position` | `d13aeb9b49185e08871da29d8ec3b5d53aaf32392bf218fa10e7a09e0ec6452e` |

Verify on [Stellar Expert testnet](https://stellar.expert/explorer/testnet).

### One command demo (read-only)

When `deploy/state.json` exists:

```bash
./scripts/demo.sh
```

## Known limitations

- Chainlink on testnet is a `mock_feed` stand-in, not the Chainlink proxy round reader.
- RedStone prices use 8 decimal fixed point in the testnet adapter Brief Factory called; decimals are hardcoded in `price_guard` for that address.
- Outlier filtering is skipped when only two fresh feeds remain, because both sit on opposite sides of the mean.
- `price_guard` is configured at deploy time. There is no admin upgrade path in this repo.
- Health check amounts use fixed scale: collateral units with 7 fractional digits, debt and USD outputs with 7 fractional digits, oracle price at 14 decimals.

## License

MIT. See `LICENSE`.