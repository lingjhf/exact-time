//! Exact rational arithmetic and interval comparisons, independent of native clocks.
use super::{OutputClock, Rounding, TimeRatio, TimeSpan, wide};
use crate::{DurationRatio, OutputEndpoints, TimeAnchors};
use crate::{MediaTime, Result, TimeError};
pub(super) fn gcd(mut a: u128, mut b: u128) -> u128 {
    while a > u64::MAX as u128 || b > u64::MAX as u128 {
        if b == 0 {
            return a;
        }
        (a, b) = (b, a % b);
    }
    let (mut a, mut b) = (a as u64, b as u64);
    if a == 0 || b == 0 {
        return (a | b).into();
    }
    let shift = (a | b).trailing_zeros();
    if b.is_power_of_two() || a.is_power_of_two() {
        return 1u128 << shift;
    }
    a >>= a.trailing_zeros();
    loop {
        b >>= b.trailing_zeros();
        let smaller = a.min(b);
        b = a.abs_diff(b);
        a = smaller;
        if b == 0 {
            return (a << shift).into();
        }
    }
}
impl MediaTime {
    /// Evaluate a wide speed with exact cancellation across both anchors.
    ///
    /// # Errors
    /// Returns [TimeError::Overflow] only if the final reduced timestamp cannot fit.
    pub fn map_duration_ratio_exact(
        self,
        anchors: TimeAnchors,
        ratio: DurationRatio,
    ) -> Result<Self> {
        if self == anchors.origin || ratio.is_zero() {
            return Ok(anchors.target.reduced());
        }
        if anchors == TimeAnchors::ZERO {
            return self.checked_mul_duration_ratio(ratio);
        }
        wide::affine(
            self,
            anchors.origin,
            anchors.target,
            ratio.numerator(),
            ratio.denominator(),
        )
    }

    /// Map anchors at a speed given by the ratio of durations.
    /// Round only the final value of `target + (self - origin) * numerator / denominator`.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn map_duration_ratio_to(
        self,
        anchors: TimeAnchors,
        ratio: DurationRatio,
        output_clock: OutputClock,
    ) -> Result<Self> {
        self.map_parts(
            anchors,
            ratio.numerator(),
            ratio.denominator(),
            output_clock,
        )
    }
    pub(super) fn map_parts(
        self,
        anchors: TimeAnchors,
        multiplier: Self,
        divisor: Self,
        output_clock: OutputClock,
    ) -> Result<Self> {
        let TimeAnchors { origin, target } = anchors;
        let (scale, rounding) = output_clock.parts();
        if origin.ticks == 0 || self.ticks_per_second() == origin.ticks_per_second() {
            let delta = i128::from(self.ticks) - i128::from(origin.ticks);
            let clock = u128::from(self.ticks_per_second()) * u128::from(target.ticks_per_second());
            let base = i128::from(target.ticks) * i128::from(self.ticks_per_second());
            if multiplier == divisor {
                let n = delta * i128::from(target.ticks_per_second()) + base;
                if let Some(scaled) = n.unsigned_abs().checked_mul(scale.into()) {
                    return Self::round_ratio(scaled, clock, n < 0, scale, rounding);
                }
            } else if divisor.ticks == i64::from(divisor.ticks_per_second()) {
                // A single rational speed is common in editing. The base fits
                // 127 signed bits, but the scaled offset may require Wide.
                let base = base * i128::from(multiplier.ticks_per_second());
                if let Some(n) = (delta * i128::from(multiplier.ticks))
                    .checked_mul(i128::from(target.ticks_per_second()))
                    .and_then(|p| p.checked_add(base))
                    && let Some(scaled) = n.unsigned_abs().checked_mul(scale.into())
                {
                    return Self::round_ratio(
                        scaled,
                        clock * u128::from(multiplier.ticks_per_second()),
                        n < 0,
                        scale,
                        rounding,
                    );
                }
            }
        }
        wide::mapped(self, origin, target, multiplier, divisor, scale, rounding)
    }
    /// Exact interpolation on a closed span. Preserve the authored endpoint
    /// clocks and report Overflow if the reduced interior value cannot fit.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed input span. Returns `Overflow` if the
    /// reduced result cannot fit in i64/u32.
    pub fn interpolate_exact(
        self,
        input_span: TimeSpan,
        endpoints: OutputEndpoints,
    ) -> Result<Self> {
        self.interpolate_on(
            input_span.start(),
            input_span.end(),
            endpoints.start,
            endpoints.end,
            None,
        )
    }
    /// Round once to the requested clock, including at both endpoints.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed input span. Returns `Overflow` if the
    /// rounded tick count cannot fit in i64.
    pub fn interpolate_to(
        self,
        input_span: TimeSpan,
        endpoints: OutputEndpoints,
        output_clock: OutputClock,
    ) -> Result<Self> {
        self.interpolate_on(
            input_span.start(),
            input_span.end(),
            endpoints.start,
            endpoints.end,
            Some(output_clock.parts()),
        )
    }

    pub(super) fn interpolate_on(
        self,
        start: Self,
        end: Self,
        first: Self,
        last: Self,
        output: Option<(u32, Rounding)>,
    ) -> Result<Self> {
        if self < start || self > end {
            return Err(TimeError::OutOfBounds);
        }
        if output.is_none() {
            if self == end {
                return Ok(last);
            }
            if self == start || first == last {
                return Ok(first);
            }
        }
        if (start.ticks == 0 || self.ticks_per_second() == start.ticks_per_second())
            && (end.ticks == 0 || self.ticks_per_second() == end.ticks_per_second())
            && first.ticks_per_second() == last.ticks_per_second()
        {
            // Positive weights sum to at most u64::MAX, so the signed sum fits i128.
            let left = i128::from(end.ticks) - i128::from(self.ticks);
            let right = i128::from(self.ticks) - i128::from(start.ticks);
            let n = left * i128::from(first.ticks) + right * i128::from(last.ticks);
            let width = (left + right) as u128;
            let d = width * u128::from(first.ticks_per_second());
            let Some((scale, mode)) = output else {
                return Self::from_ratio(n, d);
            };
            if scale == first.ticks_per_second() {
                return Self::round_ratio(n.unsigned_abs(), width, n < 0, scale, mode);
            }
            if let Some(scaled) = n.unsigned_abs().checked_mul(scale.into()) {
                return Self::round_ratio(scaled, d, n < 0, scale, mode);
            }
        }
        wide::Weights::new(start, end, first, last).evaluate(
            self,
            [start, end, first, last],
            output,
        )
    }

    /// Evaluate target + (self - origin) * rate without narrowing intermediate
    /// values to MediaTime. Only the final reduced result must fit i64/u32.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn map_exact(self, anchors: TimeAnchors, speed: TimeRatio) -> Result<Self> {
        let TimeAnchors { origin, target } = anchors;
        let rate = speed.0;
        if rate.ticks == 0 || self == origin {
            return Ok(target.reduced());
        }
        let scale = self.ticks_per_second();
        let unit_rate = rate.ticks().unsigned_abs() == u64::from(rate.ticks_per_second());
        if scale == origin.ticks_per_second() && scale == target.ticks_per_second() && unit_rate {
            let delta = i128::from(self.ticks()) - i128::from(origin.ticks());
            let ticks = i128::from(target.ticks()) + delta * i128::from(rate.ticks().signum());
            if let Ok(ticks) = i64::try_from(ticks) {
                return Ok(Self::from_raw_ticks(ticks, scale)?.reduced());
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
        wide::affine(self, origin, target, rate, Self::from_secs(1))
    }
    /// Map at a signed speed, rounding once on the output clock.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn map_to(
        self,
        anchors: TimeAnchors,
        speed: TimeRatio,
        output_clock: OutputClock,
    ) -> Result<Self> {
        self.map_parts(anchors, speed.0, Self::from_secs(1), output_clock)
    }
    /// Return signed ticks at the requested clock with a single rounding.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn ticks_at(self, output_clock: OutputClock) -> Result<i64> {
        self.rescale(output_clock).map(Self::ticks)
    }
    /// Convert to an explicit clock without passing through floating point.
    /// The result retains the output clock, including for zero and integral times.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn rescale(self, output_clock: OutputClock) -> Result<Self> {
        let (scale, rounding) = output_clock.parts();
        if scale == self.ticks_per_second() {
            return Ok(self);
        }
        let n = u128::from(self.ticks.unsigned_abs()) * u128::from(scale);
        Self::round_ratio(
            n,
            self.ticks_per_second().into(),
            self.ticks < 0,
            scale,
            rounding,
        )
    }

    pub(super) fn round_ratio(
        n: u128,
        d: u128,
        negative: bool,
        scale: u32,
        rounding: Rounding,
    ) -> Result<Self> {
        let (q, r) = if n <= u64::MAX as u128 && d <= u64::MAX as u128 {
            let (n, d) = (n as u64, d as u64);
            (u128::from(n / d), u128::from(n % d))
        } else {
            (n / d, n % d)
        };
        let increment = r != 0 && rounding.increment(negative, q & 1 != 0, r.cmp(&(d - r)));
        Self::from_magnitude(q + u128::from(increment), negative, scale)
    }

    /// Add in the exact rational domain, then round once to the caller's clock.
    /// The unsigned product fits even at the largest clock scale.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn checked_add_to(self, rhs: Self, output_clock: OutputClock) -> Result<Self> {
        let (scale, rounding) = output_clock.parts();
        // |n| < 2^96, so multiplying by a u32 scale fits unsigned u128.
        let (n, d) = if self.ticks_per_second() == rhs.ticks_per_second() {
            (
                i128::from(self.ticks) + i128::from(rhs.ticks),
                u128::from(self.ticks_per_second()),
            )
        } else {
            (
                i128::from(self.ticks) * i128::from(rhs.ticks_per_second())
                    + i128::from(rhs.ticks) * i128::from(self.ticks_per_second()),
                u128::from(self.ticks_per_second()) * u128::from(rhs.ticks_per_second()),
            )
        };
        Self::round_ratio(
            n.unsigned_abs() * u128::from(scale),
            d,
            n < 0,
            scale,
            rounding,
        )
    }

    /// Subtract first, then round once without negating i64::MIN.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn checked_sub_to(self, rhs: Self, output_clock: OutputClock) -> Result<Self> {
        let (scale, rounding) = output_clock.parts();
        let (n, d) = if self.ticks_per_second() == rhs.ticks_per_second() {
            (
                i128::from(self.ticks) - i128::from(rhs.ticks),
                u128::from(self.ticks_per_second()),
            )
        } else {
            (
                self.delta(rhs),
                u128::from(self.ticks_per_second()) * u128::from(rhs.ticks_per_second()),
            )
        };
        Self::round_ratio(
            n.unsigned_abs() * u128::from(scale),
            d,
            n < 0,
            scale,
            rounding,
        )
    }
    /// Multiply by a ratio and round only once, even if the exact product does not fit.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn checked_mul_to(self, factor: TimeRatio, output_clock: OutputClock) -> Result<Self> {
        self.mul_div_to(factor.0, Self::from_secs(1), output_clock)
    }
    /// Divide by a nonzero ratio and round only the final result.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the rounded tick
    /// count cannot fit in i64.
    pub fn checked_div_to(self, divisor: TimeRatio, output_clock: OutputClock) -> Result<Self> {
        if divisor.is_zero() {
            return Err(TimeError::DivisionByZero);
        }
        self.mul_div_to(Self::from_secs(1), divisor.0, output_clock)
    }
    /// Apply a ratio of durations without narrowing the intermediate ratio or product.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    pub fn checked_mul_duration_ratio_to(
        self,
        ratio: DurationRatio,
        output_clock: OutputClock,
    ) -> Result<Self> {
        self.mul_div_to(ratio.numerator(), ratio.denominator(), output_clock)
    }
    #[inline]
    fn mul_div_to(self, factor: Self, divisor: Self, output_clock: OutputClock) -> Result<Self> {
        let (scale, mode) = output_clock.parts();
        let negative = self.is_negative() ^ factor.is_negative() ^ divisor.is_negative();
        let n = u128::from(self.ticks.unsigned_abs()) * u128::from(factor.ticks.unsigned_abs());
        let multiplier = u64::from(divisor.ticks_per_second()) * u64::from(scale);
        // The denominator is strictly below 2^127. Only the numerator can need Wide.
        let d = u128::from(self.ticks_per_second())
            * u128::from(factor.ticks_per_second())
            * u128::from(divisor.ticks.unsigned_abs());
        if let Some(scaled) = n.checked_mul(multiplier.into()) {
            return Self::round_ratio(scaled, d, negative, scale, mode);
        }
        wide::round_product(n, multiplier, d, negative, scale, mode)
    }
    /// Apply a dimensionless rational multiplier.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_mul(self, factor: TimeRatio) -> Result<Self> {
        self.checked_mul_fraction(factor.numerator(), factor.denominator())
    }
    /// Negate after widening so reducible minimum ticks can still fit.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_neg(self) -> Result<Self> {
        Self::from_ratio(-i128::from(self.ticks), self.ticks_per_second().into())
    }
    /// Exact absolute value in reduced form.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_abs(self) -> Result<Self> {
        Self::from_ratio(i128::from(self.ticks).abs(), self.ticks_per_second().into())
    }
    /// Remainder after truncating the quotient toward zero, with the dividend's sign.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the reduced
    /// result cannot fit in i64/u32.
    pub fn checked_rem(self, rhs: Self) -> Result<Self> {
        if rhs.ticks == 0 {
            return Err(TimeError::DivisionByZero);
        }
        let a = i128::from(self.ticks) * i128::from(rhs.ticks_per_second());
        let b = i128::from(rhs.ticks) * i128::from(self.ticks_per_second());
        Self::from_ratio(
            a % b,
            u128::from(self.ticks_per_second()) * u128::from(rhs.ticks_per_second()),
        )
    }
    /// Whole seconds rounded down.
    pub fn floor_secs(self) -> i64 {
        self.ticks.div_euclid(self.ticks_per_second().into())
    }
    /// Whole seconds rounded up.
    pub fn ceil_secs(self) -> i64 {
        self.trunc_secs() + i64::from(self.ticks % i64::from(self.ticks_per_second()) > 0)
    }
    /// Whole seconds rounded toward zero.
    pub fn trunc_secs(self) -> i64 {
        self.ticks / i64::from(self.ticks_per_second())
    }
    /// Signed fractional seconds on the original clock.
    #[must_use]
    pub fn fract_secs(self) -> Self {
        Self {
            ticks: self.ticks % i64::from(self.ticks_per_second()),
            ..self
        }
    }

    /// Absolute difference, reduced before checking representability.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_abs_diff(self, other: Self) -> Result<Self> {
        if self < other {
            other.checked_sub(self)
        } else {
            self.checked_sub(other)
        }
    }
    /// Compare raw tick counts and scales, including differently scaled zeroes.
    pub const fn same_representation(self, other: Self) -> bool {
        self.ticks == other.ticks && self.ticks_per_second() == other.ticks_per_second()
    }
    /// True for zero or a negative value.
    pub const fn is_nonpositive(self) -> bool {
        self.ticks <= 0
    }
    /// Return -1, 0 or 1 according to the sign.
    pub const fn signum(self) -> i64 {
        self.ticks.signum()
    }
    /// True for zero on any clock.
    pub const fn is_zero(self) -> bool {
        self.ticks == 0
    }
    /// True for values below zero.
    pub const fn is_negative(self) -> bool {
        self.ticks < 0
    }
    /// Whether ticks and ticks per second are relatively prime.
    pub fn is_reduced(self) -> bool {
        gcd(
            self.ticks.unsigned_abs().into(),
            self.ticks_per_second().into(),
        ) == 1
    }
    /// True for zero or positive values.
    pub fn is_nonnegative(self) -> bool {
        self.ticks() >= 0
    }
    /// True for values strictly greater than zero.
    pub fn is_positive(self) -> bool {
        self.ticks() > 0
    }

    /// Reduce to relatively prime ticks and timescale. Zero becomes 0/1.
    ///
    /// # Panics
    /// Only an internal invariant violation could produce a zero clock.
    /// The greatest common divisor never exceeds the positive input scale.
    #[must_use]
    pub fn reduced(self) -> Self {
        let g = gcd(
            self.ticks.unsigned_abs().into(),
            self.ticks_per_second().into(),
        ) as u32;
        Self {
            ticks: self.ticks / i64::from(g),
            timescale: std::num::NonZeroU32::new(self.ticks_per_second() / g)
                .expect("gcd divides a positive clock"),
        }
    }
    /// Divide a duration by another duration to obtain a dimensionless ratio.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the reduced
    /// result cannot fit in i64/u32.
    pub fn ratio_to(self, denominator: Self) -> Result<TimeRatio> {
        self.checked_div(TimeRatio(denominator)).map(TimeRatio)
    }
    /// Divide by a nonzero dimensionless ratio.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the reduced
    /// result cannot fit in i64/u32.
    pub fn checked_div(self, divisor: TimeRatio) -> Result<Self> {
        let divisor = divisor.0;
        if divisor.ticks == 0 {
            return Err(TimeError::DivisionByZero);
        }
        let n = self.ticks as i128 * divisor.ticks_per_second() as i128;
        Self::from_ratio(
            if divisor.ticks < 0 { -n } else { n },
            self.ticks_per_second() as u128 * divisor.ticks.unsigned_abs() as u128,
        )
    }
    /// Apply a ratio of durations exactly, cancelling before narrowing.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_mul_duration_ratio(self, ratio: DurationRatio) -> Result<Self> {
        let (factor, divisor) = (ratio.numerator(), ratio.denominator());
        if self.ticks == 0 || factor.ticks == 0 {
            return Ok(Self::ZERO);
        }
        if factor == divisor {
            return Ok(self.reduced());
        }
        if self == divisor {
            return Ok(factor.reduced());
        }
        if divisor.ticks == i64::from(divisor.ticks_per_second()) {
            return self.checked_mul(TimeRatio(factor));
        }
        if factor.ticks_per_second() == divisor.ticks_per_second()
            || self.ticks_per_second() == divisor.ticks_per_second()
        {
            let scale = if factor.ticks_per_second() == divisor.ticks_per_second() {
                self.ticks_per_second()
            } else {
                factor.ticks_per_second()
            };
            let n = i128::from(self.ticks) * i128::from(factor.ticks);
            return Self::from_ratio(
                if divisor.ticks < 0 { -n } else { n },
                u128::from(scale) * u128::from(divisor.ticks.unsigned_abs()),
            );
        }
        // For ordinary clocks a single reduction is cheaper than nine GCDs.
        let product = i128::from(self.ticks) * i128::from(factor.ticks);
        if let Some(n) = product.checked_mul(
            i128::from(divisor.ticks_per_second()) * i128::from(divisor.ticks.signum()),
        ) {
            let d = u128::from(self.ticks_per_second())
                * u128::from(factor.ticks_per_second())
                * u128::from(divisor.ticks.unsigned_abs());
            return Self::from_ratio(n, d);
        }
        let mut top = [
            self.ticks.unsigned_abs() as u128,
            factor.ticks.unsigned_abs() as u128,
            divisor.ticks_per_second() as u128,
        ];
        let mut bottom = [
            self.ticks_per_second() as u128,
            factor.ticks_per_second() as u128,
            divisor.ticks.unsigned_abs() as u128,
        ];
        for a in &mut top {
            for b in &mut bottom {
                if *a == 1 {
                    break;
                }
                if *b == 1 {
                    continue;
                }
                let g = gcd(*a, *b);
                *a /= g;
                *b /= g;
            }
        }
        let n = top
            .into_iter()
            .try_fold(1u128, |a, b| a.checked_mul(b))
            .ok_or(TimeError::Overflow)?;
        let d = bottom
            .into_iter()
            .try_fold(1u128, |a, b| a.checked_mul(b))
            .ok_or(TimeError::Overflow)?;
        let negative = (self.ticks < 0) ^ (factor.ticks < 0) ^ (divisor.ticks < 0);
        // Every numerator factor was already cancelled against every denominator factor.
        Self::from_magnitude(
            n,
            negative,
            u32::try_from(d).map_err(|_| TimeError::Overflow)?,
        )
    }
    /// Compare to start + duration without narrowing that sum to the wire time domain.
    pub fn compare_to_sum(self, start: Self, duration: Self) -> std::cmp::Ordering {
        let delta = self.delta(start);
        let a = delta.unsigned_abs() * duration.ticks_per_second() as u128;
        let b = duration.ticks.unsigned_abs() as u128
            * self.ticks_per_second() as u128
            * start.ticks_per_second() as u128;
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
        let sample = MediaTime::from_raw_ticks(144_001, 48_000)?;
        let origin = MediaTime::from_raw_ticks(3, 1)?;
        let zero = MediaTime::from_raw_ticks(0, 1001)?;
        assert_eq!(
            sample.map_exact(
                TimeAnchors {
                    origin,
                    target: zero
                },
                crate::TimeRatio::new(3, 3)?
            )?,
            MediaTime::from_raw_ticks(1, 48_000)?
        );
        assert_eq!(
            sample.map_exact(
                TimeAnchors {
                    origin,
                    target: zero
                },
                crate::TimeRatio::new(-3, 3)?
            )?,
            MediaTime::from_raw_ticks(-1, 48_000)?
        );
        assert_eq!(
            sample.map_exact(
                TimeAnchors {
                    origin,
                    target: zero
                },
                crate::TimeRatio::new(2, 1)?
            )?,
            MediaTime::from_raw_ticks(1, 24_000)?
        );
        assert_eq!(
            MediaTime::from_raw_ticks(i64::MAX, 1)?.map_exact(
                TimeAnchors {
                    origin: MediaTime::from_raw_ticks(i64::MIN, 1)?,
                    target: zero
                },
                crate::TimeRatio::new(1, 1)?
            ),
            Err(TimeError::Overflow)
        );
        Ok(())
    }

    #[test]
    fn interpolation_rounds_only_the_final_rational_or_returns_exact() {
        let t = |n, d| MediaTime::from_raw_ticks(n, d).unwrap();
        assert_eq!(
            t(1, 65538)
                .interpolate_to(
                    crate::TimeSpan::from_bounds(t(0, 1), t(1, 65537)).unwrap(),
                    OutputEndpoints {
                        start: t(0, 1),
                        end: t(1, 65539)
                    },
                    crate::OutputClock::new(
                        crate::TimeScale::new(1_000_000_000).unwrap(),
                        crate::Rounding::NearestAway
                    )
                )
                .unwrap(),
            t(15258, 1_000_000_000)
        );
        assert_eq!(
            t(1, 2)
                .interpolate_exact(
                    crate::TimeSpan::from_bounds(t(0, 1), t(1, 1)).unwrap(),
                    OutputEndpoints {
                        start: t(i64::MAX - 2, 3),
                        end: t(i64::MAX, 3)
                    }
                )
                .unwrap(),
            t(i64::MAX - 1, 3)
        );
        assert_eq!(
            t(1, 2)
                .interpolate_exact(
                    crate::TimeSpan::from_bounds(t(0, 1), t(1, 1)).unwrap(),
                    OutputEndpoints {
                        start: t(1, 1),
                        end: t(0, 1)
                    }
                )
                .unwrap(),
            t(1, 2)
        );
        assert!(
            t(2, 1)
                .interpolate_exact(
                    crate::TimeSpan::from_bounds(t(0, 1), t(1, 1)).unwrap(),
                    OutputEndpoints {
                        start: t(0, 1),
                        end: t(1, 1)
                    }
                )
                .is_err()
        );
    }
    #[test]
    fn cancellation_and_interval_boundaries() {
        let t = |n, d| MediaTime::from_raw_ticks(n, d).unwrap();
        assert_eq!(
            t(i64::MAX, 1)
                .checked_mul_duration_ratio(DurationRatio::new(t(1, 1), t(i64::MAX, 1)).unwrap())
                .unwrap(),
            t(1, 1)
        );
        assert_eq!(
            t(i64::MIN, 1)
                .checked_mul_duration_ratio(DurationRatio::new(t(1, 1), t(i64::MIN, 1)).unwrap())
                .unwrap(),
            t(1, 1)
        );
        assert_eq!(
            t(0, 1)
                .checked_mul_duration_ratio(DurationRatio::new(t(0, 1), t(2, 1)).unwrap())
                .unwrap(),
            t(0, 1)
        );
        assert_eq!(
            t(i64::MAX, 1).compare_to_sum(t(i64::MAX, 1), t(1, 1)),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            t(-1, 2)
                .checked_div(crate::TimeRatio::new(-3, 4).unwrap())
                .unwrap(),
            t(2, 3)
        );
        assert!(
            t(1, 1)
                .checked_div(crate::TimeRatio::new(0, 1).unwrap())
                .is_err()
        );
    }
}
