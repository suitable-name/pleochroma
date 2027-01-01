//! Tests of the index wheel's geometry: box coordinates as fractions, narrowed through the
//! workspace's one `f64`-to-`f32` helper.

use super::{BOX, fraction};

/// A box coordinate becomes the nearest `f32` fraction of the box: the helper rounds like a
/// plain cast, pinned where the dial uses it.
#[test]
fn a_dial_fraction_is_the_nearest_f32() {
    assert_eq!(fraction(BOX / 2.0), 0.5_f32);
    assert_eq!(fraction(BOX), 1.0);
    assert_eq!(fraction(BOX / 3.0), 0.333_333_34_f32);
}
