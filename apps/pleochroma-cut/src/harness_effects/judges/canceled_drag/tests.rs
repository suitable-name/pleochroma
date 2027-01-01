//! The two halves of "leaves the layer where the drag left it", with the broken products.

use super::problem;

/// A handle's place, when the window gave one.
type Place = Option<(f32, f32)>;

struct Case {
    dragged: Place,
    after_cancel: Place,
    later: Place,
    check: Option<&'static str>,
}

const fn case(
    dragged: Place,
    after_cancel: Place,
    later: Place,
    check: Option<&'static str>,
) -> Case {
    Case {
        dragged,
        after_cancel,
        later,
        check,
    }
}

const AT: Place = Some((0.62, 0.40));
const KEEPS: Option<&str> = Some("pattern-pointer-cancel-keeps");
const MOVED_LATER: Option<&str> = Some("pattern-pointer-cancel");

#[test]
fn a_cancel_that_moves_the_layer_is_a_finding() {
    let origin = Some((0.0, 0.0));
    let cases = [
        case(AT, AT, AT, None),
        case(AT, Some((0.62005, 0.40)), AT, None),
        case(AT, origin, origin, KEEPS),
        case(AT, Some((0.62, 0.41)), AT, KEEPS),
        case(AT, AT, Some((0.92, 0.40)), MOVED_LATER),
        case(None, AT, AT, KEEPS),
        case(AT, None, AT, KEEPS),
        case(AT, AT, None, MOVED_LATER),
    ];
    for (number, row) in cases.iter().enumerate() {
        let found = problem(row.dragged, row.after_cancel, row.later);
        assert_eq!(found.map(|(check, _)| check), row.check, "row {number}");
    }

    assert_eq!(
        problem(AT, origin, origin).map(|(_, sentence)| sentence),
        Some("the cancel moved the handle: Some((0.62, 0.4)) -> Some((0.0, 0.0))".to_owned())
    );
    assert_eq!(
        problem(AT, AT, Some((0.92, 0.40))).map(|(_, sentence)| sentence),
        Some(
            "a move after a canceled drag moved the handle: Some((0.62, 0.4)) -> Some((0.92, 0.4))"
                .to_owned()
        )
    );
}
