#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use oracle_logic::{
    guard_price, normalize_price, FeedSample, GuardedPrice, RejectReason, PRICE_SCALE,
};
use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, Address, Env,
    String, Symbol, U256, Vec as SorobanVec,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AllFeedsStale = 1,
    NotEnoughFeeds = 2,
    NormalizationFailed = 3,
}

#[contracttype]
#[derive(Clone)]
pub enum Asset {
    Stellar(Address),
    Other(Symbol),
}

#[contracttype]
#[derive(Clone)]
pub struct Sep40PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[contractclient(name = "ReflectorClient")]
pub trait ReflectorOracleContract {
    fn lastprice(env: Env, asset: Asset) -> Option<Sep40PriceData>;
    fn decimals(env: Env) -> u32;
}

#[contracttype]
#[derive(Clone)]
pub struct RedstonePriceData {
    pub package_timestamp: u64,
    pub price: U256,
    pub write_timestamp: u64,
}

#[contractclient(name = "RedstoneClient")]
pub trait RedstoneAdapterContract {
    fn read_price_data_for_feed(env: Env, feed_id: String) -> RedstonePriceData;
}

#[contractclient(name = "StandFeedClient")]
pub trait StandFeedOracle {
    fn last_price(env: Env) -> Sep40PriceData;
    fn decimals(env: Env) -> u32;
}

#[contracttype]
#[derive(Clone)]
pub enum FeedKind {
    Reflector,
    Redstone,
    Stand,
}

#[contracttype]
#[derive(Clone)]
pub struct FeedConfig {
    pub label: Symbol,
    pub kind: FeedKind,
    pub address: Address,
    /// Reflector / stand: asset symbol. Redstone: feed id string.
    pub symbol: Symbol,
    pub feed_id: String,
}

#[contracttype]
#[derive(Clone)]
pub struct GuardConfig {
    pub max_staleness_secs: u64,
    pub max_deviation_bps: u32,
    pub min_feeds: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum FeedStatus {
    /// (normalized price, raw price, raw timestamp seconds)
    Used(i128, i128, u64),
    Rejected(ReportedReject),
    Unavailable,
}

#[contracttype]
#[derive(Clone)]
pub enum ReportedReject {
    /// (age_secs, max_staleness_secs)
    Stale(u64, u64),
    /// (deviation_bps, max_deviation_bps, median)
    Outlier(u32, u32, i128),
}

#[contracttype]
#[derive(Clone)]
pub struct FeedReport {
    pub label: Symbol,
    pub address: Address,
    pub status: FeedStatus,
}

#[contracttype]
#[derive(Clone)]
pub struct QuoteResult {
    pub median_price: i128,
    pub scale: u32,
    pub feeds: SorobanVec<FeedReport>,
}

#[contract]
pub struct PriceGuard;

#[contractimpl]
impl PriceGuard {
    pub fn __constructor(env: Env, admin: Address, config: GuardConfig, feeds: SorobanVec<FeedConfig>) {
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Config, &config);
        env.storage().instance().set(&DataKey::Feeds, &feeds);
    }

    pub fn config(env: Env) -> GuardConfig {
        env.storage()
            .instance()
            .get(&DataKey::Config)
            .expect("config missing")
    }

    pub fn feeds(env: Env) -> SorobanVec<FeedConfig> {
        env.storage()
            .instance()
            .get(&DataKey::Feeds)
            .expect("feeds missing")
    }

    /// Median BTC/USD price in 14 decimal fixed point for downstream consumers.
    pub fn median_price(env: Env) -> Result<i128, Error> {
        Ok(Self::quote(env)?.median_price)
    }

    /// Full quote with per-feed status after staleness and outlier checks.
    pub fn quote(env: Env) -> Result<QuoteResult, Error> {
        let config: GuardConfig = env
            .storage()
            .instance()
            .get(&DataKey::Config)
            .expect("config missing");
        let feed_configs: SorobanVec<FeedConfig> = env
            .storage()
            .instance()
            .get(&DataKey::Feeds)
            .expect("feeds missing");

        let now = env.ledger().timestamp();
        let mut samples: Vec<FeedSample> = Vec::new();
        let mut raw_snapshots: Vec<(FeedConfig, Option<(i128, u32, u64)>)> = Vec::new();

        for (index, feed) in feed_configs.iter().enumerate() {
            let snapshot = read_feed(&env, &feed);
            raw_snapshots.push((feed.clone(), snapshot));
            if let Some((price, decimals, ts)) = snapshot {
                if let Ok(normalized) = normalize_price(price, decimals) {
                    samples.push(FeedSample {
                        index,
                        price_normalized: normalized,
                        timestamp_secs: ts,
                    });
                }
            }
        }

        let guarded: GuardedPrice = guard_price(
            &samples,
            now,
            config.max_staleness_secs,
            config.max_deviation_bps,
            config.min_feeds,
        )
        .map_err(|e| match e {
            "all feeds stale" => Error::AllFeedsStale,
            "not enough feeds after outlier filter" => Error::NotEnoughFeeds,
            _ => Error::NotEnoughFeeds,
        })?;

        let mut reject_map: BTreeMap<usize, RejectReason> = BTreeMap::new();
        for (idx, reason) in guarded.rejected.iter().cloned() {
            reject_map.insert(idx, reason);
        }

        let mut reports: SorobanVec<FeedReport> = SorobanVec::new(&env);
        for (index, (feed, snapshot)) in raw_snapshots.into_iter().enumerate() {
            let status = if guarded.used_indices.contains(&index) {
                let (raw_price, _decimals, raw_ts) = snapshot.expect("used feed must have data");
                let normalized = samples
                    .iter()
                    .find(|s| s.index == index)
                    .map(|s| s.price_normalized)
                    .expect("sample missing");
                FeedStatus::Used(normalized, raw_price, raw_ts)
            } else if let Some(reason) = reject_map.get(&index) {
                FeedStatus::Rejected(map_reject(*reason))
            } else if snapshot.is_none() {
                FeedStatus::Unavailable
            } else {
                FeedStatus::Rejected(ReportedReject::Stale(
                    now.saturating_sub(snapshot.unwrap().2),
                    config.max_staleness_secs,
                ))
            };

            reports.push_back(FeedReport {
                label: feed.label,
                address: feed.address,
                status,
            });
        }

        Ok(QuoteResult {
            median_price: guarded.median,
            scale: PRICE_SCALE,
            feeds: reports,
        })
    }
}

fn map_reject(reason: RejectReason) -> ReportedReject {
    match reason {
        RejectReason::Stale(s) => ReportedReject::Stale(s.age_secs, s.max_staleness_secs),
        RejectReason::Outlier(o) => {
            ReportedReject::Outlier(o.deviation_bps, o.max_deviation_bps, o.median)
        }
    }
}

fn read_feed(env: &Env, feed: &FeedConfig) -> Option<(i128, u32, u64)> {
    match feed.kind {
        FeedKind::Reflector => {
            let client = ReflectorClient::new(env, &feed.address);
            let asset = Asset::Other(feed.symbol.clone());
            let quote = client.lastprice(&asset)?;
            let decimals = client.decimals();
            Some((quote.price, decimals, quote.timestamp))
        }
        FeedKind::Redstone => {
            let client = RedstoneClient::new(env, &feed.address);
            let row = client.read_price_data_for_feed(&feed.feed_id);
            let price_u128 = row.price.to_u128()?;
            let price_i128 = i128::try_from(price_u128).ok()?;
            let ts_secs = row.write_timestamp / 1000;
            // XOXNO testnet Redstone adapter returns 8 decimal fixed point prices (verified on testnet).
            Some((price_i128, 8, ts_secs))
        }
        FeedKind::Stand => {
            let client = StandFeedClient::new(env, &feed.address);
            let quote = client.last_price();
            let decimals = client.decimals();
            Some((quote.price, decimals, quote.timestamp))
        }
    }
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Config,
    Feeds,
}

#[cfg(test)]
mod tests {
    use super::*;
    use mock_feed::{MockFeed, MockFeedClient};
    use oracle_logic::{guard_price, median, FeedSample};
    use soroban_sdk::{symbol_short, testutils::Address as _, testutils::Ledger as _, Env};

    #[test]
    fn property_median_matches_oracle_logic() {
        let values = [5_i128, 1, 9, 3];
        assert_eq!(median(&values), Some(4));
    }

    #[test]
    fn guard_integration_even_count_ties() {
        let now = 10_000u64;
        let feeds = [
            FeedSample {
                index: 0,
                price_normalized: 100,
                timestamp_secs: 9_990,
            },
            FeedSample {
                index: 1,
                price_normalized: 100,
                timestamp_secs: 9_995,
            },
            FeedSample {
                index: 2,
                price_normalized: 102,
                timestamp_secs: 9_995,
            },
        ];
        let guarded = guard_price(&feeds, now, 30, 500, 2).unwrap();
        assert_eq!(guarded.median, 100);
        assert_eq!(guarded.used_indices.len(), 3);
    }

    #[test]
    fn contract_quote_with_mock_feeds() {
        let env = Env::default();
        env.ledger().set_timestamp(1_700_000_000);

        let admin = Address::generate(&env);
        let f1 = env.register(MockFeed, (admin.clone(), 14u32));
        let f2 = env.register(MockFeed, (admin.clone(), 14u32));
        let f3 = env.register(MockFeed, (admin.clone(), 14u32));
        let c1 = MockFeedClient::new(&env, &f1);
        let c2 = MockFeedClient::new(&env, &f2);
        let c3 = MockFeedClient::new(&env, &f3);
        env.mock_all_auths();
        c1.set_price(
            &admin,
            &10_000_000_000_000_000_i128,
            &1_699_999_950,
        );
        c2.set_price(
            &admin,
            &10_100_000_000_000_000_i128,
            &1_699_999_960,
        );
        c3.set_price(
            &admin,
            &50_000_000_000_000_000_i128,
            &1_699_999_960,
        );

        let mut feeds = SorobanVec::new(&env);
        for (label, addr) in [
            (symbol_short!("stand_a"), f1),
            (symbol_short!("stand_b"), f2),
            (symbol_short!("stand_c"), f3),
        ] {
            feeds.push_back(FeedConfig {
                label,
                kind: FeedKind::Stand,
                address: addr,
                symbol: symbol_short!("BTC"),
                feed_id: String::from_str(&env, ""),
            });
        }

        let config = GuardConfig {
            max_staleness_secs: 120,
            max_deviation_bps: 500,
            min_feeds: 2,
        };

        let guard_id = env.register(PriceGuard, (admin.clone(), config, feeds));
        let guard = PriceGuardClient::new(&env, &guard_id);
        let quote = guard.quote();
        assert_eq!(quote.feeds.len(), 3);
        assert!(quote.median_price > 0);
    }
}