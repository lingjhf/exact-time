//! Exact media clocks, interval semantics and normalized fractions.
mod arithmetic;
mod clock;
pub use clock::{MediaDuration, TimeBase};
pub use wide::{PhaseCursor, SamplePosition, TimeMapping};
mod conversion;
mod fraction;
mod frame_grid;
mod range;
mod sequence;
mod span;
mod types;
mod wide;
pub use conversion::Rounding;
pub use frame_grid::FrameGrid;
pub use range::{RangeDifference, TimeRange};
pub use sequence::{
    CompactSampleCursor, ExactInterpolator, FrameCursor, RoundedInterpolator, SampleCursor,
    TimeTransform,
};
pub use span::TimeSpan;
pub use types::{
    DurationRatio, FrameRate, OutputClock, OutputEndpoints, SampleGrid, TimeAnchors, TimeRatio,
    TimeScale,
};

use crate::{Result, TimeError};
use arithmetic::gcd;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

/// An exact signed media time in ticks per second.
///
/// Equality, ordering, and hashing use the represented instant.
#[derive(Clone, Copy, Debug)]
pub struct MediaTime {
    ticks: i64,
    timescale: std::num::NonZeroU32,
}
impl MediaTime {
    /// Earliest representable instant.
    pub const MIN: Self = Self::from_secs(i64::MIN);
    /// Latest representable instant.
    pub const MAX: Self = Self::from_secs(i64::MAX);
    /// Canonical zero on the one-tick clock.
    pub const ZERO: Self = Self {
        ticks: 0,
        timescale: std::num::NonZeroU32::MIN,
    };
    /// Store the supplied ticks and positive timescale without reducing them.
    ///
    /// # Errors
    /// Returns `ZeroTimescale` for a zero tick rate.
    pub const fn from_raw_ticks(ticks: i64, ticks_per_second: u32) -> Result<Self> {
        let Some(timescale) = std::num::NonZeroU32::new(ticks_per_second) else {
            return Err(TimeError::ZeroTimescale);
        };
        Ok(Self { ticks, timescale })
    }
    /// Store ticks on a validated clock.
    pub const fn from_ticks(ticks: i64, scale: TimeScale) -> Self {
        Self {
            ticks,
            timescale: scale.0,
        }
    }
    /// Whole seconds.
    pub const fn from_secs(seconds: i64) -> Self {
        Self::from_ticks(seconds, TimeScale::SECONDS)
    }
    /// Millisecond clock.
    pub const fn from_millis(milliseconds: i64) -> Self {
        Self::from_ticks(milliseconds, TimeScale::MILLISECONDS)
    }
    /// Microsecond clock.
    pub const fn from_micros(microseconds: i64) -> Self {
        Self::from_ticks(microseconds, TimeScale::MICROSECONDS)
    }
    /// Nanosecond clock.
    pub const fn from_nanos(nanoseconds: i64) -> Self {
        Self::from_ticks(nanoseconds, TimeScale::NANOSECONDS)
    }
    /// Validated clock for use in tick batches.
    pub const fn scale(self) -> TimeScale {
        TimeScale(self.timescale)
    }
    /// Signed count on this clock.
    pub const fn ticks(self) -> i64 {
        self.ticks
    }
    /// Positive number of ticks per second.
    pub const fn ticks_per_second(self) -> u32 {
        self.timescale.get()
    }
    /// Nearest binary64 seconds, ties to even. Use rational comparisons for ordering.
    pub fn as_secs_f64(self) -> f64 {
        let n = self.ticks.unsigned_abs();
        let d = self.ticks_per_second();
        if n <= 1 << 53 {
            return self.ticks as f64 / f64::from(d);
        }
        // The numerator may not round-trip through binary64. Normalize the
        // ratio before division so the single rounding step uses exact bits.
        let n = u128::from(n);
        let d = u128::from(d);
        let mut exponent = d.leading_zeros() - n.leading_zeros();
        if n < d << exponent {
            exponent -= 1;
        }
        let top = n << 52u32.saturating_sub(exponent);
        let bottom = d << exponent.saturating_sub(52);
        let q = top / bottom;
        let twice = 2 * (top % bottom);
        let up = twice > bottom || (twice == bottom && q & 1 != 0);
        let sign = (self.ticks as u64) & (1 << 63);
        f64::from_bits(sign | ((u64::from(exponent + 1022) << 52) + q as u64 + u64::from(up)))
    }
    fn delta(self, other: Self) -> i128 {
        i128::from(self.ticks) * i128::from(other.ticks_per_second())
            - i128::from(other.ticks) * i128::from(self.ticks_per_second())
    }

    fn from_magnitude(n: u128, negative: bool, scale: u32) -> Result<Self> {
        if n > i64::MAX as u128 + u128::from(negative) {
            return Err(TimeError::Overflow);
        }
        Self::from_raw_ticks(
            if negative {
                (n as i64).wrapping_neg()
            } else {
                n as i64
            },
            scale,
        )
    }

    /// Exact arithmetic; reduces before checking the representable i64/u32 domain.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_add(self, rhs: Self) -> Result<Self> {
        if self.ticks_per_second() == rhs.ticks_per_second() {
            return Self::from_ratio(
                i128::from(self.ticks) + i128::from(rhs.ticks),
                self.ticks_per_second().into(),
            );
        }
        Self::from_ratio(
            i128::from(self.ticks) * i128::from(rhs.ticks_per_second())
                + i128::from(rhs.ticks) * i128::from(self.ticks_per_second()),
            u128::from(self.ticks_per_second()) * u128::from(rhs.ticks_per_second()),
        )
    }
    /// Exact difference reduced before checking the output domain.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_sub(self, rhs: Self) -> Result<Self> {
        if self.ticks_per_second() == rhs.ticks_per_second() {
            return Self::from_ratio(
                i128::from(self.ticks) - i128::from(rhs.ticks),
                self.ticks_per_second().into(),
            );
        }
        Self::from_ratio(
            self.delta(rhs),
            u128::from(self.ticks_per_second()) * u128::from(rhs.ticks_per_second()),
        )
    }
    /// Multiply by a signed numerator over a positive denominator.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the reduced
    /// result cannot fit in i64/u32.
    pub fn checked_mul_fraction(self, numerator: i64, denominator: u32) -> Result<Self> {
        if denominator == 0 {
            return Err(TimeError::DivisionByZero);
        }
        Self::from_ratio(
            i128::from(self.ticks) * i128::from(numerator),
            u128::from(self.ticks_per_second()) * u128::from(denominator),
        )
    }
    fn from_ratio(n: i128, d: u128) -> Result<Self> {
        if let (Ok(ticks), Ok(scale)) = (i64::try_from(n), u32::try_from(d)) {
            let common = gcd(ticks.unsigned_abs().into(), scale.into()) as u32;
            return Ok(Self {
                ticks: ticks / i64::from(common),
                timescale: std::num::NonZeroU32::new(scale / common).unwrap(),
            });
        }
        if d.is_power_of_two() {
            let shift = n.trailing_zeros().min(d.trailing_zeros());
            return Self::from_raw_ticks(
                i64::try_from(n >> shift).map_err(|_| TimeError::Overflow)?,
                u32::try_from(d >> shift).map_err(|_| TimeError::Overflow)?,
            );
        }
        if n.unsigned_abs() <= u128::from(u64::MAX) && d <= u128::from(u64::MAX) {
            let common = gcd(n.unsigned_abs(), d) as u64;
            return Self::from_magnitude(
                u128::from(n.unsigned_abs() as u64 / common),
                n < 0,
                u32::try_from(d as u64 / common).map_err(|_| TimeError::Overflow)?,
            );
        }
        let common = gcd(n.unsigned_abs(), d);
        Self::from_raw_ticks(
            i64::try_from(n / common as i128).map_err(|_| TimeError::Overflow)?,
            u32::try_from(d / common).map_err(|_| TimeError::Overflow)?,
        )
    }
}
impl PartialEq for MediaTime {
    fn eq(&self, rhs: &Self) -> bool {
        self.cmp(rhs) == Ordering::Equal
    }
}
impl Eq for MediaTime {}
impl Hash for MediaTime {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let common = gcd(
            self.ticks.unsigned_abs().into(),
            self.ticks_per_second().into(),
        ) as u32;
        (self.ticks / i64::from(common)).hash(state);
        (self.ticks_per_second() / common).hash(state);
    }
}
impl PartialOrd for MediaTime {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}
impl Ord for MediaTime {
    fn cmp(&self, rhs: &Self) -> Ordering {
        (self.ticks as i128 * rhs.ticks_per_second() as i128)
            .cmp(&(rhs.ticks as i128 * self.ticks_per_second() as i128))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn exact_time_comparison_handles_large_and_negative_values() {
        assert_eq!(
            MediaTime::from_raw_ticks(1001, 30000).unwrap(),
            MediaTime::from_raw_ticks(2002, 60000).unwrap()
        );
        assert!(MediaTime::from_raw_ticks(i64::MAX, u32::MAX).unwrap() > MediaTime::ZERO);
        assert!(MediaTime::from_raw_ticks(i64::MIN, 1).unwrap() < MediaTime::ZERO);
        assert_eq!(
            MediaTime::from_raw_ticks(1, 0),
            Err(TimeError::ZeroTimescale)
        );
    }

    #[test]
    fn equal_times_share_hash_keys_across_clock_scales() -> Result<()> {
        let negative = MediaTime::from_raw_ticks(i64::MIN, 2)?;
        let precise = MediaTime::from_raw_ticks(9_007_199_254_740_993, 1001)?;
        let keys = HashSet::from([MediaTime::ZERO, negative, precise]);
        assert!(keys.contains(&MediaTime::from_raw_ticks(0, u32::MAX)?));
        assert!(keys.contains(&MediaTime::from_raw_ticks(i64::MIN / 2, 1)?));
        assert!(keys.contains(&MediaTime::from_raw_ticks(precise.ticks() * 2, 2002)?));
        assert!(!keys.contains(&MediaTime::from_raw_ticks(precise.ticks() * 2 + 1, 2002)?));
        Ok(())
    }
}
