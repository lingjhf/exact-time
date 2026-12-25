use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    ExactInterpolator, MediaTime as T, OutputClock, RoundedInterpolator as Segment, Rounding::*,
    TimeError::*, TimeScale, TimeSpan, TimeTransform,
};

fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}
fn s(n: i64) -> T {
    t(n, 1)
}
fn stamp(x: T) -> (i64, u32) {
    (x.ticks(), x.ticks_per_second())
}

#[test]
fn exact_clock_identity_and_precision_boundary() {
    let a = s(0);
    let b = t(480000, 48000);
    for (first, last) in [(s(1), t(2, 2)), (t(0, 4), t(0, 9))] {
        let seg = ExactInterpolator::new(
            TimeSpan::from_bounds(a, b).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
        );
        for (x, y) in [(a, first), (s(1), first), (s(10), last)] {
            assert_eq!(seg.interpolate(x).map(stamp), Ok(stamp(y)));
            assert_eq!(
                x.interpolate_exact(
                    TimeSpan::from_bounds(a, b).unwrap(),
                    OutputEndpoints {
                        start: first,
                        end: last
                    }
                )
                .map(stamp),
                Ok(stamp(y))
            );
        }
    }
    let l = t(48001, 48000);
    let seg = ExactInterpolator::new(
        TimeSpan::from_bounds(a, b).unwrap(),
        OutputEndpoints { start: a, end: l },
    );
    for (i, want) in [(12, Ok(t(48001, 1920000000))), (13, Err(Overflow))] {
        let x = t(i, 48000);
        assert_eq!(seg.interpolate(x), want);
        assert_eq!(
            x.interpolate_exact(
                TimeSpan::from_bounds(a, b).unwrap(),
                OutputEndpoints { start: a, end: l }
            ),
            want
        );
    }
}

#[test]
fn full_audio_span_is_monotone_without_drift() {
    let a = t(0, 48000);
    let b = t(480000, 48000);
    let l = t(48001, 48000);
    for (first, last) in [(a, l), (l, a)] {
        let seg = Segment::new(
            TimeSpan::from_bounds(a, b).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
            OutputClock::new(TimeScale::HZ_48000, NearestAway),
        );
        let mut cursor = seg.sample_ticks(a.scale(), a.ticks(), 1, 480001).unwrap();
        let mut prev = first;
        for (i, tick) in seg
            .interpolate_ticks(TimeScale::HZ_48000, 0..=480000)
            .enumerate()
        {
            let i = i as i64;
            let k = if first == a { i } else { 480000 - i };
            let expected = (k * 48001 + 240000) / 480000;
            assert_eq!(tick, Ok(expected));
            let y = cursor.next().unwrap().unwrap();
            assert_eq!(stamp(y), (expected, 48000));
            assert_eq!(
                t(i, 48000)
                    .interpolate_to(
                        TimeSpan::from_bounds(a, b).unwrap(),
                        OutputEndpoints {
                            start: first,
                            end: last
                        },
                        OutputClock::new(TimeScale::HZ_48000, NearestAway)
                    )
                    .map(stamp),
                Ok(stamp(y))
            );
            assert!(if first == a { y >= prev } else { y <= prev });
            prev = y;
        }
        assert_eq!(cursor.len(), 0);
        assert_eq!(cursor.next(), None);
    }
}

#[test]
fn signed_steps_ties_crossings_and_wide_denominators() {
    let d = u32::MAX;
    for mode in [
        Floor,
        Ceil,
        TowardZero,
        AwayFromZero,
        NearestEven,
        NearestAway,
    ] {
        for (a, b, f, l, clock, out) in [
            (s(-3), s(3), s(-3), s(3), 2, 1),
            (s(-3), s(3), s(3), s(-3), 2, 1),
            (s(-3), s(3), t(-2, 3), t(-4, 6), 2, 5),
            (
                t(i64::MIN, d),
                t(i64::MAX, d - 1),
                t(i64::MAX, d - 2),
                t(i64::MIN, d - 3),
                d - 4,
                d - 5,
            ),
            (s(-3), s(3), t(1, d), t(-1, d - 1), d, 1),
            (s(-3), s(3), s(i64::MIN), s(i64::MAX), 2, 3),
        ] {
            let seg = Segment::new(
                TimeSpan::from_bounds(a, b).unwrap(),
                OutputEndpoints { start: f, end: l },
                OutputClock::new(TimeScale::new(out).unwrap(), mode),
            );
            for (start, step, count) in [(-6, 1, 13), (6, -2, 7), (-1, 0, 3), (1, i64::MIN, 1)] {
                let mut cursor = seg
                    .sample_ticks(TimeScale::new(clock).unwrap(), start, step, count)
                    .unwrap();
                assert_eq!(cursor.len(), count);
                for i in 0..count {
                    let x = t(start + i as i64 * step, clock);
                    let expected = x
                        .interpolate_to(
                            TimeSpan::from_bounds(a, b).unwrap(),
                            OutputEndpoints { start: f, end: l },
                            OutputClock::new(TimeScale::new(out).unwrap(), mode),
                        )
                        .map(stamp);
                    assert_eq!(seg.interpolate(x).map(stamp), expected);
                    assert_eq!(cursor.next().unwrap().map(stamp), expected);
                }
                assert_eq!(cursor.next(), None);
            }
        }
    }
}

#[test]
fn shared_clocks_and_cursor_bounds() {
    let seg = Segment::new(
        TimeSpan::from_bounds(s(-1), s(1)).unwrap(),
        OutputEndpoints {
            start: s(1),
            end: s(-1),
        },
        OutputClock::from_hz(3, NearestEven).unwrap(),
    );
    let map = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: s(0),
            target: s(0),
        },
        DurationRatio::new(s(-1), s(1)).unwrap(),
        OutputClock::from_hz(3, NearestEven).unwrap(),
    );
    for (i, (a, b)) in seg
        .interpolate_ticks(TimeScale::new(2).unwrap(), -3..=3)
        .zip(map.map_ticks(TimeScale::new(2).unwrap(), -3..=3))
        .enumerate()
    {
        let x = t(i as i64 - 3, 2);
        assert_eq!(b, Ok((-x.as_secs_f64() * 3.).round_ties_even() as i64));
        assert_eq!(
            a,
            if i == 0 || i == 6 {
                Err(OutOfBounds)
            } else {
                b
            }
        );
    }
    assert_eq!(
        seg.sample_ticks(TimeScale::SECONDS, 5, 1, 0)
            .unwrap()
            .next(),
        None
    );
    assert_eq!(
        seg.sample_ticks(TimeScale::SECONDS, 0, -1, 3).unwrap_err(),
        OutOfBounds
    );
    assert_eq!(
        seg.sample_ticks(TimeScale::SECONDS, 0, 1, 3).unwrap_err(),
        OutOfBounds
    );
    assert_eq!(
        seg.sample_ticks(TimeScale::SECONDS, 1, i64::MAX, 2)
            .unwrap_err(),
        Overflow
    );
    assert_eq!(
        seg.sample_ticks(TimeScale::SECONDS, -1, i64::MIN, 2)
            .unwrap_err(),
        Overflow
    );
    assert!(std::mem::size_of::<Segment>() <= 128);
    assert!(std::mem::size_of::<TimeTransform>() <= 112);
}

#[test]
fn wide_zero_and_small_remainder_after_large_products() {
    let m = i64::MAX;
    assert_eq!(
        t(1, 2).interpolate_exact(
            TimeSpan::from_bounds(s(0), s(1)).unwrap(),
            OutputEndpoints {
                start: s(-m),
                end: s(m)
            }
        ),
        Ok(T::ZERO)
    );
    let seg = Segment::new(
        TimeSpan::from_bounds(s(0), s(m)).unwrap(),
        OutputEndpoints {
            start: s(-m),
            end: s(-m + 1),
        },
        OutputClock::from_hz(u32::MAX, NearestEven).unwrap(),
    );
    let mut cursor = seg.sample_ticks(TimeScale::SECONDS, 0, 1, 3).unwrap();
    for i in 0..3 {
        assert_eq!(cursor.next(), Some(Err(Overflow)));
        assert_eq!(seg.interpolate(s(i)), Err(Overflow));
    }
}

#[test]
fn negative_limit_is_checked_after_rounding() {
    let a = s(i64::MIN);
    let b = s(i64::MAX);
    for mode in [
        Ceil,
        TowardZero,
        NearestEven,
        NearestAway,
        Floor,
        AwayFromZero,
    ] {
        let x = t(-1, (1 << 24) - 1);
        let m = s(1 << 40);
        let d = s((1 << 48) + 1);
        let expected = if matches!(mode, Floor | AwayFromZero) {
            Err(Overflow)
        } else {
            Ok(a)
        };
        for z in [T::ZERO, t(0, (1 << 24) + 1)] {
            assert_eq!(
                x.map_duration_ratio_to(
                    TimeAnchors {
                        origin: z,
                        target: a
                    },
                    DurationRatio::new(m, d).unwrap(),
                    OutputClock::new(TimeScale::SECONDS, mode)
                ),
                expected
            );
            assert_eq!(
                TimeTransform::from_anchors_ratio(
                    TimeAnchors {
                        origin: z,
                        target: a
                    },
                    DurationRatio::new(m, d).unwrap(),
                    OutputClock::new(TimeScale::SECONDS, mode)
                )
                .map(x),
                expected
            );
        }
        let f = s(-(7 << 60));
        let x = s(i64::MAX - 2);
        let want = if matches!(mode, Ceil | TowardZero) {
            Ok((i64::MIN, 2))
        } else {
            Err(Overflow)
        };
        for l in [t(i64::MIN, 2), s(-(1 << 62))] {
            let seg = Segment::new(
                TimeSpan::from_bounds(a, b).unwrap(),
                OutputEndpoints { start: f, end: l },
                OutputClock::new(TimeScale::new(2).unwrap(), mode),
            );
            assert_eq!(
                x.interpolate_to(
                    TimeSpan::from_bounds(a, b).unwrap(),
                    OutputEndpoints { start: f, end: l },
                    OutputClock::new(TimeScale::new(2).unwrap(), mode)
                )
                .map(stamp),
                want
            );
            assert_eq!(seg.interpolate(x).map(stamp), want);
            assert_eq!(
                seg.sample_ticks(x.scale(), x.ticks(), 1, 2)
                    .unwrap()
                    .next()
                    .unwrap()
                    .map(stamp),
                want
            );
        }
    }
}

#[test]
fn equivalent_clocks_retry_compact_coefficients() {
    for clock in [1, 48000, u32::MAX] {
        let p = |n: i64| t(n * i64::from(clock), clock);
        let seg = Segment::new(
            TimeSpan::from_bounds(p(0), p(10)).unwrap(),
            OutputEndpoints {
                start: p(3600),
                end: p(3601),
            },
            OutputClock::from_hz(48000, NearestEven).unwrap(),
        )
        .with_input_scale(TimeScale::HZ_48000);
        let c = seg
            .sample_ticks(TimeScale::new(48000).unwrap(), 0, 1, 480001)
            .unwrap()
            .try_into_compact()
            .unwrap();
        assert_eq!(c.last().unwrap().map(stamp), Ok((3601 * 48000, 48000)));
        let exact = ExactInterpolator::new(
            TimeSpan::from_bounds(p(0), p(10)).unwrap(),
            OutputEndpoints {
                start: p(3600),
                end: p(3601),
            },
        );
        assert_eq!(exact.interpolate(s(10)).map(stamp), Ok(stamp(p(3601))));
        assert_eq!(exact.interpolate(s(5)), Ok(t(7201, 2)));
    }
    assert!(std::mem::size_of::<exact_time::CompactSampleCursor>() <= 80);
}

#[test]
fn wide_reduction_rejects_a_33_bit_clock() {
    // The exact result is (q+2)/(2q) with coprime numerator and denominator.
    let q = (1u32 << 31) + 1;
    let d = u32::MAX;
    let point = |n: i64| t(n * i64::from(d), d);
    let x = t(i64::from(q) + 2, q);
    assert_eq!(
        x.interpolate_exact(
            TimeSpan::from_bounds(point(0), point(2)).unwrap(),
            OutputEndpoints {
                start: point(0),
                end: point(1)
            }
        ),
        Err(Overflow)
    );
    assert_eq!(
        x.interpolate_to(
            TimeSpan::from_bounds(point(0), point(2)).unwrap(),
            OutputEndpoints {
                start: point(0),
                end: point(1)
            },
            OutputClock::from_hz(q, NearestEven).unwrap()
        ),
        Ok(t(1073741826, q))
    );
}
