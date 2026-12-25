//! Conversion from host floating-point clocks with explicit rounding.
use crate::{MediaTime, Result, TimeError};

#[derive(Clone, Copy)]
pub enum TimeRounding {
    NearestAway,
    NearestEven,
    Down,
    Up,
    TowardZero,
    AwayFromZero,
}
impl MediaTime {
    /// Represent a host rate exactly, rejecting values outside the rational
    /// clock domain instead of silently quantizing a transport multiplier.
    pub fn from_rate(rate: f32) -> Result<Self> {
        if !rate.is_finite() {
            return Err(TimeError::InvalidArgument);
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
            if shift >= 63 || numerator > (i64::MAX as u64 >> shift) {
                return Err(TimeError::InvalidArgument);
            }
            (numerator << shift, 1)
        } else {
            (
                numerator,
                1u32.checked_shl((-shift) as u32)
                    .ok_or(TimeError::InvalidArgument)?,
            )
        };
        Self::new(
            if bits >> 31 != 0 {
                -(numerator as i64)
            } else {
                numerator as i64
            },
            denominator,
        )
    }
    pub fn from_seconds(seconds: f64, scale: u32, rounding: TimeRounding) -> Result<Self> {
        if !seconds.is_finite() || scale == 0 {
            return Err(TimeError::InvalidArgument);
        }
        let value = seconds * f64::from(scale);
        let ticks = match rounding {
            TimeRounding::NearestAway => value.round(),
            TimeRounding::NearestEven => value.round_ties_even(),
            TimeRounding::Down => value.floor(),
            TimeRounding::Up => value.ceil(),
            TimeRounding::TowardZero => value.trunc(),
            TimeRounding::AwayFromZero => {
                if value.is_sign_negative() {
                    value.floor()
                } else {
                    value.ceil()
                }
            }
        };
        if !ticks.is_finite() || ticks < i64::MIN as f64 || ticks >= -(i64::MIN as f64) {
            return Err(TimeError::InvalidArgument);
        }
        Self::new(ticks as i64, scale)?.normalized()
    }
}
