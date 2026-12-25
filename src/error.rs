use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeError {
    /// Invalid parameters or an unrepresentable result.
    InvalidArgument,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidArgument => "invalid time argument or unrepresentable time",
        })
    }
}

impl std::error::Error for TimeError {}
