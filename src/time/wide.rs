//! Fixed-width arithmetic for clock expressions that exceed i128.
//! Limbs are most significant first so array ordering is numeric.
use super::{MediaTime, Rounding, arithmetic::gcd};
use crate::{Result, TimeError};
#[path = "phase.rs"]
mod phase;
pub use phase::{PhaseCursor, SamplePosition, TimeMapping};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Wide([u64; 4]);

impl Wide {
    const ZERO: Self = Self([0; 4]);

    fn new(x: u128) -> Self {
        Self([0, 0, (x >> 64) as u64, x as u64])
    }

    fn low(self) -> u128 {
        (u128::from(self.0[2]) << 64) | u128::from(self.0[3])
    }

    fn bits(self) -> u32 {
        for (i, limb) in self.0.into_iter().enumerate() {
            if limb != 0 {
                return 256 - i as u32 * 64 - limb.leading_zeros();
            }
        }
        0
    }

    fn mul(mut self, factor: u64) -> Self {
        let mut carry = 0;
        for limb in self.0.iter_mut().rev() {
            let product = u128::from(*limb) * u128::from(factor) + carry;
            *limb = product as u64;
            carry = product >> 64;
        }
        debug_assert_eq!(carry, 0);
        self
    }

    fn add(mut self, rhs: Self) -> Self {
        let mut carry = false;
        for i in (0..4).rev() {
            (self.0[i], carry) = self.0[i].carrying_add(rhs.0[i], carry);
        }
        debug_assert!(!carry);
        self
    }

    fn sub(mut self, rhs: Self) -> Self {
        let mut borrow = false;
        for i in (0..4).rev() {
            (self.0[i], borrow) = self.0[i].borrowing_sub(rhs.0[i], borrow);
        }
        debug_assert!(!borrow);
        self
    }

    fn shifted(self, shift: u32) -> Self {
        let words = shift as usize / 64;
        let bits = shift % 64;
        let mut out = Self::ZERO;
        for i in words..4 {
            out.0[i - words] = self.0[i] << bits;
            if bits != 0 && i < 3 {
                out.0[i - words] |= self.0[i + 1] >> (64 - bits);
            }
        }
        out
    }

    fn trailing(self) -> u32 {
        for (i, word) in self.0.into_iter().rev().enumerate() {
            if word != 0 {
                return i as u32 * 64 + word.trailing_zeros();
            }
        }
        256
    }

    fn shr(self, shift: u32) -> Self {
        // Binary GCD typically removes just one or two low bits.
        if shift == 0 {
            return self;
        }
        if shift < 64 {
            let [a, b, c, d] = self.0;
            let back = 64 - shift;
            return Self([
                a >> shift,
                (b >> shift) | (a << back),
                (c >> shift) | (b << back),
                (d >> shift) | (c << back),
            ]);
        }
        let words = shift as usize / 64;
        let bits = shift % 64;
        let mut out = Self::ZERO;
        for i in words..4 {
            out.0[i] = self.0[i - words] >> bits;
            if bits != 0 && i > words {
                out.0[i] |= self.0[i - words - 1] << (64 - bits);
            }
        }
        out
    }

    // Division estimates only need the low 128 bits after a nonzero shift.
    #[inline]
    fn window(self, shift: u32) -> u128 {
        let hi = (u128::from(self.0[0]) << 64) | u128::from(self.0[1]);
        if shift >= 128 {
            hi >> (shift - 128)
        } else {
            (self.low() >> shift) | (hi << (128 - shift))
        }
    }

    fn div_rem(self, d: Self) -> (Self, Self) {
        self.divide::<true>(d)
    }

    fn divide<const QUOTIENT: bool>(mut self, d: Self) -> (Self, Self) {
        debug_assert_ne!(d, Self::ZERO);
        if self < d {
            return (Self::ZERO, self);
        }
        let nbits = self.bits();
        if nbits <= 128 {
            return (
                Self::new(if QUOTIENT { self.low() / d.low() } else { 0 }),
                Self::new(self.low() % d.low()),
            );
        }
        let bits = d.bits();
        let mut q = Self::ZERO;
        if bits <= 64 {
            let divisor = d.low();
            let mut r = 0;
            for (i, word) in self.0.into_iter().enumerate() {
                let partial = (r << 64) | u128::from(word);
                if QUOTIENT {
                    q.0[i] = (partial / divisor) as u64;
                }
                r = partial % divisor;
            }
            return (q, Self::new(r));
        }
        if nbits - bits <= 62 && nbits < 256 {
            let (estimate, r) = self.short_quotient(d, bits);
            if QUOTIENT {
                q.0[3] = estimate;
            }
            return (q, r);
        }
        // Extract at most 63 quotient bits per pass. Rounding the leading
        // divisor window up gives a lower bound, so even a 256-bit dividend
        // cannot overflow the trial product. The truncated divisor is at
        // least 2^63, so the estimate is at most one below the true digit.
        let upper = d.window(bits - 64) + 1;
        loop {
            let shift = self.bits().saturating_sub(bits + 62);
            let digit = (self.window(bits - 64 + shift) / upper) as u64;
            self = self.sub(d.mul(digit).shifted(shift));
            let unit = d.shifted(shift);
            let carry = self >= unit;
            if carry {
                self = self.sub(unit);
            }
            if QUOTIENT {
                q = q.add(Self::new(u128::from(digit) + u128::from(carry)).shifted(shift));
            }
            if shift == 0 || self < d {
                return (q, self);
            }
        }
    }

    // For a quotient below 2^63, truncating the divisor to its top
    // 64 bits overestimates by at most one. Reserve one bit for correction.
    #[inline]
    fn short_quotient(self, d: Self, bits: u32) -> (u64, Self) {
        let shift = bits - 64;
        let mut estimate = (self.window(shift) / d.window(shift)) as u64;
        let mut product = d.mul(estimate);
        if product > self {
            estimate -= 1;
            product = product.sub(d);
        }
        (estimate, self.sub(product))
    }

    fn reduction_factor(mut self, mut rhs: Self) -> Result<Self> {
        // The GCD cannot exceed either nonzero reduced operand. Stop once
        // even that factor cannot reduce the result to a 64/32-bit clock.
        let min_bits = self
            .bits()
            .saturating_sub(64)
            .max(rhs.bits().saturating_sub(32));
        // Common powers of two have already been removed.
        self = self.shr(self.trailing());
        rhs = rhs.shr(rhs.trailing());
        loop {
            if self < rhs {
                std::mem::swap(&mut self, &mut rhs);
            }
            if rhs.bits() < min_bits {
                return Err(TimeError::Overflow);
            }
            if self.bits() <= 128 {
                return Ok(Self::new(gcd(self.low(), rhs.low())));
            }
            if self == rhs {
                return Ok(self);
            }
            // For a very uneven pair a remainder skips many subtractions.
            let delta = if self.bits() > rhs.bits() + 16 {
                self.divide::<false>(rhs).1
            } else {
                self.sub(rhs)
            };
            if delta == Self::ZERO {
                return Ok(rhs);
            }
            self = delta.shr(delta.trailing());
        }
    }
}

#[derive(Clone, Copy)]
struct Signed {
    negative: bool,
    magnitude: Wide,
}

impl Signed {
    fn product(a: i128, b: i64, scale: u64) -> Self {
        Self {
            negative: (a < 0) ^ (b < 0),
            magnitude: Wide::new(a.unsigned_abs()).mul(b.unsigned_abs()).mul(scale),
        }
    }

    fn add(self, rhs: Self) -> Self {
        let (a, b) = if self.magnitude >= rhs.magnitude {
            (self, rhs)
        } else {
            (rhs, self)
        };
        Self {
            negative: a.negative,
            magnitude: if a.negative == b.negative {
                a.magnitude.add(b.magnitude)
            } else {
                a.magnitude.sub(b.magnitude)
            },
        }
    }

    fn exact(self, d: Wide) -> Result<MediaTime> {
        if self.magnitude == Wide::ZERO {
            return Ok(MediaTime::ZERO);
        }
        if self.magnitude.bits() < 128 && d.bits() < 128 {
            let n = self.magnitude.low() as i128;
            return MediaTime::from_ratio(if self.negative { -n } else { n }, d.low());
        }
        let shift = self.magnitude.trailing().min(d.trailing());
        let (n, d) = if shift == 0 {
            (self.magnitude, d)
        } else {
            (self.magnitude.shr(shift), d.shr(shift))
        };
        let common = n.reduction_factor(d)?;
        let scale = d.div_rem(common).0;
        if scale.bits() > 32 {
            return Err(TimeError::Overflow);
        }
        let ticks = n.div_rem(common).0;
        if ticks.bits() > 64 {
            return Err(TimeError::Overflow);
        }
        MediaTime::from_magnitude(ticks.low(), self.negative, scale.low() as u32)
    }

    #[inline]
    fn rounded(self, d: Wide, scale: u32, mode: Rounding) -> Result<MediaTime> {
        Self {
            magnitude: self.magnitude.mul(scale.into()),
            ..self
        }
        .rounded_ticks(d, scale, mode)
    }

    #[inline]
    fn rounded_ticks(self, d: Wide, scale: u32, mode: Rounding) -> Result<MediaTime> {
        let n = self.magnitude;
        let bits = d.bits();
        let nbits = n.bits();
        // A 64-bit gap can still round to -2^63, e.g. when d is just
        // below a power of two. Check the signed limit after rounding.
        if nbits > bits + 64 {
            return Err(TimeError::Overflow);
        }
        // Mapping denominators fit in 191 bits. Compute the usual single-word
        // quotient directly and reuse the bit lengths already checked above.
        let (q, r) = if bits > 64 && nbits < bits + 63 {
            let (q, r) = n.short_quotient(d, bits);
            (u128::from(q), r)
        } else {
            let (q, r) = n.div_rem(d);
            (q.low(), r)
        };
        let increment =
            r != Wide::ZERO && mode.increment(self.negative, q & 1 != 0, r.cmp(&d.sub(r)));
        MediaTime::from_magnitude(q + u128::from(increment), self.negative, scale)
    }
}

fn scales(a: MediaTime, b: MediaTime) -> u64 {
    u64::from(a.ticks_per_second()) * u64::from(b.ticks_per_second())
}

// Each cross product contains two tick magnitudes and two clock rates.
pub(super) fn compare_ratios(
    a: MediaTime,
    b: MediaTime,
    c: MediaTime,
    d: MediaTime,
) -> std::cmp::Ordering {
    let product = |x: MediaTime, y: MediaTime, z: MediaTime, w: MediaTime| {
        Wide::new(u128::from(x.ticks.unsigned_abs()) * u128::from(y.ticks.unsigned_abs()))
            .mul(scales(z, w))
    };
    product(a, d, b, c).cmp(&product(c, b, a, d))
}

pub(super) fn affine(
    x: MediaTime,
    origin: MediaTime,
    target: MediaTime,
    rate: MediaTime,
    divisor: MediaTime,
) -> Result<MediaTime> {
    let (n, d) = mapping_ratio(x, origin, target, rate, divisor);
    n.exact(d)
}

// Prepared coefficients already include output scaling. Products require
// at most 128 + 64 + 32 bits, including mixed input clocks.
pub(super) fn linear_ticks(
    x: MediaTime,
    clock: u32,
    slope: i128,
    bias: i128,
    d: u128,
    scale: u32,
    mode: Rounding,
) -> Result<MediaTime> {
    let n = Signed::product(slope, x.ticks(), clock.into()).add(Signed::product(
        bias,
        1,
        x.ticks_per_second().into(),
    ));
    n.rounded_ticks(Wide::new(d).mul(x.ticks_per_second().into()), scale, mode)
}

pub(super) fn round_product(
    n: u128,
    multiplier: u64,
    d: u128,
    negative: bool,
    scale: u32,
    mode: Rounding,
) -> Result<MediaTime> {
    Signed {
        negative,
        magnitude: Wide::new(n).mul(multiplier),
    }
    .rounded_ticks(Wide::new(d), scale, mode)
}

pub(super) fn mapped(
    x: MediaTime,
    origin: MediaTime,
    target: MediaTime,
    multiplier: MediaTime,
    divisor: MediaTime,
    scale: u32,
    mode: Rounding,
) -> Result<MediaTime> {
    let (n, d) = mapping_ratio(x, origin, target, multiplier, divisor);
    n.rounded(d, scale, mode)
}

fn mapping_ratio(
    x: MediaTime,
    origin: MediaTime,
    target: MediaTime,
    multiplier: MediaTime,
    divisor: MediaTime,
) -> (Signed, Wide) {
    // Common denominator X*O*M*|divisor.ticks|*T (< 2^191).
    // Each term is < 2^(96+63+64), leaving 32 bits for the output scale.
    let base = Signed::product(
        i128::from(scales(x, origin)),
        target.ticks,
        divisor.ticks.unsigned_abs(),
    );
    let base = Signed {
        magnitude: base.magnitude.mul(multiplier.ticks_per_second().into()),
        ..base
    };
    let mut offset = Signed::product(x.delta(origin), multiplier.ticks, scales(divisor, target));
    offset.negative ^= divisor.ticks < 0;
    let d = Wide::new(scales(x, origin).into())
        .mul(scales(multiplier, target))
        .mul(divisor.ticks.unsigned_abs());
    (base.add(offset), d)
}

/// Fixed factors of the barycentric formula for spans too wide to expand
/// into a signed 128-bit slope and bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Weights {
    left: u64,
    right: u64,
    denominator: Wide,
}
impl Weights {
    pub(super) fn new(start: MediaTime, end: MediaTime, first: MediaTime, last: MediaTime) -> Self {
        Self {
            left: scales(start, last),
            right: scales(end, first),
            denominator: Wide::new(end.delta(start) as u128).mul(scales(first, last)),
        }
    }
    fn ratio(&self, x: MediaTime, [start, end, first, last]: [MediaTime; 4]) -> (Signed, Wide) {
        // The weighted sum fits 224 bits, leaving 32 for the output clock.
        let left = Signed::product(end.delta(x), first.ticks, self.left);
        let right = Signed::product(x.delta(start), last.ticks, self.right);
        (
            left.add(right),
            self.denominator.mul(x.ticks_per_second().into()),
        )
    }
    pub(super) fn evaluate(
        &self,
        x: MediaTime,
        points: [MediaTime; 4],
        output: Option<(u32, Rounding)>,
    ) -> Result<MediaTime> {
        let (n, d) = self.ratio(x, points);
        match output {
            Some((scale, mode)) => n.rounded(d, scale, mode),
            None => n.exact(d),
        }
    }
}

// Two samples on the same input clock have a common denominator. Subtract
// their Euclidean decompositions to obtain the exact signed increment, even
// if neither scaled numerator fits i128. Floors are bounded by 2^95.
impl Weights {
    pub(super) fn steps(
        &self,
        points: [MediaTime; 4],
        x: MediaTime,
        y: MediaTime,
        scale: u32,
    ) -> Steps {
        let (a, d) = self.ratio(x, points);
        let (b, _) = self.ratio(y, points);
        let (floor, r) = a.split(d, scale);
        let (next, s) = b.split(d, scale);
        let borrow = s < r;
        let delta = next - floor - i128::from(borrow);
        let residual = if borrow { d.sub(r.sub(s)) } else { s.sub(r) };
        Steps::from_parts(floor, delta, r, d, residual, Tail::Zero)
    }

    // The exact start and stride have denominators D*start_scale and
    // D*step_scale. Keep the running residue on the latter grid. The fractional
    // part of the initial residue never changes when adding an integer stride
    // residue. Only its position relative to zero and 1/2 affects rounding.
    pub(super) fn grid_steps(
        &self,
        points: [MediaTime; 4],
        start: MediaTime,
        step: MediaTime,
        scale: u32,
    ) -> Steps {
        let (a, initial_d) = self.ratio(start, points);
        let (floor, r) = a.split(initial_d, scale);
        let [lo, hi, first, last] = points;
        let increment = Signed::product(last.delta(first), step.ticks(), scales(lo, hi));
        let d = self.denominator.mul(step.ticks_per_second().into());
        let (delta, residual) = increment.split(d, scale);
        let divisor = u128::from(start.ticks_per_second());
        let (r, tail) = r
            .mul(step.ticks_per_second().into())
            .div_rem(Wide::new(divisor));
        let tail = match tail.low() {
            0 => Tail::Zero,
            v if 2 * v < divisor => Tail::Below,
            v if 2 * v == divisor => Tail::Half,
            _ => Tail::Above,
        };
        // Each step adds whole units of 1/d, so the tail stays fixed.
        // A quarter-unit code preserves zero and every half comparison
        // (including odd d), even after a jump.
        if d.bits() <= 62 && tail != Tail::Zero {
            let quarter = match tail {
                Tail::Below => 1,
                Tail::Half => 2,
                _ => 3,
            };
            return Steps::Small(SmallSteps {
                floor,
                delta,
                r: (r.low() as u64) * 4 + quarter,
                d: (d.low() as u64) * 4,
                step: (residual.low() as u64) * 4,
            });
        }
        Steps::from_parts(floor, delta, r, d, residual, tail)
    }
}

impl Signed {
    // Inputs and stride are bounded by the validated span, so the quotient
    // after applying the output scale fits in 96 magnitude bits.
    fn split(self, d: Wide, scale: u32) -> (i128, Wide) {
        let (q, r) = self.magnitude.mul(scale.into()).div_rem(d);
        let q = q.low() as i128;
        if !self.negative {
            (q, r)
        } else if r == Wide::ZERO {
            (-q, r)
        } else {
            (-q - 1, d.sub(r))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tail {
    Zero,
    Below,
    Half,
    Above,
}

impl Steps {
    fn from_parts(floor: i128, delta: i128, r: Wide, d: Wide, residual: Wide, tail: Tail) -> Self {
        if d.bits() <= 64 && tail == Tail::Zero {
            Steps::Small(SmallSteps {
                floor,
                delta,
                r: r.low() as u64,
                d: d.low() as u64,
                step: residual.low() as u64,
            })
        } else {
            Steps::Large {
                floor,
                delta,
                r: Residue::store(r),
                d: Residue::store(d),
                step: Residue::store(residual),
                tail,
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Steps {
    Small(SmallSteps),
    Large {
        tail: Tail,
        r: Residue,
        d: Residue,
        step: Residue,
        floor: i128,
        delta: i128,
    },
}

#[derive(Clone, Debug)]
pub(super) struct SmallSteps {
    floor: i128,
    delta: i128,
    r: u64,
    d: u64,
    step: u64,
}

// The clock product is below 2^192. Keep only the low three limbs
// between samples, widening before arithmetic that can generate a carry.
#[derive(Clone, Copy, Debug)]
pub(super) struct Residue([u64; 3]);
impl Residue {
    #[inline]
    fn store(value: Wide) -> Self {
        let [top, a, b, c] = value.0;
        debug_assert_eq!(top, 0);
        Self([a, b, c])
    }
    #[inline]
    fn wide(self) -> Wide {
        let [a, b, c] = self.0;
        Wide([0, a, b, c])
    }
}

impl Steps {
    pub(super) fn small(a: i128, b: i128, d: u64) -> Self {
        let split = |n: i128| (n.div_euclid(d.into()), n.rem_euclid(d.into()) as u64);
        let (floor, r) = split(a);
        let (next, s) = split(b);
        let step = if s < r { d - (r - s) } else { s - r };
        Self::Small(SmallSteps {
            floor,
            delta: next - floor - i128::from(s < r),
            r,
            d,
            step,
        })
    }
    pub(super) fn advance(&mut self, n: u64) {
        match self {
            Self::Small(s) => s.advance(n),
            Self::Large {
                floor,
                delta,
                r,
                d,
                step,
                ..
            } => {
                // d < 2^192 and n <= 2^64-1, hence n*step + r fits Wide.
                let (carry, next) = step.wide().mul(n).add(r.wide()).div_rem(d.wide());
                *floor += *delta * i128::from(n) + carry.low() as i128;
                *r = Residue::store(next);
            }
        }
    }
    pub(super) fn next_time(&mut self, scale: u32, mode: Rounding) -> Result<MediaTime> {
        match self {
            Self::Small(s) => s.next_time(scale, mode),
            Self::Large {
                floor,
                delta,
                r,
                d,
                step,
                tail,
            } => {
                use std::cmp::Ordering;
                let current = r.wide();
                let d = d.wide();
                let gap = d.sub(current);
                let mut half = current.cmp(&gap);
                if *tail != Tail::Zero {
                    // Compare 2*(current + tail) with d. A sub-unit tail
                    // can change the result only at equality or one unit below.
                    if half == Ordering::Equal {
                        half = Ordering::Greater
                    } else if half == Ordering::Less && gap.sub(current) == Wide::new(1) {
                        half = match tail {
                            Tail::Above => Ordering::Greater,
                            Tail::Half => Ordering::Equal,
                            _ => Ordering::Less,
                        };
                    }
                }
                let out = mode.round_floor(
                    *floor,
                    current != Wide::ZERO || *tail != Tail::Zero,
                    half,
                    scale,
                );
                *floor += *delta;
                let mut next = current.add(step.wide());
                if next >= d {
                    next = next.sub(d);
                    *floor += 1;
                }
                *r = Residue::store(next);
                out
            }
        }
    }
}

impl SmallSteps {
    pub(super) fn advance(&mut self, n: u64) {
        let total = u128::from(self.step) * u128::from(n) + u128::from(self.r);
        let d = u128::from(self.d);
        // Only jump within the validated span. Both floors fit 96 bits
        // and the carry is at most n, bounding delta*n even for large skips.
        self.floor += self.delta * i128::from(n) + (total / d) as i128;
        self.r = (total % d) as u64;
    }
    #[inline]
    pub(super) fn next_time(&mut self, scale: u32, mode: Rounding) -> Result<MediaTime> {
        let out = mode.round_floor(
            self.floor,
            self.r != 0,
            self.r.cmp(&(self.d - self.r)),
            scale,
        );
        self.floor += self.delta;
        let gap = self.d - self.step;
        if self.r >= gap {
            self.r -= gap;
            self.floor += 1;
        } else {
            self.r += self.step;
        }
        out
    }
}

fn endpoint_delta(a: MediaTime, b: MediaTime, c: MediaTime, d: MediaTime) -> Signed {
    let left = Signed::product(a.delta(c), 1, scales(b, d));
    let right = Signed::product(b.delta(d), 1, scales(a, c));
    left.add(right)
}

pub(super) fn compare_ends(
    a: MediaTime,
    b: MediaTime,
    c: MediaTime,
    d: MediaTime,
) -> std::cmp::Ordering {
    let delta = endpoint_delta(a, b, c, d);
    let order = delta.magnitude.cmp(&Wide::ZERO);
    if delta.negative {
        order.reverse()
    } else {
        order
    }
}

// Exact length (a + b) - start, even when the endpoint cannot be stored.
pub(super) fn remaining(a: MediaTime, b: MediaTime, start: MediaTime) -> Result<MediaTime> {
    let n = endpoint_delta(a, b, start, MediaTime::ZERO);
    n.exact(Wide::new(scales(a, b).into()).mul(start.ticks_per_second().into()))
}

pub(super) fn endpoints_close(
    a: MediaTime,
    b: MediaTime,
    c: MediaTime,
    d: MediaTime,
    tolerance: MediaTime,
) -> bool {
    let limit = Wide::new(scales(a, c).into())
        .mul(scales(b, d))
        .mul(tolerance.ticks as u64);
    endpoint_delta(a, b, c, d)
        .magnitude
        .mul(tolerance.ticks_per_second().into())
        <= limit
}

#[cfg(test)]
mod tests {
    use super::Wide;

    #[test]
    fn division_matches_independent_bitwise_reference() {
        let mut seed = 0x8a202211bcefu64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..6000 {
            let n = if i % 3 == 0 {
                Wide([u64::MAX; 4])
            } else {
                Wide([next(), next(), next(), next()]).shr(i % 110)
            };
            let d = if i % 4 == 0 {
                // Quotient windows straddling word boundaries and powers of two.
                let p = Wide::new(1).shifted(1 + (i / 4) % 255);
                if i % 8 == 0 {
                    p.sub(Wide::new(1))
                } else {
                    p.add(Wide::new(1))
                }
            } else {
                Wide([next(), next(), next(), next()])
                    .shr((next() % 256) as u32)
                    .max(Wide::new(1))
            };
            let (mut q, mut r) = (Wide::ZERO, Wide::ZERO);
            for bit in (0..256).rev() {
                let limb = 3 - bit / 64;
                r = r.add(r);
                r.0[3] |= (n.0[limb] >> (bit % 64)) & 1;
                if r >= d {
                    r = r.sub(d);
                    q.0[limb] |= 1 << (bit % 64);
                }
            }
            assert_eq!(n.div_rem(d), (q, r));
            assert_eq!(n.divide::<false>(d).1, r);
        }
    }

    #[test]
    fn long_division_crosses_limb_boundaries() {
        assert_eq!(Wide::ZERO.bits(), 0);
        assert_eq!(Wide::ZERO.trailing(), 256);
        let max = Wide([u64::MAX; 4]);
        for shift in 0..256 {
            let d = Wide::new(1).shifted(shift);
            assert_eq!(d.trailing(), shift);
            let (q, r) = max.div_rem(d);
            assert_eq!(r, d.sub(Wide::new(1)));
            assert_eq!(q.shifted(shift).add(r), max);
        }
        let d = Wide::new(u128::MAX);
        assert_eq!(max.div_rem(d), (Wide([0, 1, 0, 1]), Wide::ZERO));
    }
}
