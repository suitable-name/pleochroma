//! Which gesture a queued drag sample belongs to, for both apps.

use super::super::{DragValue, GestureSamples, HandleKind, value_fits};

/// A queued sample edits only the gesture that posted it. After a new press
/// the sample of the earlier gesture is refused even for the same tier and handle, as is one
/// for another tier or handle. Fails if the gesture number is not compared (the desktop and the
/// web app compared the tier and, on the desktop, the handle only).
#[test]
fn a_queued_sample_of_an_earlier_gesture_is_refused() {
    let value = DragValue::AngleDeg(40.0);
    let handle = (2, HandleKind::Angle);
    let mut samples = GestureSamples::new();
    let first = samples.press();
    samples.post(first);
    assert!(samples.takes(first, handle, 2, value), "its own sample");
    assert!(!samples.takes(first, handle, 1, value), "another tier");
    assert!(
        !samples.takes(first, handle, 2, DragValue::Mast(1.0)),
        "another handle"
    );
    // Another press of the same handle before the queue delivered.
    let second = samples.press();
    assert_ne!(second, first);
    assert!(
        !samples.takes(second, handle, 2, value),
        "the queued sample is the first gesture's"
    );
    samples.post(second);
    assert!(samples.takes(second, handle, 2, value), "its own sample");
}

/// A queued value only edits the handle kind it was made for, so a value
/// of the previous gesture cannot move another handle of the same row.
#[test]
fn a_drag_value_only_fits_the_handle_kind_it_was_made_for() {
    let kinds = [HandleKind::Angle, HandleKind::Depth, HandleKind::Index];
    let values = [
        DragValue::AngleDeg(40.0),
        DragValue::Mast(1.5),
        DragValue::IndexTeeth(2),
    ];
    for (k, kind) in kinds.into_iter().enumerate() {
        for (v, value) in values.into_iter().enumerate() {
            assert_eq!(value_fits(kind, value), k == v, "{kind:?} / {value:?}");
        }
    }
}
