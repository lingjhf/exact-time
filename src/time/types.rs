//! Validated clocks and dimensionless rates.
use super::{MediaTime, Rounding, arithmetic::gcd};
use crate::{Result, TimeError};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU32;

/// Positive ticks per second.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimeScale(pub(super) NonZeroU32);
impl TimeScale {
    /// Reject a zero clock.
    ///
    /// # Errors
    /// Returns `ZeroTimescale` for a zero tick rate.
    pub const fn new(ticks_per_second: u32) -> Result<Self> {
        match NonZeroU32::new(ticks_per_second) {
            Some(n) => Ok(Self(n)),
            None => Err(TimeError::ZeroTimescale),
        }
    }
    /// Numeric ticks per second.
    pub const fn get(self) -> u32 {
        self.0.get()
    }
    /// One tick per second.
    pub const SECONDS: Self = Self(NonZeroU32::new(1).unwrap());
    /// 1000 ticks per second.
    pub const MILLISECONDS: Self = Self(NonZeroU32::new(1000).unwrap());
    /// 1000000 ticks per second.
    pub const MICROSECONDS: Self = Self(NonZeroU32::new(1000000).unwrap());
    /// 1000000000 ticks per second.
    pub const NANOSECONDS: Self = Self(NonZeroU32::new(1000000000).unwrap());
    /// 8000 ticks per second.
    pub const HZ_8000: Self = Self(NonZeroU32::new(8000).unwrap());
    /// 16000 ticks per second.
    pub const HZ_16000: Self = Self(NonZeroU32::new(16000).unwrap());
    /// 22050 ticks per second.
    pub const HZ_22050: Self = Self(NonZeroU32::new(22050).unwrap());
    /// 24000 ticks per second.
    pub const HZ_24000: Self = Self(NonZeroU32::new(24000).unwrap());
    /// 32000 ticks per second.
    pub const HZ_32000: Self = Self(NonZeroU32::new(32000).unwrap());
    /// 44100 ticks per second.
    pub const HZ_44100: Self = Self(NonZeroU32::new(44100).unwrap());
    /// 48000 ticks per second.
    pub const HZ_48000: Self = Self(NonZeroU32::new(48000).unwrap());
    /// 88200 ticks per second.
    pub const HZ_88200: Self = Self(NonZeroU32::new(88200).unwrap());
    /// 90000 ticks per second.
    pub const HZ_90000: Self = Self(NonZeroU32::new(90000).unwrap());
    /// 96000 ticks per second.
    pub const HZ_96000: Self = Self(NonZeroU32::new(96000).unwrap());
    /// 176400 ticks per second.
    pub const HZ_176400: Self = Self(NonZeroU32::new(176400).unwrap());
    /// 192000 ticks per second.
    pub const HZ_192000: Self = Self(NonZeroU32::new(192000).unwrap());

    /// Interpret ticks on this clock without reducing.
    pub const fn time(self, ticks: i64) -> MediaTime {
        MediaTime::from_ticks(ticks, self)
    }
    /// Choose how to round fractional ticks.
    pub const fn with_rounding(self, rounding: Rounding) -> OutputClock {
        OutputClock::new(self, rounding)
    }
}

/// Output timescale and the rule used for a single final rounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputClock {
    /// Requested output ticks per second.
    pub scale: TimeScale,
    /// Rule applied to fractional ticks.
    pub rounding: Rounding,
}
impl OutputClock {
    /// Combine a validated scale with a rounding rule.
    pub const fn new(scale: TimeScale, rounding: Rounding) -> Self {
        Self { scale, rounding }
    }
    /// Validate a raw clock and set its rounding rule.
    ///
    /// # Errors
    /// Returns `ZeroTimescale` for a zero tick rate.
    pub fn from_hz(hz: u32, rounding: Rounding) -> Result<Self> {
        Ok(Self::new(TimeScale::new(hz)?, rounding))
    }
    /// Round to the nearest tick, breaking ties toward even ticks.
    pub const fn nearest_even(scale: TimeScale) -> Self {
        Self::new(scale, Rounding::NearestEven)
    }
    pub(super) const fn parts(self) -> (u32, Rounding) {
        (self.scale.get(), self.rounding)
    }
}

/// Signed dimensionless rate. Equality and hashing use the rational value.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimeRatio(pub(super) MediaTime);
impl TimeRatio {
    /// Zero speed.
    pub const ZERO: Self = Self(MediaTime::ZERO);
    /// Unit speed.
    pub const ONE: Self = Self(MediaTime::from_secs(1));
    /// Reverse at unit speed.
    pub const NEG_ONE: Self = Self(MediaTime::from_secs(-1));
    /// Construct an integer multiplier.
    pub const fn from_integer(value: i64) -> Self {
        Self(MediaTime::from_secs(value))
    }
    /// True for a positive ratio.
    pub const fn is_positive(self) -> bool {
        self.numerator() > 0
    }
    /// True for zero or positive ratios.
    pub const fn is_nonnegative(self) -> bool {
        self.numerator() >= 0
    }
    /// True for zero or negative ratios.
    pub const fn is_nonpositive(self) -> bool {
        self.0.is_nonpositive()
    }
    /// Compare the stored numerator and denominator without reducing.
    pub const fn same_representation(self, other: Self) -> bool {
        self.0.same_representation(other.0)
    }
    /// Exact distance between two rates.
    ///
    /// # Errors
    /// Returns [TimeError::Overflow] if the reduced distance cannot fit.
    pub fn checked_abs_diff(self, other: Self) -> Result<Self> {
        self.0.checked_abs_diff(other.0).map(Self)
    }
    /// True for every representation of unity.
    pub const fn is_one(self) -> bool {
        self.numerator() == self.denominator() as i64
    }
    /// True if numerator and denominator are relatively prime.
    pub fn is_reduced(self) -> bool {
        self.0.is_reduced()
    }
    /// Return -1, 0 or 1 according to the sign.
    pub const fn signum(self) -> i64 {
        self.numerator().signum()
    }
    /// Add ratios exactly and reduce the result.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_add(self, rhs: Self) -> Result<Self> {
        self.0.checked_add(rhs.0).map(Self)
    }
    /// Subtract ratios exactly and reduce the result.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_sub(self, rhs: Self) -> Result<Self> {
        self.0.checked_sub(rhs.0).map(Self)
    }
    /// Negate the ratio, reducing before checking the result.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_neg(self) -> Result<Self> {
        self.0.checked_neg().map(Self)
    }
    /// Absolute value in lowest terms.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_abs(self) -> Result<Self> {
        self.0.checked_abs().map(Self)
    }
    /// Preserve a signed numerator and a nonzero denominator.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero denominator.
    pub const fn new(numerator: i64, denominator: u32) -> Result<Self> {
        match MediaTime::from_raw_ticks(numerator, denominator) {
            Ok(time) => Ok(Self(time)),
            Err(_) => Err(TimeError::DivisionByZero),
        }
    }
    /// True for a stopped clock.
    pub const fn is_zero(self) -> bool {
        self.0.is_zero()
    }
    /// True for reverse playback.
    pub const fn is_negative(self) -> bool {
        self.0.is_negative()
    }
    /// Invert a nonzero ratio, reducing before checking storage limits.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for zero. Returns `Overflow` if the reduced result cannot
    /// fit in i64/u32.
    pub fn checked_reciprocal(self) -> Result<Self> {
        Self::ONE.checked_div(self)
    }
    /// Multiply two dimensionless ratios exactly.
    ///
    /// # Errors
    /// Returns `Overflow` if the reduced result cannot fit in i64/u32.
    pub fn checked_mul(self, rhs: Self) -> Result<Self> {
        self.0.checked_mul(rhs).map(Self)
    }
    /// Divide two dimensionless ratios exactly.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero divisor. Returns `Overflow` if the reduced
    /// result cannot fit in i64/u32.
    pub fn checked_div(self, rhs: Self) -> Result<Self> {
        self.0.checked_div(rhs).map(Self)
    }
    /// Signed numerator.
    pub const fn numerator(self) -> i64 {
        self.0.ticks()
    }
    /// Positive denominator.
    pub const fn denominator(self) -> u32 {
        self.0.ticks_per_second()
    }
    /// Nearest binary64 approximation.
    pub fn as_f64(self) -> f64 {
        self.0.as_secs_f64()
    }
    /// Canonical lowest terms.
    #[must_use]
    pub fn reduced(self) -> Self {
        Self(self.0.reduced())
    }
}

/// Positive frames per second, stored in lowest terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameRate(pub(super) [u32; 2]);
impl PartialOrd for FrameRate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for FrameRate {
    fn cmp(&self, other: &Self) -> Ordering {
        (u64::from(self.numerator()) * u64::from(other.denominator()))
            .cmp(&(u64::from(other.numerator()) * u64::from(self.denominator())))
    }
}
impl FrameRate {
    /// Exact duration of one frame.
    ///
    /// # Panics
    /// Only an internally invalid zero numerator could cause a panic.
    /// All public constructors enforce a positive rate.
    pub const fn frame_duration(self) -> MediaTime {
        MediaTime::from_ticks(
            self.denominator() as i64,
            TimeScale(NonZeroU32::new(self.numerator()).expect("validated positive frame rate")),
        )
    }
    /// Positive whole frames per second.
    ///
    /// # Errors
    /// Returns `InvalidFrameRate` if any component is zero.
    pub fn from_integer(fps: u32) -> Result<Self> {
        Self::new(fps, 1)
    }
    /// Invert an exact positive period. The reduced frame rate must fit u32/u32.
    ///
    /// # Errors
    /// Returns `InvalidFrameRate` for nonpositive periods or `Overflow` if the reduced
    /// period numerator exceeds u32.
    pub fn from_duration(duration: MediaTime) -> Result<Self> {
        if !duration.is_positive() {
            return Err(TimeError::InvalidFrameRate);
        }
        let period = duration.reduced();
        Ok(Self([
            period.ticks_per_second(),
            u32::try_from(period.ticks()).map_err(|_| TimeError::Overflow)?,
        ]))
    }
    /// Approximate frames per second.
    pub fn as_f64(self) -> f64 {
        f64::from(self.numerator()) / f64::from(self.denominator())
    }
    /// Validate and reduce a rational frame rate.
    ///
    /// # Errors
    /// Returns `InvalidFrameRate` if any component is zero.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self> {
        if numerator == 0 || denominator == 0 {
            return Err(TimeError::InvalidFrameRate);
        }
        let g = gcd(numerator.into(), denominator.into()) as u32;
        Ok(Self([numerator / g, denominator / g]))
    }
    /// Frames per period.
    pub const fn numerator(self) -> u32 {
        self.0[0]
    }
    /// Period length in seconds.
    pub const fn denominator(self) -> u32 {
        self.0[1]
    }
    /// 1/1 frames per second.
    pub const FPS_1: Self = Self([1, 1]);
    /// 12/1 frames per second.
    pub const FPS_12: Self = Self([12, 1]);
    /// 15/1 frames per second.
    pub const FPS_15: Self = Self([15, 1]);
    /// 24/1 frames per second.
    pub const FPS_24: Self = Self([24, 1]);
    /// 25/1 frames per second.
    pub const FPS_25: Self = Self([25, 1]);
    /// 30/1 frames per second.
    pub const FPS_30: Self = Self([30, 1]);
    /// 48/1 frames per second.
    pub const FPS_48: Self = Self([48, 1]);
    /// 50/1 frames per second.
    pub const FPS_50: Self = Self([50, 1]);
    /// 60/1 frames per second.
    pub const FPS_60: Self = Self([60, 1]);
    /// 100/1 frames per second.
    pub const FPS_100: Self = Self([100, 1]);
    /// 120/1 frames per second.
    pub const FPS_120: Self = Self([120, 1]);
    /// 240/1 frames per second.
    pub const FPS_240: Self = Self([240, 1]);
    /// 24000/1001 frames per second.
    pub const FPS_24000_1001: Self = Self([24000, 1001]);
    /// 30000/1001 frames per second.
    pub const FPS_30000_1001: Self = Self([30000, 1001]);
    /// 48000/1001 frames per second.
    pub const FPS_48000_1001: Self = Self([48000, 1001]);
    /// 60000/1001 frames per second.
    pub const FPS_60000_1001: Self = Self([60000, 1001]);
    /// 120000/1001 frames per second.
    pub const FPS_120000_1001: Self = Self([120000, 1001]);
}

/// The input timestamp and its corresponding output timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeAnchors {
    /// Input reference time.
    pub origin: MediaTime,
    /// Output corresponding to the origin.
    pub target: MediaTime,
}
impl TimeAnchors {
    /// Scale about zero.
    pub const ZERO: Self = Self {
        origin: MediaTime::ZERO,
        target: MediaTime::ZERO,
    };
}

/// Signed speed derived from durations without narrowing to a TimeRatio.
/// Construct with [DurationRatio::new] to validate the divisor once.
/// Equality, ordering and hashing use the signed quotient. The accessors
/// retain both original displacements, including their clocks.
#[derive(Clone, Copy, Debug)]
pub struct DurationRatio {
    numerator: MediaTime,
    denominator: MediaTime,
}
impl DurationRatio {
    /// Divide an output displacement by a nonzero input displacement.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for a zero denominator.
    pub const fn new(numerator: MediaTime, denominator: MediaTime) -> Result<Self> {
        if denominator.is_zero() {
            return Err(TimeError::DivisionByZero);
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }
    /// Authored output displacement.
    pub const fn numerator(self) -> MediaTime {
        self.numerator
    }
    /// Authored nonzero input displacement.
    pub const fn denominator(self) -> MediaTime {
        self.denominator
    }
    /// Sign of the quotient, including a possible negative divisor.
    pub const fn signum(self) -> i64 {
        self.numerator.signum() * self.denominator.signum()
    }
    /// True for zero speed.
    pub const fn is_zero(self) -> bool {
        self.numerator.is_zero()
    }
    /// True for unit speed.
    pub fn is_one(self) -> bool {
        self.numerator == self.denominator
    }
    /// True for forward playback.
    pub const fn is_positive(self) -> bool {
        self.signum() > 0
    }
    /// True for reverse playback.
    pub const fn is_negative(self) -> bool {
        self.signum() < 0
    }
    /// True for forward playback or zero.
    pub const fn is_nonnegative(self) -> bool {
        self.signum() >= 0
    }
    /// True for reverse playback or zero.
    pub const fn is_nonpositive(self) -> bool {
        self.signum() <= 0
    }
    // Both components fit in 95 magnitude bits.
    fn magnitudes(self) -> (u128, u128) {
        let component = |x: MediaTime, y: MediaTime| {
            u128::from(x.ticks().unsigned_abs()) * u128::from(y.ticks_per_second())
        };
        (
            component(self.numerator, self.denominator),
            component(self.denominator, self.numerator),
        )
    }
    /// Nearest binary64 value, rounding ties to even without narrowing to [TimeRatio].
    pub fn as_f64(self) -> f64 {
        let (mut n, mut d) = self.magnitudes();
        if n == 0 {
            return 0.0;
        }
        if n <= 1 << 53 && d <= 1 << 53 {
            return self.signum() as f64 * n as f64 / d as f64;
        }
        // Normalize to [1,2). Two 26-bit divisions keep the intermediates below 2^123.
        let mut exp = d.leading_zeros() as i32 - n.leading_zeros() as i32;
        n <<= (-exp).max(0);
        d <<= exp.max(0);
        if n < d {
            n *= 2;
            exp -= 1;
        }
        let high = n << 26;
        let low = (high % d) << 26;
        let q = ((high / d) << 26) + low / d;
        let twice = 2 * (low % d);
        let up = twice > d || (twice == d && q & 1 != 0);
        let bits = (((exp + 1022) as u64) << 52) + q as u64 + u64::from(up);
        f64::from_bits((u64::from(self.is_negative()) << 63) | bits)
    }
    /// Reverse the ratio, rejecting a zero numerator.
    ///
    /// # Errors
    /// Returns `DivisionByZero` for zero speed.
    pub const fn checked_reciprocal(self) -> Result<Self> {
        Self::new(self.denominator, self.numerator)
    }
}

impl PartialEq for DurationRatio {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for DurationRatio {}
impl PartialOrd for DurationRatio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for DurationRatio {
    fn cmp(&self, other: &Self) -> Ordering {
        let sign = self.signum();
        if sign != other.signum() || sign == 0 {
            return sign.cmp(&other.signum());
        }
        let cmp = super::wide::compare_ratios(
            self.numerator,
            self.denominator,
            other.numerator,
            other.denominator,
        );
        if sign < 0 { cmp.reverse() } else { cmp }
    }
}
impl Hash for DurationRatio {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (n, d) = self.magnitudes();
        let g = gcd(n, d);
        (self.signum(), n / g, d / g).hash(state);
    }
}
impl From<TimeRatio> for DurationRatio {
    fn from(value: TimeRatio) -> Self {
        Self {
            numerator: value.0,
            denominator: MediaTime::from_secs(1),
        }
    }
}
/// Reduce a speed to i64/u32, returning [TimeError::Overflow] if it cannot fit.
impl TryFrom<DurationRatio> for TimeRatio {
    type Error = TimeError;
    fn try_from(value: DurationRatio) -> Result<Self> {
        value.numerator.ratio_to(value.denominator)
    }
}

/// Uniform input positions. The position at index i is start + i * step.
/// Both times retain independent clocks. Negative and zero steps are valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleGrid {
    /// First input position.
    pub start: MediaTime,
    /// Signed distance between consecutive samples.
    pub step: MediaTime,
    /// Number of positions, including the first if nonzero.
    pub count: usize,
}

/// Authored interpolation values in input order. Reverse and constant outputs are valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputEndpoints {
    /// Output at the start of the input span.
    pub start: MediaTime,
    /// Output at the end of the input span.
    pub end: MediaTime,
}

use std::fmt;
impl fmt::Display for MediaTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{} s", self.ticks(), self.ticks_per_second())
    }
}
impl fmt::Display for TimeRatio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.numerator(), self.denominator())
    }
}
impl fmt::Display for TimeScale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.get())
    }
}
impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{} fps", self.numerator(), self.denominator())
    }
}

impl TryFrom<u32> for TimeScale {
    type Error = TimeError;
    fn try_from(hz: u32) -> Result<Self> {
        Self::new(hz)
    }
}
impl From<TimeScale> for u32 {
    fn from(scale: TimeScale) -> Self {
        scale.get()
    }
}
impl From<i64> for TimeRatio {
    fn from(value: i64) -> Self {
        Self::from_integer(value)
    }
}
impl Default for MediaTime {
    fn default() -> Self {
        Self::ZERO
    }
}
impl Default for TimeRatio {
    fn default() -> Self {
        Self::ZERO
    }
}
impl Default for TimeAnchors {
    fn default() -> Self {
        Self::ZERO
    }
}
