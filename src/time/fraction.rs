use crate::{MediaTime, Result, TimeError};

impl MediaTime {
    /// Normalized position inside an ordered interval, without subtracting rounded seconds.
    /// Integer differences are exact; the final binary32 fraction is rounded ties-to-even.
    pub fn fraction_between(self, start: Self, end: Self) -> Result<f32> {
        if start >= end || self < start || self > end {
            return Err(TimeError::InvalidArgument);
        }
        let offset = (i128::from(self.ticks) * i128::from(start.timescale)
            - i128::from(start.ticks) * i128::from(self.timescale)) as u128;
        let duration = (i128::from(end.ticks) * i128::from(start.timescale)
            - i128::from(start.ticks) * i128::from(end.timescale)) as u128;
        // Signed i64 ticks and u32 scales bound these nonnegative products to u128.
        Ok(unit_ratio(
            offset * u128::from(end.timescale),
            duration * u128::from(self.timescale),
        ))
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
    let mut first = 0;
    let mut significand = 0;
    for position in 1..=149 {
        let bit = next_bit(&mut remainder, denominator);
        if first == 0 && bit == 1 {
            first = position;
        }
        if first == 0 {
            continue;
        }
        significand = (significand << 1) | bit;
        if position == (first + 23).min(149) {
            let normal = first <= 126;
            let mut bits = if normal {
                ((127 - first) << 23) | (significand & 0x7f_ffff)
            } else {
                significand
            };
            let guard = next_bit(&mut remainder, denominator);
            if guard != 0 && (remainder != 0 || bits & 1 != 0) {
                bits += 1;
            }
            return f32::from_bits(bits);
        }
    }
    0.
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
    fn full_width_remainders_and_subnormal_results() {
        assert_eq!(unit_ratio(1, u128::MAX).to_bits(), 0x0020_0000);
        assert_eq!(unit_ratio(1, 1 << 127).to_bits(), 0x0040_0000);
        assert_eq!(unit_ratio(1, 1 << 126).to_bits(), 0x0080_0000);
        assert_eq!(unit_ratio(3, 1 << 127).to_bits(), 0x00c0_0000);
        assert_eq!(unit_ratio(u128::MAX - 1, u128::MAX), 1.);
        assert_eq!(unit_ratio(u128::MAX / 2, u128::MAX), 0.5);
    }
}
