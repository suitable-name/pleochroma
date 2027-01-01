//! Arithmetic sequences in the tier form's index field.

use super::indices::{MAX_INDEX_LIST_LEN, POSITION_LIMIT};
use crate::loading::number_expr::echo;

/// Return unwrapped values for `start:step:stop`. Malformed tokens retain
/// the ordinary index parser's diagnostic. Count first so that an overlong
/// request is reported even if its first two positions would coincide.
pub(super) fn parse_colon_sequence(
    token: &str,
) -> Result<Option<impl ExactSizeIterator<Item = f64>>, String> {
    let Some(parts) = sequence_parts(token) else {
        return Ok(None);
    };
    let [Some(first), Some(stride), Some(limit)] = parts.map(Decimal::from_part) else {
        let token = echo(token);
        return Err(format!(
            "Index sequence '{token}' has an exponent outside the supported range. \
             Use a smaller exponent magnitude."
        ));
    };
    if stride.mantissa.is_empty() {
        return Ok(None);
    }
    let before_stop = |k| strictly_before_stop(first, stride, limit, k);
    if before_stop(POSITION_LIMIT) {
        let token = echo(token);
        return Err(format!(
            "Index sequence '{token}' gives more than {MAX_INDEX_LIST_LEN} positions; \
             a tier takes at most {MAX_INDEX_LIST_LEN}."
        ));
    }
    // Find the first excluded term. The upper bound itself is already excluded.
    let mut low = 0;
    let mut high = POSITION_LIMIT;
    while low < high {
        let middle = high.midpoint(low);
        if before_stop(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(Some((0..low).map(move |k| {
        f64::from(k).mul_add(stride.value, first.value)
    })))
}

fn sequence_parts(token: &str) -> Option<[(&str, f64); 3]> {
    fn finite(text: &str) -> Option<(&str, f64)> {
        let text = text.trim();
        let value = text.parse::<f64>().ok()?;
        value.is_finite().then_some((text, value))
    }

    let (first, rest) = token.split_once(':')?;
    let (stride, limit) = rest.split_once(':')?;
    Some([finite(first)?, finite(stride)?, finite(limit)?])
}

/// Retain the decimal spelling for endpoint comparisons and the parsed value
/// for generation. Only a genuinely zero mantissa may ignore its exponent.
/// A very small nonzero number can round to zero as a float.
#[derive(Clone, Copy)]
struct Decimal<'a> {
    value: f64,
    mantissa: &'a str,
    low: i64,
    high: i64,
}

impl<'a> Decimal<'a> {
    fn from_part((text, value): (&'a str, f64)) -> Option<Self> {
        let unsigned = text.trim_start_matches(['+', '-']);
        let (mantissa, power) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
        if mantissa.bytes().all(|b| matches!(b, b'0' | b'.')) {
            return Some(Self {
                value,
                mantissa: "",
                low: 0,
                high: 0,
            });
        }
        let exponent = power.parse::<i64>().ok()?;
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        Some(Self {
            value,
            mantissa,
            low: exponent.checked_sub(i64::try_from(fraction.len()).ok()?)?,
            high: exponent.checked_add(i64::try_from(whole.len()).ok()?)?,
        })
    }

    fn digits(self, factor: i32) -> impl Iterator<Item = i32> + 'a {
        let signed = if self.value.is_sign_negative() {
            -factor
        } else {
            factor
        };
        self.mantissa
            .bytes()
            .rev()
            .filter(|&b| b != b'.')
            .map(move |b| signed * i32::from(b - b'0'))
    }
}

/// Test the sign of (start + k * step - stop) in the direction of travel.
/// Rounding the inputs to binary first can put an exact stop such as
/// `0.1 + 3 * 0.7` below `2.2`, while an epsilon can discard a genuinely
/// distinct position. Add the three signed decimal terms column by column.
/// Floor division carries a negative remainder all the way to the sign,
/// so no digits of the result need to be stored. Each column has at most
/// two single digits and one digit multiplied by the bounded counter.
fn strictly_before_stop<'a>(
    first: Decimal<'a>,
    stride: Decimal<'a>,
    limit: Decimal<'a>,
    k: u16,
) -> bool {
    let direction = if stride.value.is_sign_negative() {
        -1
    } else {
        1
    };
    let mut terms = [
        (first.low, first.digits(direction)),
        (stride.low, stride.digits(direction * i32::from(k))),
        (limit.low, limit.digits(-direction)),
    ];
    let mut carry = 0_i32;
    let mut place = first.low.min(stride.low).min(limit.low);
    let end = first.high.max(stride.high).max(limit.high);
    while place < end {
        let mut next = end;
        for (low, digits) in &mut terms {
            if place < *low {
                next = next.min(*low);
            } else if let Some(digit) = digits.next() {
                carry += digit;
                next = place + 1;
            }
        }
        carry = carry.div_euclid(10);
        // Empty columns cannot change a sign-extended carry. Jump across
        // exponent gaps once it stabilizes, even for inputs like 1e-999999999.
        place = if matches!(carry, -1 | 0) {
            next
        } else {
            place + 1
        };
    }
    carry < 0
}
