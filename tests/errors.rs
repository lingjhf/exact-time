use exact_time::DurationRatio;
use exact_time::Rounding;
use exact_time::{MediaTime, OutputClock, TimeError, TimeRatio, TimeScale};

#[test]
fn zero_timescale_is_a_time_error() {
    assert_eq!(
        MediaTime::from_raw_ticks(1, 0),
        Err(TimeError::ZeroTimescale)
    );
}

#[test]
fn invalid_scales_and_divisors_are_distinguished() {
    use exact_time::TimeError::*;
    let z = MediaTime::ZERO;
    let one = MediaTime::from_raw_ticks(1, 1).unwrap();
    assert_eq!(one.checked_mul_fraction(1, 0), Err(DivisionByZero));
    assert_eq!(DurationRatio::new(one, z), Err(DivisionByZero));
    assert_eq!(TimeScale::new(0), Err(ZeroTimescale));
    assert_eq!(
        OutputClock::from_hz(0, Rounding::NearestEven),
        Err(ZeroTimescale)
    );
    assert_eq!(TimeRatio::new(1, 0), Err(DivisionByZero));
}

#[test]
fn diagnostic_messages_identify_the_failure() {
    use TimeError::*;
    for (error, keyword) in [
        (ZeroTimescale, "timescale"),
        (DivisionByZero, "division"),
        (Overflow, "out of range"),
        (InexactConversion, "precision"),
        (NonFinite, "non-finite"),
        (InvalidFrameRate, "frame rate"),
        (InvalidBounds, "start"),
        (EmptySpan, "empty"),
        (NegativeDuration, "duration"),
        (NegativeTolerance, "tolerance"),
        (OutOfBounds, "interval"),
    ] {
        assert!(error.to_string().contains(keyword));
    }
}
