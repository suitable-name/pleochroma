//! What the rough's errors say and which error a fault becomes (the mapping
//! and the wording of errors).

use super::{
    HullError, MeshError, RoughBase, ShapeError,
    tests_inclusions_analytic::{kinds, plain, shell, with_box},
};

/// A hull id that is not registered is an unavailable outline, not "the cuts remove all
/// material", and the two read differently.
#[test]
fn an_unregistered_hull_has_no_outline_and_is_not_an_empty_rough() {
    let base = RoughBase::Hull {
        id: 0x0123_4567_89ab_cdef,
        x_mm: 10.0,
        y_mm: 10.0,
        z_mm: 10.0,
    };
    assert_eq!(base.validate(), Err(ShapeError::OutlineUnavailable));
    assert_eq!(
        base.to_halfspaces(false),
        Err(ShapeError::OutlineUnavailable)
    );
    assert_eq!(base.vertices(false), Err(ShapeError::OutlineUnavailable));
    let unavailable = ShapeError::OutlineUnavailable.to_string();
    let empty = ShapeError::NothingLeft.to_string();
    assert_ne!(unavailable, empty);
    assert!(!unavailable.contains("nothing is left"), "{unavailable}");
    assert!(empty.contains("cuts remove all material"), "{empty}");
}

/// A setback a little over the face reads with the digits that tell the two lengths
/// apart, not "8.0 mm is longer than 8.0 mm".
#[test]
fn a_setback_a_little_over_the_face_prints_digits_that_tell_it_apart() {
    let text = ShapeError::BadSetback {
        index: 0,
        setback_mm: 8.04,
        face_mm: 8.0,
    }
    .to_string();
    assert_eq!(
        text,
        "Cut 1: the setback 8.04 mm is longer than the face (8.00 mm)."
    );
}

/// A margin that is negative or not a number is refused as such on the route of a block,
/// a cylinder and a pebble too, and never taken for no margin.
#[test]
fn a_bad_margin_is_refused_for_every_kind_of_rough() {
    for (name, base) in kinds() {
        for margin in [-0.1, f64::NAN, f64::INFINITY] {
            assert_eq!(
                plain(base).with_inclusions_added(&[shell([10.0; 3], 4.0)], margin),
                Err(HullError::BadMargin),
                "{name}: {margin}"
            );
        }
    }
}

/// A body that crosses an inclusion the rough already has is an overlap whether or not a
/// margin is asked for; only a body that fits without its margin is "too close".
#[test]
fn an_overlap_is_not_blamed_on_the_margin() {
    let (_, block) = kinds()[0];
    let one = with_box(block);
    for margin in [0.0, 0.3] {
        assert_eq!(
            one.with_inclusions_added(&[shell([12.0, 10.0, 10.0], 8.0)], margin),
            Err(HullError::Inclusion(MeshError::InclusionsOverlap)),
            "margin {margin}"
        );
    }
}
