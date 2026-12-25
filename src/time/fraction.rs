use crate::MediaTime;

impl MediaTime {
    pub(super) fn interval_fraction(self, start: Self, end: Self) -> f32 {
        let (n, d) = self.interval_parts(start, end);
        unit_ratio(n, d)
    }

    pub(super) fn interval_parts(self, start: Self, end: Self) -> (u128, u128) {
        if self.ticks_per_second() == start.ticks_per_second()
            && start.ticks_per_second() == end.ticks_per_second()
        {
            return (
                (i128::from(self.ticks) - i128::from(start.ticks)) as u128,
                (i128::from(end.ticks) - i128::from(start.ticks)) as u128,
            );
        }
        (
            self.delta(start) as u128 * u128::from(end.ticks_per_second()),
            end.delta(start) as u128 * u128::from(self.ticks_per_second()),
        )
    }
}

fn next_bit(remainder: &mut u128, denominator: u128) -> u32 {
    // Avoid overflow in remainder * 2, even for a full-width denominator.
    let complement = denominator - *remainder;
    if *remainder >= complement {
        *remainder -= complement;
        1
    } else {
        *remainder += *remainder;
        0
    }
}

fn unit_ratio(mut remainder: u128, denominator: u128) -> f32 {
    if remainder == 0 {
        return 0.;
    }
    if remainder == denominator {
        return 1.;
    }
    if denominator < 1 << 29 {
        // Both integers fit exactly in binary64. A distinct binary32 midpoint
        // is at least 2^(exponent - 24) / denominator away, farther than
        // binary64's division error. An exact midpoint is representable.
        return (remainder as f64 / denominator as f64) as f32;
    }
    // Align the leading one and compute the 24-bit significand in a single
    // division when there is room for 24 extra bits.
    if denominator.leading_zeros() >= 24 {
        let mut shift = remainder.leading_zeros() - denominator.leading_zeros();
        if remainder << shift < denominator {
            shift += 1;
        }
        let scaled = remainder << (shift + 23);
        let q = (scaled / denominator) as u32;
        let twice = 2 * (scaled % denominator);
        let up = twice > denominator || (twice == denominator && q & 1 != 0);
        return f32::from_bits(((126 - shift) << 23) + q + u32::from(up));
    }
    // Skip leading zeros. The aligned remainder has the same bit length
    // as the denominator, so at most one more shift finds the leading one.
    let mut first = remainder.leading_zeros() - denominator.leading_zeros();
    remainder <<= first;
    if remainder >= denominator {
        remainder -= denominator;
    } else {
        first += 1;
        let leading = next_bit(&mut remainder, denominator);
        debug_assert_eq!(leading, 1);
    }
    let mut significand = 1u32;
    for _ in 0..23.min(149 - first) {
        significand = (significand << 1) | next_bit(&mut remainder, denominator);
    }
    let bits = if first <= 126 {
        ((126 - first) << 23) + significand
    } else {
        significand
    };
    let guard = next_bit(&mut remainder, denominator);
    f32::from_bits(bits + u32::from(guard != 0 && (remainder != 0 || bits & 1 != 0)))
}

#[cfg(test)]
mod tests {
    use super::unit_ratio;

    #[test]
    fn compact_division_matches_exact_rounding() {
        for denominator in [3, 750, 2_784_000, 1 << 25, (1 << 29) - 1, 1 << 29] {
            for numerator in [
                1,
                denominator / 3,
                denominator / 2,
                denominator / 2 + 1,
                denominator - 1,
            ] {
                assert_eq!(
                    unit_ratio(numerator, denominator).to_bits(),
                    unit_ratio(numerator << 32, denominator << 32).to_bits(),
                    "{numerator}/{denominator}",
                );
            }
        }
    }

    #[test]
    fn fast_division_matches_full_width_long_division() {
        let mut seed = 732195471u128;
        for bits in 2..=104 {
            for _ in 0..100 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let d = (seed & ((1 << bits) - 1)) | (1 << (bits - 1));
                let n = seed.rotate_left(39) % d;
                let shift = d.leading_zeros();
                assert_eq!(
                    unit_ratio(n, d).to_bits(),
                    unit_ratio(n << shift, d << shift).to_bits()
                );
            }
        }
    }

    #[test]
    fn full_width_remainders_and_subnormal_results() {
        assert_eq!(unit_ratio(1, u128::MAX).to_bits(), 0x0020_0000);
        assert_eq!(unit_ratio(1, 1 << 127).to_bits(), 0x0040_0000);
        assert_eq!(unit_ratio(1, 1 << 126).to_bits(), 0x0080_0000);
        assert_eq!(unit_ratio(3, 1 << 127).to_bits(), 0x00c0_0000);
        assert_eq!(unit_ratio(u128::MAX - 1, u128::MAX), 1.);
        assert_eq!(unit_ratio(u128::MAX / 2, u128::MAX), 0.5);
    }
}
