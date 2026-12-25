//! Exact media clocks, interval semantics and normalized fractions.
mod arithmetic;
mod conversion;
mod fraction;
mod frame_grid;
mod progress_span;
mod range;
pub use conversion::TimeRounding;
pub use frame_grid::FrameGrid;
pub use progress_span::ProgressSpan;
pub use range::MediaTimeRange;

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
    timescale: u32,
}
impl MediaTime {
    pub const ZERO: Self = Self {
        ticks: 0,
        timescale: 1,
    };
    pub fn new(ticks: i64, timescale: u32) -> Result<Self> {
        if timescale == 0 {
            return Err(TimeError::InvalidArgument);
        }
        Ok(Self { ticks, timescale })
    }
    pub fn ticks(self) -> i64 {
        self.ticks
    }
    pub fn timescale(self) -> u32 {
        self.timescale
    }
    pub fn seconds(self) -> f64 {
        self.ticks as f64 / self.timescale as f64
    }
    /// Exact arithmetic; reduces before checking the representable i64/u32 domain.
    pub fn checked_add(self, rhs: Self) -> Result<Self> {
        Self::from_ratio(
            i128::from(self.ticks) * i128::from(rhs.timescale)
                + i128::from(rhs.ticks) * i128::from(self.timescale),
            u128::from(self.timescale) * u128::from(rhs.timescale),
        )
    }
    pub fn checked_sub(self, rhs: Self) -> Result<Self> {
        Self::from_ratio(
            i128::from(self.ticks) * i128::from(rhs.timescale)
                - i128::from(rhs.ticks) * i128::from(self.timescale),
            u128::from(self.timescale) * u128::from(rhs.timescale),
        )
    }
    pub fn checked_scale(self, numerator: i64, denominator: u32) -> Result<Self> {
        if denominator == 0 {
            return Err(TimeError::InvalidArgument);
        }
        Self::from_ratio(
            i128::from(self.ticks) * i128::from(numerator),
            u128::from(self.timescale) * u128::from(denominator),
        )
    }
    fn from_ratio(n: i128, d: u128) -> Result<Self> {
        let common = gcd(n.unsigned_abs(), d);
        Self::new(
            i64::try_from(n / common as i128).map_err(|_| TimeError::InvalidArgument)?,
            u32::try_from(d / common).map_err(|_| TimeError::InvalidArgument)?,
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
        let common = gcd(self.ticks.unsigned_abs().into(), self.timescale.into()) as u32;
        (self.ticks / i64::from(common)).hash(state);
        (self.timescale / common).hash(state);
    }
}
impl PartialOrd for MediaTime {
    fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
        Some(self.cmp(rhs))
    }
}
impl Ord for MediaTime {
    fn cmp(&self, rhs: &Self) -> Ordering {
        (self.ticks as i128 * rhs.timescale as i128)
            .cmp(&(rhs.ticks as i128 * self.timescale as i128))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn exact_time_comparison_handles_large_and_negative_values() {
        assert_eq!(
            MediaTime::new(1001, 30000).unwrap(),
            MediaTime::new(2002, 60000).unwrap()
        );
        assert!(MediaTime::new(i64::MAX, u32::MAX).unwrap() > MediaTime::ZERO);
        assert!(MediaTime::new(i64::MIN, 1).unwrap() < MediaTime::ZERO);
        assert_eq!(MediaTime::new(1, 0), Err(TimeError::InvalidArgument));
    }

    #[test]
    fn equal_times_share_hash_keys_across_clock_scales() -> Result<()> {
        let negative = MediaTime::new(i64::MIN, 2)?;
        let precise = MediaTime::new(9_007_199_254_740_993, 1001)?;
        let keys = HashSet::from([MediaTime::ZERO, negative, precise]);
        assert!(keys.contains(&MediaTime::new(0, u32::MAX)?));
        assert!(keys.contains(&MediaTime::new(i64::MIN / 2, 1)?));
        assert!(keys.contains(&MediaTime::new(precise.ticks() * 2, 2002)?));
        assert!(!keys.contains(&MediaTime::new(precise.ticks() * 2 + 1, 2002)?));
        Ok(())
    }
}
