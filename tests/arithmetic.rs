use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{MediaTime as T, OutputClock, Rounding::*, TimeRatio, TimeScale, TimeSpan};

fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}

#[test]
fn signed_rate_limits() {
    assert_eq!(
        TimeRatio::from_f32(i64::MIN as f32).unwrap(),
        TimeRatio::new(i64::MIN, 1).unwrap()
    );
    assert!(TimeRatio::from_f32(-(i64::MIN as f32)).is_err());
}

#[test]
fn rounding_agrees_across_clocks_and_negative_divisors() {
    let modes = [
        Floor,
        Ceil,
        TowardZero,
        AwayFromZero,
        NearestAway,
        NearestEven,
    ];
    for (ticks, expected) in [
        (-5, [-3, -2, -2, -3, -3, -2]),
        (-3, [-2, -1, -1, -2, -2, -2]),
        (3, [1, 2, 1, 2, 2, 2]),
        (5, [2, 3, 2, 3, 3, 2]),
        (-4, [-2; 6]),
        (0, [0; 6]),
    ] {
        let x = t(ticks, 2);
        let rate = t(i64::MIN, u32::MAX);
        for (mode, want) in modes.into_iter().zip(expected) {
            assert_eq!(
                x.rescale(OutputClock::new(TimeScale::SECONDS, mode))
                    .unwrap()
                    .ticks(),
                want
            );
            assert_eq!(
                x.checked_add_to(T::ZERO, OutputClock::new(TimeScale::SECONDS, mode))
                    .unwrap()
                    .ticks(),
                want
            );
            let y = x
                .map_duration_ratio_to(
                    TimeAnchors {
                        origin: t(0, u32::MAX),
                        target: t(0, u32::MAX),
                    },
                    DurationRatio::new(rate, rate).unwrap(),
                    OutputClock::new(TimeScale::SECONDS, mode),
                )
                .unwrap();
            assert_eq!((y.ticks(), y.ticks_per_second()), (want, 1));
        }
    }
}

#[test]
fn full_width_intermediates_cancel_before_narrowing() {
    let d = u32::MAX;
    let lo = t(i64::MIN, d);
    let hi = t(i64::MAX, d);
    for x in [hi, lo, t(0, d), t(17, d)] {
        let y = x
            .map_duration_ratio_to(
                TimeAnchors {
                    origin: lo,
                    target: lo,
                },
                DurationRatio::new(lo, lo).unwrap(),
                OutputClock::from_hz(d, NearestEven).unwrap(),
            )
            .unwrap();
        assert_eq!((y.ticks(), y.ticks_per_second()), (x.ticks(), d));
        assert_eq!(
            x.interpolate_exact(
                TimeSpan::from_bounds(lo, hi).unwrap(),
                OutputEndpoints { start: lo, end: hi }
            )
            .unwrap(),
            x
        );
    }
    assert!(
        hi.map_duration_ratio_to(
            TimeAnchors {
                origin: lo,
                target: hi
            },
            DurationRatio::new(lo, lo).unwrap(),
            OutputClock::new(TimeScale::new(d).unwrap(), Floor)
        )
        .is_err()
    );
    assert!(
        hi.checked_add_to(hi, OutputClock::new(TimeScale::new(d).unwrap(), Floor))
            .is_err()
    );
    assert_eq!(
        lo.checked_add_to(hi, OutputClock::new(TimeScale::new(d).unwrap(), Floor))
            .unwrap(),
        t(-1, d)
    );
}

#[test]
fn interpolation_retains_exact_values_and_rounds_negative_ties_away() {
    let d = u32::MAX;
    let x = t(1, 2);
    // 3 divides u32::MAX, so the exact midpoint still fits.
    assert_eq!(
        x.interpolate_exact(
            TimeSpan::from_bounds(T::ZERO, t(1, 1)).unwrap(),
            OutputEndpoints {
                start: t(-1, d),
                end: t(-2, d)
            }
        )
        .unwrap(),
        t(-1, 2 * (d / 3))
    );
    let d = d - 1;
    let first = t(-1, d);
    let last = t(-2, d);
    assert_eq!(
        x.interpolate_to(
            TimeSpan::from_bounds(T::ZERO, t(1, 1)).unwrap(),
            OutputEndpoints {
                start: first,
                end: last
            },
            OutputClock::new(TimeScale::new(d).unwrap(), NearestAway)
        )
        .unwrap(),
        last
    );
    assert_eq!(
        x.interpolate_to(
            TimeSpan::from_bounds(T::ZERO, t(1, 1)).unwrap(),
            OutputEndpoints {
                start: first,
                end: last
            },
            OutputClock::new(TimeScale::SECONDS, NearestAway)
        )
        .unwrap(),
        T::ZERO
    );
}
