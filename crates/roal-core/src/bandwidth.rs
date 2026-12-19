//! Upload speed model: a random global budget split between torrents by swarm shape,
//! wall-clock upload accounting, and the upload reported to trackers.

use std::time::Duration;

use rand::{Rng, RngExt};

use crate::types::BytesPerSecond;

/// The unit in which real clients upload: peers request pieces in blocks of 16 KiB.
pub(crate) const BLOCK_SIZE: u64 = 16 * 1024;

/// The `uploaded` value announced for `uploaded` bytes: whole blocks only (rounded down), as a
/// real client only counts the blocks it sent. Monotonic: a larger upload never reports less.
pub(crate) const fn reported_upload(uploaded: u64) -> u64 {
    uploaded - uploaded % BLOCK_SIZE
}

/// JOAL's `PeersAwareWeightCalculator`: favours swarms with many leechers relative to seeders.
///
/// `seeders` excludes ourselves. A swarm without other seeders, or without leechers, gets 0.
pub(crate) fn weight(seeders: u32, leechers: u32) -> f64 {
    if seeders == 0 || leechers == 0 {
        return 0.0;
    }
    let leechers = f64::from(leechers);
    let ratio = leechers / (f64::from(seeders) + leechers);
    ratio * 100.0 * ratio * leechers
}

/// A random global speed, uniform in `[min, max)` kB/s (`max` when both are equal), in bytes/s.
pub(crate) fn random_global_speed(rng: &mut impl Rng, min_kb: u64, max_kb: u64) -> BytesPerSecond {
    let min = BytesPerSecond::from_kilobytes(min_kb);
    let max = BytesPerSecond::from_kilobytes(max_kb);
    if min >= max {
        max
    } else {
        BytesPerSecond(rng.random_range(min.get()..max.get()))
    }
}

/// Splits `global` proportionally to `weights` (rounding down). All zero when no torrent has
/// any weight.
pub(crate) fn distribute(global: BytesPerSecond, weights: &[f64]) -> Vec<BytesPerSecond> {
    let total: f64 = weights.iter().filter(|w| w.is_finite() && **w > 0.0).sum();
    weights
        .iter()
        .map(|&w| {
            if total <= 0.0 || !w.is_finite() || w <= 0.0 {
                return BytesPerSecond::ZERO;
            }
            // The share is in [0, 1], so the product never exceeds `global`; `as` saturates.
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss
            )]
            let speed = (global.get() as f64 * (w / total)).floor() as u64;
            BytesPerSecond(speed.min(global.get()))
        })
        .collect()
}

/// Upload accumulated at a varying speed over wall-clock time, without drift: sub-byte remainders
/// are carried between updates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Meter {
    uploaded: u64,
    /// Byte-nanoseconds not yet converted into whole bytes (always < 1e9).
    remainder: u64,
}

impl Meter {
    pub(crate) const fn uploaded(&self) -> u64 {
        self.uploaded
    }

    /// Adds `elapsed` at `speed`; returns the number of whole bytes added.
    pub(crate) fn advance(&mut self, speed: BytesPerSecond, elapsed: Duration) -> u64 {
        const NANOS: u128 = 1_000_000_000;
        let total = u128::from(speed.get())
            .saturating_mul(elapsed.as_nanos())
            .saturating_add(u128::from(self.remainder));
        let bytes = u64::try_from(total / NANOS).unwrap_or(u64::MAX);
        // `total % NANOS` < 1e9 always fits in a u64.
        self.remainder = u64::try_from(total % NANOS).unwrap_or(0);
        self.uploaded = self.uploaded.saturating_add(bytes);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= b.abs() * 1e-6 + 1e-9
    }

    // Port of PeersAwareWeightCalculatorTest.
    #[test]
    fn weights_match_joal() {
        for (seeders, leechers, expected) in [
            (1, 1, 25.0),
            (2, 1, 11.111_111),
            (30, 1, 0.104_058_273),
            (2, 100, 9_611.687_812),
            (2000, 150, 73.012_439_16),
            (150, 2000, 173_066.522_4),
            (80, 2000, 184_911.242_6),
            (2000, 2000, 50_000.0),
        ] {
            let w = weight(seeders, leechers);
            assert!(
                close(w, expected),
                "({seeders}, {leechers}) = {w}, expected {expected}"
            );
        }
        assert!(weight(0, 100).abs() < f64::EPSILON);
        assert!(weight(100, 0).abs() < f64::EPSILON);
        assert!(weight(0, 0).abs() < f64::EPSILON);
    }

    #[test]
    fn random_speed_is_in_range() {
        let mut rng = StdRng::seed_from_u64(42);
        for _ in 0..1000 {
            let s = random_global_speed(&mut rng, 30, 160).get();
            assert!((30_000..160_000).contains(&s), "{s}");
        }
        assert_eq!(
            random_global_speed(&mut rng, 50, 50),
            BytesPerSecond(50_000)
        );
        assert_eq!(random_global_speed(&mut rng, 0, 0), BytesPerSecond::ZERO);
    }

    #[test]
    fn distribution_is_proportional() {
        let speeds = distribute(BytesPerSecond(100_000), &[weight(1, 1), weight(1, 1), 0.0]);
        assert_eq!(
            speeds,
            [
                BytesPerSecond(50_000),
                BytesPerSecond(50_000),
                BytesPerSecond::ZERO
            ]
        );
        let speeds = distribute(BytesPerSecond(1000), &[1.0, 3.0]);
        assert_eq!(speeds, [BytesPerSecond(250), BytesPerSecond(750)]);
        assert_eq!(
            distribute(BytesPerSecond(1000), &[0.0, 0.0]),
            [BytesPerSecond::ZERO; 2]
        );
        assert_eq!(
            distribute(BytesPerSecond(1000), &[]),
            Vec::<BytesPerSecond>::new()
        );
        // Property: the sum never exceeds the budget.
        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..500 {
            let weights: Vec<f64> = (0..rng.random_range(1..20))
                .map(|_| f64::from(rng.random_range(0..10_000_u32)))
                .collect();
            let global = BytesPerSecond(rng.random_range(0..10_000_000));
            let total: u64 = distribute(global, &weights).iter().map(|s| s.get()).sum();
            assert!(total <= global.get());
        }
    }

    #[test]
    fn meter_accumulates_without_drift() {
        let mut meter = Meter::default();
        // 3 bytes/s, advanced in 1/7 s steps for 7 s: exactly 21 bytes.
        for _ in 0..49 {
            meter.advance(BytesPerSecond(3), Duration::from_nanos(142_857_143));
        }
        assert_eq!(meter.uploaded(), 21);
        let mut meter = Meter::default();
        assert_eq!(
            meter.advance(BytesPerSecond(51_200), Duration::from_secs(5)),
            256_000
        );
        assert_eq!(
            meter.advance(BytesPerSecond(1), Duration::from_millis(400)),
            0
        );
        assert_eq!(
            meter.advance(BytesPerSecond(1), Duration::from_millis(600)),
            1
        );
        assert_eq!(meter.uploaded(), 256_001);
        let mut meter = Meter::default();
        assert_eq!(
            meter.advance(BytesPerSecond(u64::MAX), Duration::from_secs(u64::MAX)),
            u64::MAX
        );
    }

    #[test]
    fn reported_upload_is_whole_blocks_rounded_down() {
        for (uploaded, reported) in [
            (0, 0),
            (1, 0),
            (16_383, 0),
            (16_384, 16_384),
            (16_385, 16_384),
            (50_000, 49_152),
            (1_048_576, 1_048_576),
            (u64::MAX, u64::MAX - (BLOCK_SIZE - 1)),
        ] {
            assert_eq!(reported_upload(uploaded), reported, "{uploaded}");
        }
        // Property: a multiple of the block size, at most one block below the exact value, and
        // monotonic along a growing upload.
        let mut rng = StdRng::seed_from_u64(16);
        let mut meter = Meter::default();
        let mut previous = 0;
        for _ in 0..10_000 {
            meter.advance(
                BytesPerSecond(rng.random_range(0..200_000)),
                Duration::from_millis(rng.random_range(0..2_000)),
            );
            let exact = meter.uploaded();
            let reported = reported_upload(exact);
            assert_eq!(reported % BLOCK_SIZE, 0);
            assert!(reported <= exact && exact - reported < BLOCK_SIZE);
            assert!(reported >= previous);
            previous = reported;
        }
    }
}
