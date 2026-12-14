//! Lending-style collateral health check using a guarded oracle price.
#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, Address, Env, Symbol, Vec};

/// Re-export of the guarded price shape from the price guard contract.
#[contracttype]
#[derive(Clone, Debug)]
pub struct GuardedPriceResult {
    pub median_price: i128,
    pub price_decimals: u32,
    pub observation_timestamp: u64,
    pub used_feed_labels: Vec<Symbol>,
    pub rejected: Vec<RejectedReport>,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct RejectedReport {
    pub label: Symbol,
    pub reason: u32,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct HealthResult {
    pub collateral_value: i128,
    pub debt_value: i128,
    pub max_debt_at_threshold: i128,
    pub is_undercollateralized: bool,
    pub price: GuardedPriceResult,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum HealthError {
    NotInitialized = 1,
    PriceInvokeFailed = 2,
}

#[contract]
pub struct HealthCheckContract;

#[contractimpl]
impl HealthCheckContract {
    pub fn init(env: Env, price_guard: Address, liquidation_threshold_bps: u32) {
        env.storage().instance().set(&DataKey::PriceGuard, &price_guard);
        env.storage()
            .instance()
            .set(&DataKey::ThresholdBps, &liquidation_threshold_bps);
    }

    pub fn price_guard(env: Env) -> Result<Address, HealthError> {
        env.storage()
            .instance()
            .get(&DataKey::PriceGuard)
            .ok_or(HealthError::NotInitialized)
    }

    pub fn check_health(
        env: Env,
        collateral_amount: i128,
        collateral_decimals: u32,
        debt_amount: i128,
        debt_decimals: u32,
    ) -> Result<HealthResult, HealthError> {
        let guard: Address = env
            .storage()
            .instance()
            .get(&DataKey::PriceGuard)
            .ok_or(HealthError::NotInitialized)?;
        let threshold_bps: u32 = env
            .storage()
            .instance()
            .get(&DataKey::ThresholdBps)
            .unwrap_or(7_500);

        let args: Vec<soroban_sdk::Val> = Vec::new(&env);
        let price: GuardedPriceResult =
            env.invoke_contract(&guard, &Symbol::new(&env, "guarded_price"), args);

        let scale = 14i32;
        let collateral_value = amount_to_base(
            collateral_amount,
            collateral_decimals,
            scale,
            price.median_price,
        );
        let debt_value = amount_to_base(debt_amount, debt_decimals, scale, price.median_price);

        let max_debt = collateral_value
            .saturating_mul(i128::from(threshold_bps))
            / 10_000i128;
        let is_under = debt_value > max_debt;

        Ok(HealthResult {
            collateral_value,
            debt_value,
            max_debt_at_threshold: max_debt,
            is_undercollateralized: is_under,
            price,
        })
    }
}

fn amount_to_base(amount: i128, amount_decimals: u32, price_decimals: i32, price: i128) -> i128 {
    if amount == 0 || price == 0 {
        return 0;
    }
    let mut v = amount.saturating_mul(price);
    if amount_decimals as i32 > price_decimals {
        let div = pow10((amount_decimals as i32 - price_decimals) as u32);
        v /= div;
    } else if (price_decimals as i32) > amount_decimals as i32 {
        let mul = pow10((price_decimals as i32 - amount_decimals as i32) as u32);
        v = v.saturating_mul(mul);
    }
    v
}

fn pow10(exp: u32) -> i128 {
    let mut v: i128 = 1;
    for _ in 0..exp.min(38) {
        v = v.saturating_mul(10);
    }
    v
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    PriceGuard,
    ThresholdBps,
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{symbol_short, Env};

    #[contract]
    struct GuardStub;

    #[contractimpl]
    impl GuardStub {
        pub fn guarded_price(env: Env) -> GuardedPriceResult {
            GuardedPriceResult {
                median_price: 2i128,
                price_decimals: 14,
                observation_timestamp: 1,
                used_feed_labels: Vec::from_array(&env, [symbol_short!("a")]),
                rejected: Vec::new(&env),
            }
        }
    }

    #[test]
    fn flags_underwater() {
        let env = Env::default();
        let guard = env.register(GuardStub, ());
        let id = env.register(HealthCheckContract, ());
        let client = HealthCheckContractClient::new(&env, &id);
        client.init(&guard, &5_000u32);
        let health = client.check_health(&10i128, &0u32, &20i128, &0u32);
        assert!(health.is_undercollateralized);
    }
}