//! Reusable mappings and drift-free traversal of a uniform sample grid.
use super::{
    FrameGrid, MediaTime, OutputClock, Rounding, TimeRatio, TimeScale, TimeSpan, arithmetic::gcd,
};
use crate::{DurationRatio, OutputEndpoints, SampleGrid, TimeAnchors};
use crate::{Result, TimeError};
use std::borrow::Borrow;
use std::num::NonZeroU128;

// (slope * x_in_clock_ticks + bias) / denominator. The output unit
// is seconds for exact interpolation and output ticks otherwise.
#[derive(Clone, Copy, Debug)]
struct Linear {
    slope: i128,
    bias: i128,
    denominator: NonZeroU128,
}

impl Linear {
    fn reduced(slope: i128, bias: i128, d: u128, output: u32) -> Option<Self> {
        if d > i128::MAX as u128 {
            return None;
        }
        let common = gcd(gcd(slope.unsigned_abs(), bias.unsigned_abs()), d);
        let d = d / common;
        let cancel = gcd(output.into(), d);
        let scale = i128::from(output) / cancel as i128;
        Some(Self {
            slope: (slope / common as i128).checked_mul(scale)?,
            bias: (bias / common as i128).checked_mul(scale)?,
            denominator: NonZeroU128::new(d / cancel)?,
        })
    }

    fn mapping(origin: MediaTime, target: MediaTime, rate: MediaTime, scale: u32) -> Option<Self> {
        let o = i128::from(origin.ticks_per_second());
        let t = i128::from(target.ticks_per_second());
        let r = i128::from(rate.ticks_per_second());
        let slope = i128::from(rate.ticks()) * t;
        let bias = (i128::from(target.ticks()) * o * r)
            .checked_sub(slope.checked_mul(origin.ticks().into())?)?;
        Self::reduced(slope.checked_mul(o)?, bias, (o * t * r) as u128, scale)
    }

    // A rate can exceed the public i64/u32 domain even when its linear
    // coefficients fit. Reduce the two 96-bit products before expanding
    // the offset, then use the LCM of the offset and target denominators.
    fn reduced_mapping(
        origin: MediaTime,
        target: MediaTime,
        m: MediaTime,
        v: MediaTime,
        scale: u32,
    ) -> Option<Self> {
        let origin = origin.reduced();
        let target = target.reduced();
        let n = i128::from(m.ticks())
            * i128::from(v.ticks_per_second())
            * i128::from(v.ticks().signum());
        let d = u128::from(m.ticks_per_second()) * u128::from(v.ticks().unsigned_abs());
        let g = gcd(n.unsigned_abs(), d);
        let n = n / g as i128;
        let d = d / g;
        let o = u128::from(origin.ticks_per_second());
        let t = u128::from(target.ticks_per_second());
        let cancel = gcd(n.unsigned_abs(), o);
        let extra = o / cancel;
        let offset_d = d * extra;
        let common = gcd(offset_d, t);
        let factor = (t / common) as i128;
        let slope = n.checked_mul(extra as i128)?.checked_mul(factor)?;
        let offset = (n / cancel as i128)
            .checked_mul(origin.ticks().into())?
            .checked_mul(factor)?;
        let bias = i128::from(target.ticks())
            .checked_mul((offset_d / common) as i128)?
            .checked_sub(offset)?;
        Self::reduced(slope, bias, offset_d.checked_mul(factor as u128)?, scale)
    }

    fn small_steps(self, clock: u32, x: MediaTime, y: MediaTime) -> Option<super::wide::Steps> {
        let (a, d) = self.evaluate(clock, x)?;
        let (b, _) = self.evaluate(clock, y)?;
        if let Ok(d) = u64::try_from(d) {
            return Some(super::wide::Steps::small(a, b, d));
        }
        // Both samples use the same input clock. A factor common to their
        // numerators and denominator also divides every later sample.
        // On mixed clocks the input scale and bound clock already supply
        // a known common factor, often enough to avoid two wide GCDs.
        if clock != x.ticks_per_second() {
            let g = gcd(clock.into(), x.ticks_per_second().into());
            if let Ok(small) = u64::try_from(d / g) {
                return Some(super::wide::Steps::small(
                    a / g as i128,
                    b / g as i128,
                    small,
                ));
            }
        }
        let common = gcd(gcd(a.unsigned_abs(), b.unsigned_abs()), d);
        let small = u64::try_from(d / common).ok()?;
        let common = i128::try_from(common).ok()?;
        Some(super::wide::Steps::small(a / common, b / common, small))
    }

    fn interpolation(
        start: MediaTime,
        end: MediaTime,
        first: MediaTime,
        last: MediaTime,
        scale: u32,
    ) -> Option<Self> {
        Self::coefficients(start, end, first, last, scale, 1, 1)
    }

    // Divide both input and output clock products by their shared factors
    // before expanding the barycentric expression on the retry path.
    #[inline]
    fn coefficients(
        start: MediaTime,
        end: MediaTime,
        first: MediaTime,
        last: MediaTime,
        scale: u32,
        input_gcd: i128,
        output_gcd: i128,
    ) -> Option<Self> {
        let a = i128::from(start.ticks_per_second());
        let b = i128::from(end.ticks_per_second());
        let c = i128::from(first.ticks_per_second());
        let d = i128::from(last.ticks_per_second());
        let left = (a / input_gcd) * (d / output_gcd);
        let right = (b / input_gcd) * (c / output_gcd);
        let bias = (i128::from(first.ticks()) * i128::from(end.ticks()))
            .checked_mul(left)?
            .checked_sub(
                (i128::from(last.ticks()) * i128::from(start.ticks())).checked_mul(right)?,
            )?;
        let slope = (last.delta(first) / output_gcd).checked_mul((a / input_gcd) * b)?;
        let denominator =
            ((end.delta(start) / input_gcd) as u128).checked_mul(((c / output_gcd) * d) as u128)?;
        Self::reduced(slope, bias, denominator, scale)
    }

    // Changing the input tick size multiplies the slope by old/new.
    // Cross-cancel first. If a coefficient cannot fit, the old form still
    // evaluates the same function for every input clock.
    fn bind(self, old_clock: u32, clock: u32) -> Option<Self> {
        if clock == old_clock {
            return Some(self);
        }
        let g = gcd(old_clock.into(), clock.into());
        let old = u128::from(old_clock) / g;
        let new = u128::from(clock) / g;
        let a = gcd(self.slope.unsigned_abs(), new);
        let b = if old == 1 {
            1
        } else {
            gcd(old, gcd(self.bias.unsigned_abs(), self.denominator.get()))
        };
        let multiple = new / a;
        let denominator = (self.denominator.get() / b).checked_mul(multiple)?;
        if denominator > i128::MAX as u128 {
            return None;
        }
        Some(Self {
            slope: (self.slope / a as i128).checked_mul((old / b) as i128)?,
            bias: (self.bias / b as i128).checked_mul(multiple as i128)?,
            denominator: NonZeroU128::new(denominator)?,
        })
    }

    #[inline]
    fn evaluate(&self, clock: u32, x: MediaTime) -> Option<(i128, u128)> {
        let n = self.slope.checked_mul(x.ticks().into())?;
        if clock == x.ticks_per_second() {
            return Some((n.checked_add(self.bias)?, self.denominator.get()));
        }
        let scale = i128::from(x.ticks_per_second());
        let n = n
            .checked_mul(clock.into())?
            .checked_add(self.bias.checked_mul(scale)?)?;
        let d = self.denominator.get().checked_mul(scale as u128)?;
        Some((n, d))
    }
}

// Binding costs several GCDs. Keep short or unknown-length batches lazy
// and use the existing mixed-clock evaluator for those.
const BIND_BATCH: usize = 32;

// Avoid four independent alignment gaps in stored clocks.
#[derive(Clone, Copy, Debug)]
struct Points {
    ticks: [i64; 4],
    scales: [std::num::NonZeroU32; 4],
}
impl Points {
    fn new(p: [MediaTime; 4]) -> Self {
        Self {
            ticks: p.map(|x| x.ticks),
            scales: p.map(|x| x.timescale),
        }
    }
    fn get(&self, i: usize) -> MediaTime {
        MediaTime {
            ticks: self.ticks[i],
            timescale: self.scales[i],
        }
    }
    fn all(&self) -> [MediaTime; 4] {
        std::array::from_fn(|i| self.get(i))
    }
}

impl Linear {
    #[inline]
    fn rounded(
        &self,
        clock: u32,
        input: MediaTime,
        scale: u32,
        mode: Rounding,
    ) -> Result<MediaTime> {
        if let Some((n, d)) = self.evaluate(clock, input) {
            MediaTime::round_ratio(n.unsigned_abs(), d, n < 0, scale, mode)
        } else {
            super::wide::linear_ticks(
                input,
                clock,
                self.slope,
                self.bias,
                self.denominator.get(),
                scale,
                mode,
            )
        }
    }
}

/// Reusable affine mapping. Set both anchors at construction so preparation
/// runs once and never discards an explicit input clock.
#[derive(Clone, Copy, Debug)]
pub struct TimeTransform(Transform);

/// Retain the original points only if the coefficients cannot fit.
#[derive(Clone, Copy, Debug)]
enum Transform {
    Prepared {
        line: Linear,
        clock: u32,
        output: OutputClock,
    },
    Wide {
        points: Points,
        output: OutputClock,
    },
}
impl TimeTransform {
    /// Scale about the zero origin.
    pub fn new(speed: TimeRatio, output_clock: OutputClock) -> Self {
        Self::from_anchors(TimeAnchors::ZERO, speed, output_clock)
    }
    /// Map origin to target at the specified speed.
    pub fn from_anchors(anchors: TimeAnchors, speed: TimeRatio, output_clock: OutputClock) -> Self {
        Self::build(
            anchors.origin,
            anchors.target,
            speed.0,
            MediaTime::from_secs(1),
            output_clock,
        )
    }
    /// Scale about zero without narrowing the ratio.
    pub fn from_duration_ratio(ratio: DurationRatio, output_clock: OutputClock) -> Self {
        Self::from_anchors_ratio(TimeAnchors::ZERO, ratio, output_clock)
    }
    /// Map both anchors without narrowing the validated ratio.
    pub fn from_anchors_ratio(
        anchors: TimeAnchors,
        ratio: DurationRatio,
        output_clock: OutputClock,
    ) -> Self {
        Self::build(
            anchors.origin,
            anchors.target,
            ratio.numerator(),
            ratio.denominator(),
            output_clock,
        )
    }
    fn build(
        origin: MediaTime,
        target: MediaTime,
        multiplier: MediaTime,
        divisor: MediaTime,
        output: OutputClock,
    ) -> Self {
        let scale = output.scale.get();
        let rate = if divisor == MediaTime::from_secs(1) {
            Some(multiplier)
        } else {
            multiplier.ratio_to(divisor).ok().map(|r| r.0)
        };
        let line = rate
            .and_then(|r| Linear::mapping(origin, target, r, scale))
            .or_else(|| Linear::reduced_mapping(origin, target, multiplier, divisor, scale));
        match line {
            Some(line) => Self(Transform::Prepared {
                line,
                clock: 1,
                output,
            })
            .with_input_scale(origin.scale()),
            None => Self(Transform::Wide {
                points: Points::new([origin, target, multiplier, divisor]),
                output,
            }),
        }
    }
    /// Rounding and scale applied to mapped timestamps.
    pub const fn output_clock(&self) -> OutputClock {
        match &self.0 {
            Transform::Prepared { output, .. } | Transform::Wide { output, .. } => *output,
        }
    }
    /// Optimize for an input clock. Other clocks remain valid.
    #[must_use]
    pub fn with_input_scale(mut self, input_scale: TimeScale) -> Self {
        if let Transform::Prepared { line, clock, .. } = &mut self.0
            && let Some(bound) = line.bind(*clock, input_scale.get())
        {
            *line = bound;
            *clock = input_scale.get();
        }
        self
    }
    /// Round only the final mapped position.
    ///
    /// # Errors
    /// Returns `Overflow` if the rounded tick count cannot fit in i64.
    #[inline]
    pub fn map(&self, input: MediaTime) -> Result<MediaTime> {
        match &self.0 {
            Transform::Prepared {
                line,
                clock,
                output,
            } => line.rounded(*clock, input, output.scale.get(), output.rounding),
            Transform::Wide { points, output } => {
                let [origin, target, numerator, denominator] = points.all();
                input.map_parts(
                    TimeAnchors { origin, target },
                    numerator,
                    denominator,
                    *output,
                )
            }
        }
    }
    /// Lazily map shared-clock input ticks to ticks on the output clock.
    #[inline]
    pub fn map_ticks<'a>(
        &'a self,
        input_scale: TimeScale,
        input_ticks: impl IntoIterator<Item = impl Borrow<i64>> + 'a,
    ) -> impl Iterator<Item = Result<i64>> + 'a {
        let clock = input_scale.get();
        let inputs = input_ticks.into_iter();
        let output = self.output_clock();
        let bound = match &self.0 {
            Transform::Prepared {
                line, clock: old, ..
            } if *old == clock => Some(*line),
            Transform::Prepared {
                line, clock: old, ..
            } if inputs.size_hint().0 >= BIND_BATCH => line.bind(*old, clock),
            _ => None,
        };
        inputs.map(move |value| {
            let ticks = *value.borrow();
            let x = MediaTime::from_ticks(ticks, input_scale);
            if let Some(line) = &bound {
                // Use one native division when the affine numerator fits i64.
                if let (Ok(slope), Ok(bias), Ok(d)) = (
                    i64::try_from(line.slope),
                    i64::try_from(line.bias),
                    u64::try_from(line.denominator.get()),
                ) && let Some(n) = slope.checked_mul(ticks).and_then(|p| p.checked_add(bias))
                {
                    let mag = n.unsigned_abs();
                    let (q, r) = (mag / d, mag % d);
                    let inc = r != 0
                        && output
                            .rounding
                            .increment(n < 0, q & 1 != 0, r.cmp(&(d - r)));
                    // Division by a positive integer and rounding cannot increase |n|.
                    // Only a negative input can reach magnitude 2^63.
                    let value = (q + u64::from(inc)) as i64;
                    return Ok(if n < 0 { value.wrapping_neg() } else { value });
                }
                line.rounded(clock, x, output.scale.get(), output.rounding)
            } else {
                self.map_unbound(x)
            }
            .map(MediaTime::ticks)
        })
    }

    // Keep mixed-clock evaluation out of the bound batch loop.
    #[inline(never)]
    fn map_unbound(&self, input: MediaTime) -> Result<MediaTime> {
        self.map(input)
    }

    /// Map a sequence lazily, without an intermediate allocation.
    pub fn map_many<'a>(
        &'a self,
        times: impl IntoIterator<Item = impl Borrow<MediaTime>> + 'a,
    ) -> impl Iterator<Item = Result<MediaTime>> + 'a {
        times.into_iter().map(|time| self.map(*time.borrow()))
    }
}

#[derive(Clone, Copy, Debug)]
enum Interpolation {
    Linear(Linear),
    Weighted(super::wide::Weights),
}

#[derive(Clone, Copy, Debug)]
struct Segment<O> {
    points: Points,
    clock: u32,
    output: O,
    formula: Interpolation,
}
impl<O> Segment<O> {
    fn build(
        span: TimeSpan,
        OutputEndpoints {
            start: first,
            end: last,
        }: OutputEndpoints,
        output: O,
        scale: u32,
    ) -> Self {
        let (start, end) = (span.start(), span.end());
        let clock = if start.ticks() == 0 {
            end.ticks_per_second()
        } else {
            start.ticks_per_second()
        };

        // Retry with reduced endpoints only when the direct expansion fails.
        // Retain the authored clocks for exact endpoint results.
        let line = Linear::interpolation(start, end, first, last, scale).or_else(|| {
            let a = start.reduced();
            let b = end.reduced();
            let c = first.reduced();
            let d = last.reduced();
            let common = |x: MediaTime, y: MediaTime| {
                gcd(x.ticks_per_second().into(), y.ticks_per_second().into()) as i128
            };
            Linear::coefficients(a, b, c, d, scale, common(a, b), common(c, d))
        });
        let formula = match line {
            Some(line) => Interpolation::Linear(line),
            None => Interpolation::Weighted(super::wide::Weights::new(start, end, first, last)),
        };
        Self {
            points: Points::new([start, end, first, last]),
            output,
            formula,
            clock: 1,
        }
        .bind(clock)
    }
    fn bind(mut self, clock: u32) -> Self {
        if let Interpolation::Linear(line) = self.formula
            && let Some(bound) = line.bind(self.clock, clock)
        {
            self.formula = Interpolation::Linear(bound);
            self.clock = clock;
        }
        self
    }
    #[inline]
    fn evaluate(&self, x: MediaTime, output: Option<(u32, Rounding)>) -> Result<MediaTime> {
        let [start, end, first, last] = self.points.all();
        if x < start || x > end {
            return Err(TimeError::OutOfBounds);
        }
        if output.is_none() {
            if x == end {
                return Ok(last);
            }
            if x == start || first == last {
                return Ok(first);
            }
        }
        match &self.formula {
            Interpolation::Weighted(w) => w.evaluate(x, [start, end, first, last], output),
            Interpolation::Linear(line) => {
                if let Some((scale, mode)) = output {
                    return line.rounded(self.clock, x, scale, mode);
                }
                if let Some((n, d)) = line.evaluate(self.clock, x)
                    && d <= i128::MAX as u128
                {
                    return MediaTime::from_ratio(n, d);
                }
                x.interpolate_on(start, end, first, last, None)
            }
        }
    }
}

/// Exact interpolation. Tick output and sampling are available on [RoundedInterpolator].
#[derive(Clone, Copy, Debug)]
pub struct ExactInterpolator(Segment<()>);
impl ExactInterpolator {
    /// Preserve both endpoint clocks and require exact interior values.
    pub fn new(input_span: TimeSpan, endpoints: OutputEndpoints) -> Self {
        Self(Segment::build(input_span, endpoints, (), 1))
    }
    /// Optimize for an input clock. Other clocks remain valid.
    #[must_use]
    pub fn with_input_scale(self, input_scale: TimeScale) -> Self {
        Self(self.0.bind(input_scale.get()))
    }
    /// Evaluate a position within the closed span.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed input span. Returns `Overflow` if the
    /// reduced result cannot fit in i64/u32.
    pub fn interpolate(&self, time: MediaTime) -> Result<MediaTime> {
        self.0.evaluate(time, None)
    }
    /// Evaluate lazily without allocating a buffer.
    pub fn interpolate_many<'a>(
        &'a self,
        times: impl IntoIterator<Item = impl Borrow<MediaTime>> + 'a,
    ) -> impl Iterator<Item = Result<MediaTime>> + 'a {
        times
            .into_iter()
            .map(|time| self.interpolate(*time.borrow()))
    }
}

/// Fixed-clock interpolation with one rounding rule for the entire span.
#[derive(Clone, Copy, Debug)]
pub struct RoundedInterpolator(Segment<OutputClock>);
impl RoundedInterpolator {
    /// Rounding and scale applied to every sample.
    pub const fn output_clock(&self) -> OutputClock {
        self.0.output
    }
    /// Round all samples, including endpoints, to the output clock.
    pub fn new(
        input_span: TimeSpan,
        endpoints: OutputEndpoints,
        output_clock: OutputClock,
    ) -> Self {
        Self(Segment::build(
            input_span,
            endpoints,
            output_clock,
            output_clock.scale.get(),
        ))
    }
    /// Optimize for an input clock. Other clocks remain valid.
    #[must_use]
    pub fn with_input_scale(self, input_scale: TimeScale) -> Self {
        Self(self.0.bind(input_scale.get()))
    }
    /// Evaluate a position within the closed span.
    ///
    /// # Errors
    /// Returns `OutOfBounds` outside the closed input span. Returns `Overflow` if the
    /// rounded tick count cannot fit in i64.
    pub fn interpolate(&self, time: MediaTime) -> Result<MediaTime> {
        self.0.evaluate(time, Some(self.0.output.parts()))
    }
    /// Evaluate lazily without allocating a buffer.
    pub fn interpolate_many<'a>(
        &'a self,
        times: impl IntoIterator<Item = impl Borrow<MediaTime>> + 'a,
    ) -> impl Iterator<Item = Result<MediaTime>> + 'a {
        times
            .into_iter()
            .map(|time| self.interpolate(*time.borrow()))
    }
    /// Lazily interpolate input ticks to ticks on the output clock.
    #[inline]
    pub fn interpolate_ticks<'a>(
        &'a self,
        input_scale: TimeScale,
        input_ticks: impl IntoIterator<Item = impl Borrow<i64>> + 'a,
    ) -> impl Iterator<Item = Result<i64>> + 'a {
        let timescale = input_scale.0;
        let clock = input_scale.get();
        let (scale, mode) = self.0.output.parts();
        let inputs = input_ticks.into_iter();
        let bound = match self.0.formula {
            Interpolation::Linear(line)
                if clock != self.0.clock && inputs.size_hint().0 >= BIND_BATCH =>
            {
                line.bind(self.0.clock, clock)
            }
            _ => None,
        };
        inputs.map(move |value| {
            let ticks = *value.borrow();
            let x = MediaTime { ticks, timescale };
            if let Some(line) = bound {
                if x < self.0.points.get(0) || x > self.0.points.get(1) {
                    return Err(TimeError::OutOfBounds);
                }
                line.rounded(clock, x, scale, mode)
            } else {
                self.interpolate(x)
            }
            .map(MediaTime::ticks)
        })
    }

    /// Sample exact positions on independent start and step clocks. No
    /// intermediate timestamp is rounded, even if the clock LCM exceeds u32.
    ///
    /// # Errors
    /// Returns `OutOfBounds` if any requested position falls outside the span. Output
    /// overflow is reported per item.
    pub fn sample(&self, grid: SampleGrid) -> Result<SampleCursor> {
        let SampleGrid { start, step, count } = grid;
        if count <= 1 || step.is_zero() {
            return self.sample_ticks(start.scale(), start.ticks(), 0, count);
        }
        // Use the common fast path when the start and final ticks fit the step clock.
        let scaled = i128::from(start.ticks()) * i128::from(step.ticks_per_second());
        let d = i128::from(start.ticks_per_second());
        if scaled % d == 0
            && let Ok(first) = i64::try_from(scaled / d)
            && i64::try_from(i128::from(first) + i128::from(step.ticks()) * (count - 1) as i128)
                .is_ok()
        {
            return self.sample_ticks(step.scale(), first, step.ticks(), count);
        }
        let points = self.0.points.all();
        let [lo, hi, ..] = points;
        if start < lo || start > hi {
            return Err(TimeError::OutOfBounds);
        }
        // Compare total travelled distance to the available input span.
        // The left product fits 128 bits. An overflowing right side is always too far.
        let limit = if step.is_negative() { lo } else { hi };
        let room = limit.delta(start).unsigned_abs() * u128::from(step.ticks_per_second());
        let stride = u128::from(step.ticks().unsigned_abs())
            * u128::from(limit.ticks_per_second())
            * u128::from(start.ticks_per_second());
        if stride
            .checked_mul((count - 1) as u128)
            .is_none_or(|total| total > room)
        {
            return Err(TimeError::OutOfBounds);
        }
        let (scale, mode) = self.0.output.parts();
        // Rounded output does not retain endpoint clocks. Reduce once so
        // common media scales can use the compact accumulator.
        let points = points.map(MediaTime::reduced);
        let [lo, hi, first, last] = points;
        let weights = super::wide::Weights::new(lo, hi, first, last);
        Ok(SampleCursor {
            state: weights.grid_steps(points, start, step, scale),
            remaining: count,
            scale,
            mode,
        })
    }
    /// Sample on an explicit input scale. The last input tick must fit i64.
    /// A negative stride reverses traversal. A zero stride repeats the first position.
    /// An overflowing output yields an error for that item only.
    ///
    /// # Errors
    /// Returns `Overflow` if the last input tick cannot fit in i64 or `OutOfBounds` if any
    /// position lies outside the span.
    pub fn sample_ticks(
        &self,
        input_scale: TimeScale,
        start_ticks: i64,
        step_ticks: i64,
        count: usize,
    ) -> Result<SampleCursor> {
        let initial = input_scale.time(start_ticks);
        let (scale, mode) = self.0.output.parts();
        let [start, end, first, last] = self.0.points.all();
        let offset = i128::from(step_ticks) * count.saturating_sub(1) as i128;
        let final_ticks =
            i64::try_from(i128::from(initial.ticks()) + offset).map_err(|_| TimeError::Overflow)?;
        let final_pos = MediaTime {
            ticks: final_ticks,
            ..initial
        };
        if count != 0 && (initial.min(final_pos) < start || initial.max(final_pos) > end) {
            return Err(TimeError::OutOfBounds);
        }
        let x = if count == 0 { start } else { initial };
        let y = if count <= 1 {
            x
        } else {
            MediaTime {
                ticks: x.ticks() + step_ticks,
                ..x
            }
        };
        let points = [start, end, first, last];
        let state = match self.0.formula {
            Interpolation::Linear(line) => {
                // A mixed clock may inflate the denominator beyond u64.
                // Rebind only if the inexpensive evaluation did not fit.
                line.small_steps(self.0.clock, x, y)
                    .or_else(|| {
                        if self.0.clock == x.ticks_per_second() {
                            return None;
                        }
                        line.bind(self.0.clock, x.ticks_per_second())?.small_steps(
                            x.ticks_per_second(),
                            x,
                            y,
                        )
                    })
                    .unwrap_or_else(|| {
                        super::wide::Weights::new(start, end, first, last)
                            .steps(points, x, y, scale)
                    })
            }
            Interpolation::Weighted(weights) => weights.steps(points, x, y, scale),
        };
        Ok(SampleCursor {
            state,
            remaining: count,
            scale,
            mode,
        })
    }
}

/// Exact remainder accumulation for a uniform input grid. Construct with
/// [RoundedInterpolator::sample] or [RoundedInterpolator::sample_ticks].
/// Each step uses no multiplication or division.
#[derive(Clone, Debug)]
pub struct SampleCursor {
    state: super::wide::Steps,
    remaining: usize,
    scale: u32,
    mode: Rounding,
}
impl SampleCursor {
    /// Convert to compact storage when the prepared denominator fits u64
    /// including two extra bits when the start needs a fractional offset.
    ///
    /// # Errors
    /// Returns the unchanged cursor if its state requires wide storage.
    #[allow(clippy::result_large_err)]
    pub fn try_into_compact(self) -> std::result::Result<CompactSampleCursor, Self> {
        let super::wide::Steps::Small(state) = self.state else {
            return Err(self);
        };
        Ok(CompactSampleCursor {
            state,
            remaining: self.remaining,
            scale: self.scale,
            mode: self.mode,
        })
    }
}

/// Inline storage for a uniform grid with a single-word denominator.
/// Construct by calling [SampleCursor::try_into_compact].
#[derive(Clone, Debug)]
pub struct CompactSampleCursor {
    state: super::wide::SmallSteps,
    remaining: usize,
    scale: u32,
    mode: Rounding,
}

macro_rules! interpolation_iterator {
    ($cursor:ty) => {
        impl $cursor {
            /// Skip up to count samples, returning the number consumed.
            #[inline]
            pub fn skip_samples(&mut self, count: usize) -> usize {
                let skipped = count.min(self.remaining);
                self.remaining -= skipped;
                if self.remaining != 0 && skipped != 0 {
                    self.state.advance(skipped as u64);
                }
                skipped
            }
        }
        impl Iterator for $cursor {
            type Item = Result<MediaTime>;
            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                if self.remaining == 0 {
                    return None;
                }
                self.remaining -= 1;
                Some(self.state.next_time(self.scale, self.mode))
            }
            #[inline]
            fn nth(&mut self, n: usize) -> Option<Self::Item> {
                self.skip_samples(n);
                self.next()
            }
            fn count(self) -> usize {
                self.remaining
            }
            #[inline]
            fn last(mut self) -> Option<Self::Item> {
                self.nth(self.remaining.saturating_sub(1))
            }
            fn size_hint(&self) -> (usize, Option<usize>) {
                (self.remaining, Some(self.remaining))
            }
        }
        impl ExactSizeIterator for $cursor {}
        impl std::iter::FusedIterator for $cursor {}
    };
}
interpolation_iterator!(SampleCursor);
interpolation_iterator!(CompactSampleCursor);

/// Sequential frame boundaries on a requested clock. Each step carries the
/// exact remainder and uses no division. Construct with [FrameGrid::frames_from].
/// Use [FrameCursor::remaining_frames] for spans longer than usize::MAX.
///
/// # Panics
/// [Iterator::count] panics if the count exceeds usize. Use [Self::try_len]
/// to handle this case without consuming the cursor.
#[derive(Clone, Debug)]
pub struct FrameCursor {
    floor: i128,
    remainder: u64,
    denominator: u64,
    step: u64,
    residual: u64,
    index: i64,
    scale: u32,
    mode: Rounding,
    done: bool,
}

impl FrameGrid {
    /// Start at the given index, advancing by one frame per item. The initial
    /// boundary must fit the output clock. Later overflow yields one error
    /// and ends the iterator. Index i64::MAX is the final possible frame.
    ///
    /// # Errors
    /// Returns `Overflow` if the initial rounded frame boundary cannot fit in i64.
    pub fn frames_from(self, frame_index: i64, output_clock: OutputClock) -> Result<FrameCursor> {
        let (scale, mode) = output_clock.parts();
        let [num, den] = self.rate().0.map(u64::from);
        let clock = u64::from(self.anchor_time().ticks_per_second());
        let denominator = clock * num;
        let step = den * u64::from(scale);
        let offset = i128::from(frame_index) - i128::from(self.anchor_index());
        // The frame displacement and step each fit u64. Divide their unsigned
        // product before combining with the signed origin.
        let displacement = offset.unsigned_abs() * u128::from(step);
        let whole =
            i128::try_from(displacement / u128::from(num)).map_err(|_| TimeError::Overflow)?;
        let fraction = (displacement % u128::from(num)) as i128 * offset.signum();
        let origin = i128::from(self.anchor_time().ticks()) * i128::from(scale);
        let combined = origin * i128::from(num) + fraction * i128::from(clock);
        let floor = (whole * offset.signum())
            .checked_add(combined.div_euclid(denominator.into()))
            .ok_or(TimeError::Overflow)?;
        let cursor = FrameCursor {
            floor,
            remainder: combined.rem_euclid(denominator.into()) as u64,
            denominator,
            step: step / num,
            residual: (step % num) * clock,
            index: frame_index,
            scale,
            mode,
            done: false,
        };
        cursor.current()?;
        Ok(cursor)
    }
}

impl FrameCursor {
    /// Number of remaining items including a possible terminal error.
    /// A full i64 index range can contain 2^64 items.
    pub fn remaining_frames(&self) -> u128 {
        if self.done {
            return 0;
        }
        if self.current().is_err() {
            return 1;
        }
        // At i64::MAX the nearest-even tie rounds upward (MAX is odd).
        let limit = match self.mode {
            Rounding::Floor | Rounding::TowardZero => self.denominator - 1,
            Rounding::Ceil | Rounding::AwayFromZero => 0,
            Rounding::NearestEven | Rounding::NearestAway | Rounding::NearestCeil => {
                (self.denominator - 1) / 2
            }
        };
        // A valid rounded floor is at least MIN-1. The denominator is
        // at most (2^32-1)^2, leaving room for the fractional limit.
        let d = u128::from(self.denominator);
        let room = (i128::from(i64::MAX) - self.floor) as u128 * d + u128::from(limit)
            - u128::from(self.remainder);
        let stride = u128::from(self.step) * d + u128::from(self.residual);
        let last_index = i128::from(i64::MAX) - i128::from(self.index);
        (room / stride + 1).min(last_index as u128) + 1
    }

    /// Count remaining items without consuming the cursor.
    ///
    /// # Errors
    /// Returns `Overflow` if the remaining item count exceeds `usize::MAX`.
    pub fn try_len(&self) -> Result<usize> {
        usize::try_from(self.remaining_frames()).map_err(|_| TimeError::Overflow)
    }

    // n never skips beyond the first overflowing output. Even the last
    // displacement is bounded by the output range plus one u64 stride.
    fn jump(&mut self, n: u64) {
        let total = u128::from(n) * u128::from(self.residual) + u128::from(self.remainder);
        let d = u128::from(self.denominator);
        self.floor += i128::from(n) * i128::from(self.step) + (total / d) as i128;
        self.remainder = (total % d) as u64;
        self.index = (i128::from(self.index) + i128::from(n)) as i64;
    }
    /// Skip up to count frames, counting the terminal error as one item.
    pub fn skip_frames(&mut self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        let remaining = self.remaining_frames();
        if count as u128 >= remaining {
            self.done = true;
            return remaining as usize;
        }
        self.jump(count as u64);
        count
    }

    #[inline]
    pub(super) fn current(&self) -> Result<MediaTime> {
        let r = self.remainder;
        let half = r.cmp(&(self.denominator - r));
        self.mode.round_floor(self.floor, r != 0, half, self.scale)
    }
}

impl Rounding {
    // Negative values truncate to floor + 1. Invert the magnitude
    // increment decision to obtain the increment from floor.
    #[inline]
    pub(super) fn round_floor(
        self,
        floor: i128,
        nonzero: bool,
        half: std::cmp::Ordering,
        scale: u32,
    ) -> Result<MediaTime> {
        let up = nonzero
            && if floor < 0 {
                !self.increment(true, floor & 1 == 0, half.reverse())
            } else {
                self.increment(false, floor & 1 != 0, half)
            };
        let ticks = floor
            .checked_add(i128::from(up))
            .and_then(|x| i64::try_from(x).ok())
            .ok_or(TimeError::Overflow)?;
        MediaTime::from_raw_ticks(ticks, scale)
    }
}

impl Iterator for FrameCursor {
    type Item = Result<MediaTime>;
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.skip_frames(n);
        self.next()
    }
    fn last(mut self) -> Option<Self::Item> {
        let n = self.remaining_frames().checked_sub(1)?;
        self.jump(n as u64);
        self.next()
    }
    fn count(self) -> usize {
        self.try_len()
            .expect("frame count exceeds usize, use remaining_frames")
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let upper = self.try_len().ok();
        (upper.unwrap_or(usize::MAX), upper)
    }
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let time = self.current();
        if time.is_err() || self.index == i64::MAX {
            self.done = true;
        } else {
            self.index += 1;
            self.floor += i128::from(self.step);
            let gap = self.denominator - self.residual;
            if self.remainder >= gap {
                self.remainder -= gap;
                self.floor += 1;
            } else {
                self.remainder += self.residual;
            }
        }
        Some(time)
    }
}
impl std::iter::FusedIterator for FrameCursor {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_mapping_avoids_full_path() {
        let t = |n, d| MediaTime::from_raw_ticks(n, d).unwrap();
        let u = u32::MAX;
        let p = |n: i64| t(n * i64::from(u), u);
        for (m, v) in [
            (t(6442450943, u), t(1, 1)),
            (t(1, 1), t(1 << 40, 1)),
            (t(i64::MIN, 1), t(-1, 1)),
        ] {
            let map = TimeTransform::from_anchors_ratio(
                TimeAnchors {
                    origin: p(2000000000),
                    target: p(2000000001),
                },
                DurationRatio::new(m, v).unwrap(),
                crate::OutputClock::new(
                    crate::TimeScale::new(48000).unwrap(),
                    Rounding::NearestEven,
                ),
            );
            assert!(matches!(map.0, Transform::Prepared { .. }));
        }
    }
}
