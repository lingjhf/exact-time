use exact_time::{
    FrameGrid, FrameRate, MediaDuration as D, MediaTime as T, OutputClock,
    Rounding::*,
    TimeAnchors, TimeBase as B,
    TimeError::{self, *},
    TimeMapping as M, TimeRatio as R, TimeScale as S,
};
use std::num::NonZeroU32;
fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}
#[test]
fn rational_time_base_rounds_once() -> Result<(), TimeError> {
    let a = S::HZ_48000;
    let b = S::HZ_90000;
    let common = a.checked_common(b)?;
    assert_eq!(common.get(), 720000);
    assert!(common.is_multiple_of(a) && common.is_multiple_of(b));
    assert_eq!(a.checked_common(S::new(u32::MAX)?), Err(Overflow));
    assert_eq!(S::from(NonZeroU32::from(b)), b);
    assert_eq!(B::new(0, 1), Err(ZeroTimescale));
    assert_eq!(B::new(2, 2)?.time(i64::MAX)?, T::MAX);
    let base = B::new(1001, 30000)?;
    assert_eq!(base, B::from(FrameRate::FPS_30000_1001));
    assert_eq!(base.rescale_ticks_exact(-1, b.into())?, -3003);
    assert_eq!(
        base.rescale_ticks_exact(1, a.into()),
        Err(InexactConversion)
    );
    assert_eq!(base.rescale_ticks_exact(i64::MIN, base)?, i64::MIN);
    assert_eq!(base.rescale_ticks_exact(i64::MIN, b.into()), Err(Overflow));
    assert_eq!(base.time(-30)?, t(-1001, 1000));
    assert_eq!(base.ticks_exact(t(-1001, 1000))?, -30);
    assert_eq!(base.ticks_exact(T::from_secs(1)), Err(InexactConversion));
    assert_eq!(base.ticks_at(T::from_secs(-1), Floor)?, -30);
    assert_eq!(base.rescale_ticks(1, b.into(), NearestEven)?, 3003);
    assert_eq!(
        B::new(2, 1)?.rescale_ticks(i64::MAX, B::new(2, 1)?, Floor)?,
        i64::MAX
    );
    assert_eq!(t(-1, 2).rescale_exact(S::SECONDS), Err(InexactConversion));
    assert_eq!(t(-1, 2).rescale_exact(a)?.ticks_exact(a)?, -24000);
    assert!(T::MAX.is_aligned_to(a));
    assert_eq!(T::MAX.ticks_exact(a), Err(Overflow));
    for mode in [
        NearestEven,
        NearestAway,
        Floor,
        Ceil,
        TowardZero,
        AwayFromZero,
    ] {
        for n in -51..=51 {
            assert_eq!(
                B::new(1, 2)?.rescale_ticks(n, B::new(1, 1)?, mode)?,
                t(n, 2).ticks_at(S::SECONDS.with_rounding(mode))?
            );
        }
    }
    Ok(())
}
#[test]
fn unsigned_duration_spans_entire_signed_domain() -> Result<(), TimeError> {
    let all = D::new(u64::MAX, S::SECONDS);
    assert_eq!(T::MAX.checked_duration_since(T::MIN)?, all);
    assert_eq!(T::MIN.checked_add_duration(all)?, T::MAX);
    assert_eq!(T::MAX.checked_sub_duration(all)?, T::MIN);
    assert_eq!(T::ZERO.checked_add_duration(all), Err(Overflow));
    assert!(all.covers(T::MIN, T::MAX));
    assert_eq!(T::try_from(all), Err(Overflow));
    assert_eq!(D::try_from(T::MIN), Err(NegativeDuration));
    let half = D::try_from(t(2, 4))?;
    assert!(D::ZERO.is_zero() && half > D::ZERO);
    assert_eq!((half.ticks(), half.scale().get()), (1, 2));
    let one = half.checked_add(half)?;
    assert_eq!(one.checked_sub(half)?, half);
    assert_eq!(half.checked_sub(one), Err(NegativeDuration));
    assert_eq!(one.checked_mul_fraction(1, 2)?, half);
    assert_eq!(all.checked_mul_fraction(0, 0), Err(DivisionByZero));
    assert_eq!(all.checked_add(one), Err(Overflow));
    assert_eq!(B::new(1, 2)?.duration_wide(u128::from(u64::MAX) * 2)?, all);
    assert_eq!(B::new(3, 2)?.duration_wide(u128::MAX), Err(Overflow));
    Ok(())
}
#[test]
fn frame_boundaries_keep_fractional_cadence() -> Result<(), TimeError> {
    let r = FrameRate::FPS_30000_1001;
    let grid = FrameGrid::new(r).with_anchor(t(1, 3), -1);
    assert_eq!(r.exact_scale().get(), 30000);
    let d = r.duration_for_frames(3)?;
    assert_eq!(r.frame_count(d, NearestEven)?, 3);
    assert_eq!(r.frame_count(D::new(1, S::SECONDS), Ceil)?, 30);
    assert_eq!(r.frame_ticks_exact(1, S::HZ_90000)?, 3003);
    assert_eq!(r.frame_ticks_exact(1, S::HZ_48000), Err(InexactConversion));
    let out = OutputClock::nearest_even(S::HZ_48000);
    assert_eq!(r.frame_ticks(1, out)?, 1602);
    assert_eq!(grid.frame_ticks(0, out)?, 17602);
    assert_eq!(grid.frames_range(-1, 3)?.duration(), T::try_from(d)?);
    assert_eq!(
        FrameRate::FPS_1.frame_ticks_exact(u64::MAX, S::SECONDS),
        Err(Overflow)
    );
    Ok(())
}
#[test]
fn compose_reverse_and_reanchor() -> Result<(), TimeError> {
    let m = M::new(
        TimeAnchors {
            origin: t(2, 3),
            target: t(-7, 5),
        },
        R::new(-3, 2)?,
    );
    let inv = m.checked_inverse()?;
    let x = t(23, 12);
    assert_eq!(m.checked_then(inv)?.map_exact(x)?, x);
    assert_eq!(
        m.checked_reanchor(x)?.map_exact(T::ZERO)?,
        m.map_exact(T::ZERO)?
    );
    let out = S::HZ_48000.with_rounding(Floor);
    assert_eq!(m.prepare(out).map(x)?, m.map_to(x, out)?);
    assert_eq!(
        M::new(TimeAnchors::ZERO, R::ZERO).checked_inverse(),
        Err(DivisionByZero)
    );
    Ok(())
}
#[test]
fn phase_and_seek_agree_with_exact_mapping() -> Result<(), TimeError> {
    let input = S::HZ_48000;
    let output = S::HZ_44100;
    for n in [-7, -1, 0, 1, 7] {
        let m = M::new(
            TimeAnchors {
                origin: t(3, 5),
                target: t(-3, 7),
            },
            R::new(n, 3)?,
        );
        let mut cursor = m.phase_cursor(input, output, -100, 300)?;
        assert_eq!(cursor.len(), 300);
        assert_eq!(cursor.has_constant_phase(), n == 0);
        assert_eq!(cursor.integer_stride(), if n == 0 { Some(0) } else { None });
        assert_eq!(cursor.count(), 300);
        assert_eq!(
            cursor.last().unwrap().index(),
            m.map_to(input.time(199), output.with_rounding(Floor))?
                .ticks()
        );
        for i in 0..300 {
            let p = cursor.next().unwrap();
            let v = m.map_exact(input.time(i - 100))?;
            let floor = v.rescale(output.with_rounding(Floor))?;
            assert_eq!(p.index(), floor.ticks());
            let rem = v
                .checked_sub(floor)?
                .checked_mul_fraction(output.get().into(), 1)?;
            let (a, b) = p.phase();
            assert_eq!(
                a * u128::from(rem.ticks_per_second()),
                b * rem.ticks() as u128
            );
            assert!((p.phase_f64() - rem.as_secs_f64()).abs() < 2. * f64::EPSILON);
            let mut seek = m.phase_cursor(input, output, -100, 300)?;
            assert_eq!(seek.nth(i as usize).unwrap().phase(), p.phase());
        }
        assert!(cursor.next().is_none());
    }
    let mut c = M::IDENTITY.phase_cursor(input, output, 0, 0)?;
    assert!(c.next().is_none());
    assert_eq!(
        M::IDENTITY
            .phase_cursor(input, output, i64::MAX, 2)
            .unwrap_err(),
        Overflow
    );
    assert_eq!(
        M::IDENTITY
            .phase_cursor(S::SECONDS, output, i64::MAX, 1)
            .unwrap_err(),
        Overflow
    );
    assert_eq!(
        M::new(TimeAnchors::ZERO, R::from(i64::MAX))
            .phase_cursor(S::SECONDS, output, i64::MAX, 1)
            .unwrap_err(),
        Overflow
    );
    Ok(())
}

#[test]
fn reduce_before_narrowing_and_compare_extreme_distances() -> Result<(), TimeError> {
    assert_eq!(T::from_wide_ticks(i128::from(i64::MIN) * 2, 2)?, T::MIN);
    assert_eq!(
        D::from_wide_ticks(u128::from(u64::MAX) * 3, 3)?,
        D::new(u64::MAX, S::SECONDS)
    );
    assert_eq!(T::from_wide_ticks(1, 0), Err(ZeroTimescale));
    assert_eq!(D::from_wide_ticks(1, 0), Err(ZeroTimescale));
    let base = B::new(1, 48000)?;
    assert_eq!(base.duration_ticks_exact(D::new(1, S::SECONDS))?, 48000);
    assert_eq!(
        base.duration_ticks_exact(D::new(1, S::HZ_44100)),
        Err(InexactConversion)
    );
    assert_eq!(
        T::ZERO.compare_distance(T::MIN, T::MAX),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        T::ZERO.compare_distance(t(-1, 3), t(2, 6)),
        std::cmp::Ordering::Equal
    );
    let m = M::new(
        TimeAnchors {
            origin: t(i64::MAX, u32::MAX),
            target: t(-1, u32::MAX - 2),
        },
        R::new(1, u32::MAX - 1)?,
    );
    let input = S::new(u32::MAX - 3)?;
    let o = S::HZ_44100;
    assert_eq!(
        t(i64::MAX, 2).tick_offset_f64(S::SECONDS, i64::MAX / 2),
        0.5
    );
    assert_eq!(t(-1, 2).tick_offset_f64(S::HZ_44100, -22049), -1.);
    let mut cursor = m.phase_cursor(input, o, -3, 1)?;
    assert!((0.0..1.0).contains(&cursor.next().unwrap().phase_f64()));
    let mut cursor = m.phase_cursor(input, o, -3, 1)?;
    assert_eq!(
        cursor.next().unwrap().index(),
        m.map_to(input.time(-3), o.with_rounding(Floor))?.ticks()
    );
    Ok(())
}

#[test]
fn strict_tolerances_and_wide_progress() -> Result<(), TimeError> {
    let base = B::new(1, 1000)?;
    assert!(!base.within_tick(t(-1, 2000), t(1, 2000)));
    assert!(base.within_tick(t(-1, 2000), t(1, 2001)));
    assert!(!base.within_tick(T::MIN, T::MAX));
    assert!(base.durations_within_tick(D::new(1, S::HZ_48000), D::ZERO));
    assert!(!base.durations_within_tick(D::new(u64::MAX, S::SECONDS), D::ZERO));
    let span = exact_time::TimeSpan::from_bounds(T::MIN, T::MAX)?;
    assert_eq!(span.progress_f64(T::ZERO)?, 0.5);
    let span = exact_time::TimeSpan::from_bounds(t(-1, 3), t(2, 3))?;
    assert_eq!(span.progress_f64(T::ZERO)?, 1.0 / 3.0);
    assert_eq!(span.progress_f64(T::MAX), Err(OutOfBounds));
    Ok(())
}

#[test]
fn anchored_indices_and_signed_clock_deltas() -> Result<(), TimeError> {
    let grid = FrameGrid::new(FrameRate::new(25, 1)?).with_anchor(t(1, 3), -4);
    assert_eq!(grid.frame_index_exact(t(22, 75))?, -5);
    assert_eq!(grid.frame_index_exact(t(1, 4)), Err(InexactConversion));
    assert_eq!(grid.frame_index_exact(T::MAX), Err(InexactConversion));
    assert_eq!(
        FrameGrid::new(grid.rate()).frame_index_exact(T::MAX),
        Err(Overflow)
    );
    let base = B::new(1, 3)?;
    let secs = B::from(S::SECONDS);
    let n = (u64::MAX / 3) as i64;
    assert_eq!(
        base.rescale_delta(i64::MIN, i64::MAX, secs, NearestEven)?,
        n
    );
    assert_eq!(
        base.rescale_delta(i64::MAX, i64::MIN, secs, NearestEven)?,
        -n
    );
    Ok(())
}
