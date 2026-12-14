#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUSTUP_TOOLCHAIN=1.91.0
export STELLAR_CLI_VERSION=30.0.1
export SOROBAN_SDK_BUILD_SYSTEM_SUPPORTS_SPEC_SHAKING_V2=1
for crate in mock_feed price_guard health_check; do
  cargo rustc \
    --manifest-path "$root/contracts/$crate/Cargo.toml" \
    --crate-type cdylib \
    --target wasm32v1-none \
    --release
done
echo "WASM files are in $root/target/wasm32v1-none/release/"