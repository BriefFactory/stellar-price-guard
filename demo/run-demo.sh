#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SOURCE="${STELLAR_SOURCE_ACCOUNT:-brief-factory}"
NETWORK="${STELLAR_NETWORK:-testnet}"

if [[ ! -f deployments/testnet.env ]]; then
  echo "Missing deployments/testnet.env. Run scripts/deploy-testnet.sh first."
  exit 1
fi
# shellcheck disable=SC1091
source deployments/testnet.env

echo "Guarded BTC/USD median (14 decimals) from ${PRICE_GUARD_ID}"
GUARD_TX=$(stellar contract invoke \
  --id "$PRICE_GUARD_ID" \
  --source "$SOURCE" \
  --network "$NETWORK" \
  --send yes \
  -- \
  guarded_price 2>&1 | tee /tmp/guarded-price.log)
echo "$GUARD_TX"

echo ""
echo "Collateral health sample (1 BTC collateral, 20k USD debt, 7 decimals)"
HEALTH_TX=$(stellar contract invoke \
  --id "$HEALTH_CHECK_ID" \
  --source "$SOURCE" \
  --network "$NETWORK" \
  --send yes \
  -- \
  check_health \
  --collateral_amount 10000000 \
  --collateral_decimals 8 \
  --debt_amount 20000000000000 \
  --debt_decimals 14 2>&1 | tee /tmp/health-check.log)
echo "$HEALTH_TX"