# Changelog

## 0.3.0

### Added

- Nearest rounding with ties toward positive infinity for signed host timestamps.
- Rational packet clocks, common time scales, exact tick conversion, unsigned
  durations and frame boundaries on arbitrary output clocks.
- Composable and invertible time mappings with a constant-space cursor for
  exact fractional sample positions, including reverse playback.

- Signed duration ratios with exact equality, ordering, hashing and anchored
  mapping even when the speed cannot fit a `TimeRatio`.
- Exact binary32 and binary64 rate inputs, ordered frame rates and checked
  conversion between half-open ranges and closed interpolation spans.
- A non-exhaustive `TimeError` enum. Include a fallback arm when matching errors.
- Validated frame rates, signed playback ratios, anchored time transforms
  and exact conversions to and from `std::time::Duration`.
- Fused arithmetic with one final rounding step, exact and rounded
  interpolation, and sample grids with independent start and step clocks.
- Frame and sample cursors with direct seeking, plus range operations for
  splitting, joining and subtracting clips.

### Implementation

- Replace num-bigint and num-rational with fixed-width stack arithmetic
  up to 256 bits. The library has no external dependencies and forbids unsafe code.
