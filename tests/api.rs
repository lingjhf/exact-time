use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    ExactInterpolator, FrameGrid, FrameRate, MediaTime as T, OutputClock, Rounding, TimeError,
    TimeRange, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};

#[test]
fn validated_units_are_const_and_preserve_their_clocks() {
    const TIMES: [T; 4] = [
        T::from_secs(1),
        T::from_millis(1000),
        T::from_micros(1_000_000),
        T::from_nanos(1_000_000_000),
    ];
    for (time, scale) in TIMES.into_iter().zip([
        TimeScale::SECONDS,
        TimeScale::MILLISECONDS,
        TimeScale::MICROSECONDS,
        TimeScale::NANOSECONDS,
    ]) {
        assert_eq!(time.scale(), scale);
        assert_eq!(time.ticks(), i64::from(scale.get()));
        assert_eq!(time.reduced().ticks_per_second(), 1);
    }
    let micros = T::from_micros(-1);
    assert_eq!(
        micros.rescale(OutputClock::new(TimeScale::NANOSECONDS, Rounding::Floor)),
        Ok(T::from_nanos(-1000))
    );
    let speed = TimeRatio::new(-6, 4).unwrap().reduced();
    assert_eq!((speed.numerator(), speed.denominator()), (-3, 2));
    let duration = T::from_secs(2);
    assert_eq!(duration.checked_mul(speed), Ok(T::from_secs(-3)));
    assert_eq!(T::from_secs(-3).ratio_to(duration), Ok(speed));
    assert_eq!(
        duration.checked_div(TimeRatio::ZERO),
        Err(TimeError::DivisionByZero)
    );
    let rate = FrameRate::new(60_000, 2002).unwrap();
    assert_eq!((rate.numerator(), rate.denominator()), (30_000, 1001));
    assert_eq!(FrameGrid::new(rate).frame_time(0), Ok(T::ZERO));
}

#[test]
fn anchors_and_input_clock_preserve_rate() {
    let clock = OutputClock::from_hz(90_000, Rounding::NearestEven).unwrap();
    let origin = T::from_secs(3);
    let target = T::from_millis(1500);
    let input = T::from_secs(4);
    let speed = TimeRatio::new(-1, 2).unwrap();
    let anchors = TimeAnchors { origin, target };
    let direct = TimeTransform::from_anchors(anchors, speed, clock);
    let map = direct.with_input_scale(TimeScale::HZ_48000);
    let ratio = TimeTransform::from_anchors_ratio(
        anchors,
        DurationRatio::new(T::from_secs(-1), T::from_secs(2)).unwrap(),
        clock,
    );
    for transform in [map, direct, ratio] {
        let value = transform.map(input).unwrap();
        assert_eq!(value, T::from_secs(1));
        assert_eq!(value.scale(), clock.scale);
        assert_eq!(
            input.map_to(TimeAnchors { origin, target }, speed, clock),
            Ok(value)
        );
    }
    let rate = DurationRatio::new(T::from_secs(i64::MAX), T::from_nanos(1)).unwrap();
    let huge = TimeTransform::from_duration_ratio(rate, clock);
    assert_eq!(
        TimeTransform::from_anchors_ratio(
            TimeAnchors {
                origin: input,
                target
            },
            rate,
            clock
        )
        .map(input),
        Ok(target)
    );
    assert_eq!(huge.map(input), Err(TimeError::Overflow));
}

#[test]
fn range_and_span_boundaries_are_distinct() {
    let a = T::from_secs(1);
    let b = T::from_secs(4);
    let empty = TimeRange::from_bounds(a, a).unwrap();
    assert!(empty.is_empty() && empty.fits_timeline(a));
    assert_eq!(TimeRange::from_bounds(b, a), Err(TimeError::InvalidBounds));
    assert_eq!(TimeSpan::from_bounds(a, a), Err(TimeError::EmptySpan));
    let full = TimeRange::from_bounds(a, b).unwrap();
    let cut = TimeRange::from_duration(T::from_secs(2), a).unwrap();
    let pieces = full.difference(cut).unwrap();
    assert_eq!(pieces.len(), 2);
    assert_eq!(full.difference(full).unwrap().len(), 0);
    assert_eq!(full.difference(empty).unwrap().len(), 1);
    assert!(pieces.into_iter().all(|piece| piece.duration() == a));
    let span = TimeSpan::from_bounds(a, b).unwrap();
    let exact = ExactInterpolator::new(span, OutputEndpoints { start: b, end: a });
    assert!(exact.interpolate_many([a, b]).eq([Ok(b), Ok(a)]));
    let x = T::from_millis(-1500);
    assert_eq!(
        x.rescale(OutputClock::new(TimeScale::SECONDS, Rounding::Floor)),
        Ok(T::from_secs(-2))
    );
    assert_eq!(
        x.rescale(OutputClock::new(TimeScale::SECONDS, Rounding::Ceil)),
        Ok(T::from_secs(-1))
    );
}

#[test]
fn units_ratios_and_output_clocks() -> Result<(), TimeError> {
    const CLOCK: OutputClock = OutputClock::nearest_even(TimeScale::HZ_48000);
    const RATE: TimeRatio = match TimeRatio::new(-3, 2) {
        Ok(rate) => rate,
        Err(_) => panic!("invalid constant rate"),
    };
    assert_eq!(OutputClock::nearest_even(TimeScale::HZ_48000), CLOCK);
    let x = T::from_raw_ticks(-2, 4)?;
    assert!(x.is_negative() && !x.is_zero() && !x.is_reduced());
    assert!(x.reduced().is_reduced());
    assert!(T::from_nanos(0).is_zero() && !T::from_nanos(0).is_reduced());
    assert!(RATE.is_negative() && !RATE.is_zero());
    assert!(TimeRatio::ZERO.is_zero());
    assert_eq!(RATE.checked_reciprocal()?, TimeRatio::new(-2, 3)?);
    assert_eq!(
        RATE.checked_mul(RATE.checked_reciprocal()?)?,
        TimeRatio::ONE
    );
    assert_eq!(RATE.checked_div(RATE)?, TimeRatio::ONE);
    assert_eq!(
        TimeRatio::ZERO.checked_reciprocal(),
        Err(TimeError::DivisionByZero)
    );
    assert_eq!(
        TimeRatio::new(i64::MIN, 1)?.checked_reciprocal(),
        Err(TimeError::Overflow)
    );
    let rate = FrameRate::FPS_30000_1001;
    assert_eq!(rate.frame_duration(), T::from_raw_ticks(1001, 30000)?);
    assert_eq!(x.to_string(), "-2/4 s");
    assert_eq!(RATE.to_string(), "-3/2");
    assert_eq!(CLOCK.scale.to_string(), "48000 Hz");
    assert_eq!(rate.to_string(), "30000/1001 fps");
    let span = TimeRange::from_bounds(x, T::ZERO)?.try_into_closed_span()?;
    assert_eq!(span.duration()?, T::from_millis(500));
    assert!(span.contains(x) && span.contains(T::ZERO));
    assert_eq!(span.progress(T::from_secs(1)), Err(TimeError::OutOfBounds));
    assert_eq!(span.progress_clamped(T::from_secs(1)), 1.);
    assert_eq!(
        TimeRange::from_bounds(x, x)?.try_into_closed_span(),
        Err(TimeError::EmptySpan)
    );
    assert_eq!(
        TimeRange::from_duration(T::from_secs(i64::MAX), T::from_secs(1))?.try_into_closed_span(),
        Err(TimeError::Overflow)
    );
    let segment = exact_time::RoundedInterpolator::new(
        span,
        OutputEndpoints {
            start: T::ZERO,
            end: x,
        },
        CLOCK,
    );
    assert_eq!(segment.output_clock(), CLOCK);
    let map = TimeTransform::new(RATE, CLOCK);
    assert_eq!(map.output_clock(), CLOCK);
    assert!(std::mem::size_of::<TimeTransform>() <= 64);
    assert_eq!(
        DurationRatio::new(x, T::ZERO),
        Err(TimeError::DivisionByZero)
    );
    Ok(())
}

#[test]
fn native_tick_batches_match_scalar_rounding_and_fall_back_on_overflow() -> Result<(), TimeError> {
    use Rounding::*;
    let inputs = [
        i64::MIN,
        i64::MIN + 1,
        -7,
        -5,
        -3,
        -2,
        -1,
        0,
        1,
        2,
        3,
        5,
        7,
        i64::MAX - 1,
        i64::MAX,
    ];
    for mode in [
        Floor,
        Ceil,
        TowardZero,
        AwayFromZero,
        NearestEven,
        NearestAway,
    ] {
        let output = OutputClock::new(TimeScale::SECONDS, mode);
        for speed in [
            TimeRatio::ONE,
            TimeRatio::new(-1, 1)?,
            TimeRatio::new(3, 2)?,
            TimeRatio::new(-1, 2)?,
            TimeRatio::new(i64::MAX, u32::MAX)?,
        ] {
            for target in [T::ZERO, T::from_secs(1), T::from_secs(-1)] {
                let anchors = TimeAnchors {
                    origin: T::ZERO,
                    target,
                };
                let map = TimeTransform::from_anchors(anchors, speed, output);
                for scale in [TimeScale::SECONDS, TimeScale::HZ_48000] {
                    let ticks = inputs.into_iter().cycle().take(60);
                    let expected = ticks.clone().map(|x| {
                        T::from_ticks(x, scale)
                            .map_to(anchors, speed, output)
                            .map(T::ticks)
                    });
                    assert!(map.map_ticks(scale, ticks).eq(expected));
                }
            }
        }
    }
    Ok(())
}
