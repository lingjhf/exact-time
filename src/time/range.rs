//! Checked media intervals over signed exact clocks.
use crate::{MediaTime, Result, TimeError};

/// Half-open interval with a nonnegative duration. Its end may exceed the clock domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeRange {
    start: MediaTime,
    duration: MediaTime,
}
impl TimeRange {
    /// Include the exclusive end in a closed span. Reject empty ranges and unrepresentable ends.
    ///
    /// # Errors
    /// Returns `EmptySpan` for a zero duration or `Overflow` for an unrepresentable end.
    pub fn try_into_closed_span(self) -> Result<crate::TimeSpan> {
        crate::TimeSpan::from_bounds(self.start, self.end()?)
    }
    /// Compare both interval endpoints in the exact rational domain. No
    /// intermediate sum has to fit the public i64/u32 clock.
    ///
    /// # Errors
    /// Returns `NegativeTolerance` for a negative tolerance.
    pub fn endpoints_within(self, other: Self, tolerance: MediaTime) -> Result<bool> {
        if tolerance < MediaTime::ZERO {
            return Err(TimeError::NegativeTolerance);
        }
        let close = |a: MediaTime, b: MediaTime| {
            !a.compare_to_sum(b, tolerance).is_gt() && !b.compare_to_sum(a, tolerance).is_gt()
        };
        if !close(self.start, other.start) {
            return Ok(false);
        }
        Ok(super::wide::endpoints_close(
            self.start,
            self.duration,
            other.start,
            other.duration,
            tolerance,
        ))
    }
    /// Exclusive endpoint, or overflow when it cannot be represented.
    ///
    /// # Errors
    /// Returns `Overflow` if the exclusive end cannot fit.
    pub fn end(self) -> Result<MediaTime> {
        self.start.checked_add(self.duration)
    }
    /// Construct a half-open range from its start and exclusive end.
    ///
    /// # Errors
    /// Returns `InvalidBounds` if the start is later than the end. Returns `Overflow` if
    /// the duration cannot fit.
    pub fn from_bounds(start: MediaTime, end: MediaTime) -> Result<Self> {
        if start > end {
            return Err(TimeError::InvalidBounds);
        }
        Self::from_duration(start, end.checked_sub(start)?)
    }
    /// Reject negative durations and allow empty ranges.
    ///
    /// # Errors
    /// Returns `NegativeDuration` for a negative length.
    pub fn from_duration(start: MediaTime, duration: MediaTime) -> Result<Self> {
        if !duration.is_nonnegative() {
            return Err(TimeError::NegativeDuration);
        }
        Ok(Self { start, duration })
    }
    /// Inclusive start.
    pub fn start(self) -> MediaTime {
        self.start
    }
    /// Nonnegative length.
    pub fn duration(self) -> MediaTime {
        self.duration
    }
    /// Zero-duration intervals have no members.
    pub fn is_empty(self) -> bool {
        self.duration.ticks() == 0
    }
    /// Half-open membership, excluding the end.
    pub fn contains(self, time: MediaTime) -> bool {
        time >= self.start && time.compare_to_sum(self.start, self.duration).is_lt()
    }
    /// Closed membership, including the point of a zero-length interval.
    pub fn contains_closed(self, time: MediaTime) -> bool {
        time >= self.start && !time.compare_to_sum(self.start, self.duration).is_gt()
    }
    fn cmp_end(self, other: Self) -> std::cmp::Ordering {
        if self.start == other.start {
            return self.duration.cmp(&other.duration);
        }
        if self.start.ticks_per_second() == self.duration.ticks_per_second()
            && other.start.ticks_per_second() == other.duration.ticks_per_second()
        {
            let a = i128::from(self.start.ticks) + i128::from(self.duration.ticks);
            let b = i128::from(other.start.ticks) + i128::from(other.duration.ticks);
            return (a * i128::from(other.start.ticks_per_second()))
                .cmp(&(b * i128::from(self.start.ticks_per_second())));
        }
        super::wide::compare_ends(self.start, self.duration, other.start, other.duration)
    }
    /// Both endpoints must lie within the bounds, including for an empty interval.
    pub fn contains_range(self, other: Self) -> bool {
        self.start <= other.start && !self.cmp_end(other).is_lt()
    }
    fn with_start(self, start: MediaTime) -> Result<Self> {
        if start == self.start {
            return Ok(self);
        }
        // Form the new length before narrowing the endpoint or reducing it.
        let clock = self.start.ticks_per_second();
        if clock == self.duration.ticks_per_second() && clock == start.ticks_per_second() {
            let ticks = i128::from(self.start.ticks) + i128::from(self.duration.ticks)
                - i128::from(start.ticks);
            return Self::from_duration(start, MediaTime::from_ratio(ticks, clock.into())?);
        }
        let duration = match self.end() {
            Ok(end) => end.checked_sub(start)?,
            Err(_) => super::wide::remaining(self.start, self.duration, start)?,
        };
        Self::from_duration(start, duration)
    }
    /// Nonempty intersection, or None for disjoint or adjacent ranges.
    ///
    /// # Errors
    /// Returns `Overflow` if a resulting start or duration cannot fit.
    pub fn intersection(self, other: Self) -> Result<Option<Self>> {
        if !self.overlaps(other) {
            return Ok(None);
        }
        let earlier_end = if self.cmp_end(other).is_gt() {
            other
        } else {
            self
        };
        earlier_end
            .with_start(self.start.max(other.start))
            .map(Some)
    }
    /// Return one contiguous union. A gap between nonempty ranges yields None.
    ///
    /// # Errors
    /// Returns `Overflow` if a resulting start or duration cannot fit.
    pub fn union(self, other: Self) -> Result<Option<Self>> {
        if self.is_empty() {
            // Two empty ranges retain the earlier anchor regardless of order.
            if other.is_empty() && self.start < other.start {
                return Ok(Some(self));
            }
            return Ok(Some(other));
        }
        if other.is_empty() {
            return Ok(Some(self));
        }
        let (a, b) = if self.start <= other.start {
            (self, other)
        } else {
            (other, self)
        };
        if b.start.compare_to_sum(a.start, a.duration).is_gt() {
            return Ok(None);
        }
        if a.cmp_end(b).is_lt() {
            b.with_start(a.start).map(Some)
        } else {
            Ok(Some(a))
        }
    }
    /// Subtract another range. Nonempty pieces are packed from the left in time order.
    ///
    /// # Errors
    /// Returns `Overflow` if a resulting start or duration cannot fit.
    pub fn difference(self, other: Self) -> Result<RangeDifference> {
        if self.is_empty() {
            return Ok(RangeDifference([None, None]));
        }
        if !self.overlaps(other) {
            return Ok(RangeDifference([Some(self), None]));
        }
        let mut parts = [None, None];
        if self.start < other.start {
            parts[0] = Some(Self::from_bounds(self.start, other.start)?);
        }
        if self.cmp_end(other).is_gt() {
            let slot = usize::from(parts[0].is_some());
            let clock = self.start.ticks_per_second();
            parts[slot] = Some(
                if clock == self.duration.ticks_per_second()
                    && clock == other.start.ticks_per_second()
                    && clock == other.duration.ticks_per_second()
                {
                    let end = i128::from(other.start.ticks) + i128::from(other.duration.ticks);
                    let remaining =
                        i128::from(self.start.ticks) + i128::from(self.duration.ticks) - end;
                    // cmp_end already established that the tail is positive.
                    Self {
                        start: MediaTime::from_ratio(end, clock.into())?,
                        duration: MediaTime::from_ratio(remaining, clock.into())?,
                    }
                } else {
                    self.with_start(other.end()?)?
                },
            );
        }
        Ok(RangeDifference(parts))
    }
    /// True if two nonempty half-open ranges share a boundary but no members.
    pub fn touches(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && (self
                .start
                .compare_to_sum(other.start, other.duration)
                .is_eq()
                || other
                    .start
                    .compare_to_sum(self.start, self.duration)
                    .is_eq())
    }
    /// True when the intersection is empty, including adjacent ranges.
    pub fn is_disjoint(self, other: Self) -> bool {
        !self.overlaps(other)
    }
    /// Smallest range containing both pairs of bounds, including empty anchors.
    ///
    /// # Errors
    /// Returns `Overflow` if a resulting start or duration cannot fit.
    pub fn bounding_range(self, other: Self) -> Result<Self> {
        let last = if self.cmp_end(other).is_lt() {
            other
        } else {
            self
        };
        last.with_start(self.start.min(other.start))
    }
    /// Clamp to the inclusive bounds. Only materialize the end if needed.
    ///
    /// # Errors
    /// Returns `Overflow` only if clamping requires an unrepresentable end.
    pub fn clamp_closed(self, time: MediaTime) -> Result<MediaTime> {
        if time <= self.start {
            return Ok(self.start);
        }
        if time.compare_to_sum(self.start, self.duration).is_gt() {
            return self.end();
        }
        Ok(time)
    }
    /// Translate the start without changing the duration.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_shift(self, offset: MediaTime) -> Result<Self> {
        Ok(Self {
            start: self.start.checked_add(offset)?,
            ..self
        })
    }
    /// Split at a closed boundary. At either endpoint one piece is empty.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed bounds or `Overflow` if either duration
    /// cannot fit.
    pub fn split_at(self, at: MediaTime) -> Result<(Self, Self)> {
        if !self.contains_closed(at) {
            return Err(TimeError::OutOfBounds);
        }
        Ok((
            Self::from_duration(self.start, at.checked_sub(self.start)?)?,
            self.with_start(at)?,
        ))
    }
    /// Whether the intersection has positive duration.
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
    /// Check both bounds against zero and the timeline duration, including empty ranges.
    pub fn fits_timeline(self, duration: MediaTime) -> bool {
        self.start.is_nonnegative() && !duration.compare_to_sum(self.start, self.duration).is_lt()
    }
}

/// Zero, one or two ordered pieces of a range subtraction, stored inline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeDifference([Option<TimeRange>; 2]);
impl RangeDifference {
    /// Visit the nonempty pieces in chronological order.
    pub fn iter(&self) -> impl Iterator<Item = &TimeRange> {
        self.0.iter().flatten()
    }
    /// Number of pieces.
    pub fn len(&self) -> usize {
        usize::from(self.0[0].is_some()) + usize::from(self.0[1].is_some())
    }
    /// Whether the subtraction removed the entire range.
    pub fn is_empty(&self) -> bool {
        self.0[0].is_none()
    }
}
impl<'a> IntoIterator for &'a RangeDifference {
    type Item = &'a TimeRange;
    type IntoIter = std::iter::Flatten<std::slice::Iter<'a, Option<TimeRange>>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().flatten()
    }
}
impl IntoIterator for RangeDifference {
    type Item = TimeRange;
    type IntoIter = std::iter::Flatten<std::array::IntoIter<Option<TimeRange>, 2>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter().flatten()
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;
    #[test]
    fn interval_alignment_does_not_narrow_unrepresentable_endpoint_sums() {
        let t = |n, d| MediaTime::from_raw_ticks(n, d).unwrap();
        let a = TimeRange::from_duration(t(1, 65537), t(1, 65539)).unwrap();
        assert!(a.end().is_err());
        assert!(a.endpoints_within(a, MediaTime::ZERO).unwrap());
        let b = TimeRange::from_duration(a.start, t(2, 65539)).unwrap();
        assert!(!a.endpoints_within(b, MediaTime::ZERO).unwrap());
        assert!(a.endpoints_within(b, t(1, 65539)).unwrap());
        let a = TimeRange::from_duration(t(i64::MAX, 1), t(i64::MAX, 1)).unwrap();
        let b = TimeRange::from_duration(a.start, t(i64::MAX - 1, 1)).unwrap();
        assert!(a.end().is_err());
        assert!(a.endpoints_within(b, t(1, 1)).unwrap());
        assert!(!a.endpoints_within(b, MediaTime::ZERO).unwrap());
    }
}
