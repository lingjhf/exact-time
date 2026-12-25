use exact_time::{
    DurationRatio, ExactInterpolator, FrameRate, MediaTime as T, OutputClock, OutputEndpoints,
    RoundedInterpolator,
    Rounding::{self, *},
    SampleGrid, TimeAnchors,
    TimeError::{self, *},
    TimeRange, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};
use std::time::Duration;

const MODES: [Rounding; 6] = [
    Floor,
    Ceil,
    TowardZero,
    AwayFromZero,
    NearestEven,
    NearestAway,
];
fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}

#[test]
fn constants_signs_and_interop_are_exact() -> Result<(), TimeError> {
    assert_eq!(T::default(), T::ZERO);
    assert_eq!(TimeRatio::default(), TimeRatio::ZERO);
    assert_eq!(TimeAnchors::default(), TimeAnchors::ZERO);
    assert_eq!(Rounding::default(), NearestEven);
    assert!(T::MIN.is_nonpositive() && T::ZERO.is_nonpositive());
    assert_eq!([T::MIN, T::ZERO, T::MAX].map(T::signum), [-1, 0, 1]);
    assert_eq!(T::MIN.checked_abs_diff(T::ZERO), Err(Overflow));
    assert_eq!(
        T::MAX.checked_abs_diff(T::from_secs(1))?,
        T::from_secs(i64::MAX - 1)
    );
    let scale = TimeScale::try_from(96000)?;
    assert_eq!(u32::from(scale), 96_000);
    assert_eq!(TimeScale::try_from(0), Err(ZeroTimescale));
    assert!(scale.time(1).same_representation(t(1, 96000)));
    assert!(!scale.time(0).same_representation(T::ZERO));
    assert!(!scale.time(1).same_representation(scale.time(2)));
    assert_eq!(T::from_millis(1).ticks_at(scale.with_rounding(Floor))?, 96);
    assert_eq!(FrameRate::from_integer(120)?, FrameRate::FPS_120);
    assert_eq!(FrameRate::from_integer(0), Err(InvalidFrameRate));
    assert_eq!(
        FrameRate::from_duration(t(2002, 240000))?,
        FrameRate::FPS_120000_1001
    );
    assert_eq!(FrameRate::from_duration(T::MAX), Err(Overflow));
    assert_eq!(FrameRate::from_duration(T::ZERO), Err(InvalidFrameRate));
    assert_eq!(FrameRate::FPS_48000_1001.as_f64(), 48000. / 1001.);
    for d in [
        Duration::ZERO,
        Duration::from_nanos(123456789),
        Duration::from_secs(i64::MAX as u64),
    ] {
        assert_eq!(Duration::try_from(T::try_from(d)?)?, d);
    }
    assert_eq!(T::try_from(Duration::MAX), Err(Overflow));
    assert_eq!(Duration::try_from(T::MIN), Err(NegativeDuration));
    assert_eq!(Duration::try_from(t(1, 3)), Err(InexactConversion));
    assert_eq!(
        Duration::try_from(t(1, 2_000_000_000)),
        Err(InexactConversion)
    );
    Ok(())
}

#[test]
fn ratio_invariants_and_fused_rounding() -> Result<(), TimeError> {
    let two = TimeRatio::from(2);
    assert!(two.is_positive() && two.is_nonnegative());
    assert_eq!(two.signum(), 1);
    assert_eq!(two.checked_neg()?.checked_abs()?, two);
    assert_eq!(TimeRatio::NEG_ONE.checked_add(two)?, TimeRatio::ONE);
    assert_eq!(TimeRatio::ONE.checked_sub(two)?, TimeRatio::NEG_ONE);
    let unit = TimeRatio::new(5, 5)?;
    assert!(unit.is_one() && !unit.is_reduced());
    let half = DurationRatio::new(T::from_secs(1), T::from_secs(2))?;
    assert_eq!(TimeRatio::try_from(half.checked_reciprocal()?)?, two);
    assert_eq!(
        DurationRatio::new(T::ZERO, T::MAX)?.checked_reciprocal(),
        Err(DivisionByZero)
    );
    let tiny = t(1, u32::MAX);
    assert_eq!(tiny.checked_mul_duration_ratio(half), Err(Overflow));
    let output = OutputClock::nearest_even(TimeScale::MILLISECONDS);
    assert!(
        tiny.checked_mul_to(TimeRatio::try_from(half)?, output)?
            .same_representation(T::from_millis(0))
    );
    assert!(
        tiny.checked_div_to(two, output)?
            .same_representation(T::from_millis(0))
    );
    assert_eq!(
        tiny.checked_div_to(TimeRatio::ZERO, output),
        Err(DivisionByZero)
    );
    let wide = DurationRatio::new(T::MAX, t(1, u32::MAX))?;
    assert_eq!(TimeRatio::try_from(wide), Err(Overflow));
    assert_eq!(
        tiny.checked_mul_duration_ratio_to(wide, OutputClock::nearest_even(TimeScale::SECONDS))?,
        T::MAX
    );
    let ratio = DurationRatio::new(t(i64::MIN, u32::MAX), t(i64::MIN, u32::MAX))?;
    let max_clock = OutputClock::from_hz(u32::MAX, NearestEven)?;
    assert!(
        ratio
            .numerator()
            .checked_mul_duration_ratio_to(ratio, max_clock)?
            .same_representation(ratio.numerator())
    );
    assert_eq!(T::MAX.checked_mul_to(two, output), Err(Overflow));
    for mode in MODES {
        let clock = TimeScale::HZ_48000.with_rounding(mode);
        for x in [T::MIN, T::MAX, t(-7, 96000), t(5, 96000), t(1, 3), T::ZERO] {
            for y in [T::MIN, t(1, 2), t(-3, 7), T::MAX] {
                let speed = TimeRatio::new(y.ticks(), y.ticks_per_second())?;
                let one = T::from_secs(1);
                assert_eq!(
                    x.checked_mul_to(speed, clock),
                    x.map_to(TimeAnchors::ZERO, speed, clock)
                );
                assert_eq!(
                    x.checked_div_to(speed, clock),
                    x.map_duration_ratio_to(TimeAnchors::ZERO, DurationRatio::new(one, y)?, clock)
                );
                for z in [T::MIN, t(-1, 3), t(i64::MAX, u32::MAX)] {
                    let rate = DurationRatio::new(y, z)?;
                    assert_eq!(
                        x.checked_mul_duration_ratio_to(rate, clock),
                        x.map_duration_ratio_to(TimeAnchors::ZERO, rate, clock)
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn closed_and_half_open_bounds() -> Result<(), TimeError> {
    let s = T::from_secs;
    let a = TimeRange::from_bounds(s(1), s(3))?;
    let b = a.checked_shift(s(2))?;
    let empty = TimeRange::from_bounds(s(7), s(7))?;
    assert!(a.touches(b) && b.touches(a) && a.is_disjoint(b));
    assert!(!a.touches(empty) && !a.touches(a));
    assert_eq!(b.bounding_range(a)?, TimeRange::from_bounds(s(1), s(5))?);
    let outer = a.bounding_range(empty)?;
    assert_eq!(outer, TimeRange::from_bounds(s(1), s(7))?);
    let parts = outer.difference(b)?;
    let mut borrowed = (&parts).into_iter();
    assert_eq!(borrowed.next(), Some(&a));
    assert_eq!(borrowed.next().unwrap().start(), s(5));
    assert_eq!(a.clamp_closed(s(-1))?, s(1));
    assert_eq!(a.clamp_closed(s(2))?, s(2));
    assert_eq!(a.clamp_closed(s(4))?, s(3));
    assert_eq!(
        TimeRange::from_duration(T::MAX, T::MAX)?.clamp_closed(T::MAX)?,
        T::MAX
    );
    let span = TimeSpan::from_duration(s(1), s(2))?;
    assert_eq!(span.checked_shift(s(2))?, b.try_into_closed_span()?);
    assert_eq!(span.clamp(s(5)), s(3));
    assert_eq!(
        TimeSpan::from_duration(T::ZERO, T::MIN),
        Err(NegativeDuration)
    );
    assert_eq!(TimeSpan::from_duration(s(1), s(0)), Err(EmptySpan));
    assert_eq!(span.checked_shift(T::MAX), Err(Overflow));
    Ok(())
}

#[test]
fn borrowed_batches_accept_slices() -> Result<(), TimeError> {
    let times: &[T] = &[T::ZERO, T::from_secs(1)];
    let ticks: &[i64] = &[0, 1];
    let span = TimeSpan::from_bounds(times[0], times[1])?;
    let endpoints = OutputEndpoints {
        start: times[0],
        end: times[1],
    };
    let clock = OutputClock::nearest_even(TimeScale::SECONDS);
    let map = TimeTransform::new(TimeRatio::ONE, clock);
    let exact = ExactInterpolator::new(span, endpoints);
    let rounded = RoundedInterpolator::new(span, endpoints, clock);
    assert!(map.map_many(times).eq(times.iter().copied().map(Ok)));
    assert!(
        exact
            .interpolate_many(times)
            .eq(rounded.interpolate_many(times))
    );
    assert!(
        map.map_ticks(clock.scale, ticks)
            .eq(rounded.interpolate_ticks(clock.scale, ticks))
    );
    Ok(())
}

#[test]
fn mixed_grid_rounding_and_random_access() -> Result<(), TimeError> {
    let span = TimeSpan::from_bounds(T::ZERO, T::from_secs(1))?;
    for mode in MODES {
        for (first, last) in [(0, 1), (1, -1), (-1, 0), (3, -4)] {
            let endpoints = OutputEndpoints {
                start: T::from_secs(first),
                end: T::from_secs(last),
            };
            let segment =
                RoundedInterpolator::new(span, endpoints, TimeScale::SECONDS.with_rounding(mode));
            for (start, step, count) in [
                (t(1, 6), t(1, 3), 3),
                (t(5, 6), t(-1, 3), 3),
                (t(1, 8), t(1, 3), 3),
                (t(1, 4), t(1, 3), 3),
                (t(1, 4), t(1, 2), 2),
                (t(1, 17), t(1, 1024), 900),
                (t(1, 2), T::ZERO, 4),
                (T::ZERO, t(1, 3), 4),
            ] {
                let grid = SampleGrid { start, step, count };
                let cursor = segment.sample(grid)?;
                assert!(cursor.clone().try_into_compact().is_ok());
                for (i, y) in cursor.clone().enumerate() {
                    let x = start.checked_add(step.checked_mul_fraction(i as i64, 1)?)?;
                    assert_eq!(y, segment.interpolate(x), "{grid:?} {mode:?} at {i}");
                    if i % 23 == 0 {
                        assert_eq!(cursor.clone().nth(i), Some(y));
                    }
                }
                assert_eq!(cursor.clone().last(), cursor.collect::<Vec<_>>().pop());
            }
        }
    }
    Ok(())
}

#[test]
fn grid_uses_independent_scales_without_narrowing_positions() -> Result<(), TimeError> {
    let span = TimeSpan::from_bounds(T::ZERO, T::from_secs(1))?;
    let endpoints = OutputEndpoints {
        start: T::ZERO,
        end: T::from_secs(1),
    };
    let seg = RoundedInterpolator::new(span, endpoints, OutputClock::from_hz(65537, NearestEven)?);
    let grid = SampleGrid {
        start: t(1, 65537),
        step: t(1, 65539),
        count: 1024,
    };
    assert_eq!(grid.start.checked_add(grid.step), Err(Overflow));
    assert_eq!(seg.sample(grid)?.last().unwrap()?.ticks(), 1024);
    assert_eq!(
        seg.sample(SampleGrid {
            start: T::MIN,
            ..grid
        })
        .unwrap_err(),
        OutOfBounds
    );
    assert_eq!(
        seg.sample(SampleGrid {
            step: T::MAX,
            count: usize::MAX,
            ..grid
        })
        .unwrap_err(),
        OutOfBounds
    );
    assert_eq!(
        seg.sample(SampleGrid {
            start: T::MIN,
            count: 0,
            ..grid
        })?
        .len(),
        0
    );
    let step = TimeScale::HZ_48000.time(1);
    let make = |start| {
        seg.sample(SampleGrid {
            start,
            step,
            count: 48001,
        })
    };
    assert!(make(T::ZERO)?.eq(make(step.scale().time(0))?));
    let huge = TimeSpan::from_bounds(T::MIN, T::MAX)?;
    let extreme = RoundedInterpolator::new(
        huge,
        endpoints,
        OutputClock::nearest_even(TimeScale::SECONDS),
    );
    let mut cursor = extreme.sample(SampleGrid {
        start: T::from_secs(i64::MAX - 1),
        step: t(1, 3),
        count: 4,
    })?;
    assert_eq!(cursor.skip_samples(3), 3);
    assert_eq!(cursor.next(), Some(Ok(T::from_secs(1))));
    Ok(())
}

#[cfg(target_pointer_width = "64")]
#[test]
fn mixed_grid_can_seek_across_usize_max_samples() -> Result<(), TimeError> {
    let identity = RoundedInterpolator::new(
        TimeSpan::from_bounds(T::MIN, T::MAX)?,
        OutputEndpoints {
            start: T::MIN,
            end: T::MAX,
        },
        OutputClock::nearest_even(TimeScale::SECONDS),
    );
    let mut samples = identity.sample(SampleGrid {
        start: t(1, 3),
        step: t(1, 4),
        count: usize::MAX,
    })?;
    // The last position is 2^62 - 1/6 seconds.
    assert_eq!(
        samples.nth(usize::MAX - 1),
        Some(Ok(T::from_secs(1_i64 << 62)))
    );
    assert_eq!(samples.next(), None);
    Ok(())
}

#[test]
fn wide_offsets_straddle_a_half_tick() -> Result<(), TimeError> {
    for length in [(1_i64 << 59) + 1, (1_i64 << 59) + 2] {
        let span = TimeSpan::from_bounds(T::ZERO, T::from_secs(length))?;
        let endpoints = OutputEndpoints {
            start: T::ZERO,
            end: T::from_secs(1),
        };
        for mode in MODES {
            let segment =
                RoundedInterpolator::new(span, endpoints, TimeScale::SECONDS.with_rounding(mode));
            for offset in [-1, 0, 1] {
                let start = t(length * 10 + offset, 20);
                let grid = SampleGrid {
                    start,
                    step: t(1, 9),
                    count: 2,
                };
                let mut cursor = segment.sample(grid)?;
                assert_eq!(
                    cursor.clone().try_into_compact().is_ok(),
                    length % 2 == 0 && offset == 0
                );
                assert_eq!(cursor.next(), Some(segment.interpolate(start)));
                assert_eq!(
                    cursor.next(),
                    Some(Ok(T::from_secs(if matches!(mode, Floor | TowardZero) {
                        0
                    } else {
                        1
                    })))
                );
            }
        }
    }
    Ok(())
}
