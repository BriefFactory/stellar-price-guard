#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
state="$root/deploy/state.json"
if [[ ! -f "$state" ]]; then
  echo "Missing $state. Run scripts/deploy-testnet.sh first (requires funded testnet key SOURCE)." >&2
  exit 1
fi
PG=$(jq -r '.contracts.price_guard' "$state")
HC=$(jq -r '.contracts.health_check' "$state")
network="${NETWORK:-testnet}"
source_key="${SOURCE:-default}"

echo "Guarded quote:"
stellar contract invoke --id "$PG" --network "$network" --source-account "$source_key" --send no -- quote

echo "Health check (1.0 BTC units with 7 fractional digits vs 400 USD debt, 150% min ratio):"
stellar contract invoke --id "$HC" --network "$network" --source-account "$source_key" --send no \
  -- check_position \
  --price_guard "$PG" \
  --collateral_asset_units 10000000 \
  --debt_usd 4000000000 \
  --min_collateral_ratio_bps 15000