//! Explicit uniform timeline samples, independent of decoders and GPU clocks.
use crate::{MediaTime, Result, TimeError};

/// `first_frame` starts at `origin`; each frame owns a half-open interval.
/// The rate is explicit and rational. No source cadence or floating clock is
/// inferred, including when seeking backwards or sampling negative times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameGrid {
    origin: MediaTime,
    rate: [u32; 2],
    first_frame: i64,
}
impl FrameGrid {
    pub fn new(
        origin: MediaTime,
        numerator: u32,
        denominator: u32,
        first_frame: i64,
    ) -> Result<Self> {
        if numerator == 0 || denominator == 0 {
            return Err(TimeError::InvalidArgument);
        }
        let rate = MediaTime::new(i64::from(numerator), denominator)?.normalized()?;
        Ok(Self {
            origin,
            rate: [rate.ticks() as u32, rate.timescale()],
            first_frame,
        })
    }
    pub fn origin(self) -> MediaTime {
        self.origin
    }
    pub fn rate(self) -> [u32; 2] {
        self.rate
    }
    pub fn first_frame(self) -> i64 {
        self.first_frame
    }
    pub fn index(self, time: MediaTime) -> Result<i64> {
        let delta = i128::from(time.ticks()) * i128::from(self.origin.timescale())
            - i128::from(self.origin.ticks()) * i128::from(time.timescale());
        // The unsigned numerator fits 128 bits: |delta| < 2^96 and rate < 2^32.
        // A signed multiplication could overflow even for a representable result.
        let numerator = delta.unsigned_abs() * u128::from(self.rate[0]);
        let denominator = u128::from(time.timescale())
            * u128::from(self.origin.timescale())
            * u128::from(self.rate[1]);
        let quotient = numerator / denominator;
        if quotient > u128::from(u64::MAX) {
            return Err(TimeError::InvalidArgument);
        }
        let offset = if delta < 0 {
            -(quotient as i128) - i128::from(numerator % denominator != 0)
        } else {
            quotient as i128
        };
        i64::try_from(i128::from(self.first_frame) + offset).map_err(|_| TimeError::InvalidArgument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(n: i64, d: u32) -> MediaTime {
        MediaTime::new(n, d).unwrap()
    }
    #[test]
    fn exact_fractional_rates_seek_and_negative_half_open_boundaries() {
        for (num, den) in [(24, 1), (30000, 1001), (24000, 1001), (60, 1)] {
            let grid = FrameGrid::new(t(7, 3), num, den, 1000).unwrap();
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
                assert_eq!(grid.index(time).unwrap(), frame + 1000);
                assert_eq!(
                    grid.index(time.checked_sub(t(1, num * 2)).unwrap())
                        .unwrap(),
                    frame + 999
                );
            }
        }
        assert_eq!(
            FrameGrid::new(t(1, 2), 60000, 2002, 0).unwrap(),
            FrameGrid::new(t(3, 6), 30000, 1001, 0).unwrap()
        );
    }
    #[test]
    fn full_width_cancellation_and_rejection_without_signed_overflow() {
        for scale in [1, u32::MAX] {
            let grid = FrameGrid::new(t(i64::MIN, scale), scale, 1, i64::MIN).unwrap();
            assert_eq!(grid.index(t(i64::MAX, scale)).unwrap(), i64::MAX);
            let reverse = FrameGrid::new(t(i64::MAX, scale), scale, 1, i64::MAX).unwrap();
            assert_eq!(reverse.index(t(i64::MIN, scale)).unwrap(), i64::MIN);
        }
        assert!(FrameGrid::new(t(0, 1), 0, 1, 0).is_err());
        assert!(FrameGrid::new(t(0, 1), 1, 0, 0).is_err());
        assert!(
            FrameGrid::new(t(i64::MIN, 1), u32::MAX, 1, 0)
                .unwrap()
                .index(t(i64::MAX, 1))
                .is_err()
        );
    }
}
