use std::fmt;
/// Failures returned by checked clock operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TimeError {
    /// A clock needs at least one tick per second.
    ZeroTimescale,
    /// A rational divisor was zero.
    DivisionByZero,
    /// The reduced value or requested clock ticks do not fit.
    Overflow,
    /// The requested conversion would discard precision.
    InexactConversion,
    /// NaN or infinity cannot represent a timestamp.
    NonFinite,
    /// Both frame rate components must be positive.
    InvalidFrameRate,
    /// Start is later than end.
    InvalidBounds,
    /// A strict span requires distinct endpoints.
    EmptySpan,
    /// A duration must be nonnegative.
    NegativeDuration,
    /// An endpoint tolerance must be nonnegative.
    NegativeTolerance,
    /// Position outside the interval.
    OutOfBounds,
}
impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ZeroTimescale => "zero timescale",
            Self::DivisionByZero => "division by zero",
            Self::Overflow => "time or frame index out of range",
            Self::InexactConversion => "conversion would lose precision",
            Self::NonFinite => "non-finite clock input",
            Self::InvalidFrameRate => "invalid frame rate",
            Self::InvalidBounds => "start is later than end",
            Self::EmptySpan => "empty time span",
            Self::NegativeDuration => "negative duration",
            Self::NegativeTolerance => "negative tolerance",
            Self::OutOfBounds => "position outside the interval",
        })
    }
}
impl std::error::Error for TimeError {}
