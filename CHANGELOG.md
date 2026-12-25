# Changelog

## 0.3.0

### Breaking changes from the 0.1.0 repository version

- Replace `MediaTime::new(ticks, timescale)` with `MediaTime::from_raw_ticks(ticks, ticks_per_second)`.
  Use `MediaTime::from_ticks` with a validated `TimeScale`.
- Replace `timescale()` and `seconds()` with `ticks_per_second()` and `as_secs_f64()`.
- Use `TimeRange` for half-open clips and `TimeSpan` for closed interpolation
  intervals in place of `MediaTimeRange` and `ProgressSpan`.
- Replace `TimeRounding` with `Rounding`. Pair it with a `TimeScale` in
  `OutputClock` to specify how to round a result.
- Replace `checked_scale(n, d)` with `checked_mul(TimeRatio::new(n, d)?)`.

### Added

- Validated frame rates, signed playback ratios, anchored time transforms
  and exact conversions to and from `std::time::Duration`.
- Fused arithmetic with one final rounding step, exact and rounded
  interpolation, and sample grids with independent start and step clocks.
- Frame and sample cursors with direct seeking, plus range operations for
  splitting, joining and subtracting clips.

### Implementation

- Replace num-bigint and num-rational with fixed-width stack arithmetic
  up to 256 bits. The library has no external dependencies and forbids unsafe code.
