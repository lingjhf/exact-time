//! Exact rational timestamps, frame grids and sampling.
mod error;
pub use error::TimeError;
type Result<T> = std::result::Result<T, TimeError>;
pub mod time;
pub use time::{FrameGrid, MediaTime, MediaTimeRange, ProgressSpan, TimeRounding};
