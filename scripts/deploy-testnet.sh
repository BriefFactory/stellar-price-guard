#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
network="${NETWORK:-testnet}"
source_key="${SOURCE:-default}"
state="$root/deploy/state.json"
mkdir -p "$root/deploy"
wasm="$root/target/wasm32v1-none/release"
admin="$(stellar keys address "$source_key")"

deploy_contract() {
  local name="$1"
  shift
  stellar contract deploy \
    --wasm "$wasm/$name.wasm" \
    --network "$network" \
    --source-account "$source_key" \
    -- "$@"
}

if [[ ! -f "$wasm/mock_feed.wasm" ]]; then
  "$root/scripts/build-contracts.sh"
fi

echo "Deploying Chainlink stand-in mock feed..."
CHAINLINK_STAND=$(deploy_contract mock_feed --admin "$admin" --decimals 14)
echo "CHAINLINK_STAND=$CHAINLINK_STAND"

echo "Seeding stand-in price to match Reflector BTC quote..."
ref_json="$(stellar contract invoke --id "$REFLECTOR" --network "$network" --source-account "$source_key" --send no \
  -- lastprice --asset '{"Other":"BTC"}')"
ref_price="$(echo "$ref_json" | jq -r .price)"
ref_ts="$(echo "$ref_json" | jq -r .timestamp)"
stellar contract invoke --id "$CHAINLINK_STAND" --network "$network" --source-account "$source_key" --send yes \
  -- set_price --admin "$admin" --price "$ref_price" --timestamp-secs "$ref_ts" >/dev/null

REFLECTOR="CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63"
REDSTONE="CBIHT4HVRIT5OMVLSXZ44J2ZAXYBDDGOSCN3LTN2DOC6SWHDS5IP6BK3"

feeds_json='[
  {"label":"reflector_cex","kind":"Reflector","address":"'"$REFLECTOR"'","symbol":"BTC","feed_id":""},
  {"label":"redstone","kind":"Redstone","address":"'"$REDSTONE"'","symbol":"BTC","feed_id":"BTC"},
  {"label":"chainlink_stand","kind":"Stand","address":"'"$CHAINLINK_STAND"'","symbol":"BTC","feed_id":""}
]'

config_json='{"max_staleness_secs":7200,"max_deviation_bps":500,"min_feeds":2}'

echo "Deploying price_guard..."
PRICE_GUARD=$(stellar contract deploy \
  --wasm "$wasm/price_guard.wasm" \
  --network "$network" \
  --source-account "$source_key" \
  -- --admin "$admin" --config "$config_json" --feeds "$feeds_json")
echo "PRICE_GUARD=$PRICE_GUARD"

echo "Deploying health_check..."
HEALTH_CHECK=$(deploy_contract health_check)
echo "HEALTH_CHECK=$HEALTH_CHECK"

echo "Running demo quote..."
stellar contract invoke --id "$PRICE_GUARD" --network "$network" --source-account "$source_key" --send yes -- quote

echo "Running health check..."
stellar contract invoke --id "$HEALTH_CHECK" --network "$network" --source-account "$source_key" --send yes \
  -- check_position \
  --price_guard "$PRICE_GUARD" \
  --collateral_asset_units 1000000000 \
  --debt_usd 40000000000 \
  --min_collateral_ratio_bps 15000

cat >"$state" <<EOF
{
  "network": "$network",
  "admin": "$admin",
  "contracts": {
    "chainlink_stand_feed": "$CHAINLINK_STAND",
    "price_guard": "$PRICE_GUARD",
    "health_check": "$HEALTH_CHECK",
    "reflector_cex": "$REFLECTOR",
    "redstone_adapter": "$REDSTONE"
  }
}
EOF

echo "Wrote $state"