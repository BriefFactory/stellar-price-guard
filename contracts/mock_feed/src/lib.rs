//! Brief Factory stand-in oracle for demos when a live testnet feed is unavailable.
#![no_std]
use soroban_sdk::{contract, contracterror, contractimpl, contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub struct PriceSnapshot {
    pub price: i128,
    pub timestamp: u64,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum MockFeedError {
    NotInitialized = 1,
    Unauthorized = 2,
}

#[contract]
pub struct MockFeedContract;

#[contractimpl]
impl MockFeedContract {
    pub fn init(env: Env, admin: Address) {
        if env.storage().instance().has(&DataKey::Admin) {
            return;
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Decimals, &14u32);
    }

    pub fn set_snapshot(env: Env, admin: Address, price: i128, timestamp: u64) -> Result<(), MockFeedError> {
        admin.require_auth();
        let stored: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(MockFeedError::NotInitialized)?;
        if stored != admin {
            return Err(MockFeedError::Unauthorized);
        }
        env.storage().instance().set(
            &DataKey::Snapshot,
            &PriceSnapshot { price, timestamp },
        );
        Ok(())
    }

    pub fn last_price(env: Env) -> Result<PriceSnapshot, MockFeedError> {
        env.storage()
            .instance()
            .get(&DataKey::Snapshot)
            .ok_or(MockFeedError::NotInitialized)
    }

    pub fn decimals(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::Decimals)
            .unwrap_or(14)
    }
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Decimals,
    Snapshot,
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Address, Env};

    #[test]
    fn set_and_read() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(MockFeedContract, ());
        let client = MockFeedContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        client.init(&admin);
        client.set_snapshot(&admin, &1_500_000_000_000_000i128, &1_700_000_000u64);
        let snap = client.last_price();
        assert_eq!(snap.price, 1_500_000_000_000_000);
    }
}