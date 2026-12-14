#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SOURCE="${STELLAR_SOURCE_ACCOUNT:-brief-factory}"
NETWORK="${STELLAR_NETWORK:-testnet}"
OUT="${ROOT}/deployments/testnet.env"

mkdir -p deployments

build_one() {
  stellar contract build --package "$1" >/dev/null
}

deploy_one() {
  local pkg="$1"
  local alias="$2"
  build_one "$pkg"
  stellar contract deploy \
    --wasm "target/wasm32v1-none/release/${pkg}.wasm" \
    --source "$SOURCE" \
    --network "$NETWORK" \
    --alias "$alias"
}

echo "Deploying contracts to ${NETWORK} with source ${SOURCE}..."

MOCK_ID=$(deploy_one mock_feed mock_feed)
echo "MOCK_FEED_ID=${MOCK_ID}"

GUARD_ID=$(deploy_one price_guard price_guard)
echo "PRICE_GUARD_ID=${GUARD_ID}"

HEALTH_ID=$(deploy_one health_check health_check)
echo "HEALTH_CHECK_ID=${HEALTH_ID}"

ADMIN=$(stellar keys address "$SOURCE")
REFLECTOR="CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63"
REDSTONE="CA4ANRUJLWRNEY6JT46LP2O7YM2R7HJWYWWIQUPW3WQEYXTV7GHIPC3L"
CHAINLINK="CBUF6IADAWPWIDWRTHJNINKXHG2UTIQ6TU2F2HRAXWAI7OT3KJPKK6O4"
DATA_ID='01a0b4d920000332000000000000000000000000000000000000000000000000'

tx_hash() {
  rg -o '[a-f0-9]{64}' <<<"$1" | tail -1
}

stellar contract invoke \
  --id "$GUARD_ID" \
  --source "$SOURCE" \
  --network "$NETWORK" \
  --send yes \
  -- \
  init \
  --admin "$ADMIN" \
  --staleness_window_secs 7200 \
  --max_outlier_bps 500 \
  --feeds "[{\"label\":\"reflector\",\"address\":\"${REFLECTOR}\",\"kind\":\"Sep40\",\"sep40_symbol\":\"BTC\",\"chainlink_data_id\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"chainlink_decimals\":18},{\"label\":\"redstone\",\"address\":\"${REDSTONE}\",\"kind\":\"RedStone\",\"sep40_symbol\":\"BTC\",\"chainlink_data_id\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"chainlink_decimals\":18},{\"label\":\"chainlink\",\"address\":\"${CHAINLINK}\",\"kind\":\"Chainlink\",\"sep40_symbol\":\"BTC\",\"chainlink_data_id\":\"${DATA_ID}\",\"chainlink_decimals\":18}]" \
  2>&1 | tee /tmp/init-guard.log)
INIT_TX=$(tx_hash "$(rg 'explorer/testnet/tx' /tmp/init-guard.log || echo '')")

HEALTH_INIT_OUT=$(stellar contract invoke \
  --id "$HEALTH_ID" \
  --source "$SOURCE" \
  --network "$NETWORK" \
  --send yes \
  -- \
  init \
  --price_guard "$GUARD_ID" \
  --liquidation_threshold_bps 7500 \
  2>&1 | tee /tmp/init-health.log)
HEALTH_INIT_TX=$(tx_hash "$(rg 'explorer/testnet/tx' /tmp/init-health.log || echo '')")

cat >"$OUT" <<EOF
MOCK_FEED_ID=${MOCK_ID}
PRICE_GUARD_ID=${GUARD_ID}
HEALTH_CHECK_ID=${HEALTH_ID}
ADMIN_ADDRESS=${ADMIN}
INIT_PRICE_GUARD_TX=${INIT_TX}
INIT_HEALTH_CHECK_TX=${HEALTH_INIT_TX}
REFLECTOR_ORACLE=${REFLECTOR}
REDSTONE_BTC_FEED=${REDSTONE}
CHAINLINK_PROXY=${CHAINLINK}
EOF

echo "Wrote ${OUT}"