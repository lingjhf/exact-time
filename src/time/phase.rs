use super::{Wide, mapping_ratio};
use crate::{
    MediaTime, OutputClock, Result, TimeAnchors, TimeError, TimeRatio, TimeScale, TimeTransform,
};

/// Exact affine map. Rounding is chosen only at evaluation time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeMapping {
    /// Corresponding input and output positions.
    pub anchors: TimeAnchors,
    /// Signed output units per input unit.
    pub speed: TimeRatio,
}
impl TimeMapping {
    /// Map each instant to itself.
    pub const IDENTITY: Self = Self::new(TimeAnchors::ZERO, TimeRatio::ONE);
    /// Associate a speed with a pair of anchors.
    pub const fn new(anchors: TimeAnchors, speed: TimeRatio) -> Self {
        Self { anchors, speed }
    }
    /// Evaluate without rounding.
    ///
    /// # Errors
    /// Returns Overflow if the reduced result cannot fit.
    pub fn map_exact(self, input: MediaTime) -> Result<MediaTime> {
        input.map_exact(self.anchors, self.speed)
    }
    /// Evaluate on an output clock.
    ///
    /// # Errors
    /// Returns Overflow if the rounded tick count cannot fit.
    pub fn map_to(self, input: MediaTime, output_clock: OutputClock) -> Result<MediaTime> {
        input.map_to(self.anchors, self.speed, output_clock)
    }
    /// Bind the output clock for repeated calls.
    pub fn prepare(self, output_clock: OutputClock) -> TimeTransform {
        TimeTransform::from_anchors(self.anchors, self.speed, output_clock)
    }
    /// Exchange input and output.
    ///
    /// # Errors
    /// Returns DivisionByZero for stopped playback or Overflow for an unrepresentable inverse.
    pub fn checked_inverse(self) -> Result<Self> {
        Ok(Self::new(
            TimeAnchors {
                origin: self.anchors.target,
                target: self.anchors.origin,
            },
            self.speed.checked_reciprocal()?,
        ))
    }
    /// Keep the same map with a different input anchor.
    ///
    /// # Errors
    /// Returns Overflow if the new target cannot fit.
    pub fn checked_reanchor(self, origin: MediaTime) -> Result<Self> {
        Ok(Self::new(
            TimeAnchors {
                origin,
                target: self.map_exact(origin)?,
            },
            self.speed,
        ))
    }
    /// Apply self and then next. Keep the first input anchor and map its target exactly.
    ///
    /// # Errors
    /// Returns Overflow if the composed speed or target cannot fit.
    pub fn checked_then(self, next: Self) -> Result<Self> {
        Ok(Self::new(
            TimeAnchors {
                origin: self.anchors.origin,
                target: next.map_exact(self.anchors.target)?,
            },
            self.speed.checked_mul(next.speed)?,
        ))
    }
    /// Map consecutive input ticks to floor indices and exact sub-tick phases.
    /// Validates the full interval before iteration. Negative and zero rates are valid.
    ///
    /// # Errors
    /// Returns Overflow when a requested input or floor index exceeds i64.
    pub fn phase_cursor(
        self,
        input_scale: TimeScale,
        output_scale: TimeScale,
        start: i64,
        count: usize,
    ) -> Result<PhaseCursor> {
        if count == 0 {
            return Ok(PhaseCursor {
                index: 0,
                phase: 0,
                den: 1,
                whole: 0,
                step: 0,
                remaining: 0,
            });
        }
        let end = i64::try_from(i128::from(start) + (count - 1) as i128)
            .map_err(|_| TimeError::Overflow)?;
        let output = output_scale.get();
        let at = |i| {
            mapping_ratio(
                input_scale.time(i),
                self.anchors.origin,
                self.anchors.target,
                self.speed.0,
                MediaTime::from_secs(1),
            )
        };
        // The denominator contains exactly four u32 scales. The numerator
        // can be wider, so check its quotient before narrowing.
        let (first, d) = at(start);
        let floor = |v: super::Signed| -> Result<(i64, u128)> {
            let n = v.magnitude.mul(output.into());
            if n.bits() > d.bits() + 64 {
                return Err(TimeError::Overflow);
            }
            let (q, r) = v.split(d, output);
            Ok((i64::try_from(q).map_err(|_| TimeError::Overflow)?, r.low()))
        };
        let (index, phase) = floor(first)?;
        let den = d.low();
        // Monotonicity bounds every intermediate index and the signed stride.
        let (whole, step) = if count > 1 {
            floor(at(end).0)?;
            let delta = super::Signed::product(
                i128::from(self.speed.numerator()),
                i64::from(output),
                super::scales(self.anchors.origin, self.anchors.target),
            );
            let (q, r) = delta.split(d, 1);
            (q, r.low())
        } else {
            (0, 0)
        };
        Ok(PhaseCursor {
            index,
            phase,
            den,
            whole,
            step,
            remaining: count,
        })
    }
}
/// A signed floor index plus a nonnegative rational fraction.
#[derive(Clone, Copy, Debug)]
pub struct SamplePosition {
    index: i64,
    phase: u128,
    den: u128,
}
impl SamplePosition {
    /// Tick at or before the position.
    pub const fn index(self) -> i64 {
        self.index
    }
    /// Exact fractional numerator and denominator, not necessarily reduced.
    pub const fn phase(self) -> (u128, u128) {
        (self.phase, self.den)
    }
    /// Approximate fraction in [0,1), clamped below one after conversion.
    #[inline]
    pub fn phase_f64(self) -> f64 {
        // For common audio clocks both operands fit the native signed conversion.
        let fraction = if self.den <= i64::MAX as u128 {
            self.phase as i64 as f64 / self.den as i64 as f64
        } else {
            self.phase as f64 / self.den as f64
        };
        fraction.min(1.0f64.next_down())
    }
}
/// Constant-space affine traversal. Stepping uses only integer addition and carry.
#[derive(Clone, Copy, Debug)]
pub struct PhaseCursor {
    index: i64,
    phase: u128,
    den: u128,
    whole: i128,
    step: u128,
    remaining: usize,
}
impl PhaseCursor {
    /// Whether every sample has the same fractional offset.
    pub const fn has_constant_phase(&self) -> bool {
        self.step == 0
    }
    /// Whole stride for constant-phase sequences, or None for fractional strides.
    pub fn integer_stride(&self) -> Option<i128> {
        self.has_constant_phase().then_some(self.whole)
    }
    /// Skip up to count positions without iterating.
    pub fn skip_samples(&mut self, count: usize) -> usize {
        let n = count.min(self.remaining);
        self.remaining -= n;
        if self.remaining != 0 && n != 0 {
            let (q, r) = Wide::new(self.step)
                .mul(n as u64)
                .add(Wide::new(self.phase))
                .div_rem(Wide::new(self.den));
            self.index = (i128::from(self.index) + self.whole * n as i128 + q.low() as i128) as i64;
            self.phase = r.low();
        }
        n
    }
}
impl Iterator for PhaseCursor {
    type Item = SamplePosition;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let out = SamplePosition {
            index: self.index,
            phase: self.phase,
            den: self.den,
        };
        self.remaining -= 1;
        if self.remaining != 0 {
            let gap = self.den - self.step;
            let carry = self.phase >= gap;
            if carry {
                self.phase -= gap;
            } else {
                self.phase += self.step;
            }
            self.index = (i128::from(self.index) + self.whole + i128::from(carry)) as i64;
        }
        Some(out)
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.skip_samples(n);
        self.next()
    }
    fn last(mut self) -> Option<Self::Item> {
        self.nth(self.remaining.saturating_sub(1))
    }
    fn count(self) -> usize {
        self.remaining
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl ExactSizeIterator for PhaseCursor {}
impl std::iter::FusedIterator for PhaseCursor {}
