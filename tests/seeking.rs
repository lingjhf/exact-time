use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    FrameGrid, FrameRate, MediaTime as T, OutputClock, RoundedInterpolator as Segment,
    Rounding::{self, *},
    TimeError::Overflow,
    TimeScale, TimeSpan, TimeTransform,
};
const MODES: [Rounding; 6] = [
    Floor,
    Ceil,
    TowardZero,
    AwayFromZero,
    NearestAway,
    NearestEven,
];
fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}
fn s(n: i64) -> T {
    t(n, 1)
}

#[test]
fn seek_matches_sequential_for_both_storage_paths() {
    let d = u32::MAX;
    for mode in MODES {
        for (a, b, f, l, clock, scale, wide) in [
            (s(-10), s(10), s(53), s(-7), 100, 3, false),
            (s(-10), s(10), s(i64::MIN), s(i64::MAX), 100, d, false),
            (
                t(i64::MIN, d),
                t(i64::MAX, d - 1),
                t(i64::MAX, d - 2),
                t(i64::MIN, d - 3),
                d - 4,
                d - 5,
                true,
            ),
        ] {
            let seg = Segment::new(
                TimeSpan::from_bounds(a, b).unwrap(),
                OutputEndpoints { start: f, end: l },
                OutputClock::new(TimeScale::new(scale).unwrap(), mode),
            );
            for step in [-3, 0, 3] {
                let cursor = seg
                    .sample_ticks(TimeScale::new(clock).unwrap(), -step * 250, step, 501)
                    .unwrap();
                let all: Vec<_> = cursor.clone().collect();
                assert_eq!(cursor.clone().count(), all.len());
                assert_eq!(cursor.clone().last(), all.last().copied());
                for k in [0, 1, 27, 249, 250, 499, 500, 501, usize::MAX] {
                    let mut c = cursor.clone();
                    assert_eq!(c.nth(k), all.get(k).copied());
                    assert_eq!(c.next(), all.get(k.saturating_add(1)).copied());
                    assert_eq!(
                        c.skip_samples(usize::MAX),
                        501usize.saturating_sub(k.saturating_add(2))
                    );
                    assert_eq!(c.next(), None);
                    match cursor.clone().try_into_compact() {
                        Ok(mut compact) => {
                            assert!(!wide);
                            assert_eq!(compact.len(), 501);
                            assert_eq!(compact.clone().count(), 501);
                            assert_eq!(compact.clone().last(), all.last().copied());
                            assert_eq!(compact.nth(k), all.get(k).copied());
                            assert_eq!(compact.next(), all.get(k.saturating_add(1)).copied());
                        }
                        Err(mut large) => {
                            assert!(wide);
                            assert_eq!(large.skip_samples(k), k.min(501));
                            assert_eq!(large.next(), all.get(k).copied());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn frame_seek_respects_index_and_first_error() {
    for mode in MODES {
        for origin in [s(i64::MAX - 3), t(-7, 2), t(i64::MIN, 3)] {
            for (num, den) in [(2, 1), (7, 3), (1, 5), (u32::MAX, 1), (1, u32::MAX)] {
                let start = i64::MAX - 24;
                let grid =
                    FrameGrid::new(FrameRate::new(num, den).unwrap()).with_anchor(origin, start);
                let c = grid
                    .frames_from(start, OutputClock::new(TimeScale::SECONDS, mode))
                    .unwrap();
                let mut walk = c.clone();
                let mut all = Vec::new();
                for v in walk.by_ref() {
                    all.push(v);
                    assert!(all.len() <= 25);
                }
                assert_eq!(c.remaining_frames(), all.len() as u128);
                assert_eq!(c.try_len(), Ok(all.len()));
                assert_eq!(c.clone().count(), all.len());
                assert_eq!(c.clone().last(), all.last().copied());
                assert_eq!(walk.last(), None);
                for k in 0..=26 {
                    let mut copy = c.clone();
                    assert_eq!(copy.nth(k), all.get(k).copied());
                    assert_eq!(copy.next(), all.get(k + 1).copied());
                    assert_eq!(
                        copy.remaining_frames(),
                        all.len().saturating_sub(k + 2) as u128
                    );
                }
            }
        }
    }
    let c = FrameGrid::new(FrameRate::new(1, 1).unwrap())
        .with_anchor(s(i64::MAX - 1), 0)
        .frames_from(0, OutputClock::new(TimeScale::SECONDS, Floor))
        .unwrap();
    assert_eq!(c.clone().nth(2), Some(Err(Overflow)));
    assert_eq!(c.clone().nth(3), None);
    assert_eq!(c.last(), Some(Err(Overflow)));
}

#[test]
fn full_frame_domain_and_empty_samples() {
    let mut c = FrameGrid::new(FrameRate::new(1, 1).unwrap())
        .with_anchor(s(0), 0)
        .frames_from(
            i64::MIN,
            OutputClock::from_hz(1, Rounding::NearestEven).unwrap(),
        )
        .unwrap();
    assert_eq!(c.remaining_frames(), 1u128 << 64);
    assert_eq!(c.try_len(), Err(Overflow));
    assert_eq!(c.size_hint(), (usize::MAX, None));
    assert_eq!(c.clone().last(), Some(Ok(s(i64::MAX))));
    assert_eq!(c.skip_frames(usize::MAX), usize::MAX);
    if usize::BITS == 64 {
        assert_eq!(c.next(), Some(Ok(s(i64::MAX))));
        assert_eq!(c.next(), None);
    }
    let seg = Segment::new(
        TimeSpan::from_bounds(s(0), s(1)).unwrap(),
        OutputEndpoints {
            start: s(0),
            end: s(1),
        },
        OutputClock::new(TimeScale::SECONDS, Floor),
    );
    let empty = seg.sample_ticks(TimeScale::SECONDS, 0, 0, 0).unwrap();
    assert_eq!(empty.clone().last(), None);
    assert_eq!(empty.try_into_compact().unwrap().last(), None);
}

#[cfg(target_pointer_width = "64")]
#[test]
fn full_width_jump_with_fractional_carry() {
    let d = u32::MAX;
    let a = t(i64::MIN, d);
    let b = t(i64::MAX, d - 1);
    let f = t(i64::MAX, d - 2);
    let l = t(i64::MIN, d - 3);
    let seg = Segment::new(
        TimeSpan::from_bounds(a, b).unwrap(),
        OutputEndpoints { start: f, end: l },
        OutputClock::from_hz(d - 4, Rounding::NearestEven).unwrap(),
    );
    let mut cursor = seg
        .sample_ticks(a.scale(), a.ticks(), 1, usize::MAX)
        .unwrap();
    assert_eq!(cursor.skip_samples(1 << 63), 1 << 63);
    assert_eq!(cursor.next(), Some(seg.interpolate(T::ZERO)));
    assert_eq!(cursor.last(), Some(seg.interpolate(t(i64::MAX - 1, d))));
}

#[test]
fn mixed_clock_cursor_reduces_before_widening() {
    assert!(std::mem::size_of::<exact_time::SampleCursor>() <= 128);
    let ns = 1_000_000_000;
    let end = t(480001, 48000);
    let last = t(1000000001, ns);
    for mode in MODES {
        let seg = Segment::new(
            TimeSpan::from_bounds(s(0), end).unwrap(),
            OutputEndpoints {
                start: s(0),
                end: last,
            },
            OutputClock::new(TimeScale::HZ_44100, mode),
        );
        let manual = seg.with_input_scale(TimeScale::new(ns).unwrap());
        for (start, step) in [(0, 10000), (10_000_000_000, -10000)] {
            let mut compact = seg
                .sample_ticks(TimeScale::new(ns).unwrap(), start, step, 1000001)
                .unwrap()
                .try_into_compact()
                .unwrap();
            for skip in [0, 12, 479999, 500000] {
                let i = 1000001 - compact.len() + skip;
                let x = t(start + i as i64 * step, ns);
                let want = x.interpolate_to(
                    TimeSpan::from_bounds(s(0), end).unwrap(),
                    OutputEndpoints {
                        start: s(0),
                        end: last,
                    },
                    OutputClock::new(TimeScale::HZ_44100, mode),
                );
                assert_eq!(manual.interpolate(x), want);
                assert_eq!(compact.nth(skip), Some(want));
            }
        }
    }
}

#[test]
fn bound_tick_batches_preserve_results_and_errors() {
    use exact_time::TimeTransform;
    let d = u32::MAX;
    let clock = 1_000_000_000;
    for mode in MODES {
        let a = t(1, 48000);
        let b = t(1, 30000);
        let end = t(480001, 48000);
        let last = t(1000000001, clock);
        let seg = Segment::new(
            TimeSpan::from_bounds(a, end).unwrap(),
            OutputEndpoints {
                start: b,
                end: last,
            },
            OutputClock::new(TimeScale::HZ_44100, mode),
        );
        for (m, v) in [
            (t(1000, 1001), s(1)),
            (t(1, d), s(-(1 << 35))),
            (s(i64::MIN), s(-1)),
        ] {
            let map = TimeTransform::from_anchors_ratio(
                TimeAnchors {
                    origin: a,
                    target: b,
                },
                DurationRatio::new(m, v).unwrap(),
                OutputClock::new(TimeScale::HZ_44100, mode),
            );
            for len in [0, 1, 31, 32, 33, 1024] {
                let input = (0..len).map(|i| i * 11000000 - 3);
                let mapped = map.map_ticks(TimeScale::new(clock).unwrap(), input.clone());
                let samples = seg.interpolate_ticks(TimeScale::new(clock).unwrap(), input.clone());
                for (n, (value, sample)) in input.zip(mapped.zip(samples)) {
                    let x = t(n, clock);
                    assert_eq!(
                        value,
                        x.map_duration_ratio_to(
                            TimeAnchors {
                                origin: a,
                                target: b
                            },
                            DurationRatio::new(m, v).unwrap(),
                            OutputClock::new(TimeScale::HZ_44100, mode)
                        )
                        .map(T::ticks)
                    );
                    assert_eq!(
                        sample,
                        x.interpolate_to(
                            TimeSpan::from_bounds(a, end).unwrap(),
                            OutputEndpoints {
                                start: b,
                                end: last
                            },
                            OutputClock::new(TimeScale::HZ_44100, mode)
                        )
                        .map(T::ticks)
                    );
                }
            }
        }
    }
}

#[test]
fn stride_can_reduce_a_wide_denominator() {
    let seg = Segment::new(
        TimeSpan::from_bounds(s(0), s(1 << 34)).unwrap(),
        OutputEndpoints {
            start: s(0),
            end: t(1, 1 << 31),
        },
        OutputClock::new(TimeScale::SECONDS, Ceil),
    );
    let mut compact = seg
        .sample_ticks(TimeScale::SECONDS, 0, 4, 5)
        .unwrap()
        .try_into_compact()
        .unwrap();
    let mut wide = seg
        .sample_ticks(TimeScale::SECONDS, 0, 1, 17)
        .unwrap()
        .try_into_compact()
        .unwrap_err();
    assert_eq!(compact.next(), Some(Ok(s(0))));
    assert_eq!(compact.last(), Some(Ok(s(1))));
    assert_eq!(wide.next(), Some(Ok(s(0))));
    assert_eq!(wide.last(), Some(Ok(s(1))));
}

#[test]
fn unrepresentable_bias_falls_back_without_losing_cancellation() {
    let max = s(i64::MAX);
    let map = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: max,
            target: s(7),
        },
        DurationRatio::new(max, t(1, u32::MAX)).unwrap(),
        OutputClock::from_hz(1, Rounding::NearestEven).unwrap(),
    );
    assert_eq!(map.map(max), Ok(s(7)));
    let mut values = map.map_ticks(TimeScale::SECONDS, i64::MAX - 40..=i64::MAX);
    assert_eq!(values.next(), Some(Err(Overflow)));
    assert_eq!(values.last(), Some(Ok(7)));
}

// Independent of the cursor's closed-form count: locate the first
// unrepresentable frame by probing fresh cursors on the index domain.
#[test]
fn frame_horizon_matches_binary_search() {
    let mut seed = 0x5d89_a9fd_38c6_4a72u64;
    let mut word = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..4096 {
        let mode = MODES[i % 6];
        let first = word() as i64;
        let scale = (word() as u32).max(1);
        let origin = t(word() as i64, scale);
        let grid =
            FrameGrid::new(FrameRate::new((word() as u32).max(1), (word() as u32).max(1)).unwrap())
                .with_anchor(origin, first);
        let cursor = grid
            .frames_from(
                first,
                OutputClock::new(TimeScale::new(scale).unwrap(), mode),
            )
            .unwrap();
        let mut lo = i128::from(first);
        let mut hi = i128::from(i64::MAX) + 1;
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if grid
                .frames_from(
                    mid as i64,
                    OutputClock::new(TimeScale::new(scale).unwrap(), mode),
                )
                .is_ok()
            {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let terminal = hi.min(i128::from(i64::MAX));
        let count = (terminal - i128::from(first)) as u128 + 1;
        assert_eq!(cursor.remaining_frames(), count);
        let at = |index: i64| {
            grid.frames_from(
                index,
                OutputClock::new(TimeScale::new(scale).unwrap(), mode),
            )
            .and_then(|mut c| c.next().unwrap())
        };
        assert_eq!(cursor.clone().last(), Some(at(terminal as i64)));
        let k = word() as usize;
        let target = i128::from(first) + k as i128;
        assert_eq!(
            cursor.clone().nth(k),
            (target <= terminal).then(|| at(target as i64))
        );
        assert_eq!(
            cursor.try_len(),
            usize::try_from(count).map_err(|_| Overflow)
        );
    }
}
