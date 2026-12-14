//! Median oracle guard for Stellar lending and DeFi consumers.
#![no_std]

use price_guard_logic::{evaluate_guard, FeedReading, GuardError, RejectReason, MAX_FEEDS};
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, BytesN, Env, I256, IntoVal,
    InvokeError, Symbol, U256, Val, Vec, panic_with_error,
};

pub const TARGET_DECIMALS: u32 = 14;

/// Chainlink BTC/USD feed id (same on testnet and mainnet).
pub const CHAINLINK_BTC_USD_DATA_ID: [u8; 32] =
    hex32("01a0b4d920000332000000000000000000000000000000000000000000000000");

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedKind {
    Sep40,
    RedStone,
    Chainlink,
    Mock,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct FeedConfig {
    pub label: Symbol,
    pub address: Address,
    pub kind: FeedKind,
    /// SEP-40 `Asset::Other` symbol, for example `BTC`.
    pub sep40_symbol: Symbol,
    /// Chainlink 32-byte feed id (zero when unused).
    pub chainlink_data_id: BytesN<32>,
    /// Decimals passed to Chainlink `latest_round`.
    pub chainlink_decimals: u32,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub enum Sep40Asset {
    Stellar(Address),
    Other(Symbol),
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct ChainlinkRound {
    pub answer: I256,
    pub round_id: u64,
    pub timestamp: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct RedStonePriceData {
    pub package_timestamp: u64,
    pub price: U256,
    pub write_timestamp: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct RejectedReport {
    pub label: Symbol,
    pub reason: u32,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct GuardedPriceResult {
    pub median_price: i128,
    pub price_decimals: u32,
    pub observation_timestamp: u64,
    pub used_feed_labels: Vec<Symbol>,
    pub rejected: Vec<RejectedReport>,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PriceGuardError {
    NotInitialized = 1,
    Unauthorized = 2,
    GuardFailed = 3,
    TooManyFeeds = 4,
    FeedConfig = 5,
}

#[contract]
pub struct PriceGuardContract;

#[contractimpl]
impl PriceGuardContract {
    pub fn init(
        env: Env,
        admin: Address,
        staleness_window_secs: u64,
        max_outlier_bps: u32,
        feeds: Vec<FeedConfig>,
    ) -> Result<(), PriceGuardError> {
        if feeds.len() > MAX_FEEDS as u32 {
            return Err(PriceGuardError::TooManyFeeds);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::Staleness, &staleness_window_secs);
        env.storage()
            .instance()
            .set(&DataKey::OutlierBps, &max_outlier_bps);
        env.storage().instance().set(&DataKey::Feeds, &feeds);
        Ok(())
    }

    pub fn update_params(
        env: Env,
        admin: Address,
        staleness_window_secs: u64,
        max_outlier_bps: u32,
    ) -> Result<(), PriceGuardError> {
        admin.require_auth();
        require_admin(&env, &admin)?;
        env.storage()
            .instance()
            .set(&DataKey::Staleness, &staleness_window_secs);
        env.storage()
            .instance()
            .set(&DataKey::OutlierBps, &max_outlier_bps);
        Ok(())
    }

    pub fn feeds(env: Env) -> Vec<FeedConfig> {
        env.storage()
            .instance()
            .get(&DataKey::Feeds)
            .unwrap_or(Vec::new(&env))
    }

    /// Returns a guarded median price at [`TARGET_DECIMALS`] decimals plus feed audit trail.
    pub fn guarded_price(env: Env) -> GuardedPriceResult {
        let feeds: Vec<FeedConfig> = env
            .storage()
            .instance()
            .get(&DataKey::Feeds)
            .unwrap_or_else(|| panic_with_error!(&env, PriceGuardError::NotInitialized));
        if feeds.is_empty() {
            panic_with_error!(&env, PriceGuardError::FeedConfig);
        }

        let staleness: u64 = env
            .storage()
            .instance()
            .get(&DataKey::Staleness)
            .unwrap_or_else(|| panic_with_error!(&env, PriceGuardError::NotInitialized));
        let outlier_bps: u32 = env
            .storage()
            .instance()
            .get(&DataKey::OutlierBps)
            .unwrap_or_else(|| panic_with_error!(&env, PriceGuardError::NotInitialized));

        let now = env.ledger().timestamp();
        let feed_count = feeds.len().min(MAX_FEEDS as u32) as usize;
        let mut readings: [FeedReading; MAX_FEEDS] = [FeedReading {
            feed_index: 0,
            price: None,
            timestamp: None,
        }; MAX_FEEDS];
        let mut labels = Vec::new(&env);

        for i in 0..feed_count {
            let cfg = feeds.get(i as u32).unwrap();
            labels.push_back(cfg.label.clone());
            readings[i].feed_index = i as u32;
            match read_feed(&env, &cfg) {
                Some((price, ts)) => {
                    readings[i].price = Some(price);
                    readings[i].timestamp = Some(ts);
                }
                None => {
                    readings[i].price = None;
                    readings[i].timestamp = None;
                }
            }
        }

        let outcome = evaluate_guard(&readings[..feed_count], now, staleness, outlier_bps)
            .unwrap_or_else(|e| panic_with_error!(&env, map_guard_error(e)));

        let mut used_labels = Vec::new(&env);
        let mut obs_ts = 0u64;
        for j in 0..outcome.used_count {
            let idx = outcome.used_feed_indexes[j] as usize;
            used_labels.push_back(labels.get(idx as u32).unwrap());
            if let Some(ts) = readings[idx].timestamp {
                obs_ts = obs_ts.max(ts);
            }
        }

        let mut rejected = Vec::new(&env);
        for j in 0..outcome.rejected_count {
            let item = outcome.rejected[j];
            let label = labels.get(item.feed_index).unwrap();
            rejected.push_back(RejectedReport {
                label,
                reason: reason_code(item.reason),
            });
        }

        GuardedPriceResult {
            median_price: outcome.median_price,
            price_decimals: TARGET_DECIMALS,
            observation_timestamp: obs_ts,
            used_feed_labels: used_labels,
            rejected,
        }
    }
}

fn map_guard_error(e: GuardError) -> PriceGuardError {
    match e {
        GuardError::NoFeeds | GuardError::AllStale | GuardError::AllOutliers
        | GuardError::NoValidAfterFilter => PriceGuardError::GuardFailed,
    }
}

fn reason_code(r: RejectReason) -> u32 {
    match r {
        RejectReason::Stale => 1,
        RejectReason::Outlier => 2,
        RejectReason::MissingPrice => 3,
    }
}

fn require_admin(env: &Env, admin: &Address) -> Result<(), PriceGuardError> {
    let stored: Address = env
        .storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(PriceGuardError::NotInitialized)?;
    if stored != *admin {
        return Err(PriceGuardError::Unauthorized);
    }
    Ok(())
}

fn read_feed(env: &Env, cfg: &FeedConfig) -> Option<(i128, u64)> {
    match cfg.kind {
        FeedKind::Sep40 => read_sep40(env, &cfg.address, &cfg.sep40_symbol),
        FeedKind::RedStone => read_redstone(env, &cfg.address),
        FeedKind::Chainlink => read_chainlink(
            env,
            &cfg.address,
            &cfg.chainlink_data_id,
            cfg.chainlink_decimals,
        ),
        FeedKind::Mock => read_mock(env, &cfg.address),
    }
}

fn read_redstone(env: &Env, feed: &Address) -> Option<(i128, u64)> {
    let empty: Vec<Val> = Vec::new(env);
    let data: RedStonePriceData =
        match env.try_invoke_contract::<RedStonePriceData, InvokeError>(
            feed,
            &Symbol::new(env, "read_price_data"),
            empty.clone(),
        ) {
            Ok(Ok(d)) => d,
            _ => return None,
        };
    let price_u = data.price.to_u128()?;
    let price_i = i128::try_from(price_u).ok()?;
    let decimals: u64 = env.invoke_contract(feed, &Symbol::new(env, "decimals"), empty);
    let scaled = scale_to_target(price_i, decimals as u32)?;
    let ts_secs = data
        .write_timestamp
        .checked_div(1000)
        .unwrap_or(data.write_timestamp);
    Some((scaled, ts_secs))
}

fn read_sep40(env: &Env, oracle: &Address, sym: &Symbol) -> Option<(i128, u64)> {
    let asset = Sep40Asset::Other(sym.clone());
    let mut args: Vec<Val> = Vec::new(env);
    args.push_back(asset.into_val(env));
    let data: Option<PriceData> = env.invoke_contract(oracle, &Symbol::new(env, "lastprice"), args);
    let pd = data?;
    let dec_args: Vec<Val> = Vec::new(env);
    let decimals: u32 = env.invoke_contract(oracle, &Symbol::new(env, "decimals"), dec_args);
    let scaled = scale_to_target(pd.price, decimals)?;
    Some((scaled, pd.timestamp))
}

fn read_chainlink(env: &Env, proxy: &Address, data_id: &BytesN<32>, decimals: u32) -> Option<(i128, u64)> {
    let mut args: Vec<Val> = Vec::new(env);
    args.push_back(data_id.into_val(env));
    args.push_back(decimals.into_val(env));
    let round: ChainlinkRound =
        match env.try_invoke_contract::<ChainlinkRound, InvokeError>(
            proxy,
            &Symbol::new(env, "latest_round"),
            args,
        ) {
            Ok(Ok(r)) => r,
            _ => return None,
        };
    let answer = round.answer.to_i128()?;
    let scaled = scale_to_target(answer, decimals)?;
    Some((scaled, round.timestamp))
}

fn read_mock(env: &Env, feed: &Address) -> Option<(i128, u64)> {
    let args: Vec<Val> = Vec::new(env);
    let snap: MockPriceSnapshot = env.invoke_contract(feed, &Symbol::new(env, "last_price"), args);
    let dec_args: Vec<Val> = Vec::new(env);
    let decimals: u32 = env.invoke_contract(feed, &Symbol::new(env, "decimals"), dec_args);
    let scaled = scale_to_target(snap.price, decimals)?;
    Some((scaled, snap.timestamp))
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct MockPriceSnapshot {
    pub price: i128,
    pub timestamp: u64,
}

fn scale_to_target(price: i128, feed_decimals: u32) -> Option<i128> {
    if feed_decimals == TARGET_DECIMALS {
        return Some(price);
    }
    if feed_decimals < TARGET_DECIMALS {
        let shift = TARGET_DECIMALS - feed_decimals;
        let factor = pow10_i128(shift)?;
        price.checked_mul(factor)
    } else {
        let shift = feed_decimals - TARGET_DECIMALS;
        let factor = pow10_i128(shift)?;
        Some(price / factor)
    }
}

fn pow10_i128(exp: u32) -> Option<i128> {
    if exp > 38 {
        return None;
    }
    let mut v: i128 = 1;
    for _ in 0..exp {
        v = v.checked_mul(10)?;
    }
    Some(v)
}

const fn hex32(hex: &str) -> [u8; 32] {
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(bytes[i * 2]) * 16 + nibble(bytes[i * 2 + 1]);
        i += 1;
    }
    out
}

const fn nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Staleness,
    OutlierBps,
    Feeds,
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{
        symbol_short, testutils::Address as _, testutils::Ledger, Address, Env,
    };

    #[contract]
    struct Sep40Stub;

    #[contractimpl]
    impl Sep40Stub {
        pub fn lastprice(_env: Env, _asset: Sep40Asset) -> Option<PriceData> {
            Some(PriceData {
                price: 100_000_000_000_000i128,
                timestamp: 10,
            })
        }

        pub fn decimals(_env: Env) -> u32 {
            14
        }
    }

    fn feed_vec(env: &Env, entries: &[FeedConfig]) -> Vec<FeedConfig> {
        let mut v = Vec::new(env);
        for e in entries {
            v.push_back(e.clone());
        }
        v
    }

    #[test]
    fn guarded_price_uses_stub() {
        let env = Env::default();
        let admin = Address::generate(&env);
        let stub = env.register(Sep40Stub, ());
        let guard_id = env.register(PriceGuardContract, ());
        let client = PriceGuardContractClient::new(&env, &guard_id);

        let cfg = FeedConfig {
            label: symbol_short!("stub"),
            address: stub,
            kind: FeedKind::Sep40,
            sep40_symbol: symbol_short!("BTC"),
            chainlink_data_id: BytesN::from_array(&env, &[0u8; 32]),
            chainlink_decimals: 18,
        };
        client.init(
            &admin,
            &600u64,
            &500u32,
            &feed_vec(&env, &[cfg]),
        );
        env.ledger().set_timestamp(10);
        let res = client.guarded_price();
        assert_eq!(res.median_price, 100_000_000_000_000);
        assert_eq!(res.used_feed_labels.len(), 1);
    }
}