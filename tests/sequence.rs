use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    ExactInterpolator, FrameGrid, FrameRate, MediaTime as T, OutputClock, Rounding::*,
    TimeError::*, TimeRange as R, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};
fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}
fn s(n: i64) -> T {
    t(n, 1)
}

#[test]
fn fixed_clock_overflow_does_not_change_the_clock() {
    assert_eq!(
        t(1, 2).interpolate_to(
            TimeSpan::from_bounds(s(0), s(1)).unwrap(),
            OutputEndpoints {
                start: s(-1),
                end: s(1)
            },
            OutputClock::new(TimeScale::SECONDS, NearestAway)
        ),
        Ok(T::ZERO)
    );
    let m = i64::MAX;
    for sign in [-1, 1] {
        let a = t(sign * (m - 1), 4);
        let b = t(sign * m, 4);
        for x in [s(9), t(18, 2)] {
            for (first, last) in [(a, b), (b, a)] {
                assert_eq!(
                    x.interpolate_to(
                        TimeSpan::from_bounds(s(0), s(10)).unwrap(),
                        OutputEndpoints {
                            start: first,
                            end: last
                        },
                        OutputClock::new(TimeScale::new(5).unwrap(), NearestAway)
                    ),
                    Err(Overflow)
                );
            }
        }
    }
    for end in [s(10), s(2)] {
        assert_eq!(
            s(1).interpolate_to(
                TimeSpan::from_bounds(s(0), end).unwrap(),
                OutputEndpoints {
                    start: s(m - 1),
                    end: s(m)
                },
                OutputClock::new(TimeScale::new(2).unwrap(), NearestAway)
            ),
            Err(Overflow)
        );
    }
}

#[test]
fn empty_union_and_equivalent_seconds_are_deterministic() {
    let a = R::from_duration(s(1), T::ZERO).unwrap();
    let b = R::from_duration(s(2), T::ZERO).unwrap();
    assert_eq!(a.union(b), b.union(a));
    assert_eq!(a.union(b), Ok(Some(a)));
    let n = 709490156681136600;
    assert_eq!(t(n, 3).as_secs_f64(), t(n * 13, 39).as_secs_f64());
    assert_eq!(t(n, 3).as_secs_f64(), 236496718893712200.0);
    assert_eq!(s(i64::MIN).as_secs_f64(), i64::MIN as f64);
    for sign in [-1, 1] {
        let base = 1i64 << 53;
        for offset in [1, 3, 5, 7, 9] {
            let n = sign * (base + offset);
            assert_eq!(s(n).as_secs_f64(), n as f64);
            assert_eq!(
                t(n, 1 << 31).as_secs_f64(),
                (n as f64) / (1u64 << 31) as f64
            );
        }
    }
}

#[test]
fn ratio_shortcuts_and_cross_cancellation() {
    let m = i64::MAX;
    assert_eq!(
        s(2).checked_mul_duration_ratio(DurationRatio::new(t(3, 2), s(1)).unwrap()),
        Ok(s(3))
    );
    assert_eq!(
        s(2).checked_mul_duration_ratio(DurationRatio::new(s(7), t(4, 2)).unwrap()),
        Ok(s(7))
    );
    assert_eq!(
        s(3).checked_mul_duration_ratio(DurationRatio::new(t(2, 3), t(4, 6)).unwrap()),
        Ok(s(3))
    );
    assert_eq!(
        s(3).checked_mul_duration_ratio(DurationRatio::new(t(2, 3), s(-4)).unwrap()),
        Ok(t(-1, 2))
    );
    assert_eq!(
        s(m).checked_mul_duration_ratio(DurationRatio::new(s(m), t(1, u32::MAX)).unwrap()),
        Err(Overflow)
    );
    assert_eq!(
        t(m, 2).checked_mul_duration_ratio(DurationRatio::new(t(m, 3), t(m, 6)).unwrap()),
        Ok(s(m))
    );
    assert_eq!(
        t(m, 2).checked_mul_duration_ratio(DurationRatio::new(t(-m, 3), t(-m, 6)).unwrap()),
        Ok(s(m))
    );
}

#[test]
fn batch_transform_handles_cancelled_scales_and_overflow() {
    let one = s(1);
    let big = s(i64::MAX);
    let d = u32::MAX;

    assert_eq!(DurationRatio::new(one, T::ZERO), Err(DivisionByZero));
    let large_bias = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: t(0, d),
            target: s(i64::MAX),
        },
        DurationRatio::new(t(1, d - 1), one).unwrap(),
        OutputClock::new(TimeScale::new(d - 2).unwrap(), Floor),
    );
    assert_eq!(large_bias.map(t(1, d)), Err(Overflow));
    for (a, b, m, v) in [
        (s(0), s(0), s(0), one),
        (one, t(-1, 2), s(-3), s(7)),
        (one, big, big, t(1, d)),
        (t(1, d), t(i64::MAX, d - 1), t(i64::MAX, d - 2), one),
        (one, t(1, d - 1), big, one),
    ] {
        let op = TimeTransform::from_anchors_ratio(
            TimeAnchors {
                origin: a,
                target: b,
            },
            DurationRatio::new(m, v).unwrap(),
            OutputClock::from_hz(d, NearestEven).unwrap(),
        );
        let inputs = [a, one, big, t(i64::MIN, d), s(-5), s(0)];
        for (x, y) in inputs.into_iter().zip(op.map_many(inputs)) {
            assert_eq!(
                y,
                x.map_duration_ratio_to(
                    TimeAnchors {
                        origin: a,
                        target: b
                    },
                    DurationRatio::new(m, v).unwrap(),
                    OutputClock::from_hz(d, NearestEven).unwrap()
                )
            );
            if let Ok(t) = y {
                assert_eq!(t.ticks_per_second(), d);
            }
        }
    }
}

#[test]
fn long_frame_walk_matches_independent_seeks() {
    for (n, d, clock) in [
        (30000, 1001, 48000),
        (24000, 1001, 90000),
        (2, 1, 1),
        (60, 1, 1000),
    ] {
        let grid = FrameGrid::new(FrameRate::new(n, d).unwrap()).with_anchor(t(-1, 8), 5);
        for mode in [
            Floor,
            Ceil,
            NearestEven,
            NearestAway,
            TowardZero,
            AwayFromZero,
        ] {
            let mut cursor = grid
                .frames_from(
                    -5000,
                    OutputClock::new(TimeScale::new(clock).unwrap(), mode),
                )
                .unwrap();
            for index in -5000..=5000 {
                let at = cursor.next().unwrap().unwrap();
                let expected = grid
                    .frame_time(index)
                    .unwrap()
                    .rescale(OutputClock::new(TimeScale::new(clock).unwrap(), mode))
                    .unwrap();
                assert_eq!(
                    (at.ticks(), at.ticks_per_second()),
                    (expected.ticks(), clock)
                );
            }
        }
    }
}

#[test]
fn cursor_extremes_and_end_of_stream() {
    let m = i64::MAX;
    let d = u32::MAX;
    let g = FrameGrid::new(FrameRate::new(1, 1).unwrap()).with_anchor(s(m), 0);
    assert_eq!(
        g.frames_from(1, OutputClock::new(TimeScale::SECONDS, Floor))
            .unwrap_err(),
        Overflow
    );
    let mut c = g
        .frames_from(0, OutputClock::new(TimeScale::SECONDS, Floor))
        .unwrap();
    assert_eq!(c.next(), Some(Ok(s(m))));
    assert_eq!(c.next(), Some(Err(Overflow)));
    assert_eq!(c.next(), None);
    let mut c = FrameGrid::new(FrameRate::new(1, 1).unwrap())
        .with_anchor(s(i64::MIN), i64::MIN)
        .frames_from(m, OutputClock::from_hz(1, NearestEven).unwrap())
        .unwrap();
    assert_eq!(c.next(), Some(Ok(s(m))));
    assert_eq!(c.next(), None);
    let grid = FrameGrid::new(FrameRate::new(1, d).unwrap()).with_anchor(T::ZERO, i64::MIN);
    assert_eq!(
        grid.frames_from(m, OutputClock::new(TimeScale::new(d).unwrap(), Ceil))
            .unwrap_err(),
        Overflow
    );
    // The intermediate exact timestamp does not need to fit a public clock.
    let grid = FrameGrid::new(FrameRate::new(d - 1, 1).unwrap()).with_anchor(t(1, d), 0);
    assert_eq!(grid.frame_time(1), Err(Overflow));
    assert_eq!(
        grid.frames_from(1, OutputClock::new(TimeScale::new(d).unwrap(), Ceil))
            .unwrap()
            .next(),
        Some(Ok(t(3, d)))
    );
}

#[test]
fn snapping_does_not_require_a_representable_absolute_frame_number() {
    for first in [i64::MIN, i64::MAX] {
        let grid = FrameGrid::new(FrameRate::new(1, 1).unwrap()).with_anchor(T::ZERO, first);
        let sign = if first < 0 { -1 } else { 1 };
        let at = s(sign);
        assert_eq!(grid.frame_index(at), Err(Overflow));
        assert_eq!(grid.floor_to_frame(at), Ok(at));
        assert_eq!(grid.ceil_to_frame(at), Ok(at));
        assert_eq!(grid.round_to_frame(at), Ok(at));
        let half = t(sign, 2);
        assert_eq!(
            grid.round_to_frame(half),
            Ok(if first & 1 == 0 { T::ZERO } else { at })
        );
    }
    for rate in [30, u32::MAX] {
        let grid = FrameGrid::new(FrameRate::new(rate, 1).unwrap()).with_anchor(T::ZERO, 0);
        for x in [s(i64::MIN), s(i64::MAX)] {
            assert_eq!(grid.frame_index(x), Err(Overflow));
            assert_eq!(grid.round_to_frame(x), Ok(x));
        }
    }
    // The offset spans nearly 2^96 frames. Cancellation still gives an exact timestamp.
    let grid =
        FrameGrid::new(FrameRate::new(u32::MAX, 1).unwrap()).with_anchor(s(i64::MIN), i64::MAX);
    assert_eq!(grid.ceil_to_frame(s(i64::MAX)), Ok(s(i64::MAX)));
    let grid = FrameGrid::new(FrameRate::new(1, 1).unwrap()).with_anchor(t(1, 2), 0);
    assert_eq!(grid.ceil_to_frame(s(i64::MAX)), Err(Overflow));
}

#[test]
fn prepared_clocks_preserve_endpoints_and_rounding() {
    use exact_time::RoundedInterpolator;
    let a = T::ZERO;
    let b = t(480000, 48000);
    let first = t(300300, 30000);
    let last = t(1001, 30000);
    let interp = RoundedInterpolator::new(
        TimeSpan::from_bounds(a, b).unwrap(),
        OutputEndpoints {
            start: first,
            end: last,
        },
        OutputClock::new(TimeScale::HZ_90000, NearestAway),
    );

    assert_eq!(TimeSpan::from_bounds(b, a).unwrap_err(), InvalidBounds);
    let map = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: a,
            target: first,
        },
        DurationRatio::new(s(-3), s(2)).unwrap(),
        OutputClock::from_hz(90000, NearestEven).unwrap(),
    );
    let stamp = |x: T| (x.ticks(), x.ticks_per_second());
    let inputs = [a, t(1, 48000), t(3, 2), t(9000, 1001), b, s(11), s(-1)];
    let mut prepared = map;
    let mut segment = interp;
    for clock in [48000, 90000, 1, u32::MAX, 44100] {
        prepared = prepared.with_input_scale(TimeScale::new(clock).unwrap());
        segment = segment.with_input_scale(TimeScale::new(clock).unwrap());
        for (x, y) in inputs.into_iter().zip(segment.interpolate_many(inputs)) {
            assert_eq!(
                y.map(stamp),
                x.interpolate_to(
                    TimeSpan::from_bounds(a, b).unwrap(),
                    OutputEndpoints {
                        start: first,
                        end: last
                    },
                    OutputClock::new(TimeScale::HZ_90000, NearestAway)
                )
                .map(stamp)
            );
            assert_eq!(
                prepared.map(x).map(stamp),
                x.map_duration_ratio_to(
                    TimeAnchors {
                        origin: a,
                        target: first
                    },
                    DurationRatio::new(s(-3), s(2)).unwrap(),
                    OutputClock::from_hz(90000, NearestEven).unwrap()
                )
                .map(stamp)
            );
        }
    }
    let d = u32::MAX;
    let huge = RoundedInterpolator::new(
        TimeSpan::from_bounds(t(i64::MIN, d), t(i64::MAX, d - 1)).unwrap(),
        OutputEndpoints {
            start: t(i64::MAX, d - 2),
            end: t(i64::MIN, d - 3),
        },
        OutputClock::new(TimeScale::new(1000).unwrap(), NearestAway),
    );
    assert_eq!(
        huge.interpolate(a),
        a.interpolate_to(
            TimeSpan::from_bounds(t(i64::MIN, d), t(i64::MAX, d - 1)).unwrap(),
            OutputEndpoints {
                start: t(i64::MAX, d - 2),
                end: t(i64::MIN, d - 3)
            },
            OutputClock::new(TimeScale::new(1000).unwrap(), NearestAway)
        )
    );
    let extreme = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: a,
            target: a,
        },
        DurationRatio::new(s(i64::MAX), s(1)).unwrap(),
        OutputClock::new(TimeScale::new(d).unwrap(), Floor),
    );
    assert_eq!(extreme.map(s(i64::MAX)), Err(Overflow));
}

#[test]
fn fused_range_lengths_survive_large_intermediate_sums() {
    let m = i64::MAX;
    let outer = R::from_duration(t(m - 10, 3), t(20, 3)).unwrap();
    let inner = R::from_duration(t(m - 8, 3), t(5, 3)).unwrap();
    let pieces = outer.difference(inner).unwrap();
    let mut it = pieces.into_iter();
    let (Some(left), Some(right)) = (it.next(), it.next()) else {
        panic!("two pieces expected")
    };
    assert_eq!(left.duration(), t(2, 3));
    assert_eq!(right.duration(), t(13, 3));
    assert_eq!(outer.intersection(right).unwrap(), Some(right));
    assert_eq!(
        left.union(inner).unwrap().unwrap().union(right),
        Ok(Some(outer))
    );
    let (l, r) = outer.split_at(t(m, 3)).unwrap();
    assert_eq!((l.duration(), r.duration()), (t(10, 3), t(10, 3)));
}

#[test]
fn mixed_clocks_and_unrepresentable_interval_endpoints() {
    assert_eq!(
        t(1, 7).checked_mul_duration_ratio(DurationRatio::new(t(3, 5), t(4, 5)).unwrap()),
        Ok(t(3, 28))
    );
    assert_eq!(
        t(2, 3).checked_mul_duration_ratio(DurationRatio::new(t(5, 7), t(-11, 13)).unwrap()),
        Ok(t(-130, 231))
    );
    let m = i64::MAX;
    let outer = R::from_duration(s(m - 1), s(5)).unwrap();
    let (_, tail) = outer.split_at(t(m, 1)).unwrap();
    assert_eq!(tail.duration(), s(4));
    let mixed = R::from_duration(s(m - 1), t(10, 2)).unwrap();
    assert_eq!(mixed.split_at(s(m)).unwrap().1, tail);
    let hole = R::from_duration(s(m), s(2)).unwrap();
    assert_eq!(outer.difference(hole), Err(Overflow));
    let varied = R::from_duration(s(1), t(1, 2)).unwrap();
    let r = R::from_duration(s(0), s(4)).unwrap();
    let pieces = r.difference(varied).unwrap();
    assert_eq!(pieces.into_iter().nth(1).unwrap().duration(), t(5, 2));
    let reverse = ExactInterpolator::new(
        TimeSpan::from_bounds(s(m - 2), s(m)).unwrap(),
        OutputEndpoints {
            start: t(0, 4),
            end: s(m),
        },
    );
    assert_eq!(reverse.interpolate(s(m - 1)), Ok(t(m, 2)));
    let d = u32::MAX;
    for (start, first) in [(t(0, 2), t(0, d)), (s(0), t(1, 2))] {
        let last = t(1, d);
        let interp = ExactInterpolator::new(
            TimeSpan::from_bounds(start, s(m)).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
        )
        .with_input_scale(TimeScale::new(d).unwrap());
        let mid = t(m, 2);
        assert_eq!(
            interp.interpolate(mid),
            mid.interpolate_exact(
                TimeSpan::from_bounds(start, s(m)).unwrap(),
                OutputEndpoints {
                    start: first,
                    end: last
                }
            )
        );
    }
}

#[test]
fn wide_interpolation_coefficients_and_mixed_input_fallbacks() {
    let m = i64::MAX;
    let d = u32::MAX;
    assert_eq!(
        t(i64::MIN, 3).map_exact(
            TimeAnchors {
                origin: t(0, d),
                target: t(0, d - 2)
            },
            TimeRatio::new(-6, 1).unwrap()
        ),
        Err(Overflow)
    );
    let start = s(-m);
    let end = s(m);
    for (first, last) in [(t(m, 2), t(m - 1, 2)), (s(1), s(-m))] {
        let segment = ExactInterpolator::new(
            TimeSpan::from_bounds(start, end).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
        );
        for x in [t(1, d), s(0), s(2)] {
            assert_eq!(
                segment.interpolate(x),
                x.interpolate_exact(
                    TimeSpan::from_bounds(start, end).unwrap(),
                    OutputEndpoints {
                        start: first,
                        end: last
                    }
                )
            );
        }
    }
}

#[test]
fn explicit_mapping_fast_path_matches_independent_ticks() {
    let d = u32::MAX;
    let one = s(1);
    let factor = t(1000, 1001);
    for origin in [T::ZERO, t(0, 48000)] {
        let result = t(48048, 48000)
            .map_duration_ratio_to(
                TimeAnchors {
                    origin,
                    target: t(-1, 3),
                },
                DurationRatio::new(factor, one).unwrap(),
                OutputClock::from_hz(90000, NearestEven).unwrap(),
            )
            .unwrap();
        assert_eq!((result.ticks(), result.ticks_per_second()), (60000, 90000));
    }
    let max = t(i64::MAX, d);
    let min = t(i64::MIN, d);
    assert_eq!(
        max.map_duration_ratio_to(
            TimeAnchors {
                origin: min,
                target: max
            },
            DurationRatio::new(max, one).unwrap(),
            OutputClock::new(TimeScale::new(d).unwrap(), Ceil)
        ),
        Err(Overflow)
    );
    let rate = t(i64::MAX, d - 1);
    assert_eq!(
        max.map_duration_ratio_to(
            TimeAnchors {
                origin: max,
                target: T::ZERO
            },
            DurationRatio::new(rate, min).unwrap(),
            OutputClock::from_hz(d, NearestEven).unwrap()
        ),
        Ok(T::ZERO)
    );
}
