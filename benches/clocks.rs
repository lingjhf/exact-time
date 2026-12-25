use exact_time::Rounding;
use exact_time::{DurationRatio, OutputEndpoints, SampleGrid, TimeAnchors};
use exact_time::{
    ExactInterpolator, FrameGrid, FrameRate, MediaTime as T, OutputClock, RoundedInterpolator,
    TimeRange as Range, TimeRatio, TimeScale, TimeSpan, TimeTransform,
};
use std::{hint::black_box, time::Instant};

fn measure<R>(name: &str, iterations: u32, mut f: impl FnMut() -> R) {
    // Warm up and adapt batch size so fast operations span multiple timer ticks.
    let mut iterations = iterations;
    loop {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(f());
        }
        if start.elapsed().as_millis() >= 10 || iterations >= 16_000_000 {
            break;
        }
        iterations *= 2;
    }
    let mut samples = [0.; 7];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(f());
        }
        *sample = start.elapsed().as_secs_f64() * 1e9 / f64::from(iterations);
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[3];
    println!("{name:22} {median:9.2} ns/op");
    if let Ok(path) = std::env::var("CLOCKS_BASELINE") {
        let data = std::fs::read_to_string(path).expect("read baseline");
        let reference = data
            .lines()
            .find_map(|line| {
                let (label, value) = line.split_once('=')?;
                (label == name).then(|| value.parse::<f64>().expect("numeric timing"))
            })
            .expect("benchmark missing from baseline");
        let change = (median / reference - 1.) * 100.;
        println!("  change {change:+.1}%");
        if let Ok(limit) = std::env::var("CLOCKS_MAX_REGRESSION_PCT") {
            assert!(
                change <= limit.parse::<f64>().expect("numeric percentage"),
                "{name} regressed by {change:.1}%"
            );
        }
    }
    if std::env::var_os("CLOCKS_SAVE").is_some() {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("target/clocks-baseline.txt")
            .unwrap();
        writeln!(file, "{name}={median}").unwrap();
    }
}

fn main() {
    if std::env::var_os("CLOCKS_SAVE").is_some() {
        assert!(
            std::env::var_os("CLOCKS_BASELINE").is_none(),
            "save and compare separately"
        );
        std::fs::create_dir_all("target").unwrap();
        std::fs::write("target/clocks-baseline.txt", "").unwrap();
    }
    let t = |n, d| T::from_raw_ticks(n, d).unwrap();
    let packet = exact_time::TimeBase::new(1001, 30000).unwrap();
    measure("packet rescale", 100000, || {
        black_box(packet)
            .rescale_ticks(
                black_box(-18001),
                TimeScale::HZ_90000.into(),
                Rounding::NearestEven,
            )
            .unwrap()
    });
    let mapping = exact_time::TimeMapping::IDENTITY;
    let phases = || {
        black_box(mapping)
            .phase_cursor(TimeScale::new(44100).unwrap(), TimeScale::HZ_48000, 0, 1024)
            .unwrap()
    };
    measure("phase setup", 10000, phases);
    let mut cursor = phases();
    measure("phase sample", 100000, || {
        let sample = cursor.next().unwrap_or_else(|| {
            cursor = phases();
            cursor.next().unwrap()
        });
        (sample.index(), sample.phase_f64())
    });
    let audio_clock = OutputClock::from_hz(48000, Rounding::NearestEven).unwrap();
    let pts_clock = OutputClock::from_hz(90000, Rounding::NearestEven).unwrap();
    let mixed_clock = OutputClock::from_hz(44100, Rounding::NearestEven).unwrap();
    let x = t(314159, 48000);
    let a = t(1, 48000);
    let b = t(480000, 48000);
    let first = t(1001, 30000);
    let last = t(300300, 30000);
    measure("rescale", 200000, || black_box(x).rescale(pts_clock));
    measure("add same clock", 200000, || {
        black_box(x).checked_add(black_box(a))
    });
    measure("add rescaled", 200000, || {
        black_box(x).checked_add_to(first, pts_clock)
    });
    measure("map", 50000, || {
        black_box(x).map_duration_ratio_to(
            TimeAnchors {
                origin: a,
                target: first,
            },
            DurationRatio::new(t(1, 1), t(1, 1)).unwrap(),
            pts_clock,
        )
    });
    let span = TimeSpan::from_bounds(a, b).unwrap();
    measure("interpolate", 50000, || {
        black_box(x).interpolate_to(
            span,
            OutputEndpoints {
                start: first,
                end: last,
            },
            pts_clock,
        )
    });
    let grid = FrameGrid::new(FrameRate::FPS_30000_1001).with_anchor(a, 1);

    measure("progress", 200000, || span.progress_clamped(black_box(x)));
    measure("frame seek", 200000, || grid.frame_index(black_box(x)));
    measure("frame snap", 50000, || grid.round_to_frame(black_box(x)));
    measure("seconds", 200000, || {
        T::from_secs_f64(black_box(1.2345), audio_clock)
    });
    let factor = t(1000, 1001);
    let speed = TimeRatio::new(1000, 1001).unwrap();
    measure("multiply to clock", 100000, || {
        black_box(x).checked_mul_to(black_box(speed), pts_clock)
    });
    let ratio = DurationRatio::new(x, b).unwrap();
    let tiny = t(1, u32::MAX);
    let wide = DurationRatio::new(T::MAX, tiny).unwrap();
    let near = DurationRatio::new(T::from_secs(i64::MAX - 1), tiny).unwrap();
    measure("wide rate comparison", 100000, || {
        black_box(wide).cmp(&black_box(near))
    });
    measure("wide rate to f64", 100000, || black_box(wide).as_f64());
    let anchors = TimeAnchors {
        origin: tiny,
        target: T::MAX,
    };
    measure("wide exact mapping", 10000, || {
        black_box(T::ZERO).map_duration_ratio_exact(anchors, black_box(wide))
    });
    measure("mul div to clock", 100000, || {
        black_box(x).checked_mul_duration_ratio_to(black_box(ratio), pts_clock)
    });
    measure("ratio", 10000, || {
        black_box(x).checked_mul_duration_ratio(
            DurationRatio::new(black_box(first), black_box(factor)).unwrap(),
        )
    });
    measure("ratio unity", 10000, || {
        black_box(x).checked_mul_duration_ratio(
            DurationRatio::new(black_box(first), black_box(first)).unwrap(),
        )
    });
    measure("near zero progress", 10000, || {
        TimeSpan::from_bounds(t(0, u32::MAX), t(i64::MAX, 1))
            .unwrap()
            .progress(black_box(t(1, u32::MAX)))
    });
    measure("variable speed", 10000, || {
        black_box(x).map_duration_ratio_to(
            TimeAnchors {
                origin: a,
                target: first,
            },
            DurationRatio::new(factor, t(1, 1)).unwrap(),
            pts_clock,
        )
    });
    measure("frame rescaled", 10000, || {
        grid.frame_time(black_box(314))
            .and_then(|x| x.rescale(audio_clock))
    });
    let transform = TimeTransform::from_anchors(
        TimeAnchors {
            origin: a,
            target: first,
        },
        speed,
        pts_clock,
    );
    measure("typed map", 10000, || {
        black_box(x).map_to(
            TimeAnchors {
                origin: a,
                target: first,
            },
            speed,
            pts_clock,
        )
    });
    measure("prepared map", 10000, || transform.map(black_box(x)));
    let mut cursor = grid.frames_from(314, audio_clock).unwrap();
    measure("frame cursor", 10000, || cursor.next());
    let zero = T::ZERO;
    let audio = FrameGrid::new(FrameRate::FPS_30000_1001).with_anchor(zero, 0);
    let clip = Range::from_duration(a, t(480001, 48000)).unwrap();
    let other = Range::from_duration(t(100, 48000), t(750000, 48000)).unwrap();
    measure("audio snap", 10000, || audio.round_to_frame(black_box(x)));
    measure("clip intersection", 10000, || {
        black_box(clip).intersection(black_box(other))
    });
    measure("clip union", 10000, || {
        black_box(clip).union(black_box(other))
    });
    measure("clip split", 10000, || {
        black_box(clip).split_at(black_box(x))
    });
    measure("clip difference", 10000, || {
        black_box(clip).difference(black_box(other))
    });
    measure("ratio same clock", 10000, || {
        black_box(x).checked_mul_duration_ratio(
            DurationRatio::new(black_box(t(7500, 48000)), black_box(t(6400, 48000))).unwrap(),
        )
    });
    let zero_map = TimeTransform::from_anchors(
        TimeAnchors {
            origin: zero,
            target: first,
        },
        speed,
        pts_clock,
    );
    measure("zero origin map", 10000, || zero_map.map(black_box(x)));
    measure("zero origin interp", 10000, || {
        black_box(x).interpolate_to(
            TimeSpan::from_bounds(zero, b).unwrap(),
            OutputEndpoints {
                start: first,
                end: last,
            },
            pts_clock,
        )
    });
    let bound = zero_map.with_input_scale(TimeScale::HZ_48000);
    measure("bound map", 10000, || bound.map(black_box(x)));
    let interp = RoundedInterpolator::new(
        TimeSpan::from_bounds(zero, b).unwrap(),
        OutputEndpoints {
            start: first,
            end: last,
        },
        pts_clock,
    );
    measure("prepared interp", 10000, || {
        interp.interpolate(black_box(x))
    });
    let exact = ExactInterpolator::new(
        TimeSpan::from_bounds(zero, b).unwrap(),
        OutputEndpoints {
            start: first,
            end: last,
        },
    );
    measure("prepared exact", 10000, || exact.interpolate(black_box(x)));
    let make_cursor = || {
        interp
            .sample_ticks(TimeScale::new(48000).unwrap(), 0, 1, 480001)
            .unwrap()
    };
    let mixed_grid = SampleGrid {
        start: t(1, 1001),
        step: t(1, 48000),
        count: 48000,
    };
    measure("mixed grid setup", 10000, || {
        interp.sample(black_box(mixed_grid)).unwrap()
    });
    let mut mixed_samples = interp.sample(mixed_grid).unwrap();
    measure("mixed grid cursor", 10000, || {
        mixed_samples.next().unwrap_or_else(|| {
            mixed_samples = interp.sample(mixed_grid).unwrap();
            mixed_samples.next().unwrap()
        })
    });
    let mut samples = make_cursor();
    measure("interpolation cursor", 10000, || {
        samples.next().unwrap_or_else(|| {
            samples = make_cursor();
            samples.next().unwrap()
        })
    });
    let initial = make_cursor();
    let compact = initial.clone().try_into_compact().unwrap();
    let frames = grid.frames_from(0, audio_clock).unwrap();
    measure("cursor nth 480000", 10000, || {
        black_box(initial.clone()).nth(black_box(480000))
    });
    measure("compact nth 480000", 10000, || {
        black_box(compact.clone()).nth(black_box(480000))
    });
    measure("frame nth 480000", 10000, || {
        black_box(frames.clone()).nth(black_box(480000))
    });
    measure("cursor count", 10000, || black_box(initial.clone()).count());
    measure("cursor last", 10000, || black_box(initial.clone()).last());
    let mut small = compact.clone();
    measure("compact cursor", 10000, || {
        small.next().unwrap_or_else(|| {
            small = compact.clone();
            small.next().unwrap()
        })
    });
    let large_clock = |v: i64| t(v * i64::from(u32::MAX), u32::MAX);
    let reduced = RoundedInterpolator::new(
        TimeSpan::from_bounds(large_clock(0), large_clock(10)).unwrap(),
        OutputEndpoints {
            start: large_clock(3600),
            end: large_clock(3601),
        },
        audio_clock,
    )
    .with_input_scale(TimeScale::HZ_48000);
    measure("reduced coefficients", 10000, || {
        reduced.interpolate(black_box(x))
    });
    let mut batch = interp.interpolate_ticks(TimeScale::HZ_48000, (0..480000).cycle());
    measure("interpolate ticks", 10000, || batch.next());
    let mut mapped = bound.map_ticks(TimeScale::HZ_48000, (0..480000).cycle());
    measure("map ticks", 10000, || mapped.next());
    let ns = 1_000_000_000;
    let mixed = RoundedInterpolator::new(
        TimeSpan::from_bounds(zero, t(480001, 48000)).unwrap(),
        OutputEndpoints {
            start: zero,
            end: t(1000000001, ns),
        },
        mixed_clock,
    );
    let mixed_map = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: a,
            target: t(1, 30000),
        },
        DurationRatio::new(factor, t(1, 1)).unwrap(),
        mixed_clock,
    );
    measure("mixed cursor init", 10000, || {
        black_box(mixed).sample_ticks(TimeScale::new(ns).unwrap(), 0, 10000, 1000001)
    });
    let mixed_cursor = mixed
        .sample_ticks(TimeScale::new(ns).unwrap(), 0, 10000, 1000001)
        .unwrap();
    measure("mixed cursor seek", 10000, || {
        black_box(mixed_cursor.clone()).nth(black_box(480000))
    });
    for n in [8, 1024] {
        measure(&format!("mixed map x{n}"), 1000, || {
            mixed_map
                .map_ticks(TimeScale::new(ns).unwrap(), 0..black_box(n))
                .map(Result::unwrap)
                .sum::<i64>()
        });
        measure(&format!("mixed interp x{n}"), 1000, || {
            mixed
                .interpolate_ticks(TimeScale::new(ns).unwrap(), 0..black_box(n))
                .map(Result::unwrap)
                .sum::<i64>()
        });
    }
    let large_map = TimeTransform::from_anchors_ratio(
        TimeAnchors {
            origin: large_clock(2000000000),
            target: large_clock(2000000001),
        },
        DurationRatio::new(t(6442450943, u32::MAX), t(1, 1)).unwrap(),
        audio_clock,
    )
    .with_input_scale(TimeScale::HZ_48000);
    measure("reduced mapping", 10000, || {
        large_map.map(black_box(t(2000000000 * 48000 + 9, 48000)))
    });
    let p = t(123456789, 4294967291);
    let q = t(1234567891, 4294967279);
    let r = t(2345678910, 4294967231);
    let s = t(-987654321, 4294967197);
    let u = t(1234567890, 4294967189);
    measure("wide map", 2000, || {
        black_box(q).map_duration_ratio_to(
            TimeAnchors {
                origin: p,
                target: s,
            },
            DurationRatio::new(r, u).unwrap(),
            pts_clock,
        )
    });
    measure("wide interpolate", 2000, || {
        black_box(q).interpolate_to(
            TimeSpan::from_bounds(p, r).unwrap(),
            OutputEndpoints { start: s, end: u },
            pts_clock,
        )
    });
    let big = RoundedInterpolator::new(
        TimeSpan::from_bounds(p, r).unwrap(),
        OutputEndpoints { start: s, end: u },
        pts_clock,
    );
    measure("prepared wide interp", 2000, || {
        big.interpolate(black_box(q))
    });
    let l = Range::from_duration(p, q).unwrap();
    let h = Range::from_duration(s, u).unwrap();
    measure("wide alignment", 2000, || {
        black_box(l).endpoints_within(h, r)
    });
}
