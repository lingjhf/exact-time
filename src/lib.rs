#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod error;
pub use error::TimeError;
type Result<T> = std::result::Result<T, TimeError>;
pub mod time;
pub use time::{
    CompactSampleCursor, DurationRatio, ExactInterpolator, FrameCursor, FrameGrid, FrameRate,
    MediaTime, OutputClock, OutputEndpoints, RangeDifference, RoundedInterpolator, Rounding,
    SampleCursor, SampleGrid, TimeAnchors, TimeRange, TimeRatio, TimeScale, TimeSpan,
    TimeTransform,
};
