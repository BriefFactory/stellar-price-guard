#![no_std]

/// Basis points denominator (100% = 10_000 bps).
pub const BPS_DENOM: u128 = 10_000;

pub const MAX_FEEDS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    Stale,
    Outlier,
    MissingPrice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RejectedFeed {
    pub feed_index: u32,
    pub reason: RejectReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardOutcome {
    pub median_price: i128,
    pub used_feed_indexes: [u32; MAX_FEEDS],
    pub used_count: usize,
    pub rejected: [RejectedFeed; MAX_FEEDS],
    pub rejected_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardError {
    NoFeeds,
    AllStale,
    AllOutliers,
    NoValidAfterFilter,
}

/// Raw reading from an oracle before guard rules run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedReading {
    pub feed_index: u32,
    pub price: Option<i128>,
    pub timestamp: Option<u64>,
}

/// Median of an odd-length sorted slice.
pub fn median_sorted(sorted: &[i128]) -> Option<i128> {
    if sorted.is_empty() {
        return None;
    }
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Some(sorted[mid])
    } else {
        let left = sorted[mid - 1];
        let right = sorted[mid];
        Some(left.saturating_add(right) / 2)
    }
}

/// Median of values (stack buffer up to MAX_FEEDS).
pub fn median_of(values: &[i128]) -> Option<i128> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: [i128; MAX_FEEDS] = [0; MAX_FEEDS];
    let n = values.len().min(MAX_FEEDS);
    sorted[..n].copy_from_slice(&values[..n]);
    sorted[..n].sort_unstable();
    median_sorted(&sorted[..n])
}

/// Absolute deviation in basis points from reference.
pub fn deviation_bps(reference: i128, value: i128) -> u32 {
    if reference == 0 {
        return if value == 0 { 0 } else { u32::MAX };
    }
    let diff = value.saturating_sub(reference);
    let abs = diff.unsigned_abs();
    let ref_u = reference.unsigned_abs();
    let bps = abs.saturating_mul(BPS_DENOM) / ref_u;
    bps.min(u128::from(u32::MAX)) as u32
}

/// Core guard: drop stale and missing, median, drop outliers, median again.
pub fn evaluate_guard(
    readings: &[FeedReading],
    now_secs: u64,
    staleness_window_secs: u64,
    max_outlier_bps: u32,
) -> Result<GuardOutcome, GuardError> {
    if readings.is_empty() {
        return Err(GuardError::NoFeeds);
    }

    let mut rejected: [RejectedFeed; MAX_FEEDS] = [RejectedFeed {
        feed_index: 0,
        reason: RejectReason::MissingPrice,
    }; MAX_FEEDS];
    let mut rejected_count = 0usize;

    let mut fresh_idx: [u32; MAX_FEEDS] = [0; MAX_FEEDS];
    let mut fresh_price: [i128; MAX_FEEDS] = [0; MAX_FEEDS];
    let mut fresh_count = 0usize;

    for r in readings {
        if rejected_count >= MAX_FEEDS || fresh_count >= MAX_FEEDS {
            break;
        }
        let (price, ts) = match (r.price, r.timestamp) {
            (Some(p), Some(t)) => (p, t),
            _ => {
                rejected[rejected_count] = RejectedFeed {
                    feed_index: r.feed_index,
                    reason: RejectReason::MissingPrice,
                };
                rejected_count += 1;
                continue;
            }
        };
        if now_secs.saturating_sub(ts) > staleness_window_secs {
            rejected[rejected_count] = RejectedFeed {
                feed_index: r.feed_index,
                reason: RejectReason::Stale,
            };
            rejected_count += 1;
            continue;
        }
        fresh_idx[fresh_count] = r.feed_index;
        fresh_price[fresh_count] = price;
        fresh_count += 1;
    }

    if fresh_count == 0 {
        return Err(GuardError::AllStale);
    }

    let first_median = median_of(&fresh_price[..fresh_count]).ok_or(GuardError::NoValidAfterFilter)?;

    let mut used_idx: [u32; MAX_FEEDS] = [0; MAX_FEEDS];
    let mut used_price: [i128; MAX_FEEDS] = [0; MAX_FEEDS];
    let mut used_count = 0usize;

    if fresh_count == 1 {
        used_idx[0] = fresh_idx[0];
        used_price[0] = fresh_price[0];
        used_count = 1;
    } else {
        for i in 0..fresh_count {
            if used_count >= MAX_FEEDS || rejected_count >= MAX_FEEDS {
                break;
            }
            let price = fresh_price[i];
            if deviation_bps(first_median, price) <= max_outlier_bps {
                used_idx[used_count] = fresh_idx[i];
                used_price[used_count] = price;
                used_count += 1;
            } else {
                rejected[rejected_count] = RejectedFeed {
                    feed_index: fresh_idx[i],
                    reason: RejectReason::Outlier,
                };
                rejected_count += 1;
            }
        }
    }

    if used_count == 0 {
        return Err(GuardError::AllOutliers);
    }

    let median_price = median_of(&used_price[..used_count]).ok_or(GuardError::NoValidAfterFilter)?;

    Ok(GuardOutcome {
        median_price,
        used_feed_indexes: used_idx,
        used_count,
        rejected,
        rejected_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    extern crate std;

    fn reading(idx: u32, price: i128, ts: u64) -> FeedReading {
        FeedReading {
            feed_index: idx,
            price: Some(price),
            timestamp: Some(ts),
        }
    }

    fn used_vec(out: &GuardOutcome) -> std::vec::Vec<u32> {
        out.used_feed_indexes[..out.used_count].to_vec()
    }

    #[test]
    fn median_odd_even_and_one() {
        assert_eq!(median_of(&[100]), Some(100));
        assert_eq!(median_of(&[100, 200]), Some(150));
        assert_eq!(median_of(&[100, 200, 300]), Some(200));
        assert_eq!(median_of(&[100, 100, 200, 200]), Some(150));
    }

    #[test]
    fn rejects_stale() {
        let now = 1_000_000u64;
        let window = 300u64;
        let r = evaluate_guard(
            &[reading(0, 50_000, now - window - 1), reading(1, 50_100, now)],
            now,
            window,
            500,
        )
        .unwrap();
        assert_eq!(used_vec(&r), std::vec![1]);
        assert!(r.rejected[..r.rejected_count]
            .iter()
            .any(|x| x.reason == RejectReason::Stale));
    }

    #[test]
    fn all_stale_errors() {
        let now = 1_000u64;
        let err = evaluate_guard(
            &[reading(0, 1, now - 10), reading(1, 2, now - 10)],
            now,
            5,
            500,
        )
        .unwrap_err();
        assert_eq!(err, GuardError::AllStale);
    }

    #[test]
    fn outlier_dropped() {
        let now = 10_000u64;
        let base = 1_000_000i128;
        let r = evaluate_guard(
            &[
                reading(0, base, now),
                reading(1, base + 10, now),
                reading(2, base + 20, now),
                reading(3, base * 2, now),
            ],
            now,
            600,
            100,
        )
        .unwrap();
        assert!(!used_vec(&r).contains(&3));
        assert!(r.rejected[..r.rejected_count]
            .iter()
            .any(|x| x.reason == RejectReason::Outlier));
    }

    #[test]
    fn single_feed_skips_outlier() {
        let now = 5u64;
        let r = evaluate_guard(&[reading(0, 999, now)], now, 10, 1).unwrap();
        assert_eq!(r.median_price, 999);
        assert_eq!(used_vec(&r), std::vec![0]);
    }

    proptest! {
        #[test]
        fn median_in_sorted_range(prices in proptest::collection::vec(-1_000_000i128..1_000_000, 1..12)) {
            let m = median_of(&prices).unwrap();
            let mut sorted = prices.clone();
            sorted.sort_unstable();
            let min = sorted[0];
            let max = *sorted.last().unwrap();
            prop_assert!(m >= min && m <= max);
        }

        #[test]
        fn guard_never_uses_stale(
            now in 10_000u64..1_000_000u64,
            window in 1u64..5_000u64,
            stale_age in 1u64..5_000u64,
        ) {
            let fresh_ts = now;
            let stale_ts = now.saturating_sub(window.saturating_add(stale_age));
            prop_assume!(stale_ts < now.saturating_sub(window));
            let r = evaluate_guard(
                &[
                    reading(0, 100, stale_ts),
                    reading(1, 100, fresh_ts),
                ],
                now,
                window,
                10_000,
            );
            if let Ok(out) = r {
                prop_assert!(!used_vec(&out).contains(&0));
            }
        }
    }
}