//! Checked media intervals over signed exact clocks.
use crate::{MediaTime, Result, TimeError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaTimeRange {
    pub start: MediaTime,
    pub duration: MediaTime,
}
impl MediaTimeRange {
    /// Compare both interval endpoints in the exact rational domain. No
    /// intermediate sum has to fit the public i64/u32 clock.
    pub fn aligned_with(self, other: Self, tolerance: MediaTime) -> Result<bool> {
        if self.duration < MediaTime::ZERO
            || other.duration < MediaTime::ZERO
            || tolerance < MediaTime::ZERO
        {
            return Err(TimeError::InvalidArgument);
        }
        let close = |a: MediaTime, b: MediaTime| {
            !a.compare_to_sum(b, tolerance).is_gt() && !b.compare_to_sum(a, tolerance).is_gt()
        };
        if !close(self.start, other.start) {
            return Ok(false);
        }
        if let (Ok(a), Ok(b)) = (self.end(), other.end()) {
            return Ok(close(a, b));
        }
        use num_bigint::BigInt;
        use num_rational::BigRational;
        let q =
            |t: MediaTime| BigRational::new(BigInt::from(t.ticks()), BigInt::from(t.timescale()));
        let difference = q(self.start) + q(self.duration) - q(other.start) - q(other.duration);
        let tolerance = q(tolerance);
        Ok(difference >= -tolerance.clone() && difference <= tolerance)
    }
    pub fn end(self) -> Result<MediaTime> {
        self.start.checked_add(self.duration)
    }
    pub fn new(start: MediaTime, duration: MediaTime) -> Result<Self> {
        if !duration.is_nonnegative() {
            return Err(TimeError::InvalidArgument);
        }
        Ok(Self { start, duration })
    }
    pub fn contains(self, time: MediaTime, closed: bool) -> bool {
        self.duration.ticks() > 0
            && time >= self.start
            && match time.compare_to_sum(self.start, self.duration) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal => closed,
                std::cmp::Ordering::Greater => false,
            }
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.duration.ticks() > 0
            && other.duration.ticks() > 0
            && self
                .start
                .compare_to_sum(other.start, other.duration)
                .is_lt()
            && other
                .start
                .compare_to_sum(self.start, self.duration)
                .is_lt()
    }
    pub fn fits_nonnegative_timeline(self, duration: MediaTime, require_nonempty: bool) -> bool {
        self.start.is_nonnegative()
            && (!require_nonempty || self.duration.ticks() > 0)
            && !duration.compare_to_sum(self.start, self.duration).is_lt()
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;
    #[test]
    fn interval_alignment_does_not_narrow_unrepresentable_endpoint_sums() {
        let t = |n, d| MediaTime::new(n, d).unwrap();
        let a = MediaTimeRange::new(t(1, 65537), t(1, 65539)).unwrap();
        assert!(a.end().is_err());
        assert!(a.aligned_with(a, MediaTime::ZERO).unwrap());
        let b = MediaTimeRange::new(a.start, t(2, 65539)).unwrap();
        assert!(!a.aligned_with(b, MediaTime::ZERO).unwrap());
        assert!(a.aligned_with(b, t(1, 65539)).unwrap());
        let a = MediaTimeRange::new(t(i64::MAX, 1), t(i64::MAX, 1)).unwrap();
        let b = MediaTimeRange::new(a.start, t(i64::MAX - 1, 1)).unwrap();
        assert!(a.end().is_err());
        assert!(a.aligned_with(b, t(1, 1)).unwrap());
        assert!(!a.aligned_with(b, MediaTime::ZERO).unwrap());
    }
}
