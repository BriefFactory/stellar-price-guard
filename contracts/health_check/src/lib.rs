#![no_std]
use oracle_logic::PRICE_SCALE;
use soroban_sdk::{contract, contractclient, contracterror, contractimpl, contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub struct HealthResult {
    pub undercollateralized: bool,
    pub collateral_value_usd: i128,
    pub debt_usd: i128,
    pub required_collateral_usd: i128,
    pub guarded_median_price: i128,
    pub price_scale: u32,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum PriceGuardError {
    AllFeedsStale = 1,
    NotEnoughFeeds = 2,
    NormalizationFailed = 3,
}

#[contractclient(name = "PriceGuardClient")]
pub trait PriceGuardApi {
    fn median_price(env: Env) -> Result<i128, PriceGuardError>;
}

#[contract]
pub struct HealthCheck;

#[contractimpl]
impl HealthCheck {
    pub fn check_position(
        env: Env,
        price_guard: Address,
        collateral_asset_units: i128,
        debt_usd: i128,
        min_collateral_ratio_bps: u32,
    ) -> HealthResult {
        let guard = PriceGuardClient::new(&env, &price_guard);
        let median = guard.median_price();

        let collateral_value_usd =
            mul_price(collateral_asset_units, median).expect("overflow");
        let required = debt_usd
            .checked_mul(min_collateral_ratio_bps as i128)
            .expect("overflow")
            .checked_div(10_000)
            .expect("divide");

        let under = collateral_value_usd < required;

        HealthResult {
            undercollateralized: under,
            collateral_value_usd,
            debt_usd,
            required_collateral_usd: required,
            guarded_median_price: median,
            price_scale: PRICE_SCALE,
        }
    }
}

fn mul_price(units: i128, price: i128) -> Option<i128> {
    let mut scale = PRICE_SCALE;
    let mut divisor: i128 = 1;
    while scale > 0 {
        divisor = divisor.checked_mul(10)?;
        scale -= 1;
    }
    units.checked_mul(price)?.checked_div(divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_price_scales_units() {
        let value = mul_price(2_000_000_000_000_i128, 50_000_000_000_000_i128).unwrap();
        assert_eq!(value, 1_000_000_000_000_i128);
    }
}