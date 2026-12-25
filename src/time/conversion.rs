//! Conversion from host floating-point clocks with explicit rounding.
use crate::{MediaTime, Result, TimeError};

/// Directed and nearest rounding for signed tick counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rounding {
    /// Nearest tick, ties away from zero.
    NearestAway,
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
            Self::NearestAway => !half.is_lt(),
            Self::NearestEven => half.is_gt() || (half.is_eq() && odd),
        }
    }
}
impl super::TimeRatio {
    /// Represent a host rate exactly, rejecting values outside the rational
    /// clock domain instead of silently quantizing a transport multiplier.
    pub fn from_f32(rate: f32) -> Result<Self> {
        if !rate.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let bits = rate.to_bits();
        let exponent = ((bits >> 23) & 255) as i32;
        let mut numerator = u64::from(bits & 0x7fffff);
        let mut shift = if exponent == 0 {
            -149
        } else {
            numerator |= 1 << 23;
            exponent - 150
        };
        if numerator == 0 {
            return Ok(Self::ZERO);
        }
        let zeros = numerator.trailing_zeros();
        numerator >>= zeros;
        shift += zeros as i32;
        let (numerator, denominator) = if shift >= 0 {
            if shift >= 64 || numerator > (u64::MAX >> shift) {
                return Err(TimeError::Overflow);
            }
            (numerator << shift, 1)
        } else {
            (
                numerator,
                1u32.checked_shl((-shift) as u32)
                    .ok_or(TimeError::Overflow)?,
            )
        };
        MediaTime::from_magnitude(numerator.into(), bits >> 31 != 0, denominator).map(Self)
    }
}
impl MediaTime {
    /// Round the exact binary64 input once to the requested clock, retaining its scale.
    /// Decimal literals such as 0.15 may lie just below a decimal midpoint.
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
