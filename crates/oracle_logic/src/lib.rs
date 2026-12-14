//! Pure median, staleness, and outlier rules shared by the Soroban contract and tests.

#![no_std]

extern crate alloc;

#[cfg(test)]
use alloc::format;
#[cfg(test)]
use alloc::string::String;
use alloc::vec::Vec;

/// Fixed scale for comparing prices across feeds (matches Reflector testnet decimals).
pub const PRICE_SCALE: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReasonKind {
    Stale,
    Outlier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleReject {
    pub age_secs: u64,
    pub max_staleness_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlierReject {
    pub deviation_bps: u32,
    pub max_deviation_bps: u32,
    pub median: i128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    Stale(StaleReject),
    Outlier(OutlierReject),
}

impl RejectReason {
    #[cfg(test)]
    pub fn detail(&self) -> String {
        match self {
            RejectReason::Stale(s) => {
                format!("age_secs={} max_staleness_secs={}", s.age_secs, s.max_staleness_secs)
            }
            RejectReason::Outlier(o) => format!(
                "deviation_bps={} max_deviation_bps={} median={}",
                o.deviation_bps, o.max_deviation_bps, o.median
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardedPrice {
    pub median: i128,
    pub used_indices: Vec<usize>,
    pub rejected: Vec<(usize, RejectReason)>,
}

/// Normalize `price` at `from_decimals` into [`PRICE_SCALE`] without floating point.
pub fn normalize_price(price: i128, from_decimals: u32) -> Result<i128, &'static str> {
    if from_decimals > PRICE_SCALE {
        let exp = from_decimals - PRICE_SCALE;
        let divisor = pow10_i128(exp)?;
        Ok(price / divisor)
    } else if from_decimals < PRICE_SCALE {
        let exp = PRICE_SCALE - from_decimals;
        let factor = pow10_i128(exp)?;
        price
            .checked_mul(factor)
            .ok_or("price overflow during normalization")
    } else {
        Ok(price)
    }
}

fn pow10_i128(exp: u32) -> Result<i128, &'static str> {
    let mut acc: i128 = 1;
    for _ in 0..exp {
        acc = acc.checked_mul(10).ok_or("decimal scale overflow")?;
    }
    Ok(acc)
}

/// Returns the median of `values`. For an even count, uses the average of the two middle values.
pub fn median(values: &[i128]) -> Option<i128> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid])
    } else {
        let a = sorted[mid - 1];
        let b = sorted[mid];
        Some(a.checked_add(b)?.checked_div(2)?)
    }
}

/// True when `age_secs` is strictly greater than `max_staleness_secs`.
pub fn is_stale(quote_timestamp_secs: u64, now_secs: u64, max_staleness_secs: u64) -> bool {
    now_secs.saturating_sub(quote_timestamp_secs) > max_staleness_secs
}

/// Absolute deviation from `median` in basis points (10_000 = 100%).
pub fn deviation_bps(price: i128, median: i128) -> Option<u32> {
    if median == 0 {
        return None;
    }
    let diff = price.checked_sub(median)?.abs();
    let bps = diff
        .checked_mul(10_000)?
        .checked_div(median.abs())?;
    u32::try_from(bps).ok()
}

pub fn is_outlier(price: i128, median: i128, max_deviation_bps: u32) -> bool {
    match deviation_bps(price, median) {
        Some(bps) => bps > max_deviation_bps,
        None => true,
    }
}

/// Feed snapshot used by the guard algorithm.
#[derive(Debug, Clone, Copy)]
pub struct FeedSample {
    pub index: usize,
    pub price_normalized: i128,
    pub timestamp_secs: u64,
}

/// Apply staleness removal, median, then outlier removal, then median again.
pub fn guard_price(
    feeds: &[FeedSample],
    now_secs: u64,
    max_staleness_secs: u64,
    max_deviation_bps: u32,
    min_feeds_after_filter: u32,
) -> Result<GuardedPrice, &'static str> {
    let mut rejected: Vec<(usize, RejectReason)> = Vec::new();
    let mut fresh: Vec<FeedSample> = Vec::new();

    for feed in feeds {
        if is_stale(feed.timestamp_secs, now_secs, max_staleness_secs) {
            let age = now_secs.saturating_sub(feed.timestamp_secs);
            rejected.push((
                feed.index,
                RejectReason::Stale(StaleReject {
                    age_secs: age,
                    max_staleness_secs,
                }),
            ));
        } else {
            fresh.push(*feed);
        }
    }

    if fresh.is_empty() {
        return Err("all feeds stale");
    }

    let prices: Vec<i128> = fresh.iter().map(|f| f.price_normalized).collect();
    let first_median = median(&prices).ok_or("median unavailable")?;

    let mut inliers: Vec<FeedSample> = Vec::new();
    // With only two fresh quotes, both sit on opposite sides of the mean, so skip outlier drops.
    if fresh.len() <= 2 {
        inliers = fresh.clone();
    } else {
        for feed in &fresh {
            if is_outlier(feed.price_normalized, first_median, max_deviation_bps) {
                let bps = deviation_bps(feed.price_normalized, first_median).unwrap_or(u32::MAX);
                rejected.push((
                    feed.index,
                    RejectReason::Outlier(OutlierReject {
                        deviation_bps: bps,
                        max_deviation_bps,
                        median: first_median,
                    }),
                ));
            } else {
                inliers.push(*feed);
            }
        }
    }

    let min = min_feeds_after_filter as usize;
    if inliers.len() < min {
        return Err("not enough feeds after outlier filter");
    }

    let inlier_prices: Vec<i128> = inliers.iter().map(|f| f.price_normalized).collect();
    let final_median = median(&inlier_prices).ok_or("median unavailable")?;
    let used_indices: Vec<usize> = inliers.iter().map(|f| f.index).collect();

    Ok(GuardedPrice {
        median: final_median,
        used_indices,
        rejected,
    })
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod unit_tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn median_odd_even_and_single() {
        assert_eq!(median(&[5]), Some(5));
        assert_eq!(median(&[1, 3, 2]), Some(2));
        assert_eq!(median(&[10, 20]), Some(15));
        assert_eq!(median(&[4, 1, 3, 2]), Some(2));
    }

    #[test]
    fn staleness_boundary() {
        assert!(!is_stale(100, 150, 50));
        assert!(!is_stale(100, 150, 51));
        assert!(is_stale(100, 151, 50));
    }

    #[test]
    fn outlier_bps() {
        let m = 1_000_000;
        assert_eq!(deviation_bps(m + 50_000, m), Some(500));
        assert!(!is_outlier(m + 50_000, m, 500));
        assert!(is_outlier(m + 60_000, m, 500));
    }

    #[test]
    fn guard_drops_stale_and_outlier() {
        let now = 1_000u64;
        let feeds = [
            FeedSample {
                index: 0,
                price_normalized: 100,
                timestamp_secs: 990,
            },
            FeedSample {
                index: 1,
                price_normalized: 102,
                timestamp_secs: 995,
            },
            FeedSample {
                index: 2,
                price_normalized: 200,
                timestamp_secs: 995,
            },
            FeedSample {
                index: 3,
                price_normalized: 101,
                timestamp_secs: 800,
            },
        ];
        let result = guard_price(&feeds, now, 60, 500, 2).expect("guard");
        assert_eq!(result.median, 101);
        assert_eq!(result.used_indices, vec![0, 1]);
        assert_eq!(result.rejected.len(), 2);
    }

    #[test]
    fn guard_fails_when_all_stale() {
        let feeds = [FeedSample {
            index: 0,
            price_normalized: 10,
            timestamp_secs: 0,
        }];
        assert_eq!(guard_price(&feeds, 1000, 10, 500, 1), Err("all feeds stale"));
    }
}

#[cfg(test)]
mod proptest_median {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn median_is_middle_value(values in proptest::collection::vec(-1_000_000_000_000i128..=1_000_000_000_000i128, 1..=20)) {
            let m = median(&values).expect("median in range");
            let mut sorted = values.clone();
            sorted.sort_unstable();
            let mid = sorted.len() / 2;
            let expected = if sorted.len() % 2 == 1 {
                sorted[mid]
            } else {
                (sorted[mid - 1] + sorted[mid]) / 2
            };
            prop_assert_eq!(m, expected);
        }

        #[test]
        fn stale_iff_age_exceeds_window(
            quote_ts in 0u64..1_000_000u64,
            now in 0u64..1_000_000u64,
            window in 0u64..10_000u64,
        ) {
            let stale = is_stale(quote_ts, now, window);
            let age = now.saturating_sub(quote_ts);
            prop_assert_eq!(stale, age > window);
        }
    }
}