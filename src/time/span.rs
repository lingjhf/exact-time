//! Closed input spans for interpolation and progress.
use crate::{MediaTime, Result, TimeError};

/// Closed input interval with strictly increasing bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeSpan {
    start: MediaTime,
    end: MediaTime,
}
impl TimeSpan {
    /// Exclude the upper endpoint and store the exact duration.
    ///
    /// # Errors
    /// Returns [TimeError::Overflow] if the duration cannot fit.
    pub fn try_into_half_open_range(self) -> Result<crate::TimeRange> {
        crate::TimeRange::from_bounds(self.start, self.end)
    }
    /// Construct a strictly increasing span.
    ///
    /// # Errors
    /// Returns `InvalidBounds` if the start is later than the end. Returns `EmptySpan` for
    /// equal bounds.
    pub fn from_bounds(start: MediaTime, end: MediaTime) -> Result<Self> {
        if end == start {
            return Err(TimeError::EmptySpan);
        }
        if end < start {
            return Err(TimeError::InvalidBounds);
        }
        Ok(Self { start, end })
    }
    /// Construct a closed span with a positive length and representable end.
    ///
    /// # Errors
    /// Returns `NegativeDuration` for a negative duration, `EmptySpan` for zero or
    /// `Overflow` if the end cannot fit.
    pub fn from_duration(start: MediaTime, duration: MediaTime) -> Result<Self> {
        if duration.is_negative() {
            return Err(TimeError::NegativeDuration);
        }
        Self::from_bounds(start, start.checked_add(duration)?)
    }
    /// Clamp a position to either inclusive endpoint.
    pub fn clamp(self, time: MediaTime) -> MediaTime {
        time.clamp(self.start, self.end)
    }
    /// Translate both endpoints by the same exact amount.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_shift(self, offset: MediaTime) -> Result<Self> {
        Ok(Self {
            start: self.start.checked_add(offset)?,
            end: self.end.checked_add(offset)?,
        })
    }
    /// Position with zero progress.
    pub fn start(self) -> MediaTime {
        self.start
    }
    /// Position with full progress.
    pub fn end(self) -> MediaTime {
        self.end
    }
    /// Both endpoints belong to the span.
    pub fn contains(self, time: MediaTime) -> bool {
        time >= self.start && time <= self.end
    }
    /// Exact distance between endpoints, if representable.
    ///
    /// # Errors
    /// Returns `Overflow` if the distance between endpoints cannot fit.
    pub fn duration(self) -> Result<MediaTime> {
        self.end.checked_sub(self.start)
    }
    /// Return the normalized position, rejecting timestamps outside the span.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed input span.
    pub fn progress(self, time: MediaTime) -> Result<f32> {
        if !self.contains(time) {
            return Err(TimeError::OutOfBounds);
        }
        Ok(time.interval_fraction(self.start, self.end))
    }
    /// Approximate normalized progress in binary64. Subtraction and clock
    /// cancellation are exact, even when neither time difference can be stored.
    ///
    /// # Errors
    /// Returns [TimeError::OutOfBounds] outside the closed span.
    pub fn progress_f64(self, time: MediaTime) -> Result<f64> {
        if !self.contains(time) {
            return Err(TimeError::OutOfBounds);
        }
        let (n, d) = time.interval_parts(self.start, self.end);
        Ok(n as f64 / d as f64)
    }

    /// Clamp outside the span. Interior progress uses the same ties-to-even
    /// binary32 rounding as [Self::progress].
    pub fn progress_clamped(self, time: MediaTime) -> f32 {
        if time <= self.start {
            return 0.;
        }
        if time >= self.end {
            return 1.;
        }
        time.interval_fraction(self.start, self.end)
    }
}
impl TryFrom<TimeSpan> for crate::TimeRange {
    type Error = TimeError;
    fn try_from(value: TimeSpan) -> Result<Self> {
        value.try_into_half_open_range()
    }
}
impl TryFrom<crate::TimeRange> for TimeSpan {
    type Error = TimeError;
    fn try_from(value: crate::TimeRange) -> Result<Self> {
        value.try_into_closed_span()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn t(n: i64, d: u32) -> MediaTime {
        MediaTime::from_raw_ticks(n, d).unwrap()
    }
    #[test]
    fn rational_endpoints_reverse_seeks_and_large_timestamp_cancellation() {
        let span = TimeSpan::from_bounds(t(-1001, 30000), t(1001, 30000)).unwrap();
        for (time, expected) in [
            (t(0, 1), 0.5),
            (t(1001, 60000), 0.75),
            (t(-1, 1), 0.),
            (t(1, 1), 1.),
            (t(-2002, 60000), 0.),
            (t(2002, 60000), 1.),
            (t(0, 1), 0.5),
        ] {
            assert_eq!(span.progress_clamped(time), expected);
        }
        let large =
            TimeSpan::from_bounds(t(i64::MAX - 4, u32::MAX), t(i64::MAX, u32::MAX)).unwrap();
        assert_eq!(large.progress_clamped(t(i64::MAX - 3, u32::MAX)), 0.25);
        assert_eq!(
            TimeSpan::from_bounds(t(i64::MIN, 1), t(i64::MAX, 1))
                .unwrap()
                .progress_clamped(t(0, u32::MAX)),
            0.5
        );
        assert!(TimeSpan::from_bounds(t(1, 2), t(2, 4)).is_err());
        assert!(TimeSpan::from_bounds(t(1, 1), t(0, 1)).is_err());
    }
}
