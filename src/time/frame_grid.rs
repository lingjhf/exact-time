//! Explicit uniform timeline samples, independent of decoders and GPU clocks.
use crate::{MediaTime, Result, TimeError};

/// `anchor_index` starts at `anchor_time`; each frame owns a half-open interval.
/// The rate is explicit and rational. No source cadence or floating clock is
/// inferred, including when seeking backwards or sampling negative times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameGrid {
    anchor_time: MediaTime,
    rate: [u32; 2],
    anchor_index: i64,
}
impl FrameGrid {
    /// Anchor frame zero at time zero.
    pub const fn new(frame_rate: super::FrameRate) -> Self {
        Self {
            anchor_time: MediaTime::ZERO,
            rate: frame_rate.0,
            anchor_index: 0,
        }
    }
    /// Place the start of a particular frame at the specified timestamp.
    #[must_use]
    pub const fn with_anchor(mut self, anchor_time: MediaTime, anchor_index: i64) -> Self {
        self.anchor_time = anchor_time;
        self.anchor_index = anchor_index;
        self
    }
    /// Timestamp at the start of the anchor frame.
    pub fn anchor_time(self) -> MediaTime {
        self.anchor_time
    }
    /// Reduced frames per second.
    pub const fn rate(self) -> super::FrameRate {
        super::FrameRate(self.rate)
    }
    /// Signed index assigned to the anchor_time.
    pub fn anchor_index(self) -> i64 {
        self.anchor_index
    }
    /// Exact duration of one frame.
    pub const fn frame_duration(self) -> MediaTime {
        self.rate().frame_duration()
    }
    /// Start of the indexed frame, including indices before the anchor_time.
    ///
    /// # Errors
    /// Returns `Overflow` if the exact frame boundary cannot fit.
    pub fn frame_time(self, frame_index: i64) -> Result<MediaTime> {
        let offset = i128::from(frame_index) - i128::from(self.anchor_index);
        self.boundary(offset)
    }

    fn boundary(self, offset: i128) -> Result<MediaTime> {
        // For snapping, |offset| <= 2^64 * fps + 1, so this product
        // fits in 97 bits even when the absolute index cannot fit i64.
        let n = offset * i128::from(self.rate[1]);
        if self.anchor_time.ticks == 0 {
            return MediaTime::from_ratio(n, self.rate[0].into());
        }
        let d = i128::from(self.rate[0]);
        if let Some(sum) = n
            .checked_mul(self.anchor_time.ticks_per_second().into())
            .and_then(|x| x.checked_add(i128::from(self.anchor_time.ticks) * d))
        {
            return MediaTime::from_ratio(
                sum,
                u128::from(self.anchor_time.ticks_per_second()) * u128::from(self.rate[0]),
            );
        }
        // A product outside i128 exceeds the largest representable numerator
        // (i64 ticks times a denominator below 2^64) even after adding anchor_time.
        Err(TimeError::Overflow)
    }
    /// Half-open interval owned by this frame.
    ///
    /// # Errors
    /// Returns `Overflow` if the exact frame boundary cannot fit.
    pub fn frame_range(self, frame_index: i64) -> Result<super::TimeRange> {
        super::TimeRange::from_duration(self.frame_time(frame_index)?, self.frame_duration())
    }
    /// Index of the containing frame, rounding toward negative infinity.
    ///
    /// # Errors
    /// Returns `Overflow` if the absolute frame index cannot fit in i64.
    pub fn frame_index(self, time: MediaTime) -> Result<i64> {
        let offset = self.rounded_offset(time, super::Rounding::Floor);
        i64::try_from(i128::from(self.anchor_index) + offset).map_err(|_| TimeError::Overflow)
    }
    /// Absolute frame index at an exact boundary, including negative indices.
    ///
    /// # Errors
    /// Returns InexactConversion between frames or Overflow outside i64.
    pub fn frame_index_exact(self, time: MediaTime) -> Result<i64> {
        let (negative, n, d) = self.offset_ratio(time);
        if !n.is_multiple_of(d) {
            return Err(TimeError::InexactConversion);
        }
        let offset = (n / d) as i128;
        let index = i128::from(self.anchor_index) + if negative { -offset } else { offset };
        i64::try_from(index).map_err(|_| TimeError::Overflow)
    }
    /// Start of the containing frame, even when its index exceeds i64.
    ///
    /// # Errors
    /// Returns `Overflow` if the exact frame boundary cannot fit.
    pub fn floor_to_frame(self, time: MediaTime) -> Result<MediaTime> {
        self.boundary(self.rounded_offset(time, super::Rounding::Floor))
    }
    /// First frame boundary at or after the timestamp.
    ///
    /// # Errors
    /// Returns `Overflow` if the exact frame boundary cannot fit.
    pub fn ceil_to_frame(self, time: MediaTime) -> Result<MediaTime> {
        self.boundary(self.rounded_offset(time, super::Rounding::Ceil))
    }
    /// Closest frame boundary. Halfway cases select the even absolute index.
    ///
    /// # Errors
    /// Returns `Overflow` if the exact frame boundary cannot fit.
    pub fn round_to_frame(self, time: MediaTime) -> Result<MediaTime> {
        self.boundary(self.rounded_offset(time, super::Rounding::NearestEven))
    }

    #[inline]
    fn offset_ratio(self, time: MediaTime) -> (bool, u128, u128) {
        let (delta, clock) = if self.anchor_time.ticks == 0
            || time.ticks_per_second() == self.anchor_time.ticks_per_second()
        {
            (
                i128::from(time.ticks) - i128::from(self.anchor_time.ticks),
                u128::from(time.ticks_per_second()),
            )
        } else {
            (
                time.delta(self.anchor_time),
                u128::from(time.ticks_per_second())
                    * u128::from(self.anchor_time.ticks_per_second()),
            )
        };
        let n = delta.unsigned_abs() * u128::from(self.rate[0]);
        let d = clock * u128::from(self.rate[1]);
        (delta < 0, n, d)
    }

    fn rounded_offset(self, time: MediaTime, mode: super::Rounding) -> i128 {
        let (negative, n, d) = self.offset_ratio(time);
        let q = n / d;
        let r = n % d;
        // Subtraction and addition have the same parity. The signed time
        // span is below 2^64 seconds and fps below 2^32, so q fits i128.
        let odd = (q ^ self.anchor_index as u128) & 1 != 0;
        let step = q as i128 + i128::from(r != 0 && mode.increment(negative, odd, r.cmp(&(d - r))));
        if negative { -step } else { step }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(n: i64, d: u32) -> MediaTime {
        MediaTime::from_raw_ticks(n, d).unwrap()
    }
    #[test]
    fn exact_fractional_rates_seek_and_negative_half_open_boundaries() {
        for (num, den) in [(24, 1), (30000, 1001), (24000, 1001), (60, 1)] {
            let grid =
                FrameGrid::new(crate::FrameRate::new(num, den).unwrap()).with_anchor(t(7, 3), 1000);
            for frame in [
                0,
                1,
                -1,
                16777217,
                -16777217,
                i32::MAX as i64,
                i32::MIN as i64,
                37,
                0,
            ] {
                let time = t(7, 3).checked_add(t(frame * i64::from(den), num)).unwrap();
                assert_eq!(grid.frame_index(time).unwrap(), frame + 1000);
                assert_eq!(
                    grid.frame_index(time.checked_sub(t(1, num * 2)).unwrap())
                        .unwrap(),
                    frame + 999
                );
            }
        }
        assert_eq!(
            FrameGrid::new(crate::FrameRate::new(60000, 2002).unwrap()).with_anchor(t(1, 2), 0),
            FrameGrid::new(crate::FrameRate::new(30000, 1001).unwrap()).with_anchor(t(3, 6), 0)
        );
    }
    #[test]
    fn full_width_cancellation_and_rejection_without_signed_overflow() {
        for scale in [1, u32::MAX] {
            let grid = FrameGrid::new(crate::FrameRate::new(scale, 1).unwrap())
                .with_anchor(t(i64::MIN, scale), i64::MIN);
            assert_eq!(grid.frame_index(t(i64::MAX, scale)).unwrap(), i64::MAX);
            let reverse = FrameGrid::new(crate::FrameRate::new(scale, 1).unwrap())
                .with_anchor(t(i64::MAX, scale), i64::MAX);
            assert_eq!(reverse.frame_index(t(i64::MIN, scale)).unwrap(), i64::MIN);
        }
        assert!(crate::FrameRate::new(0, 1).is_err());
        assert!(crate::FrameRate::new(1, 0).is_err());
        assert!(
            FrameGrid::new(crate::FrameRate::new(u32::MAX, 1).unwrap())
                .with_anchor(t(i64::MIN, 1), 0)
                .frame_index(t(i64::MAX, 1))
                .is_err()
        );
    }
}
