//! Exact rational arithmetic and interval comparisons, independent of native clocks.
use super::TimeRounding;
use crate::{MediaTime, Result, TimeError};
pub(super) fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
impl MediaTime {
    /// Evaluate target + (self - origin) * multiplier / divisor and round only
    /// the final value to the output clock. Arbitrary precision is a fallback
    /// for independently timed host clocks, not an intermediate MediaTime.
    pub fn checked_mapped_rescaled(
        self,
        origin: Self,
        target: Self,
        multiplier: Self,
        divisor: Self,
        scale: u32,
        rounding: TimeRounding,
    ) -> Result<Self> {
        if scale == 0 || divisor.ticks() == 0 {
            return Err(TimeError::InvalidArgument);
        }
        if let Ok(value) = multiplier
            .checked_div(divisor)
            .and_then(|rate| self.checked_affine(origin, target, rate))
        {
            return value.rescaled(scale, rounding);
        }
        use num_bigint::BigInt;
        use num_rational::BigRational;
        let q = |t: Self| BigRational::new(BigInt::from(t.ticks()), BigInt::from(t.timescale()));
        let value =
            (q(target) + (q(self) - q(origin)) * q(multiplier) / q(divisor)) * BigInt::from(scale);
        let floor = value.floor().to_integer();
        let fraction = &value - BigRational::from_integer(floor.clone());
        let zero = BigRational::from_integer(BigInt::from(0));
        let half = BigRational::new(BigInt::from(1), BigInt::from(2));
        let increment = fraction != zero
            && match rounding {
                TimeRounding::Down => false,
                TimeRounding::Up => true,
                TimeRounding::TowardZero => value < zero,
                TimeRounding::AwayFromZero => value > zero,
                TimeRounding::NearestAway => fraction > half || (fraction == half && value >= zero),
                TimeRounding::NearestEven => {
                    fraction > half || (fraction == half && &floor % 2 != BigInt::from(0))
                }
            };
        Self::new(
            i64::try_from(floor + BigInt::from(u8::from(increment)))
                .map_err(|_| TimeError::InvalidArgument)?,
            scale,
        )
    }
    /// Interpolate exactly between endpoints. If the reduced rational cannot
    /// fit the public clock, round once to `fallback_scale` and clamp to the
    /// authored source bounds. Big integers are used only on the slow path.
    pub fn interpolate(
        self,
        start: Self,
        end: Self,
        first: Self,
        last: Self,
        fallback_scale: u32,
    ) -> Result<Self> {
        if start >= end || self < start || self > end || fallback_scale == 0 {
            return Err(TimeError::InvalidArgument);
        }
        if self == start || first == last {
            return Ok(first);
        }
        if self == end {
            return Ok(last);
        }
        let exact = (|| {
            let rate = last
                .checked_sub(first)?
                .checked_div(end.checked_sub(start)?)?;
            self.checked_affine(start, first, rate)
        })();
        if let Ok(time) = exact {
            return Ok(time);
        }
        use num_bigint::BigInt;
        use num_rational::BigRational;
        let rational =
            |t: Self| BigRational::new(BigInt::from(t.ticks()), BigInt::from(t.timescale()));
        let value = rational(first)
            + (rational(last) - rational(first)) * (rational(self) - rational(start))
                / (rational(end) - rational(start));
        if let (Ok(ticks), Ok(scale)) = (i64::try_from(value.numer()), u32::try_from(value.denom()))
        {
            return Self::new(ticks, scale);
        }
        let ticks = value * BigInt::from(fallback_scale);
        let rounded = ticks.round().to_integer();
        let time = Self::new(
            i64::try_from(rounded).map_err(|_| TimeError::InvalidArgument)?,
            fallback_scale,
        )?;
        Ok(time.clamp(first.min(last), first.max(last)))
    }
    /// Evaluate target + (self - origin) * rate without narrowing intermediate
    /// values to MediaTime. Only the final reduced result must fit i64/u32.
    pub fn checked_affine(self, origin: Self, target: Self, rate: Self) -> Result<Self> {
        let scale = self.timescale();
        let unit_rate = rate.ticks().unsigned_abs() == u64::from(rate.timescale());
        if scale == origin.timescale() && scale == target.timescale() && unit_rate {
            let delta = i128::from(self.ticks()) - i128::from(origin.ticks());
            let ticks = i128::from(target.ticks()) + delta * i128::from(rate.ticks().signum());
            if let Ok(ticks) = i64::try_from(ticks) {
                return Self::new(ticks, scale)?.normalized();
            }
        }
        if unit_rate && target.ticks() == 0 {
            // A clip-local clock with no scale change only needs one exact
            // subtraction, even when the host and clip use different scales.
            return if rate.ticks() > 0 {
                self.checked_sub(origin)
            } else {
                origin.checked_sub(self)
            };
        }
        let delta = i128::from(self.ticks()) * i128::from(origin.timescale())
            - i128::from(origin.ticks()) * i128::from(self.timescale());
        if delta == 0 || rate.ticks() == 0 {
            return target.normalized();
        }
        let mut top = [
            delta.unsigned_abs(),
            u128::from(rate.ticks().unsigned_abs()),
        ];
        let mut bottom = [
            u128::from(self.timescale()) * u128::from(origin.timescale()),
            u128::from(rate.timescale()),
        ];
        for numerator in &mut top {
            for denominator in &mut bottom {
                let common = gcd(*numerator, *denominator);
                *numerator /= common;
                *denominator /= common;
            }
        }
        let denominator = bottom[0] * bottom[1]; // At most 96 bits.
        // Adding target can cancel denominator factors only from target's scale.
        // A larger reduced denominator cannot yield an i64/u32 MediaTime.
        if denominator > u128::from(u32::MAX) * u128::from(target.timescale()) {
            return Err(TimeError::InvalidArgument);
        }
        let numerator = top[0]
            .checked_mul(top[1])
            .ok_or(TimeError::InvalidArgument)?;
        let whole = numerator / denominator;
        // target is bounded by signed i64 ticks, so it cannot cancel a larger
        // whole component into the public time domain. This also proves that a
        // product exceeding u128 above cannot conceal a representable result.
        if whole > u128::from(u64::MAX) {
            return Err(TimeError::InvalidArgument);
        }
        let sign = if (delta < 0) ^ (rate.ticks() < 0) {
            -1i128
        } else {
            1
        };
        let scale = u128::from(target.timescale());
        let common = gcd(denominator, scale);
        let fraction_scale = denominator / common * scale; // At most 96 bits.
        let fraction = sign * ((numerator % denominator) * (scale / common)) as i128
            + (i128::from(target.ticks()) % scale as i128) * (denominator / common) as i128;
        let whole = sign * whole as i128
            + i128::from(target.ticks()) / scale as i128
            + fraction.div_euclid(fraction_scale as i128);
        let remainder = fraction.rem_euclid(fraction_scale as i128) as u128;
        let common = gcd(remainder, fraction_scale);
        let scale = fraction_scale / common;
        if scale > u128::from(u32::MAX) {
            return Err(TimeError::InvalidArgument);
        }
        Self::new(
            i64::try_from(whole * scale as i128 + (remainder / common) as i128)
                .map_err(|_| TimeError::InvalidArgument)?,
            scale as u32,
        )
    }
    /// Convert to an explicit clock without passing through floating point.
    /// The result retains `scale`, including for zero and integral times.
    pub fn rescaled(self, scale: u32, rounding: TimeRounding) -> Result<Self> {
        self.checked_add_rescaled(Self::ZERO, scale, rounding)
    }

    /// Add in the exact rational domain, then round once to the caller's clock.
    /// Splitting whole and fractional parts avoids overflowing wide products.
    pub fn checked_add_rescaled(
        self,
        rhs: Self,
        scale: u32,
        rounding: TimeRounding,
    ) -> Result<Self> {
        if scale == 0 {
            return Err(TimeError::InvalidArgument);
        }
        let n = i128::from(self.ticks()) * i128::from(rhs.timescale())
            + i128::from(rhs.ticks()) * i128::from(self.timescale());
        let d = u128::from(self.timescale()) * u128::from(rhs.timescale());
        let fraction = n.rem_euclid(d as i128) as u128 * u128::from(scale);
        let floor = n.div_euclid(d as i128) * i128::from(scale) + (fraction / d) as i128;
        let remainder = fraction % d;
        let increment = remainder != 0
            && match rounding {
                TimeRounding::Down => false,
                TimeRounding::Up => true,
                TimeRounding::TowardZero => n < 0,
                TimeRounding::AwayFromZero => n > 0,
                TimeRounding::NearestAway => remainder * 2 > d || (remainder * 2 == d && n >= 0),
                TimeRounding::NearestEven => {
                    remainder * 2 > d || (remainder * 2 == d && floor % 2 != 0)
                }
            };
        Self::new(
            i64::try_from(floor + i128::from(increment)).map_err(|_| TimeError::InvalidArgument)?,
            scale,
        )
    }

    pub fn is_nonnegative(self) -> bool {
        self.ticks() >= 0
    }
    pub fn is_positive(self) -> bool {
        self.ticks() > 0
    }

    pub fn normalized(self) -> Result<Self> {
        Self::from_ratio(self.ticks as i128, self.timescale as u128)
    }
    pub fn checked_div(self, rhs: Self) -> Result<Self> {
        if rhs.ticks == 0 {
            return Err(TimeError::InvalidArgument);
        }
        let n = self.ticks as i128 * rhs.timescale as i128;
        Self::from_ratio(
            if rhs.ticks < 0 { -n } else { n },
            self.timescale as u128 * rhs.ticks.unsigned_abs() as u128,
        )
    }
    pub fn checked_ratio(self, factor: Self, divisor: Self) -> Result<Self> {
        if divisor.ticks == 0 {
            return Err(TimeError::InvalidArgument);
        }
        let mut top = [
            self.ticks.unsigned_abs() as u128,
            factor.ticks.unsigned_abs() as u128,
            divisor.timescale as u128,
        ];
        let mut bottom = [
            self.timescale as u128,
            factor.timescale as u128,
            divisor.ticks.unsigned_abs() as u128,
        ];
        for a in &mut top {
            for b in &mut bottom {
                let g = gcd(*a, *b);
                *a /= g;
                *b /= g;
            }
        }
        let n = top
            .into_iter()
            .try_fold(1u128, |a, b| a.checked_mul(b))
            .ok_or(TimeError::InvalidArgument)?;
        let d = bottom
            .into_iter()
            .try_fold(1u128, |a, b| a.checked_mul(b))
            .ok_or(TimeError::InvalidArgument)?;
        let negative = (self.ticks < 0) ^ (factor.ticks < 0) ^ (divisor.ticks < 0);
        if n > if negative {
            1u128 << 63
        } else {
            i64::MAX as u128
        } || d > u32::MAX as u128
        {
            return Err(TimeError::InvalidArgument);
        }
        Self::from_ratio(if negative { -(n as i128) } else { n as i128 }, d)
    }
    /// Compare to start + duration without narrowing that sum to the wire time domain.
    pub fn compare_to_sum(self, start: Self, duration: Self) -> std::cmp::Ordering {
        let delta = self.ticks as i128 * start.timescale as i128
            - start.ticks as i128 * self.timescale as i128;
        let a = delta.unsigned_abs() * duration.timescale as u128;
        let b = duration.ticks.unsigned_abs() as u128
            * self.timescale as u128
            * start.timescale as u128;
        match (delta < 0, duration.ticks < 0) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => b.cmp(&a),
            (false, false) => a.cmp(&b),
        }
    }
}

#[cfg(test)]
mod arithmetic_tests {
    use super::*;

    #[test]
    fn unit_rate_clip_local_time_keeps_the_exact_sample_offset() -> Result<()> {
        let sample = MediaTime::new(144_001, 48_000)?;
        let origin = MediaTime::new(3, 1)?;
        let zero = MediaTime::new(0, 1001)?;
        assert_eq!(
            sample.checked_affine(origin, zero, MediaTime::new(3, 3)?)?,
            MediaTime::new(1, 48_000)?
        );
        assert_eq!(
            sample.checked_affine(origin, zero, MediaTime::new(-3, 3)?)?,
            MediaTime::new(-1, 48_000)?
        );
        assert_eq!(
            sample.checked_affine(origin, zero, MediaTime::new(2, 1)?)?,
            MediaTime::new(1, 24_000)?
        );
        assert_eq!(
            MediaTime::new(i64::MAX, 1)?.checked_affine(
                MediaTime::new(i64::MIN, 1)?,
                zero,
                MediaTime::new(1, 1)?,
            ),
            Err(TimeError::InvalidArgument)
        );
        Ok(())
    }

    #[test]
    fn interpolation_rounds_only_the_final_rational_and_preserves_authored_bounds() {
        let t = |n, d| MediaTime::new(n, d).unwrap();
        assert_eq!(
            t(1, 65538)
                .interpolate(t(0, 1), t(1, 65537), t(0, 1), t(1, 65539), 1_000_000_000)
                .unwrap(),
            t(15258, 1_000_000_000)
        );
        assert_eq!(
            t(1, 2)
                .interpolate(
                    t(0, 1),
                    t(1, 1),
                    t(i64::MAX - 2, 3),
                    t(i64::MAX, 3),
                    1_000_000_000
                )
                .unwrap(),
            t(i64::MAX - 1, 3)
        );
        assert_eq!(
            t(1, 2)
                .interpolate(t(0, 1), t(1, 1), t(1, 1), t(0, 1), 1_000_000_000)
                .unwrap(),
            t(1, 2)
        );
        assert!(
            t(2, 1)
                .interpolate(t(0, 1), t(1, 1), t(0, 1), t(1, 1), 1_000_000_000)
                .is_err()
        );
    }
    #[test]
    fn cancellation_and_interval_boundaries() {
        let t = |n, d| MediaTime::new(n, d).unwrap();
        assert_eq!(
            t(i64::MAX, 1)
                .checked_ratio(t(1, 1), t(i64::MAX, 1))
                .unwrap(),
            t(1, 1)
        );
        assert_eq!(
            t(i64::MIN, 1)
                .checked_ratio(t(1, 1), t(i64::MIN, 1))
                .unwrap(),
            t(1, 1)
        );
        assert_eq!(t(0, 1).checked_ratio(t(0, 1), t(2, 1)).unwrap(), t(0, 1));
        assert_eq!(
            t(i64::MAX, 1).compare_to_sum(t(i64::MAX, 1), t(1, 1)),
            std::cmp::Ordering::Less
        );
        assert_eq!(t(-1, 2).checked_div(t(-3, 4)).unwrap(), t(2, 3));
        assert!(t(1, 1).checked_div(t(0, 1)).is_err());
    }
}
