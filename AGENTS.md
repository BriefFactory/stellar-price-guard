# AGENTS.md

## Prerequisites

- Rust stable with `wasm32v1-none` target
- Stellar CLI 30.0.1
- Funded Stellar testnet account (default identity `brief-factory` or set `STELLAR_SOURCE_ACCOUNT`)

## Build

```bash
stellar contract build
```

## Test

```bash
cargo test
```

## Deploy (testnet)

```bash
./scripts/deploy-testnet.sh
```

## Demo

```bash
./demo/run-demo.sh
```