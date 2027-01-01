//! Float to integer conversions that cannot truncate, wrap or panic.
//!
//! A cast with `as` silently saturates or truncates; these functions state the rule instead:
//! the result is the mathematical floor, saturated to the `i32` range, and `NaN` gives `0`.
//! They read the bits of the float, so no cast is involved.

/// The largest `f32` exponent field whose integer part still fits an `i32` after the shift
/// (the value is `mantissa * 2^(exponent - 150)` with a 24-bit mantissa).
const BIAS_OF_MANTISSA: u32 = 150;

/// The floor of `value` as an `i32`: saturated at both ends, `0` for `NaN`.
pub fn floor_i32(value: f32) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let bits = value.to_bits();
    let negative = bits >> 31 != 0;
    let exponent = (bits >> 23) & 0xFF;
    if exponent == 0xFF {
        return if negative { i32::MIN } else { i32::MAX };
    }
    let mantissa = (bits & 0x007F_FFFF) | 0x0080_0000;
    let (whole, has_fraction) = if exponent < 127 {
        // The magnitude is below one: zero, or a fraction.
        (0_u32, bits & 0x7FFF_FFFF != 0)
    } else if exponent >= BIAS_OF_MANTISSA {
        let shift = exponent - BIAS_OF_MANTISSA;
        if shift >= 8 {
            return if negative { i32::MIN } else { i32::MAX };
        }
        (mantissa << shift, false)
    } else {
        let shift = BIAS_OF_MANTISSA - exponent;
        (mantissa >> shift, mantissa & ((1_u32 << shift) - 1) != 0)
    };
    let magnitude = i32::try_from(whole).unwrap_or(i32::MAX);
    if negative {
        0_i32
            .saturating_sub(magnitude)
            .saturating_sub(i32::from(has_fraction))
    } else {
        magnitude
    }
}

/// The ceiling of `value` as an `i32`, under the rules of [`floor_i32`].
pub fn ceil_i32(value: f32) -> i32 {
    0_i32.saturating_sub(floor_i32(-value))
}

/// `value` rounded to the nearest integer, halves rounded up (toward positive infinity), as an
/// `i32` under the rules of [`floor_i32`]. This is the one snapping rule of the crate.
pub fn round_i32(value: f32) -> i32 {
    floor_i32(value + 0.5)
}

#[cfg(test)]
mod tests {
    use super::{ceil_i32, floor_i32, round_i32};

    #[test]
    fn floor_matches_the_mathematical_floor() {
        let cases = [
            (0.0, 0),
            (-0.0, 0),
            (0.4, 0),
            (0.999, 0),
            (1.0, 1),
            (1.5, 1),
            (-0.1, -1),
            (-1.0, -1),
            (-1.5, -2),
            (-2.0, -2),
            (123.75, 123),
            (-123.75, -124),
            (8_388_608.0, 8_388_608),
            (1.0e-30, 0),
            (-1.0e-30, -1),
        ];
        for (value, expected) in cases {
            assert_eq!(floor_i32(value), expected, "floor({value})");
        }
    }

    #[test]
    fn conversions_saturate_and_survive_nan_and_infinity() {
        assert_eq!(floor_i32(f32::NAN), 0);
        assert_eq!(floor_i32(f32::INFINITY), i32::MAX);
        assert_eq!(floor_i32(f32::NEG_INFINITY), i32::MIN);
        assert_eq!(floor_i32(1.0e20), i32::MAX);
        assert_eq!(floor_i32(-1.0e20), i32::MIN);
    }

    #[test]
    fn ceil_and_round_follow_the_stated_rules() {
        assert_eq!(ceil_i32(0.2), 1);
        assert_eq!(ceil_i32(-0.2), 0);
        assert_eq!(ceil_i32(3.0), 3);
        assert_eq!(round_i32(2.5), 3);
        assert_eq!(round_i32(2.49), 2);
        assert_eq!(round_i32(-2.5), -2);
        assert_eq!(round_i32(-2.51), -3);
    }
}
