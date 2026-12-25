//! Conversion from host floating-point clocks with explicit rounding.
use crate::{MediaTime, Result, TimeError};

/// Directed and nearest rounding for signed tick counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rounding {
    /// Nearest tick, ties away from zero.
    NearestAway,
    /// Nearest tick, ties toward positive infinity.
    NearestCeil,
    /// Nearest tick, ties to the even tick.
    #[default]
    NearestEven,
    /// Toward negative infinity.
    Floor,
    /// Toward positive infinity.
    Ceil,
    /// Discard fractional ticks.
    TowardZero,
    /// Increase magnitude whenever a fractional tick remains.
    AwayFromZero,
}
impl Rounding {
    // For a nonzero remainder, round the truncated magnitude up by one?
    #[inline]
    pub(super) fn increment(self, negative: bool, odd: bool, half: std::cmp::Ordering) -> bool {
        match self {
            Self::Floor => negative,
            Self::Ceil => !negative,
            Self::TowardZero => false,
            Self::AwayFromZero => true,
            Self::NearestCeil => half.is_gt() || (half.is_eq() && !negative),
            Self::NearestAway => !half.is_lt(),
            Self::NearestEven => half.is_gt() || (half.is_eq() && odd),
        }
    }
}
impl super::TimeRatio {
    /// Represent a binary32 rate exactly. See [Self::from_f64] for limits.
    ///
    /// # Errors
    /// Returns `NonFinite` for NaN or infinity. Returns `Overflow` if the reduced result
    /// cannot fit in i64/u32.
    pub fn from_f32(value: f32) -> Result<Self> {
        Self::from_f64(f64::from(value))
    }

    /// Preserve the exact binary64 value, including its sign. For a decimal
    /// rate such as one tenth, prefer `TimeRatio::new(1, 10)`.
    ///
    /// # Errors
    /// Non-finite values return [TimeError::NonFinite]. A reduced numerator
    /// or denominator outside i64/u32 returns [TimeError::Overflow].
    pub fn from_f64(value: f64) -> Result<Self> {
        if !value.is_finite() {
            return Err(TimeError::NonFinite);
        }
        if value == 0.0 {
            return Ok(Self::ZERO);
        }
        // Every nonzero subnormal is smaller than the minimum positive ratio.
        let bits = value.to_bits();
        let exp = ((bits >> 52) & 2047) as i32;
        let significand = (bits & ((1 << 52) - 1)) | (1 << 52);
        let zeros = significand.trailing_zeros();
        let n = significand >> zeros;
        let shift = exp - 1075 + zeros as i32;
        let (n, d) = if shift >= 0 {
            if shift >= 64 || n > (u64::MAX >> shift) {
                return Err(TimeError::Overflow);
            }
            (n << shift, 1)
        } else {
            (
                n,
                1u32.checked_shl((-shift) as u32)
                    .ok_or(TimeError::Overflow)?,
            )
        };
        MediaTime::from_magnitude(n.into(), value.is_sign_negative(), d).map(Self)
    }
}
impl MediaTime {
    /// Round the exact binary32 input once, using [Self::from_secs_f64] after lossless widening.
    ///
    /// # Errors
    /// Returns `NonFinite` for NaN or infinity. Returns `Overflow` if the rounded tick
    /// count cannot fit in i64.
    pub fn from_secs_f32(seconds: f32, output_clock: super::OutputClock) -> Result<Self> {
        Self::from_secs_f64(f64::from(seconds), output_clock)
    }

    /// Round the exact binary64 input once to the requested clock, retaining its scale.
    /// Decimal literals such as 0.15 may lie just below a decimal midpoint.
    ///
    /// # Errors
    /// Returns `NonFinite` for NaN or infinity. Returns `Overflow` if the rounded tick
    /// count cannot fit in i64.
    pub fn from_secs_f64(seconds: f64, output_clock: super::OutputClock) -> Result<Self> {
        let (scale, rounding) = output_clock.parts();
        if !seconds.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let bits = seconds.to_bits();
        let negative = bits >> 63 != 0;
        let exponent = ((bits >> 52) & 2047) as i32;
        let mut significand = bits & ((1 << 52) - 1);
        if exponent != 0 {
            significand |= 1 << 52;
        }
        // The scaled significand fits 85 bits, even for a full-width clock.
        let n = u128::from(significand) * u128::from(scale);
        let shift = 1075 - exponent.max(1);
        let magnitude = if shift <= 0 {
            if shift < -11 {
                return Err(TimeError::Overflow);
            }
            n << (-shift)
        } else if shift >= 128 {
            u128::from(n != 0 && rounding.increment(negative, false, std::cmp::Ordering::Less))
        } else {
            let q = n >> shift;
            let r = n & ((1u128 << shift) - 1);
            q + u128::from(
                r != 0 && rounding.increment(negative, q & 1 != 0, r.cmp(&(1u128 << (shift - 1)))),
            )
        };
        Self::from_magnitude(magnitude, negative, scale)
    }
}
impl TryFrom<std::time::Duration> for MediaTime {
    type Error = TimeError;
    /// Preserve the exact nanosecond count, reducing before checking storage.
    fn try_from(duration: std::time::Duration) -> Result<Self> {
        Self::from_ratio(duration.as_nanos() as i128, 1_000_000_000)
    }
}
impl TryFrom<MediaTime> for std::time::Duration {
    type Error = TimeError;
    /// Reject negative durations and fractional nanoseconds.
    fn try_from(time: MediaTime) -> Result<Self> {
        if time.is_negative() {
            return Err(TimeError::NegativeDuration);
        }
        let scale = u64::from(time.ticks_per_second());
        let ticks = time.ticks() as u64;
        let nanos = (ticks % scale) * 1_000_000_000;
        if !nanos.is_multiple_of(scale) {
            return Err(TimeError::InexactConversion);
        }
        Ok(Self::new(ticks / scale, (nanos / scale) as u32))
    }
}
