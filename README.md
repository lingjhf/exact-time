# exact-time

Convert audio samples to video timestamps, align edits to frame boundaries,
and change playback speed without accumulating rounding errors. This crate
uses safe Rust and has no dependencies.

## Installation

Add the following dependency to your Cargo.toml. The minimum supported Rust
version is 1.99.0.

```toml
[dependencies]
exact-time = "0.3.0"
```

## Quick start

At 30,000/1,001 frames per second, one frame lasts exactly 3,003 ticks
on a 90 kHz clock. Generate frame boundaries directly on the output clock.

```rust
use exact_time::{FrameGrid, FrameRate, OutputClock, TimeScale};

fn main() -> Result<(), exact_time::TimeError> {
    let grid = FrameGrid::new(FrameRate::FPS_30000_1001);
    let clock = OutputClock::nearest_even(TimeScale::HZ_90000);
    let mut frames = grid.frames_from(0, clock)?;
    assert_eq!(frames.next().unwrap()?.ticks(), 0);
    assert_eq!(frames.next().unwrap()?.ticks(), 3_003);
    assert_eq!(frames.next().unwrap()?.ticks(), 6_006);
    Ok(())
}
```

Timestamps store signed i64 ticks and a positive u32 tick rate. Intermediate
calculations use stack integers up to 256 bits. Exact operations return an
error if the reduced result cannot fit. Choose an output clock when rounding
is acceptable.

## Clocks and rates

Use [MediaTime] for timestamps and durations, [TimeRatio] for signed playback
speeds, and [FrameRate] for positive frame rates. [TimeScale] validates a
clock once. [OutputClock] pairs it with a rounding rule.

```rust
use exact_time::{MediaTime as T, OutputClock, TimeRatio, TimeScale};

const SAMPLE: T = T::from_ticks(1, TimeScale::HZ_48000);
let speed = TimeRatio::new(3, 2)?;
let pts = SAMPLE.checked_mul_to(speed, OutputClock::nearest_even(TimeScale::HZ_90000))?;
assert_eq!((pts.ticks(), pts.ticks_per_second()), (3, 90_000));
assert_eq!(T::from_millis(1500).ratio_to(T::from_secs(1))?, speed);
# Ok::<(), exact_time::TimeError>(())
```

For a raw clock use `OutputClock::from_hz(hz, rounding)?`. The validated
constructor `OutputClock::nearest_even(scale)` is usable in constants.
`scale()` returns a [TimeScale] and `ticks_per_second()` returns its numeric value.
`floor_secs()`, `ceil_secs()` and `trunc_secs()` return whole seconds.
`fract_secs()` retains the sign and the original scale.

Construction preserves the supplied clock. Equality, ordering and hashing
compare rational values. Use `reduced()` for lowest terms. Exact arithmetic
returns [TimeError::Overflow] when the reduced result cannot fit. Rescaling
rounds once and retains the requested clock. [MediaTime::from_secs_f64]
rounds the actual binary64 input, so decimal 0.15 at 10 Hz rounds to one
tick with nearest-even. Use `MediaTime::from_raw_ticks(3, 20)` for the exact fraction.

Use `same_representation()` to compare ticks and clocks together.
[MediaTime::checked_mul_to], [MediaTime::checked_div_to] and
[MediaTime::checked_mul_duration_ratio_to] round only the final result. They can succeed
even if an exact intermediate timestamp would overflow.

Conversions to and from [std::time::Duration] use `TryFrom`. Negative durations
and fractional nanoseconds cannot be exported. To allow rounding, rescale
to nanoseconds explicitly before converting. [MediaTime] and [TimeRatio]
default to zero. [Rounding] defaults to nearest-even.

Use `TimeRatio::from_f32` or `TimeRatio::from_f64` for exact binary rates.
A decimal such as `0.1_f64` needs a larger denominator than u32 allows.
Use `TimeRatio::new(1, 10)` for one tenth. To round a timestamp to a
chosen clock, use `MediaTime::from_secs_f32` or `MediaTime::from_secs_f64`.

Multiplication requires a dimensionless speed. This misuse fails to compile.

```compile_fail,E0308
use exact_time::MediaTime;
let time = MediaTime::from_secs(2);
let _ = time.checked_mul(time);
```

## Packet clocks and audio samples

`TimeBase` measures **seconds per tick**. A `FrameRate` measures frames per second.
Convert packet indices directly to round once, or use `ticks_exact` to reject
off-grid timestamps. `MediaDuration` stores nonnegative intervals with a full
`u64` tick count, including the distance between the extreme signed timestamps.

```rust
use exact_time::{MediaTime, Rounding, TimeBase, TimeMapping, TimeScale};

let packet = TimeBase::new(1001, 30000)?;
let pts = TimeScale::HZ_90000;
assert_eq!(packet.rescale_ticks(-2, pts.into(), Rounding::Floor)?, -6006);
assert_eq!(packet.duration(30)?, MediaTime::from_millis(1001).try_into()?);

let mut samples = TimeMapping::IDENTITY.phase_cursor(
    TimeScale::new(44100)?, TimeScale::HZ_48000, -1, 2,
)?;
let p = samples.next().unwrap();
assert_eq!(p.index(), -2);
let (n, d) = p.phase();
assert_eq!(n * 147, d * 134);
assert_eq!(samples.next().unwrap().index(), 0);
# Ok::<(), exact_time::TimeError>(())
```

Use `checked_then` to compose mappings in application order. The cursor
checks both ends up front and advances by integer addition with carry.
For reverse playback the index is still the mathematical floor and the
fraction stays nonnegative. Convert the fraction to floating point only
when computing interpolation weights.

## Frames and ranges

[FrameGrid] starts frame zero at time zero unless you set an anchor. Frame
intervals are half-open. Nearest-frame ties select the even absolute index.
Snapping can succeed even if the absolute index overflows.

```rust
use exact_time::{FrameGrid, FrameRate, MediaTime as T, TimeRange};

let grid = FrameGrid::new(FrameRate::FPS_30000_1001).with_anchor(T::ZERO, 100);
let cut = grid.round_to_frame(T::from_secs(1))?;
assert_eq!(grid.frame_index(cut)?, 130);
let clip = TimeRange::from_bounds(T::ZERO, T::from_secs(2))?;
let (left, right) = clip.split_at(cut)?;
assert!(!left.contains(cut) && right.contains(cut));
assert_eq!(left.union(right)?, Some(clip));
let mut pieces = clip.difference(left)?.into_iter();
assert_eq!(pieces.next(), Some(right));
assert_eq!(pieces.next(), None);
# Ok::<(), exact_time::TimeError>(())
```

[TimeRange::from_duration] stores start and duration even when the exclusive
end cannot fit. Empty ranges are valid. A gap between nonempty ranges gives
`None` for union. A union of two empty ranges keeps the earlier start.
[TimeRange::bounding_range] spans both ranges, including any gap and the
positions of empty ranges. [TimeRange::try_into_closed_span] includes the
upper bound for interpolation and rejects empty ranges.
[TimeSpan::try_into_half_open_range] excludes that bound again. Both
conversions also implement `TryFrom` and check the new representation.
[RangeDifference] stores up to two pieces inline. Use
`!clip.is_empty() && clip.fits_timeline(duration)` to require a nonempty clip.

## Playback mapping

[TimeTransform] computes `target + (input - origin) * speed`. Pass [TimeAnchors] once at construction. Other input clocks stay valid.

```rust
use exact_time::{MediaTime as T, TimeRatio, TimeAnchors, TimeTransform, TimeScale, OutputClock};

let output = OutputClock::nearest_even(TimeScale::HZ_90000);
let speed = TimeRatio::new(3, 2)?;
let anchors = TimeAnchors { origin: T::from_secs(1), target: T::ZERO };
let map = TimeTransform::from_anchors(anchors, speed, output)
    .with_input_scale(TimeScale::HZ_48000);
let mut pts = map.map_ticks(TimeScale::HZ_48000, [48_000, 72_000]);
assert_eq!(pts.next().unwrap()?, 0);
assert_eq!(pts.next().unwrap()?, 67_500);
# Ok::<(), exact_time::TimeError>(())
```

Use [TimeTransform::new] for zero anchors. Batch mapping and interpolation
accept owned inputs and borrowed slices. For a rate
derived from two durations, [TimeTransform::from_duration_ratio] and
[TimeTransform::from_anchors_ratio] avoid narrowing the intermediate ratio.
The latter takes [TimeAnchors] and [DurationRatio]. Its numerator is the
output displacement and its denominator is the nonzero input displacement.
For one position choose the operation by the speed type and output needed.

| Speed | Exact timestamp | Rounded timestamp |
| --- | --- | --- |
| [TimeRatio] | [MediaTime::map_exact] | [MediaTime::map_to] |
| [DurationRatio] | [MediaTime::map_duration_ratio_exact] | [MediaTime::map_duration_ratio_to] |

[DurationRatio] compares and hashes by the signed quotient, including when
the denominator is negative. The original displacements remain accessible.
Use `TimeRatio::try_from` to narrow a rate. For a zero origin and target,
[MediaTime::checked_mul_duration_ratio] applies the rate directly.

```rust
use exact_time::{DurationRatio, MediaTime as T, TimeAnchors, TimeError, TimeRatio};

let step = T::from_raw_ticks(1, u32::MAX)?;
let speed = DurationRatio::new(T::MAX, step)?;
assert_eq!(TimeRatio::try_from(speed), Err(TimeError::Overflow));
let anchors = TimeAnchors { origin: step, target: T::MAX };
assert_eq!(T::ZERO.map_duration_ratio_exact(anchors, speed)?, T::ZERO);
assert_eq!(T::from_secs(3).checked_mul_fraction(1, 2)?, T::from_millis(1500));
# Ok::<(), TimeError>(())
```

Swapping the anchors and durations is a compile-time error.

```compile_fail,E0308
use exact_time::{DurationRatio, MediaTime, OutputClock, TimeAnchors, TimeScale, TimeTransform};
let rate = DurationRatio::new(MediaTime::from_secs(2), MediaTime::from_secs(1)).unwrap();
let clock = OutputClock::nearest_even(TimeScale::HZ_48000);
let _ = TimeTransform::from_anchors_ratio(rate, TimeAnchors::ZERO, clock);
```

## Interpolation and progress

[TimeSpan] requires increasing bounds. Both endpoints are included.
`progress()` rejects positions outside the span and `progress_clamped()` clamps them.
Both return a binary32 fraction rounded to nearest, ties to even.
Output endpoints can be increasing, decreasing or equal.

```rust
use exact_time::{OutputEndpoints, ExactInterpolator, MediaTime as T, TimeSpan, RoundedInterpolator,
                 OutputClock, TimeScale};

let second = T::from_secs(1);
let span = TimeSpan::from_bounds(T::ZERO, second)?;
let endpoints = OutputEndpoints { start: second, end: T::ZERO };
let exact = ExactInterpolator::new(span, endpoints);
assert_eq!(exact.interpolate(T::from_raw_ticks(1, 3)?)?, T::from_raw_ticks(2, 3)?);
let segment = RoundedInterpolator::new(span, endpoints, OutputClock::nearest_even(TimeScale::HZ_90000));
let mut ticks = segment.interpolate_ticks(TimeScale::HZ_48000, [12_000, 24_000]);
assert_eq!(ticks.next().unwrap()?, 67_500);
assert_eq!(ticks.next().unwrap()?, 45_000);

let grid = exact_time::SampleGrid {
    start: T::from_millis(1),
    step: TimeScale::HZ_48000.time(1),
    count: 3,
};
assert_eq!(segment.sample(grid)?.last().unwrap()?.ticks(), 89_906);

let mut cursor = segment.sample_ticks(TimeScale::HZ_48000, 0, 1, 48_001)?.try_into_compact().unwrap();
assert_eq!(cursor.skip_samples(12_000), 12_000);
assert_eq!(cursor.next().unwrap()?.ticks(), 67_500);
assert_eq!(cursor.last().unwrap()?.ticks(), 0);
# Ok::<(), exact_time::TimeError>(())
```

Use [RoundedInterpolator::sample] when the starting position and step have
different clocks. Positions are computed as `start + index * step` even if
the combined scale exceeds u32. For raw ticks on one input clock use
[RoundedInterpolator::sample_ticks]. Negative steps traverse in reverse.

[ExactInterpolator] preserves authored endpoint clocks and requires exact
interior results. [RoundedInterpolator] rounds once for every sample, including
endpoints. A rounded endpoint may be outside the authored interval by less
than a tick. Only the fixed-clock type supports tick output and cursors.

```compile_fail,E0599
use exact_time::{OutputEndpoints, ExactInterpolator, MediaTime as T, TimeSpan};
let span = TimeSpan::from_bounds(T::ZERO, T::from_secs(1)).unwrap();
let exact = ExactInterpolator::new(span, OutputEndpoints { start: T::ZERO, end: T::from_secs(1) });
let _ = exact.sample_ticks(exact_time::TimeScale::SECONDS, 0, 1, 10);
```

## Seeking and storage

Batch operations are lazy. Use `map_many` and `interpolate_many` for mixed
clocks. Shared-clock tick batches can bind the clock once when the iterator
guarantees at least 32 items. For repeated short batches use
`with_input_scale()`. Sampling uses signed input tick steps and an exact
remainder without per-step division. Processing N items takes O(N) time and
O(1) auxiliary space excluding caller storage.

Both cursor families implement constant-time `nth`, `last` and `count` for
fixed integer widths. `skip_samples(n)` and `skip_frames(n)` return how many
items they consumed. Frame iteration terminates after its first overflow
error, which counts as one item. [FrameCursor::remaining_frames] counts up to
2^64 items. [FrameCursor::try_len] checks conversion to usize without
consuming the cursor. Standard `count()` panics above usize::MAX.
Interpolation overflow affects only the individual sample.

```rust
use exact_time::{FrameGrid, FrameRate, OutputClock, Rounding, TimeScale};
let grid = FrameGrid::new(FrameRate::FPS_30000_1001);
let output = OutputClock::new(TimeScale::HZ_48000, Rounding::NearestEven);
let mut cursor = grid.frames_from(0, output)?;
assert_eq!(cursor.next().unwrap()?.ticks(), 0);
assert_eq!(cursor.next().unwrap()?.ticks(), 1_602);
assert_eq!(cursor.next().unwrap()?.ticks(), 3_203);
# Ok::<(), exact_time::TimeError>(())
```

The sample cursor reduces the denominator using the input clock and stride.
Wide remainders occupy 192 bits and widen to 256 bits for jumps.
[SampleCursor::try_into_compact] returns the original cursor unchanged if
the prepared denominator needs more than 64 bits. This includes two extra
bits when the starting position needs a fractional offset on the step clock. Neither path allocates.

## Validation and benchmarks

Run `cargo test --locked --offline` and repeat with `--release`. Run
`cargo bench --locked --offline --bench clocks` for median timings over
seven samples. Compare on the same machine and toolchain under similar load.

In PowerShell, save a baseline before making changes and compare it with a
subsequent run. Saving replaces the previous local baseline.

```powershell
$env:CLOCKS_SAVE = "1"
cargo bench --locked --offline --bench clocks
Remove-Item Env:CLOCKS_SAVE
$env:CLOCKS_BASELINE = "target/clocks-baseline.txt"
cargo bench --locked --offline --bench clocks
Remove-Item Env:CLOCKS_BASELINE
```

Set CLOCKS_MAX_REGRESSION_PCT during comparison to fail on a larger slowdown.
CI archives per-platform timings without imposing an absolute time limit.

## Production line coverage

Install matching tools with `rustup component add llvm-tools-preview`.
Run `python3 scripts/coverage.py` with Python 3.9 or newer. To use existing
compatible LLVM tools, set LLVM_BIN to the directory containing llvm-cov
and llvm-profdata. The script uses the Python standard library only.

CI requires 98% overall, 99% each for arithmetic.rs and wide.rs, and 100%
for conversion.rs. The report counts executable lines under src, excluding
top-level inline test modules marked with `#[cfg(test)]`. It runs unit and
integration tests without benchmarks or documentation examples. See
`target/coverage/summary.txt` for the enforced totals and
`target/coverage/production.lcov` for line counts. The raw LLVM HTML report
in `target/coverage/html` also shows inline test code.

## License

Choose either the [MIT License](https://github.com/lingjhf/exact-time/blob/main/LICENSE-MIT)
or the [Apache License, Version 2.0](https://github.com/lingjhf/exact-time/blob/main/LICENSE-APACHE).
