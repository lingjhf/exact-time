#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod error;
pub use error::TimeError;
type Result<T> = std::result::Result<T, TimeError>;
pub mod time;
pub use time::{
    CompactSampleCursor, DurationRatio, ExactInterpolator, FrameCursor, FrameGrid, FrameRate,
    MediaDuration, MediaTime, OutputClock, OutputEndpoints, PhaseCursor, RangeDifference,
    RoundedInterpolator, Rounding, SampleCursor, SampleGrid, SamplePosition, TimeAnchors, TimeBase,
    TimeMapping, TimeRange, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};
