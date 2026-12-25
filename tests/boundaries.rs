use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    FrameGrid, FrameRate, MediaTime as T, OutputClock, Rounding::*, TimeError::*, TimeRange as R,
    TimeRatio, TimeScale, TimeSpan,
};

fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}
fn s(n: i64) -> T {
    t(n, 1)
}
fn range(start: i64, len: i64) -> R {
    R::from_duration(s(start), s(len)).unwrap()
}

#[test]
fn binary_seconds_round_once_and_preserve_scale() {
    let x = T::from_secs_f64(0.15, OutputClock::from_hz(10, NearestEven).unwrap()).unwrap();
    assert_eq!((x.ticks(), x.ticks_per_second()), (1, 10));
    let tiny = f64::from_bits(1);
    for (v, mode, want) in [
        (tiny, Ceil, 1),
        (-tiny, Floor, -1),
        (tiny, NearestEven, 0),
        (-tiny, TowardZero, 0),
        (-tiny, AwayFromZero, -1),
        (-0.0, Floor, 0),
    ] {
        let result =
            T::from_secs_f64(v, OutputClock::new(TimeScale::new(u32::MAX).unwrap(), mode)).unwrap();
        assert_eq!(
            (result.ticks(), result.ticks_per_second()),
            (want, u32::MAX)
        );
    }
    for (mode, positive, negative) in [
        (NearestEven, 2, -2),
        (NearestAway, 3, -3),
        (NearestCeil, 3, -2),
        (Floor, 2, -3),
        (Ceil, 3, -2),
        (AwayFromZero, 3, -3),
        (TowardZero, 2, -2),
    ] {
        for (value, expected) in [(0.625, positive), (-0.625, negative)] {
            assert_eq!(
                T::from_secs_f64(value, OutputClock::new(TimeScale::new(4).unwrap(), mode))
                    .unwrap()
                    .ticks(),
                expected
            );
            assert_eq!(
                t(expected, 4)
                    .rescale(OutputClock::new(TimeScale::new(4).unwrap(), mode))
                    .unwrap()
                    .ticks(),
                expected
            );
            assert_eq!(
                T::from_secs_f64(i64::MIN as f64, OutputClock::new(TimeScale::SECONDS, mode)),
                Ok(s(i64::MIN))
            );
            assert_eq!(
                T::from_secs_f64(
                    -(i64::MIN as f64),
                    OutputClock::new(TimeScale::SECONDS, mode)
                ),
                Err(Overflow)
            );
            assert_eq!(
                T::from_secs_f64(
                    f64::MAX,
                    OutputClock::new(TimeScale::new(u32::MAX).unwrap(), mode)
                ),
                Err(Overflow)
            );
        }
    }
}

#[test]
fn progress_rounds_exactly_at_a_binary32_boundary() {
    let end = s(1 << 61);
    let span = TimeSpan::from_bounds(s(0), end).unwrap();
    for i in -1..=1 {
        let x = s((1 << 60) + (1 << 36) + i);
        let expected = 0x3f000000 + u32::from(i > 0);
        assert_eq!(
            TimeSpan::from_bounds(s(0), end)
                .unwrap()
                .progress(x)
                .unwrap()
                .to_bits(),
            expected
        );
        assert_eq!(span.progress_clamped(x).to_bits(), expected);
    }
    assert_eq!(
        TimeSpan::from_bounds(s(0), end).unwrap().progress(s(-1)),
        Err(OutOfBounds)
    );
}

#[test]
fn signed_arithmetic_and_reducible_minimum() {
    let x = t(-7, 3);
    assert_eq!(
        (
            x.floor_secs(),
            x.ceil_secs(),
            x.trunc_secs(),
            x.fract_secs()
        ),
        (-3, -2, -2, t(-1, 3))
    );
    assert_eq!(x.checked_mul(TimeRatio::new(-9, 2).unwrap()), Ok(t(21, 2)));
    assert_eq!(x.checked_rem(t(-2, 3)), Ok(t(-1, 3)));
    assert_eq!(x.checked_abs(), Ok(t(7, 3)));
    assert_eq!(s(i64::MIN).checked_neg(), Err(Overflow));
    assert_eq!(t(i64::MIN, 2).checked_abs(), Ok(s(1 << 62)));
    assert_eq!(
        s(i64::MIN).checked_sub_to(
            s(i64::MIN),
            OutputClock::new(TimeScale::new(u32::MAX).unwrap(), Floor)
        ),
        Ok(T::ZERO)
    );
    assert_eq!(s(i64::MAX).ceil_secs(), i64::MAX);
}

#[test]
fn error_kinds_are_distinct() {
    assert_eq!(
        s(1).checked_div(TimeRatio::new(0, 1).unwrap()),
        Err(DivisionByZero)
    );
    assert_eq!(s(1).checked_rem(s(0)), Err(DivisionByZero));
    assert_eq!(TimeRatio::from_f32(f32::NAN), Err(NonFinite));
    assert_eq!(
        T::from_secs_f64(f64::INFINITY, OutputClock::new(TimeScale::SECONDS, Floor)),
        Err(NonFinite)
    );
    assert_eq!(FrameRate::new(0, 1), Err(InvalidFrameRate));
    assert_eq!(R::from_duration(s(1), s(-1)), Err(NegativeDuration));
    assert_eq!(s(i64::MAX).checked_add(s(1)), Err(Overflow));
}

#[test]
fn frame_boundaries_and_extreme_indices() {
    let g = FrameGrid::new(FrameRate::new(2, 1).unwrap()).with_anchor(s(0), 1);
    assert_eq!(g.round_to_frame(t(1, 4)), Ok(t(1, 2)));
    assert_eq!(g.round_to_frame(t(-1, 4)), Ok(t(-1, 2)));
    assert_eq!(g.floor_to_frame(t(-1, 8)), Ok(t(-1, 2)));
    assert_eq!(g.ceil_to_frame(t(-1, 8)), Ok(s(0)));
    assert_eq!(g.frame_range(1).unwrap().duration(), t(1, 2));
    for scale in [1, u32::MAX] {
        let g = FrameGrid::new(FrameRate::new(scale, 1).unwrap())
            .with_anchor(t(i64::MIN, scale), i64::MIN);
        assert_eq!(g.frame_time(i64::MAX), Ok(t(i64::MAX, scale)));
    }
    let g =
        FrameGrid::new(FrameRate::new(1, u32::MAX).unwrap()).with_anchor(t(1, u32::MAX), i64::MIN);
    assert_eq!(g.frame_time(i64::MAX), Err(Overflow));
}

#[test]
fn ranges_are_half_open_and_contiguous() {
    let a = range(-2, 6);
    let b = range(0, 2);
    assert_eq!(a.intersection(b), Ok(Some(b)));
    assert_eq!(
        a.difference(b).unwrap().into_iter().collect::<Vec<_>>(),
        [range(-2, 2), range(2, 2)]
    );
    assert!(b.difference(a).unwrap().is_empty());
    assert!(a.contains_range(b));
    assert!(a.contains(s(-2)) && !a.contains(s(4)) && a.contains_closed(s(4)));
    assert!(range(4, 0).contains_closed(s(4)) && !range(4, 0).contains(s(4)));
    assert_eq!(a.union(range(4, 1)), Ok(Some(range(-2, 7))));
    assert_eq!(a.intersection(range(4, 1)), Ok(None));
    assert_eq!(a.union(range(5, 1)), Ok(None));
    assert!(a.split_at(s(4)).unwrap().1.is_empty());
    assert_eq!(a.split_at(s(5)), Err(OutOfBounds));
    assert!(a.checked_shift(s(2)).unwrap().fits_timeline(s(6)));
    let large = range(i64::MAX - 1, 4);
    let inside = range(i64::MAX, 3);
    assert!(large.end().is_err());
    assert_eq!(large.intersection(inside), Ok(Some(inside)));
    assert_eq!(large.split_at(s(i64::MAX)).unwrap().1, inside);
}

#[test]
fn rounding_at_both_signed_tick_limits() {
    let half = t(1, 2);
    let max = s(i64::MAX);
    let min = s(i64::MIN);
    for mode in [
        Floor,
        Ceil,
        TowardZero,
        AwayFromZero,
        NearestEven,
        NearestAway,
        NearestCeil,
    ] {
        let hi = match mode {
            Floor | TowardZero => Ok(max),
            _ => Err(Overflow),
        };
        let lo = match mode {
            Ceil | TowardZero | NearestEven | NearestCeil => Ok(min),
            _ => Err(Overflow),
        };
        assert_eq!(
            max.checked_add_to(half, OutputClock::new(TimeScale::SECONDS, mode)),
            hi
        );
        assert_eq!(
            min.checked_sub_to(half, OutputClock::new(TimeScale::SECONDS, mode)),
            lo
        );
        let rate = t(i64::MIN, u32::MAX);
        assert_eq!(
            half.map_duration_ratio_to(
                TimeAnchors {
                    origin: T::ZERO,
                    target: max
                },
                DurationRatio::new(rate, rate).unwrap(),
                OutputClock::new(TimeScale::SECONDS, mode)
            ),
            hi
        );
        assert_eq!(
            T::ZERO.map_duration_ratio_to(
                TimeAnchors {
                    origin: half,
                    target: min
                },
                DurationRatio::new(rate, rate).unwrap(),
                OutputClock::new(TimeScale::SECONDS, mode)
            ),
            lo
        );
    }
}

#[test]
fn exact_binary_rates_and_denominator_limits() {
    for (rate, n, d) in [
        (0., 0, 1),
        (-0., 0, 1),
        (0.25, 1, 4),
        (0.5, 1, 2),
        (-1.5, -3, 2),
        (1.5, 3, 2),
        (2., 2, 1),
        (2f32.powi(-31), 1, 1 << 31),
    ] {
        let value = TimeRatio::from_f32(rate).unwrap();
        assert_eq!((value.numerator(), value.denominator()), (n, d));
        assert_eq!(value.as_f64(), f64::from(rate));
    }
    for rate in [
        f32::from_bits(1),
        -f32::from_bits(1),
        f32::MIN_POSITIVE,
        2f32.powi(-32),
        f32::MAX,
        -f32::MAX,
    ] {
        assert_eq!(TimeRatio::from_f32(rate), Err(Overflow));
    }
    for rate in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(TimeRatio::from_f32(rate), Err(NonFinite));
    }
}

#[test]
fn affine_shortcuts_and_wide_overflow() {
    let target = t(12, 6);
    for (x, origin, rate, expected) in [
        (t(7, 6), t(1, 6), s(1), 3),
        (t(7, 6), t(1, 6), t(-2, 2), 1),
        (s(7), s(2), s(0), 2),
        (s(7), t(14, 2), s(i64::MAX), 2),
    ] {
        let mapped = x
            .map_exact(
                TimeAnchors { origin, target },
                TimeRatio::new(rate.ticks(), rate.ticks_per_second()).unwrap(),
            )
            .unwrap();
        assert_eq!((mapped.ticks(), mapped.ticks_per_second()), (expected, 1));
    }
    // Wide product whose denominator cannot reduce it into the clock domain.
    assert_eq!(
        s(i64::MAX).map_exact(
            TimeAnchors {
                origin: s(0),
                target: s(0)
            },
            TimeRatio::new(i64::MAX, 1).unwrap()
        ),
        Err(Overflow)
    );
    // 3 * i64::MAX has 65 bits even after reduction.
    assert_eq!(
        s(i64::MAX).map_exact(
            TimeAnchors {
                origin: s(0),
                target: s(0)
            },
            TimeRatio::new(3, 1).unwrap()
        ),
        Err(Overflow)
    );
    // An overflowing fast-path tick count may still reduce to a valid time.
    assert_eq!(
        t(i64::MAX, 2).map_exact(
            TimeAnchors {
                origin: t(0, 2),
                target: t(i64::MAX, 2)
            },
            TimeRatio::new(1, 1).unwrap()
        ),
        Ok(s(i64::MAX))
    );
}

#[test]
fn same_clock_interpolation_rounds_on_requested_clock() {
    let d = u32::MAX - 1;
    for sign in [-1, 1] {
        let first = t(sign, d);
        let last = t(2 * sign, d);
        let midpoint = |scale| {
            s(1).interpolate_to(
                TimeSpan::from_bounds(s(0), s(2)).unwrap(),
                OutputEndpoints {
                    start: first,
                    end: last,
                },
                OutputClock::new(TimeScale::new(scale).unwrap(), NearestAway),
            )
        };
        assert_eq!(midpoint(d), Ok(last));
        assert_eq!(midpoint(1), Ok(T::ZERO));
        // The same interval on different clocks uses the wide path.
        assert_eq!(
            t(2, 2).interpolate_to(
                TimeSpan::from_bounds(s(0), s(2)).unwrap(),
                OutputEndpoints {
                    start: first,
                    end: last
                },
                OutputClock::new(TimeScale::new(d).unwrap(), NearestAway)
            ),
            midpoint(d)
        );
    }
}

#[test]
fn interpolation_widens_when_scaling_the_weighted_sum_overflows_u128() {
    let d = u32::MAX;
    let first = t(i64::MAX - 1, d);
    let last = t(i64::MAX, d);
    // One tick past the start advances by 1/(2^64-1) of an output tick.
    // The exact denominator cannot fit and scaling the numerator needs 159 bits.
    let result = s(i64::MIN + 1)
        .interpolate_to(
            TimeSpan::from_bounds(s(i64::MIN), s(i64::MAX)).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
            OutputClock::new(TimeScale::new(d - 1).unwrap(), NearestAway),
        )
        .unwrap();
    assert_eq!(
        result,
        first
            .rescale(OutputClock::new(
                TimeScale::new(d - 1).unwrap(),
                NearestAway
            ))
            .unwrap()
    );
}

#[test]
fn signed_sums_and_alignment_limits() {
    for x in -5..=2 {
        assert_eq!(s(x).compare_to_sum(s(-1), s(-2)), x.cmp(&-3));
        assert_eq!(s(x).is_positive(), x > 0);
    }
    let a = range(0, 5);
    let b = range(2, 3);
    assert_eq!(a.endpoints_within(b, s(-1)), Err(NegativeTolerance));
    assert_eq!(a.endpoints_within(b, s(1)), Ok(false));
    assert_eq!(a.endpoints_within(b, s(2)), Ok(true));
}

#[test]
fn grid_and_progress_expose_authored_bounds() {
    let start = t(-3, 4);
    let end = t(7, 5);
    let grid = FrameGrid::new(FrameRate::new(60000, 2002).unwrap()).with_anchor(start, -7);
    assert_eq!(grid.anchor_time(), start);
    assert_eq!(grid.anchor_index(), -7);
    assert_eq!(grid.rate(), FrameRate::FPS_30000_1001);
    assert_eq!(grid.frame_time(grid.anchor_index()), Ok(grid.anchor_time()));
    let span = TimeSpan::from_bounds(start, end).unwrap();
    assert_eq!((span.start(), span.end()), (start, end));
    for (at, want) in [(start, 0.), (end, 1.)] {
        assert_eq!(span.progress(at), Ok(want));
        assert_eq!(span.progress_clamped(at), want);
    }
}
