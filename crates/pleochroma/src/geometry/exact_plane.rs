//! Exact determinant signs for ambiguous intersections of finite half-spaces.
//!
//! A finite f64 is an integer significand times a power of two. The 24
//! determinant terms are products of four such significands. Separate
//! nonnegative fixed-size integers hold the positive and negative terms;
//! their comparison gives the exact sign, including exact concurrence.

use std::cmp::Ordering;

const MIN_EXPONENT: i32 = -1074 * 4;
// The largest finite binary64 has magnitude below 2^1024. Four factors and
// the sum of at most 24 terms need at most 4101 integer bits above exponent 0.
const LIMBS: usize = 132;
const MASK: u128 = (1_u128 << 64) - 1;

#[derive(Clone, Copy)]
struct Binary {
    significand: u64,
    power: i32,
    negative: bool,
}

impl Binary {
    fn new(value: f64) -> Self {
        let bits = value.to_bits();
        let exponent = u16::try_from((bits >> 52) & 0x7ff).expect("exponent field is 11 bits");
        let significand = bits & ((1 << 52) - 1);
        let (significand, power) = if exponent == 0 {
            (significand, -1074)
        } else {
            (significand | (1 << 52), i32::from(exponent) - 1075)
        };
        Self {
            significand,
            power,
            negative: value.is_sign_negative(),
        }
    }
}

fn add_word(total: &mut [u64; LIMBS], mut at: usize, mut word: u64) {
    while word != 0 {
        let (sum, carry) = total[at].overflowing_add(word);
        total[at] = sum;
        at += 1;
        word = u64::from(carry);
    }
}

fn add_product(
    terms: [Binary; 4],
    parity: bool,
    positive: &mut [u64; LIMBS],
    negative: &mut [u64; LIMBS],
) {
    if terms.iter().any(|term| term.significand == 0) {
        return;
    }
    let mut digits = [1_u64, 0, 0, 0];
    let mut sign = parity;
    let mut exponent = -MIN_EXPONENT;
    for term in terms {
        let mut carry = 0;
        for word in &mut digits {
            let wide = u128::from(*word) * u128::from(term.significand) + carry;
            *word = u64::try_from(wide & MASK).expect("masked product fits in one word");
            carry = wide >> 64;
        }
        sign ^= term.negative;
        exponent += term.power;
    }
    let exponent = usize::try_from(exponent).expect("four finite factors have a bounded exponent");
    let (skip, shift) = (exponent / 64, exponent % 64);
    let total = if sign { negative } else { positive };
    for (index, word) in digits.into_iter().enumerate() {
        add_word(total, skip + index, word << shift);
        if shift != 0 {
            add_word(total, skip + index + 1, word >> (64 - shift));
        }
    }
}

/// Exact sign of a 4x4 determinant of finite f64 coefficients.
pub(super) fn determinant_sign(rows: [[f64; 4]; 4]) -> Ordering {
    const PERMUTATIONS: [([usize; 4], bool); 24] = [
        ([0, 1, 2, 3], false),
        ([0, 1, 3, 2], true),
        ([0, 2, 1, 3], true),
        ([0, 2, 3, 1], false),
        ([0, 3, 1, 2], false),
        ([0, 3, 2, 1], true),
        ([1, 0, 2, 3], true),
        ([1, 0, 3, 2], false),
        ([1, 2, 0, 3], false),
        ([1, 2, 3, 0], true),
        ([1, 3, 0, 2], true),
        ([1, 3, 2, 0], false),
        ([2, 0, 1, 3], false),
        ([2, 0, 3, 1], true),
        ([2, 1, 0, 3], true),
        ([2, 1, 3, 0], false),
        ([2, 3, 0, 1], false),
        ([2, 3, 1, 0], true),
        ([3, 0, 1, 2], true),
        ([3, 0, 2, 1], false),
        ([3, 1, 0, 2], false),
        ([3, 1, 2, 0], true),
        ([3, 2, 0, 1], true),
        ([3, 2, 1, 0], false),
    ];
    let rows = rows.map(|row| row.map(Binary::new));
    let (mut positive, mut negative) = ([0; LIMBS], [0; LIMBS]);
    for ([a, b, c, d], parity) in PERMUTATIONS {
        add_product(
            [rows[0][a], rows[1][b], rows[2][c], rows[3][d]],
            parity,
            &mut positive,
            &mut negative,
        );
    }
    positive.iter().rev().cmp(negative.iter().rev())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_orientation_resolves_one_ulp_and_subnormal_distances() {
        let rows = [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0, 1.0],
        ];
        assert_eq!(determinant_sign(rows), Ordering::Equal);
        let mut outside = rows;
        outside[3][3] = 1.0_f64.next_down();
        assert_eq!(determinant_sign(outside), Ordering::Less);
        outside.swap(1, 2);
        assert_eq!(determinant_sign(outside), Ordering::Greater);
        let tiny = f64::from_bits(1);
        assert_eq!(
            determinant_sign([
                [tiny, 0.0, 0.0, 0.0],
                [0.0, tiny, 0.0, 0.0],
                [0.0, 0.0, tiny, 0.0],
                [0.0, 0.0, 0.0, tiny],
            ]),
            Ordering::Greater,
        );
    }
}
