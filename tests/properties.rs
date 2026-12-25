use exact_time::{DurationRatio, OutputEndpoints, TimeAnchors};
use exact_time::{
    ExactInterpolator, FrameGrid, FrameRate, MediaTime as T, OutputClock, RoundedInterpolator,
    Rounding::{self, *},
    TimeRange as Range, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};

struct Inputs(u64);
impl Inputs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn integer(&mut self) -> i64 {
        (self.next() % 20001) as i64 - 10000
    }
}
fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}

// Independent signed floor/remainder oracle for the magnitude-based implementation.
fn rounded(n: i128, d: i128, mode: Rounding) -> i64 {
    let q = n.div_euclid(d);
    let r = n.rem_euclid(d);
    let up = r != 0
        && match mode {
            Floor => false,
            Ceil => true,
            TowardZero => n < 0,
            AwayFromZero => n > 0,
            NearestEven => 2 * r > d || (2 * r == d && q % 2 != 0),
            NearestCeil => 2 * r >= d,
            NearestAway => 2 * r > d || (2 * r == d && n > 0),
        };
    i64::try_from(q + i128::from(up)).unwrap()
}
#[test]
fn fifty_thousand_equivalent_clocks() {
    let mut rng = Inputs(0x9a5580114ace);
    for i in 0..50000 {
        let [x, a, b, m, mut v] = std::array::from_fn(|_| rng.integer());
        if v == 0 {
            v = 1;
        }
        let mode = [
            Floor,
            Ceil,
            TowardZero,
            AwayFromZero,
            NearestEven,
            NearestAway,
            NearestCeil,
        ][i % 7];
        let scale = (rng.next() % 100000 + 1) as u32;
        // Encode the same integers on large unrelated clocks to force wide products.
        let [xx, aa, bb, mm, vv] = [x, a, b, m, v].map(|n| {
            let d = rng.next() as u32 | (1 << 31);
            t(n * i64::from(d), d)
        });
        let expected = rounded(
            i128::from((b * v + (x - a) * m) * v.signum()) * i128::from(scale),
            i128::from(v.abs()),
            mode,
        );
        let mapped = xx
            .map_duration_ratio_to(
                TimeAnchors {
                    origin: aa,
                    target: bb,
                },
                DurationRatio::new(mm, vv).unwrap(),
                OutputClock::new(TimeScale::new(scale).unwrap(), mode),
            )
            .unwrap();
        assert_eq!(
            (mapped.ticks(), mapped.ticks_per_second()),
            (expected, scale)
        );
        let transform = TimeTransform::from_anchors_ratio(
            TimeAnchors {
                origin: aa,
                target: bb,
            },
            DurationRatio::new(mm, vv).unwrap(),
            OutputClock::new(TimeScale::new(scale).unwrap(), mode),
        );
        assert_eq!(transform.map(xx), Ok(mapped));
        let same_clock = t(x * i64::from(aa.ticks_per_second()), aa.ticks_per_second());
        assert_eq!(transform.map(same_clock), Ok(mapped));
        let mut points = [xx, aa, bb];
        points.sort();
        let [start, mid, end] = points;
        if start < end {
            let [l, c, r] = points.map(T::trunc_secs);
            let want = t((r - c) * m + (c - l) * v, (r - l) as u32);
            assert_eq!(
                mid.interpolate_exact(
                    TimeSpan::from_bounds(start, end).unwrap(),
                    OutputEndpoints { start: mm, end: vv }
                ),
                Ok(want)
            );
            let segment = ExactInterpolator::new(
                TimeSpan::from_bounds(start, end).unwrap(),
                OutputEndpoints { start: mm, end: vv },
            )
            .with_input_scale(TimeScale::new(mid.ticks_per_second()).unwrap());
            assert_eq!(segment.interpolate(mid), Ok(want));
            let fixed = RoundedInterpolator::new(
                TimeSpan::from_bounds(start, end).unwrap(),
                OutputEndpoints { start: mm, end: vv },
                OutputClock::new(TimeScale::new(scale).unwrap(), mode),
            );
            let tick = rounded(
                i128::from(want.ticks()) * i128::from(scale),
                i128::from(want.ticks_per_second()),
                mode,
            );
            assert_eq!(fixed.interpolate(mid), Ok(t(tick, scale)));
            assert_eq!(
                mid.interpolate_to(
                    TimeSpan::from_bounds(start, end).unwrap(),
                    OutputEndpoints { start: mm, end: vv },
                    OutputClock::new(TimeScale::new(scale).unwrap(), mode)
                ),
                Ok(t(tick, scale))
            );
            assert_eq!(
                t(c, 1).interpolate_exact(
                    TimeSpan::from_bounds(t(l, 1), t(r, 1)).unwrap(),
                    OutputEndpoints {
                        start: t(m, 1),
                        end: t(v, 1)
                    }
                ),
                Ok(want)
            );
        }
        let lhs = t(x, 37);
        let rhs = t(a, 53);
        let diff = lhs
            .checked_sub_to(rhs, OutputClock::new(TimeScale::new(scale).unwrap(), mode))
            .unwrap();
        assert_eq!(
            diff.ticks(),
            rounded(
                i128::from(x * 53 - a * 37) * i128::from(scale),
                37 * 53,
                mode
            )
        );
        assert_eq!(lhs.checked_add(rhs).unwrap().checked_sub(rhs), Ok(lhs));
    }
}

#[test]
fn frame_roundtrips_and_range_set_operations() {
    let mut rng = Inputs(0xbabecafe);
    for _ in 0..5000 {
        let grid = FrameGrid::new(FrameRate::FPS_30000_1001)
            .with_anchor(t(rng.integer(), 48000), rng.integer());
        let i = rng.integer();
        let frame = grid.frame_range(i).unwrap();
        assert_eq!(grid.frame_index(frame.start()), Ok(i));
        assert_eq!(frame.end(), grid.frame_time(i + 1));
        assert_eq!(grid.ceil_to_frame(frame.start()), Ok(frame.start()));
        let mut make = || {
            Range::from_duration(t(rng.integer() % 12, 3), t(rng.integer().abs() % 12, 5)).unwrap()
        };
        let a = make();
        let b = make();
        let intersection = a.intersection(b).unwrap();
        let pieces = a.difference(b).unwrap();
        let union = a.union(b).unwrap();
        assert_eq!(a.overlaps(b), intersection.is_some());
        for k in -20..=32 {
            let x = t(k, 5);
            let (l, r) = (a.contains(x), b.contains(x));
            assert_eq!(intersection.is_some_and(|p| p.contains(x)), l && r);
            assert_eq!(pieces.iter().any(|p| p.contains(x)), l && !r);
            if let Some(u) = union {
                assert_eq!(u.contains(x), l || r);
            }
        }
    }
}

#[test]
fn binary_rates_and_seconds_match_integer_oracle() {
    let mut rng = Inputs(0x3971fe00);
    for i in 0..50_000 {
        // 24 significant bits and at most 31 fractional bits: both the f32
        // input and its expected rational representation are exact.
        let n = (rng.next() as i32 >> 8) as i64;
        let d = 1u32 << (rng.next() % 32);
        let rate = n as f32 / d as f32;
        assert_eq!(TimeRatio::from_f32(rate), TimeRatio::new(n, d));
        let scale = rng.next() as u32 | 1;
        let mode = [
            Floor,
            Ceil,
            TowardZero,
            AwayFromZero,
            NearestEven,
            NearestAway,
            NearestCeil,
        ][i % 7];
        let expected = rounded(i128::from(n) * i128::from(scale), i128::from(d), mode);
        let converted = T::from_secs_f64(
            f64::from(rate),
            OutputClock::new(TimeScale::new(scale).unwrap(), mode),
        )
        .unwrap();
        assert_eq!(
            (converted.ticks(), converted.ticks_per_second()),
            (expected, scale)
        );
        assert_eq!(
            t(n, d).rescale(OutputClock::new(TimeScale::new(scale).unwrap(), mode)),
            Ok(converted)
        );
    }
}

#[test]
fn extreme_frame_anchors_match_signed_rational_reference() {
    let mut rng = Inputs(0xbafe230905);
    for i in 0..20_000 {
        let anchor = [i64::MAX, i64::MIN, i64::MAX - 1, i64::MIN + 1][i % 4];
        let (p, q) = [(1, 1), (30000, 1001), (24, 1), (60000, 1001)][i % 4];
        let origin = rng.integer();
        let sample = rng.integer();
        let grid = FrameGrid::new(FrameRate::new(p, q).unwrap()).with_anchor(t(origin, 37), anchor);
        let time = t(sample, 53);
        let num = i128::from(sample * 37 - origin * 53) * i128::from(p);
        let den = 37 * 53 * i128::from(q);
        let absolute = i128::from(anchor) * den + num;
        let floor = absolute.div_euclid(den);
        let remainder = absolute.rem_euclid(den);
        let ceil = floor + i128::from(remainder != 0);
        let nearest =
            floor + i128::from(2 * remainder > den || (2 * remainder == den && floor % 2 != 0));
        let at = |k: i128| {
            let offset = i64::try_from(k - i128::from(anchor)).unwrap();
            t(origin * i64::from(p) + offset * 37 * i64::from(q), 37 * p)
        };
        assert_eq!(grid.frame_index(time).ok(), i64::try_from(floor).ok());
        assert_eq!(grid.floor_to_frame(time), Ok(at(floor)));
        assert_eq!(grid.ceil_to_frame(time), Ok(at(ceil)));
        assert_eq!(grid.round_to_frame(time), Ok(at(nearest)));
    }
}
