#![no_std]
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[contract]
pub struct MockFeed;

#[contractimpl]
impl MockFeed {
    pub fn __constructor(env: Env, admin: Address, decimals: u32) {
        admin.require_auth();
        env.storage().instance().set(&SymbolKey::Admin, &admin);
        env.storage().instance().set(&SymbolKey::Decimals, &decimals);
        env.storage()
            .instance()
            .set(&SymbolKey::Price, &0_i128);
        env.storage()
            .instance()
            .set(&SymbolKey::Timestamp, &0_u64);
    }

    pub fn set_price(env: Env, admin: Address, price: i128, timestamp_secs: u64) {
        let stored: Address = env
            .storage()
            .instance()
            .get(&SymbolKey::Admin)
            .expect("admin missing");
        stored.require_auth();
        let _ = admin;
        env.storage().instance().set(&SymbolKey::Price, &price);
        env.storage()
            .instance()
            .set(&SymbolKey::Timestamp, &timestamp_secs);
    }

    pub fn last_price(env: Env) -> PriceData {
        let price: i128 = env
            .storage()
            .instance()
            .get(&SymbolKey::Price)
            .unwrap_or(0);
        let timestamp: u64 = env
            .storage()
            .instance()
            .get(&SymbolKey::Timestamp)
            .unwrap_or(0);
        PriceData { price, timestamp }
    }

    pub fn decimals(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&SymbolKey::Decimals)
            .unwrap_or(14)
    }
}

#[contracttype]
#[derive(Clone)]
enum SymbolKey {
    Admin,
    Decimals,
    Price,
    Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env};

    #[test]
    fn stores_and_reads_price() {
        let env = Env::default();
        let admin = Address::generate(&env);
        let id = env.register(MockFeed, (admin.clone(), 14u32));
        let client = MockFeedClient::new(&env, &id);
        env.mock_all_auths();
        client.set_price(&admin, &1_000_000, &1_700_000_000);
        let q = client.last_price();
        assert_eq!(q.price, 1_000_000);
        assert_eq!(q.timestamp, 1_700_000_000);
    }
}