//! Rational tick periods, exact clock conversion and unsigned durations.
use super::{arithmetic::gcd, *};
use std::num::NonZeroU32;

impl From<NonZeroU32> for TimeScale {
    fn from(value: NonZeroU32) -> Self {
        Self(value)
    }
}
impl From<TimeScale> for NonZeroU32 {
    fn from(value: TimeScale) -> Self {
        value.0
    }
}
impl TimeScale {
    /// Smallest clock representing both tick grids.
    ///
    /// # Errors
    /// Returns Overflow if the least common multiple exceeds u32.
    pub fn checked_common(self, other: Self) -> Result<Self> {
        let a = self.get();
        let b = other.get();
        Self::new(
            (a / gcd(a.into(), b.into()) as u32)
                .checked_mul(b)
                .ok_or(TimeError::Overflow)?,
        )
    }
    /// Whether every tick of other is on this grid.
    pub const fn is_multiple_of(self, other: Self) -> bool {
        self.get().is_multiple_of(other.get())
    }
}
/// A positive, reduced number of seconds per tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeBase(FrameRate);
impl TimeBase {
    /// Construct a period numerator / denominator in seconds.
    ///
    /// # Errors
    /// Returns ZeroTimescale for either zero component.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self> {
        FrameRate::new(denominator, numerator)
            .map(Self)
            .map_err(|_| TimeError::ZeroTimescale)
    }
    /// Seconds per period.
    pub const fn numerator(self) -> u32 {
        self.0.denominator()
    }
    /// Ticks per period.
    pub const fn denominator(self) -> u32 {
        self.0.numerator()
    }
    /// Exact timestamp at a signed index.
    ///
    /// # Errors
    /// Returns Overflow if the reduced timestamp does not fit.
    pub fn time(self, ticks: i64) -> Result<MediaTime> {
        MediaTime::from_ratio(
            i128::from(ticks) * i128::from(self.numerator()),
            self.denominator().into(),
        )
    }
    /// Exact elapsed time over an unsigned count.
    ///
    /// # Errors
    /// Returns Overflow if the reduced duration does not fit.
    pub fn duration(self, count: u64) -> Result<MediaDuration> {
        self.duration_wide(count.into())
    }
    /// Duration of a wide count of repeated edit units.
    ///
    /// # Errors
    /// Returns Overflow if the reduced result cannot fit.
    pub fn duration_wide(self, count: u128) -> Result<MediaDuration> {
        MediaDuration::reduce(
            count
                .checked_mul(self.numerator().into())
                .ok_or(TimeError::Overflow)?,
            self.denominator().into(),
        )
    }
    /// True when the absolute difference is strictly less than one period.
    /// Does not require a representable intermediate duration.
    pub fn within_tick(self, a: MediaTime, b: MediaTime) -> bool {
        self.less_than_tick(a.delta(b).unsigned_abs(), a.scale(), b.scale())
    }

    /// The strict one-period comparison for nonnegative intervals.
    pub fn durations_within_tick(self, a: MediaDuration, b: MediaDuration) -> bool {
        let x = u128::from(a.ticks) * u128::from(b.scale.get());
        let y = u128::from(b.ticks) * u128::from(a.scale.get());
        self.less_than_tick(x.abs_diff(y), a.scale, b.scale)
    }

    fn less_than_tick(self, delta: u128, a: TimeScale, b: TimeScale) -> bool {
        // Both signed and unsigned differences are below 2^96.
        delta * u128::from(self.denominator())
            < u128::from(self.numerator()) * u128::from(a.get()) * u128::from(b.get())
    }

    /// Exact tick index on this grid.
    ///
    /// # Errors
    /// Returns InexactConversion off grid or Overflow outside i64.
    pub fn ticks_exact(self, time: MediaTime) -> Result<i64> {
        Self::from(time.scale()).rescale_ticks_exact(time.ticks(), self)
    }
    /// Exact signed container ticks for a nonnegative duration.
    ///
    /// # Errors
    /// Returns InexactConversion off grid or Overflow above i64::MAX.
    pub fn duration_ticks_exact(self, duration: MediaDuration) -> Result<i64> {
        exact_ticks(
            i128::from(duration.ticks) * i128::from(self.denominator()),
            i128::from(duration.scale.get()) * i128::from(self.numerator()),
        )
    }
    /// Round a timestamp to a tick index.
    ///
    /// # Errors
    /// Returns Overflow if the rounded index exceeds i64.
    pub fn ticks_at(self, time: MediaTime, rounding: Rounding) -> Result<i64> {
        Self::from(time.scale()).rescale_ticks(time.ticks(), self, rounding)
    }
    /// Convert indices directly, rounding only once.
    ///
    /// # Errors
    /// Returns Overflow if the result exceeds i64.
    pub fn rescale_ticks(self, ticks: i64, destination: Self, rounding: Rounding) -> Result<i64> {
        self.rescale_delta(0, ticks, destination, rounding)
    }
    /// Convert a signed difference of native indices and round once. The
    /// difference can exceed i64 even when the converted result fits.
    ///
    /// # Errors
    /// Returns Overflow when the rounded difference exceeds i64.
    pub fn rescale_delta(
        self,
        start: i64,
        end: i64,
        destination: Self,
        rounding: Rounding,
    ) -> Result<i64> {
        let (factor, d) = self.conversion(1, destination);
        let n = u128::from(start.abs_diff(end)) * factor as u128;
        MediaTime::round_ratio(n, d as u128, end < start, 1, rounding).map(MediaTime::ticks)
    }
    /// Convert native indices without constructing an intermediate timestamp.
    ///
    /// # Errors
    /// Returns InexactConversion off grid or Overflow outside i64.
    pub fn rescale_ticks_exact(self, ticks: i64, destination: Self) -> Result<i64> {
        let (n, d) = self.conversion(ticks, destination);
        exact_ticks(n, d)
    }
    fn conversion(self, ticks: i64, destination: Self) -> (i128, i128) {
        // A signed i64 multiplied by two u32 factors fits in i128.
        (
            i128::from(ticks)
                * i128::from(self.numerator())
                * i128::from(destination.denominator()),
            i128::from(self.denominator()) * i128::from(destination.numerator()),
        )
    }
}
impl From<TimeScale> for TimeBase {
    fn from(value: TimeScale) -> Self {
        Self(FrameRate([value.get(), 1]))
    }
}
impl From<FrameRate> for TimeBase {
    fn from(value: FrameRate) -> Self {
        Self(value)
    }
}
fn exact_ticks(n: i128, d: i128) -> Result<i64> {
    if n % d != 0 {
        return Err(TimeError::InexactConversion);
    }
    i64::try_from(n / d).map_err(|_| TimeError::Overflow)
}
impl MediaTime {
    /// Reduce a wide timestamp or duration before checking the storage limits.
    ///
    /// # Errors
    /// Returns ZeroTimescale for zero scale or Overflow if the reduced value cannot fit.
    pub fn from_wide_ticks(ticks: i128, scale: u64) -> Result<Self> {
        if scale == 0 {
            return Err(TimeError::ZeroTimescale);
        }
        Self::from_ratio(ticks, scale.into())
    }
    /// Compare the distances to two timestamps, including differences too large
    /// to materialize. Equal distances compare equal regardless of direction.
    pub fn compare_distance(self, a: Self, b: Self) -> Ordering {
        // Cancel the shared clock before cross multiplication (96 + 32 bits).
        (self.delta(a).unsigned_abs() * u128::from(b.ticks_per_second()))
            .cmp(&(self.delta(b).unsigned_abs() * u128::from(a.ticks_per_second())))
    }
    /// Exact ticks on a clock without rounding.
    ///
    /// # Errors
    /// Returns InexactConversion off grid or Overflow outside i64.
    pub fn ticks_exact(self, scale: TimeScale) -> Result<i64> {
        if self.scale() == scale {
            return Ok(self.ticks());
        }
        exact_ticks(
            i128::from(self.ticks()) * i128::from(scale.get()),
            self.ticks_per_second().into(),
        )
    }
    /// Preserve the value and use the requested clock.
    ///
    /// # Errors
    /// Same errors as [Self::ticks_exact].
    pub fn rescale_exact(self, scale: TimeScale) -> Result<Self> {
        Ok(scale.time(self.ticks_exact(scale)?))
    }
    /// Mathematical alignment, independent of index overflow.
    pub fn is_aligned_to(self, scale: TimeScale) -> bool {
        (i128::from(self.ticks()) * i128::from(scale.get())) % i128::from(self.ticks_per_second())
            == 0
    }
    /// Approximate the offset from an integer tick on the requested clock.
    /// Subtract before converting to floating point to preserve tiny offsets
    /// near very large positions, even when the absolute index exceeds i64.
    pub fn tick_offset_f64(self, scale: TimeScale, origin_ticks: i64) -> f64 {
        self.delta(scale.time(origin_ticks)) as f64 / f64::from(self.ticks_per_second())
    }

    fn shift_unsigned(self, d: MediaDuration, sign: i128) -> Result<Self> {
        let a = i128::from(self.ticks_per_second());
        let b = i128::from(d.scale.get());
        Self::from_ratio(
            i128::from(self.ticks()) * b + sign * i128::from(d.ticks) * a,
            (a * b) as u128,
        )
    }
    /// Add a nonnegative interval.
    ///
    /// # Errors
    /// Returns Overflow if the final reduced timestamp cannot fit.
    pub fn checked_add_duration(self, duration: MediaDuration) -> Result<Self> {
        self.shift_unsigned(duration, 1)
    }
    /// Subtract a nonnegative interval.
    ///
    /// # Errors
    /// Returns Overflow if the final reduced timestamp cannot fit.
    pub fn checked_sub_duration(self, duration: MediaDuration) -> Result<Self> {
        self.shift_unsigned(duration, -1)
    }
    /// Elapsed time from an earlier timestamp.
    ///
    /// # Errors
    /// Returns NegativeDuration for reversed bounds or Overflow outside u64/u32.
    pub fn checked_duration_since(self, earlier: Self) -> Result<MediaDuration> {
        let delta = self.delta(earlier);
        MediaDuration::reduce(
            u128::try_from(delta).map_err(|_| TimeError::NegativeDuration)?,
            u128::from(self.ticks_per_second()) * u128::from(earlier.ticks_per_second()),
        )
    }
}
/// Nonnegative elapsed time stored in lowest terms with a full u64 numerator.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct MediaDuration {
    ticks: u64,
    scale: TimeScale,
}
impl MediaDuration {
    /// Reduce a wide timestamp or duration before checking the storage limits.
    ///
    /// # Errors
    /// Returns ZeroTimescale for zero scale or Overflow if the reduced value cannot fit.
    pub fn from_wide_ticks(ticks: u128, scale: u64) -> Result<Self> {
        if scale == 0 {
            return Err(TimeError::ZeroTimescale);
        }
        Self::reduce(ticks, scale.into())
    }
    /// Zero seconds.
    pub const ZERO: Self = Self {
        ticks: 0,
        scale: TimeScale::SECONDS,
    };
    /// Construct and reduce a duration.
    ///
    /// # Panics
    /// Only if the internal gcd exceeds the positive input scale.
    pub fn new(ticks: u64, scale: TimeScale) -> Self {
        let g = gcd(ticks.into(), scale.get().into()) as u32;
        Self {
            ticks: ticks / u64::from(g),
            scale: TimeScale(NonZeroU32::new(scale.get() / g).unwrap()),
        }
    }
    fn reduce(n: u128, d: u128) -> Result<Self> {
        let g = gcd(n, d);
        Ok(Self {
            ticks: (n / g).try_into().map_err(|_| TimeError::Overflow)?,
            scale: TimeScale::new((d / g).try_into().map_err(|_| TimeError::Overflow)?)?,
        })
    }
    /// Reduced numerator.
    pub const fn ticks(self) -> u64 {
        self.ticks
    }
    /// Reduced denominator.
    pub const fn scale(self) -> TimeScale {
        self.scale
    }
    /// Whether no time elapses.
    pub const fn is_zero(self) -> bool {
        self.ticks == 0
    }
    /// True when end is at or before start plus this duration, even for unrepresentable sums.
    pub fn covers(self, start: MediaTime, end: MediaTime) -> bool {
        let delta = end.delta(start);
        delta <= 0
            || delta as u128 * u128::from(self.scale.get())
                <= u128::from(self.ticks)
                    * u128::from(start.ticks_per_second())
                    * u128::from(end.ticks_per_second())
    }
    /// Add elapsed times.
    ///
    /// # Errors
    /// Returns Overflow outside u64/u32 after reduction.
    pub fn checked_add(self, other: Self) -> Result<Self> {
        self.combine(other, false)
    }
    /// Subtract elapsed times.
    ///
    /// # Errors
    /// Returns NegativeDuration for negative results or Overflow outside u64/u32.
    pub fn checked_sub(self, other: Self) -> Result<Self> {
        self.combine(other, true)
    }
    fn combine(self, other: Self, subtract: bool) -> Result<Self> {
        let a = u128::from(self.scale.get());
        let b = u128::from(other.scale.get());
        let x = u128::from(self.ticks) * b;
        let y = u128::from(other.ticks) * a;
        Self::reduce(
            if subtract {
                x.checked_sub(y).ok_or(TimeError::NegativeDuration)?
            } else {
                x + y
            },
            a * b,
        )
    }
    /// Multiply by an unsigned fraction.
    ///
    /// # Errors
    /// Returns DivisionByZero for a zero denominator or Overflow outside u64/u32.
    pub fn checked_mul_fraction(self, numerator: u32, denominator: u32) -> Result<Self> {
        if denominator == 0 {
            return Err(TimeError::DivisionByZero);
        }
        Self::reduce(
            u128::from(self.ticks) * u128::from(numerator),
            u128::from(self.scale.get()) * u128::from(denominator),
        )
    }
}
impl Ord for MediaDuration {
    fn cmp(&self, other: &Self) -> Ordering {
        (u128::from(self.ticks) * u128::from(other.scale.get()))
            .cmp(&(u128::from(other.ticks) * u128::from(self.scale.get())))
    }
}
impl PartialOrd for MediaDuration {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl TryFrom<MediaTime> for MediaDuration {
    type Error = TimeError;
    fn try_from(value: MediaTime) -> Result<Self> {
        value.checked_duration_since(MediaTime::ZERO)
    }
}
impl TryFrom<MediaDuration> for MediaTime {
    type Error = TimeError;
    fn try_from(value: MediaDuration) -> Result<Self> {
        Ok(value
            .scale
            .time(value.ticks.try_into().map_err(|_| TimeError::Overflow)?))
    }
}
impl FrameRate {
    /// Minimum tick rate that represents all frame boundaries.
    pub const fn exact_scale(self) -> TimeScale {
        self.frame_duration().scale()
    }
    /// Elapsed time for a nonnegative frame count.
    ///
    /// # Errors
    /// Returns Overflow outside u64/u32.
    pub fn duration_for_frames(self, count: u64) -> Result<MediaDuration> {
        TimeBase(self).duration(count)
    }
    /// Convert a duration to a frame count.
    ///
    /// # Errors
    /// Returns Overflow outside u64.
    pub fn frame_count(self, duration: MediaDuration, rounding: Rounding) -> Result<u64> {
        let n = u128::from(duration.ticks) * u128::from(self.numerator());
        let d = u128::from(duration.scale.get()) * u128::from(self.denominator());
        let q = n / d;
        let r = n % d;
        u64::try_from(
            q + u128::from(r != 0 && rounding.increment(false, q & 1 != 0, r.cmp(&(d - r)))),
        )
        .map_err(|_| TimeError::Overflow)
    }
    /// Rounded output ticks for an unsigned frame index from zero.
    ///
    /// # Errors
    /// Returns Overflow outside i64.
    pub fn frame_ticks(self, index: u64, clock: OutputClock) -> Result<i64> {
        MediaTime::round_ratio(
            self.scaled(index, clock.scale),
            self.numerator().into(),
            false,
            clock.scale.get(),
            clock.rounding,
        )
        .map(MediaTime::ticks)
    }
    fn scaled(self, index: u64, scale: TimeScale) -> u128 {
        u128::from(index) * u128::from(self.denominator()) * u128::from(scale.get())
    }
    /// Exact output ticks at an unsigned index from zero.
    ///
    /// # Errors
    /// Returns InexactConversion off grid or Overflow outside i64.
    pub fn frame_ticks_exact(self, index: u64, scale: TimeScale) -> Result<i64> {
        let n = self.scaled(index, scale);
        let d = u128::from(self.numerator());
        if !n.is_multiple_of(d) {
            return Err(TimeError::InexactConversion);
        }
        i64::try_from(n / d).map_err(|_| TimeError::Overflow)
    }
}
impl FrameGrid {
    /// Evaluate an anchored boundary directly on the output clock.
    ///
    /// # Errors
    /// Returns Overflow if the rounded result cannot fit.
    pub fn frame_time_to(self, index: i64, clock: OutputClock) -> Result<MediaTime> {
        self.frames_from(index, clock)?.current()
    }
    /// Signed output ticks at an anchored boundary.
    ///
    /// # Errors
    /// Returns Overflow if the rounded result cannot fit.
    pub fn frame_ticks(self, index: i64, clock: OutputClock) -> Result<i64> {
        self.frame_time_to(index, clock).map(MediaTime::ticks)
    }
    /// Half-open interval starting at the given frame, allowing zero frames.
    ///
    /// # Errors
    /// Returns Overflow if the start or duration cannot fit.
    pub fn frames_range(self, start: i64, count: u64) -> Result<TimeRange> {
        TimeRange::from_duration(
            self.frame_time(start)?,
            self.rate().duration_for_frames(count)?.try_into()?,
        )
    }
}
