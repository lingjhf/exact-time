use exact_time::{MediaTime, TimeError};

#[test]
fn zero_timescale_is_a_time_error() {
    assert_eq!(MediaTime::new(1, 0), Err(TimeError::InvalidArgument));
}
