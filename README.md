# stellar-price-guard

Brief Factory entry for Stellar Hacks: Full Orbit. A Soroban median oracle guard on Stellar testnet (Protocol 30 Bell) that reads several BTC/USD feeds, returns a guarded median price, and reports which feeds were used and why each rejected feed was dropped.

## Who this is for

Lending and DeFi apps on Stellar that should not trust a single oracle. Pools, CDPs, and health monitors can call one contract that enforces staleness and outlier rules before acting on a price.

## What it does

- Pulls BTC/USD from Reflector (SEP-40), RedStone (testnet MultiFeed BTC contract), and Chainlink (testnet Data Feeds proxy).
- Normalizes quotes to 14 decimals, drops feeds older than a configurable staleness window, drops outliers beyond a configurable basis-point band from the median, then recomputes the median.
- Returns `used_feed_labels` and a `rejected` list with reason codes: `1` stale, `2` outlier, `3` missing or failed read.
- `health_check` consumer calls the guard and flags positions where debt exceeds the collateral value at the liquidation threshold.

## How to run

### Prerequisites

- Rust stable and `rustup target add wasm32v1-none`
- [Stellar CLI 30.0.1](https://developers.stellar.org/docs/networks/software-versions) (Protocol 30 Bell; Soroban SDK 30.0.0)
- A funded testnet account. Set `STELLAR_SOURCE_ACCOUNT` to your identity name (no secret files in the repo).

Environment variables, both optional: `STELLAR_SOURCE_ACCOUNT` is the CLI identity name (default `brief-factory`), and `STELLAR_NETWORK` is the network (default `testnet`). Read-only calls with `--send no` need no key; any funded testnet address works as `--source`.

### Build and test

```bash
stellar contract build
cargo test
```

### Deploy and demo (testnet)

```bash
./scripts/deploy-testnet.sh
./demo/run-demo.sh
```

`deployments/testnet.env` records contract IDs from the Brief Factory testnet deploy. Judges can replay reads without redeploying:

```bash
source deployments/testnet.env
stellar contract invoke --id "$PRICE_GUARD_ID" --source "$STELLAR_SOURCE_ACCOUNT" --network testnet --send no -- guarded_price
```

## Testnet contract IDs

| Contract | ID |
| --- | --- |
| Price guard | `CB6NBEGK6ORAD56U2YPTUOMYL5CAVJJ2RMR6SNXMLWBJ5HLS5WXJIHH4` |
| Health check consumer | `CBUKYF4S35ZTMPZBK3ESD52IWZWLC5HCQETQLSBQ3OMJR4D3FLK6RDNJ` |
| Mock stand-in feed | `CDFRLDVUJAFEGOSKLMC545UOY4C263HAFNDIFT7VVCNCOJG36W43DZ4Q` |

External feeds wired in the guard:

| Provider | Testnet contract | Notes |
| --- | --- | --- |
| Reflector | `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63` | SEP-40, symbol `BTC` |
| RedStone | `CA4ANRUJLWRNEY6JT46LP2O7YM2R7HJWYWWIQUPW3WQEYXTV7GHIPC3L` | MultiFeed BTC/USD (`read_price_data`, 8 decimals) |
| Chainlink | `CBUF6IADAWPWIDWRTHJNINKXHG2UTIQ6TU2F2HRAXWAI7OT3KJPKK6O4` | `latest_round` with BTC `data_id` at 18 decimals |

## Sample transaction hashes (testnet)

| Step | Hash |
| --- | --- |
| Deploy price guard WASM | `d955995b4453078b6abf10de4343574d4184c2f309d01596a3a4432966b77f0b` |
| Deploy price guard contract | `9cf8b0594bae74137bbcb0e6a20a24f4e7f251377d792e846dbd0b21b7d16531` |
| Initialize price guard feeds | `1abd3f5a791dab7e40ef00bb81fec1e25c803c88577c8b78754417f7b4caf040` |
| Deploy health check | `2e55b862795bc0ab3578fb8e6c7c9b451cedd64f86804b1be2b69194f6ae9bbc` |
| Initialize health check | `7d1832b09cc7d9898ec635801f63ead81ccd01087a1187dc835bc5f433ba5484` |
| Demo `guarded_price` | `b818e2f471376c3ccbb0bbcb7fcdfc348d825826c01cfa71020aee1c6e4f114a` |
| Demo `check_health` | `b16167f697c381535121f01075013a282ce5942cf65d89a7391b08533cd76580` |

Explorer links use the form `https://stellar.expert/explorer/testnet/tx/<hash>`.

## Mock feed

`mock_feed` is deployed as a documented stand-in with the same `last_price` shape as a simple oracle. The default guard configuration uses live Reflector, RedStone, and Chainlink feeds only. Point a `FeedConfig` with `kind` `Mock` at `MOCK_FEED_ID` if you need a controlled price for integration tests.

The deployed mock was never initialized. Calling `last_price` on `MOCK_FEED_ID` returns contract error 1 (NotInitialized) until someone calls `init` and `set_snapshot` on it.

## Known limitations

- Contract WASM is built without Stellar CLI `additional-libs` post-optimization in this environment (larger WASM, same behavior).
- Feed list is set at `init` time; only staleness and outlier parameters update via `update_params`. No `add_feed` admin hook yet.
- Health check valuation is a single-asset teaching example: collateral and debt are scaled with the same BTC/USD guarded price, not separate borrow and collateral oracles. Because both amounts get multiplied by the BTC/USD price, the health check only gives a correct ratio when collateral and debt are both BTC amounts. The sample in `demo/run-demo.sh` passes a debt of 2 BTC (20000000000000 at 14 decimals), not a USD amount, so it comes back undercollateralized. The comment above that call in the script calls it 20k USD, which does not match.
- RedStone write timestamps are in milliseconds and are converted to seconds before staleness checks.
- At most 16 feeds per guard (`price_guard_logic::MAX_FEEDS`).
- Chainlink and RedStone invocations that return contract errors are treated as missing reads (reason code `3`), not as aborts.

## Repository layout

- `contracts/price_guard`: guarded median oracle
- `contracts/health_check`: lending-style health check consumer
- `contracts/mock_feed`: stand-in oracle
- `crates/price_guard_logic`: shared median, staleness, and outlier logic (unit and proptest)
- `scripts/deploy-testnet.sh`, `demo/run-demo.sh`