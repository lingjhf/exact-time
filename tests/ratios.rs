use TimeError::{EmptySpan, NonFinite, Overflow};
use exact_time::{
    DurationRatio as D, FrameRate, MediaTime as T, OutputClock, TimeAnchors, TimeError, TimeRange,
    TimeRatio as R, TimeScale, TimeSpan,
};
use std::collections::{BTreeSet, HashSet};

fn t(n: i64, d: u32) -> T {
    T::from_raw_ticks(n, d).unwrap()
}

#[test]
fn quotient_is_the_key_even_with_negative_denominators() -> Result<(), TimeError> {
    let s = T::from_secs;
    let half = D::new(s(1), s(2))?;
    let negative = D::new(s(1), s(-2))?;
    let zero = D::new(s(0), s(-2))?;
    let rates = [
        half,
        D::new(s(2), s(4))?,
        D::new(t(-2, 3), t(-8, 6))?,
        negative,
        D::new(s(-1), s(2))?,
        zero,
        D::from(R::ZERO),
    ];
    assert_eq!(rates.into_iter().collect::<HashSet<_>>().len(), 3);
    assert_eq!(
        rates
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>(),
        [negative, zero, half]
    );
    assert!(half.is_positive() && half.is_nonnegative() && !half.is_one());
    assert!(negative.is_negative() && negative.is_nonpositive());
    assert!(zero.is_zero() && zero.is_nonnegative() && zero.is_nonpositive());
    assert_eq!(negative.as_f64(), -0.5);
    assert_eq!(zero.as_f64().to_bits(), 0);
    assert!(D::new(T::MIN, T::MIN)?.is_one());
    assert!(D::from(R::NEG_ONE) < negative);
    assert_eq!(R::try_from(half)?, R::new(1, 2)?);
    assert!(rates[2].numerator().same_representation(t(-2, 3)));
    Ok(())
}

#[test]
fn wide_comparison_survives_float_collisions() -> Result<(), TimeError> {
    let max = u32::MAX;
    let a = t(i64::MAX, max);
    let b = t(i64::MAX - 1, max);
    let above = D::new(a, b)?;
    let below = D::new(b, a)?;
    assert_eq!(above.as_f64(), below.as_f64());
    assert!(above > D::from(R::ONE) && below < D::from(R::ONE));
    assert_eq!(R::try_from(above), Err(Overflow));
    assert!(D::new(T::MIN, t(1, max))? < D::from(R::from(i64::MIN)));
    assert_eq!(
        D::new(T::MIN, t(1, max))?.as_f64(),
        i64::MIN as f64 * f64::from(max)
    );
    assert_eq!(
        D::new(t(1, max), T::MIN)?.as_f64(),
        1.0 / (i64::MIN as f64 * f64::from(max))
    );
    for n in [(1 << 53) + 1, (1 << 53) + 3, i64::MAX, i64::MIN] {
        assert_eq!(D::from(R::from(n)).as_f64(), n as f64);
    }
    assert!(FrameRate::FPS_30000_1001 < FrameRate::FPS_30);
    assert!(FrameRate::new(max, max - 1)? < FrameRate::new(max - 1, max - 2)?);
    Ok(())
}

#[test]
fn exact_mapping_reduces_after_anchor_cancellation() -> Result<(), TimeError> {
    let tiny = t(1, u32::MAX);
    let wide = D::new(T::MAX, tiny)?;
    let anchors = TimeAnchors {
        origin: tiny,
        target: T::MAX,
    };
    assert_eq!(T::ZERO.map_duration_ratio_exact(anchors, wide)?, T::ZERO);
    assert_eq!(tiny.map_duration_ratio_exact(anchors, wide)?, T::MAX);
    assert_eq!(
        tiny.map_duration_ratio_exact(TimeAnchors::ZERO, wide)?,
        T::MAX
    );
    assert_eq!(
        T::MAX.map_duration_ratio_exact(anchors, wide),
        Err(Overflow)
    );
    let minus = D::new(T::MAX, t(-1, u32::MAX))?;
    assert_eq!(
        t(2, u32::MAX).map_duration_ratio_exact(anchors, minus)?,
        T::ZERO
    );
    for x in [T::MIN, T::ZERO, tiny, t(1, 3), T::MAX] {
        for r in [R::ZERO, R::NEG_ONE, R::new(3, 7)?, R::from(i64::MIN)] {
            assert_eq!(
                x.map_duration_ratio_exact(anchors, r.into()),
                x.map_exact(anchors, r)
            );
        }
    }
    Ok(())
}

#[test]
fn floating_rates_require_lossless_conversion() -> Result<(), TimeError> {
    let half = R::new(-1, 2)?;
    let raw = R::new(-2, 4)?;
    assert_eq!(half, raw);
    assert!(raw.is_nonpositive() && !raw.same_representation(half));
    assert_eq!(raw.checked_abs_diff(R::ONE)?, R::new(3, 2)?);
    assert_eq!(R::from_f64(-0.5)?, half);
    assert_eq!(R::from_f64(-0.0)?, R::ZERO);
    assert_eq!(R::from_f64(i64::MIN as f64)?, R::from(i64::MIN));
    assert_eq!(R::from_f64(2f64.powi(-31))?, R::new(1, 1 << 31)?);
    for x in [
        f64::from_bits(1),
        0.1,
        2f64.powi(-32),
        2f64.powi(63),
        f64::MAX,
    ] {
        assert_eq!(R::from_f64(x), Err(Overflow));
    }
    assert_eq!(R::from_f64(f64::NAN), Err(NonFinite));
    let output = OutputClock::nearest_even(TimeScale::SECONDS);
    assert_eq!(T::from_secs_f32(-1.5, output)?, T::from_secs(-2));
    assert_eq!(T::from_secs_f32(f32::INFINITY, output), Err(NonFinite));
    Ok(())
}

#[test]
fn interval_conversion_changes_endpoint_membership() -> Result<(), TimeError> {
    let span = TimeSpan::from_bounds(T::ZERO, T::from_secs(1))?;
    let range = TimeRange::try_from(span)?;
    assert!(span.contains(span.end()) && !range.contains(span.end()));
    assert_eq!(TimeSpan::try_from(range)?, span);
    assert_eq!(
        TimeRange::try_from(TimeSpan::from_bounds(T::MIN, T::MAX)?),
        Err(Overflow)
    );
    assert_eq!(
        TimeSpan::try_from(TimeRange::from_duration(T::ZERO, T::ZERO)?),
        Err(EmptySpan)
    );
    Ok(())
}
