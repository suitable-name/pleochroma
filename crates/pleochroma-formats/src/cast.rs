//! Float conversions with the saturating semantics of the `as` cast, written without `as`.
//!
//! The parsers read numbers as `f64` and check them to be whole and in range before they turn
//! them into integers; the custom material table narrows `f64` text values back to `f32`. The
//! `as` cast does both with saturation (NaN gives 0, out-of-range values clamp, `f64` to `f32`
//! rounds to nearest even and overflows to infinity), but the cast lints flag every such cast.
//! The helpers here do the same from the bits of the float and checked integer conversions, so
//! no `as` is written. `the_cast_helpers_match_the_as_cast_at_the_edges` pins the edge values
//! as literals, and two oracle tests compare the helpers with the exact decimal text of the
//! value. (L9 lint round: the cast attributes of the format readers.)

const MANTISSA_BITS: u32 = 52;
const MANTISSA_MASK: u64 = (1 << MANTISSA_BITS) - 1;
const EXPONENT_FIELD_MASK: u64 = 0x7FF;
const EXPONENT_BIAS: i32 = 1023;
const EXPONENT_FIELD_SPECIAL: i32 = 0x7FF;
/// 2^64 as an `f64`: the first value that no longer fits a `u64`.
const TWO_POW_64: f64 = 1.844_674_407_370_955_2e19;
/// The bits of `f32::INFINITY`.
const F32_INFINITY_BITS: u32 = 0x7F80_0000;
const F32_SIGN_BIT: u32 = 1 << 31;
/// How many low mantissa bits an `f32` does not keep (52 - 23).
const F32_DROPPED_BITS: u32 = 29;
const F32_MANTISSA_ONE: u32 = 1 << 23;

/// The exponent field of the `f64` with `bits` (0 to 2047).
fn exponent_field(bits: u64) -> i32 {
    i32::try_from((bits >> MANTISSA_BITS) & EXPONENT_FIELD_MASK).unwrap_or(0)
}

/// `value >> shift`, rounded to nearest with ties to even.
const fn round_shift(value: u64, shift: u32) -> u64 {
    if shift == 0 {
        return value;
    }
    if shift >= 64 {
        return 0;
    }
    let quotient = value >> shift;
    let remainder = value - (quotient << shift);
    let half = 1_u64 << (shift - 1);
    if remainder > half || (remainder == half && quotient & 1 == 1) {
        quotient + 1
    } else {
        quotient
    }
}

/// `x` truncated toward zero as the saturating `x as u64`: NaN and every value at or below zero
/// give 0, every value from 2^64 up gives `u64::MAX`.
fn f64_to_u64(x: f64) -> u64 {
    if x.is_nan() || x <= 0.0 {
        return 0;
    }
    if x >= TWO_POW_64 {
        return u64::MAX;
    }
    let bits = x.to_bits();
    let exponent = exponent_field(bits) - EXPONENT_BIAS;
    if exponent < 0 {
        return 0;
    }
    // The value is `mantissa * 2^(exponent - 52)`.
    let mantissa = (bits & MANTISSA_MASK) | (1 << MANTISSA_BITS);
    let shift = exponent - 52;
    if shift >= 0 {
        mantissa << u32::try_from(shift).unwrap_or(0)
    } else {
        mantissa >> u32::try_from(-shift).unwrap_or(63)
    }
}

/// `x` truncated toward zero as the saturating `x as u32`.
pub fn f64_to_u32(x: f64) -> u32 {
    u32::try_from(f64_to_u64(x)).unwrap_or(u32::MAX)
}

/// `x` truncated toward zero as the saturating `x as i32`.
pub fn f64_to_i32(x: f64) -> i32 {
    if x < 0.0 {
        let magnitude = i64::try_from(f64_to_u64(-x)).unwrap_or(i64::MAX);
        i32::try_from(-magnitude).unwrap_or(i32::MIN)
    } else {
        i32::try_from(f64_to_u64(x)).unwrap_or(i32::MAX)
    }
}

/// `x` rounded to the nearest `f32` (ties to even) as `x as f32`: overflow gives infinity,
/// values below half the smallest subnormal give zero, NaN stays NaN, the sign of zero stays.
pub fn f64_to_f32(x: f64) -> f32 {
    let bits = x.to_bits();
    let sign = if x.is_sign_negative() {
        F32_SIGN_BIT
    } else {
        0
    };
    let field = exponent_field(bits);
    let fraction = bits & MANTISSA_MASK;
    if field == EXPONENT_FIELD_SPECIAL {
        return if fraction == 0 {
            f32::from_bits(sign | F32_INFINITY_BITS)
        } else {
            f32::NAN
        };
    }
    if field == 0 {
        // Zero, and the `f64` subnormals, which are far below the `f32` range.
        return f32::from_bits(sign);
    }
    let exponent = field - EXPONENT_BIAS;
    let mantissa = fraction | (1 << MANTISSA_BITS);
    let magnitude = if exponent > 127 {
        F32_INFINITY_BITS
    } else if exponent >= -126 {
        // A normal `f32`: 24 significant bits. A carry out of the mantissa raises the exponent,
        // and the largest exponent with a carry is the infinity pattern.
        let kept = u32::try_from(round_shift(mantissa, F32_DROPPED_BITS)).unwrap_or(0);
        let exponent_bits = u32::try_from(exponent + 127).unwrap_or(0) << 23;
        exponent_bits + (kept - F32_MANTISSA_ONE)
    } else {
        // A subnormal `f32`: whole multiples of 2^-149. A carry reaches the smallest normal.
        let shift = u32::try_from(-exponent - 97).unwrap_or(64);
        u32::try_from(round_shift(mantissa, shift)).unwrap_or(0)
    };
    f32::from_bits(sign | magnitude)
}

#[cfg(test)]
mod tests {
    use super::{f64_to_f32, f64_to_i32, f64_to_u32, f64_to_u64};

    /// 2^`exponent` as an exact `f64`.
    fn pow2(exponent: i32) -> f64 {
        let field = u64::try_from(exponent + 1023).expect("a normal exponent");
        f64::from_bits(field << 52)
    }

    /// The next random 64 bits (xorshift64, a fixed seed gives a fixed run).
    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// The cast helpers give the values of the saturating `as` cast (the literals below are the
    /// values the Rust reference states for each edge).
    #[test]
    fn the_cast_helpers_match_the_as_cast_at_the_edges() {
        let unsigned_cases: [(f64, u32); 18] = [
            (f64::NAN, 0),
            (f64::INFINITY, u32::MAX),
            (f64::NEG_INFINITY, 0),
            (0.0, 0),
            (-0.0, 0),
            (0.999_999_999_999_999_9, 0),
            (1.0, 1),
            (255.5, 255),
            (256.0, 256),
            (65_535.9, 65_535),
            (2_147_483_648.0, 2_147_483_648),
            (4_294_967_295.0, u32::MAX),
            (4_294_967_295.9, u32::MAX),
            (4_294_967_296.0, u32::MAX),
            (-0.5, 0),
            (-1.5, 0),
            (f64::MIN_POSITIVE, 0),
            (1e30, u32::MAX),
        ];
        for (x, expected) in unsigned_cases {
            assert_eq!(f64_to_u32(x), expected, "{x} as u32");
        }
        let signed_cases: [(f64, i32); 19] = [
            (f64::NAN, 0),
            (f64::INFINITY, i32::MAX),
            (f64::NEG_INFINITY, i32::MIN),
            (0.0, 0),
            (-0.0, 0),
            (0.999_999_999_999_999_9, 0),
            (-0.5, 0),
            (-1.5, -1),
            (255.5, 255),
            (-255.5, -255),
            (2_147_483_647.0, i32::MAX),
            (2_147_483_647.9, i32::MAX),
            (2_147_483_648.0, i32::MAX),
            (-2_147_483_648.0, i32::MIN),
            (-2_147_483_648.9, i32::MIN),
            (-2_147_483_649.0, i32::MIN),
            (f64::MIN_POSITIVE, 0),
            (1e30, i32::MAX),
            (-1e30, i32::MIN),
        ];
        for (x, expected) in signed_cases {
            assert_eq!(f64_to_i32(x), expected, "{x} as i32");
        }
        let to_u64: [(f64, u64); 6] = [
            (f64::NAN, 0),
            (-1.0, 0),
            (9_007_199_254_740_992.0, 9_007_199_254_740_992),
            (pow2(63), 1 << 63),
            (pow2(64), u64::MAX),
            (f64::INFINITY, u64::MAX),
        ];
        for (x, expected) in to_u64 {
            assert_eq!(f64_to_u64(x), expected, "{x} as u64");
        }
    }

    /// `f64` to `f32` at the edges: the literals are the results of `x as f32`.
    #[test]
    fn the_f32_narrowing_matches_the_as_cast_at_the_edges() {
        assert!(f64_to_f32(f64::NAN).is_nan());
        assert_eq!(f64_to_f32(f64::INFINITY), f32::INFINITY);
        assert_eq!(f64_to_f32(f64::NEG_INFINITY), f32::NEG_INFINITY);
        assert_eq!(f64_to_f32(f64::MAX), f32::INFINITY);
        assert_eq!(f64_to_f32(f64::MIN), f32::NEG_INFINITY);
        assert_eq!(f64_to_f32(0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(f64_to_f32(-0.0).to_bits(), (-0.0_f32).to_bits());
        assert_eq!(f64_to_f32(f64::MIN_POSITIVE).to_bits(), 0);
        assert_eq!(f64_to_f32(1.0), 1.0);
        assert_eq!(f64_to_f32(-2.5), -2.5);
        for narrow in [0.2_f32, 0.1, 1.5e-30, 7.25e20, f32::MAX, f32::MIN_POSITIVE] {
            assert_eq!(f64_to_f32(f64::from(narrow)).to_bits(), narrow.to_bits());
        }
        // The tie between f32::MAX and 2^128 rounds to the even neighbor, which is infinity;
        // one step below the tie stays at f32::MAX.
        let tie = f64::from(f32::MAX) + pow2(103);
        assert_eq!(f64_to_f32(tie), f32::INFINITY);
        assert_eq!(f64_to_f32(f64::from_bits(tie.to_bits() - 1)), f32::MAX);
        // Ties to even next to 1.0: 1 + 2^-24 is half way to the next f32 and rounds down.
        assert_eq!(f64_to_f32(1.0 + pow2(-24)), 1.0);
        assert_eq!(
            f64_to_f32(f64::from_bits((1.0 + pow2(-24)).to_bits() + 1)),
            1.0 + f32::EPSILON
        );
        let wide_step = 3.0 * pow2(-24);
        let narrow_step = 2.0 * f32::EPSILON;
        assert_eq!(
            f64_to_f32(1.0 + wide_step).to_bits(),
            (1.0 + narrow_step).to_bits()
        );
        // The subnormal range: units of 2^-149.
        assert_eq!(f64_to_f32(f64::from(f32::from_bits(1))).to_bits(), 1);
        assert_eq!(f64_to_f32(pow2(-150)).to_bits(), 0);
        assert_eq!(
            f64_to_f32(f64::from_bits(pow2(-150).to_bits() + 1)).to_bits(),
            1
        );
        assert_eq!(f64_to_f32(3.0 * pow2(-150)).to_bits(), 2);
        assert_eq!(
            f64_to_f32(pow2(-126)).to_bits(),
            f32::MIN_POSITIVE.to_bits()
        );
        // 2^-130 is 2^19 units of 2^-149.
        assert_eq!(f64_to_f32(-pow2(-130)).to_bits(), 0x8000_0000 | (1 << 19));
        // Just below the smallest normal rounds up into it.
        let below = f64::from_bits(pow2(-126).to_bits() - 1);
        assert_eq!(f64_to_f32(below).to_bits(), f32::MIN_POSITIVE.to_bits());
    }

    /// The decimal text of a whole `f64` is exact, so it is an oracle for the integer helpers.
    #[test]
    fn the_integer_helpers_agree_with_the_exact_decimal_text() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..3000 {
            let field = 1020 + next(&mut state) % 75;
            let bits = (field << 52) | (next(&mut state) & ((1 << 52) - 1));
            let x = f64::from_bits(bits);
            let text = format!("{:.0}", x.trunc());
            let parsed_wide = text.parse::<u64>().unwrap_or(u64::MAX);
            assert_eq!(f64_to_u64(x), parsed_wide, "{x:e}");
            let expected_u32 = u32::try_from(parsed_wide).unwrap_or(u32::MAX);
            assert_eq!(f64_to_u32(x), expected_u32, "{x:e}");
            let expected_signed = i32::try_from(parsed_wide).unwrap_or(i32::MAX);
            assert_eq!(f64_to_i32(x), expected_signed, "{x:e}");
            let expected_negative = i64::try_from(parsed_wide)
                .map_or(i32::MIN, |m| i32::try_from(-m).unwrap_or(i32::MIN));
            assert_eq!(f64_to_i32(-x), expected_negative, "-{x:e}");
        }
    }

    /// A correctly rounded parse of the exact decimal text of an `f64` is an oracle for the
    /// narrowing, including the ties that the random mantissas are steered onto.
    #[test]
    fn the_f32_narrowing_agrees_with_the_exact_decimal_text() {
        let mut state = 0xD1B5_4A32_D192_ED03_u64;
        for round in 0..3000_u64 {
            let field = 873 + next(&mut state) % 295;
            let mut mantissa = next(&mut state) & ((1 << 52) - 1);
            let high = mantissa & !((1 << 29) - 1);
            match round % 4 {
                // Exactly half way between two f32 values, and one step either side of it.
                1 => mantissa = high | (1 << 28),
                2 => mantissa = (high | (1 << 28)) + 1,
                3 => mantissa = high | ((1 << 28) - 1),
                _ => {}
            }
            let sign = (next(&mut state) & 1) << 63;
            let x = f64::from_bits(sign | (field << 52) | mantissa);
            let exact = format!("{x:.1100e}");
            let expected: f32 = exact.parse().expect("the text parses");
            assert_eq!(f64_to_f32(x).to_bits(), expected.to_bits(), "{x:e}");
        }
    }
}
