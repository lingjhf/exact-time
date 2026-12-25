//! Explicit clamped progress on an exact media-time interval.
use crate::{MediaTime, Result, TimeError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressSpan {
    start: MediaTime,
    end: MediaTime,
}
impl ProgressSpan {
    pub fn new(start: MediaTime, end: MediaTime) -> Result<Self> {
        if end <= start {
            return Err(TimeError::InvalidArgument);
        }
        Ok(Self { start, end })
    }
    pub fn start(self) -> MediaTime {
        self.start
    }
    pub fn end(self) -> MediaTime {
        self.end
    }
    /// Endpoints and clamping use exact rational comparisons. Interior progress
    /// uses an unsigned rational difference before conversion through f64 to f32;
    /// it never subtracts large floating point timestamps.
    pub fn progress(self, time: MediaTime) -> f32 {
        if time <= self.start {
            return 0.;
        }
        if time >= self.end {
            return 1.;
        }
        let delta = |a: MediaTime, b: MediaTime| -> u128 {
            (i128::from(a.ticks()) * i128::from(b.timescale())
                - i128::from(b.ticks()) * i128::from(a.timescale())) as u128
        };
        // Each positive difference is below 2^96; multiplying by a u32 scale
        // fits u128, including the full signed i64 timestamp domain.
        let n = delta(time, self.start) * u128::from(self.end.timescale());
        let d = delta(self.end, self.start) * u128::from(time.timescale());
        (n as f64 / d as f64) as f32
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn t(n: i64, d: u32) -> MediaTime {
        MediaTime::new(n, d).unwrap()
    }
    #[test]
    fn rational_endpoints_reverse_seeks_and_large_timestamp_cancellation() {
        let span = ProgressSpan::new(t(-1001, 30000), t(1001, 30000)).unwrap();
        for (time, expected) in [
            (t(0, 1), 0.5),
            (t(1001, 60000), 0.75),
            (t(-1, 1), 0.),
            (t(1, 1), 1.),
            (t(-2002, 60000), 0.),
            (t(2002, 60000), 1.),
            (t(0, 1), 0.5),
        ] {
            assert_eq!(span.progress(time), expected);
        }
        let large = ProgressSpan::new(t(i64::MAX - 4, u32::MAX), t(i64::MAX, u32::MAX)).unwrap();
        assert_eq!(large.progress(t(i64::MAX - 3, u32::MAX)), 0.25);
        assert_eq!(
            ProgressSpan::new(t(i64::MIN, 1), t(i64::MAX, 1))
                .unwrap()
                .progress(t(0, u32::MAX)),
            0.5
        );
        assert!(ProgressSpan::new(t(1, 2), t(2, 4)).is_err());
        assert!(ProgressSpan::new(t(1, 1), t(0, 1)).is_err());
    }
}
