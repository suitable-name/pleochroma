//! Read the index field in input order with one token of lookahead.

use super::{INDEX_TOLERANCE, sequence::parse_colon_sequence};
use crate::loading::number_expr::{ECHO_LIMIT, echo, echo_chars};
use std::{collections::BTreeSet, fmt::Display};

// A small counter can be converted losslessly to both usize and f64.
pub(super) const POSITION_LIMIT: u16 = 720;

/// Maximum total number of positions in one tier, matching the largest ASC gear.
pub const MAX_INDEX_LIST_LEN: usize = POSITION_LIMIT as usize;

/// Parses a tier form's index field into validated index-wheel positions.
///
/// Tokens separated by commas, spaces or semicolons may be plain numbers,
/// `start:step:stop` sequences or `base xN` orbits. A sequence stops strictly
/// before the unwrapped decimal endpoint in the direction of travel. An orbit
/// requires a positive fold count no larger than the gear's tooth count on a
/// positive gear. Both shorthands wrap the generated positions onto the gear.
///
/// The result keeps input order and typed values, including a closing tooth
/// such as `96` on a 96-tooth gear. That tooth and `0` name the same position.
/// The tier, concave and Generate steps forms share this parser.
///
/// # Errors
///
/// Names the offending entry if a position is invalid, nonfinite, off the gear
/// or within the orbit tolerance of an earlier position around the ring.
/// A shorthand or list exceeding [`MAX_INDEX_LIST_LEN`] positions is rejected
/// before expanding the offending entry. Quoted entries are shortened after
/// 40 characters. Validation always uses the complete tokens.
pub fn parse_index_list(indices: &str, gear_teeth_abs: u32) -> Result<Vec<f64>, String> {
    let gear = f64::from(gear_teeth_abs);
    let mut list = IndexList {
        gear,
        values: Vec::new(),
        positions: BTreeSet::new(),
    };
    let mut tokens = indices
        .split([',', ' ', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .peekable();

    while let Some(token) = tokens.next() {
        let remaining = MAX_INDEX_LIST_LEN - list.values.len();
        if let Some(sequence) = parse_colon_sequence(token)? {
            if sequence.len() > remaining {
                return Err(list_too_long(echo(token)));
            }
            for current in sequence {
                let value = wheel_position(current, gear);
                list.push(value, || format!("{value} (from '{}')", echo(token)))?;
            }
            continue;
        }
        let base = token
            .parse::<f64>()
            .map_err(|_| format!("Index '{}' is not a number.", echo(token)))?;
        if let Some(&next) = tokens.peek()
            && let Some(count) = validated_fold_count(token, next, gear_teeth_abs, remaining)?
        {
            tokens.next();
            // A zero gear has no orbit. Keep its original single-base behavior.
            let folds = if gear_teeth_abs == 0 { 1 } else { count };
            let step = gear / f64::from(folds);
            for k in 0..folds {
                let value = wheel_position(f64::from(k).mul_add(step, base), gear);
                list.push(value, || {
                    format!("{value} (from '{}')", orbit_echo(token, next))
                })?;
            }
        } else {
            if remaining == 0 {
                return Err(list_too_long(echo(token)));
            }
            list.push(base, || echo(token))?;
        }
    }
    Ok(list.values)
}

fn orbit_echo(base: &str, suffix: &str) -> String {
    echo_chars(base.chars().chain([' ']).chain(suffix.chars()))
}

fn list_too_long(label: impl Display) -> String {
    format!(
        "Index list '{label}' is longer than {MAX_INDEX_LIST_LEN} positions; \
         a tier takes at most {MAX_INDEX_LIST_LEN}."
    )
}

/// Reads a positive `xN` or `XN` suffix and checks both bounds before the
/// caller can generate even the first position. Unrecognized suffixes (including
/// `x0`) remain ordinary tokens for the usual "not a number" diagnostic.
pub(super) fn validated_fold_count(
    token: &str,
    next: &str,
    gear_teeth_abs: u32,
    remaining: usize,
) -> Result<Option<u16>, String> {
    let Some(fold_count) = next
        .strip_prefix(['x', 'X'])
        .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
        .map(|digits| digits.trim_start_matches('0'))
        .filter(|digits| !digits.is_empty())
    else {
        return Ok(None);
    };
    // A digit string overflowing u32 already exceeds every possible gear.
    let parsed = fold_count.parse::<u32>().ok();
    if gear_teeth_abs > 0 && parsed.is_none_or(|n| n > gear_teeth_abs) {
        let shown = orbit_echo(token, next);
        // Never present a shortened number as the actual count.
        if fold_count.len() > ECHO_LIMIT {
            return Err(format!(
                "Index shorthand '{shown}' asks for more positions than the {gear_teeth_abs} teeth on this gear."
            ));
        }
        return Err(format!(
            "Index shorthand '{shown}' asks for {fold_count} positions, \
             but this gear has only {gear_teeth_abs} teeth."
        ));
    }
    let count = parsed
        .and_then(|n| u16::try_from(n).ok())
        .filter(|&n| usize::from(n) <= remaining)
        .ok_or_else(|| list_too_long(orbit_echo(token, next)))?;
    Ok(Some(count))
}

struct IndexList {
    gear: f64,
    values: Vec<f64>,
    positions: BTreeSet<u64>,
}

impl IndexList {
    fn push(&mut self, value: f64, label: impl FnOnce() -> String) -> Result<(), String> {
        if !value.is_finite() {
            return Err(format!("Index '{}' must be a finite number.", label()));
        }
        let gear = self.gear;
        if value < 0.0 || value > gear {
            return Err(format!(
                "Index '{}' is off the gear. \
                 Indices run from 0 to {gear} on this gear.",
                label()
            ));
        }
        // For finite nonnegative positions the bits sort in numeric order.
        // Normalize signed zero in the lookup key only.
        let position = wheel_position(value, gear).abs();
        let key = position.to_bits();
        let left = self
            .positions
            .range(..key)
            .next_back()
            .or_else(|| self.positions.last());
        let right = self
            .positions
            .range(key..)
            .next()
            .or_else(|| self.positions.first());
        if [left, right]
            .into_iter()
            .flatten()
            .any(|&neighbor| ring_gap(position, f64::from_bits(neighbor), gear) <= INDEX_TOLERANCE)
        {
            return Err(format!("Index '{}' is listed more than once.", label()));
        }
        self.positions.insert(key);
        self.values.push(value);
        Ok(())
    }
}

/// Wrap a generated position or lookup key only when the gear exists.
fn wheel_position(value: f64, gear: f64) -> f64 {
    if gear <= 0.0 {
        return value;
    }
    let position = value.rem_euclid(gear);
    // For a tiny negative result, the final addition can round up to the gear.
    if position >= gear { 0.0 } else { position }
}

/// Shortest distance around a wheel, or ordinary distance without a wheel.
pub(super) fn ring_gap(a: f64, b: f64, gear: f64) -> f64 {
    let gap = (a - b).abs();
    if gear > 0.0 {
        let wrapped = gap.rem_euclid(gear);
        wrapped.min(gear - wrapped)
    } else {
        gap
    }
}
