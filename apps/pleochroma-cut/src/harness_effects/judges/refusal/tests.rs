//! Each broken product gives its check, and only that.

use super::RefusedOffset;

const GOOD: RefusedOffset<'static> = RefusedOffset {
    typed: "1.5x",
    said: Some("Cheater offset '1.5x' is not a number."),
    draft: "1.5x",
    shown: Some("1.5x"),
    design_kept: true,
    solve_started: false,
};

/// The check names of `seen`.
fn checks(seen: RefusedOffset<'_>) -> Vec<&'static str> {
    seen.problems("leaving")
        .into_iter()
        .map(|(check, _)| check)
        .collect()
}

#[test]
fn a_refusal_that_is_not_shown_or_not_kept_is_named() {
    assert_eq!(GOOD.problems("leaving"), [] as [(&str, String); 0]);

    let silent = RefusedOffset { said: None, ..GOOD };
    assert_eq!(
        silent.problems("leaving"),
        [(
            "refused-offset-says-why",
            "leaving: the message reads None".to_owned()
        )]
    );
    let earlier = RefusedOffset {
        said: Some("Cheater offset 'abc' is not a number."),
        ..GOOD
    };
    assert_eq!(checks(earlier), ["refused-offset-says-why"]);

    let dropped = RefusedOffset { draft: "", ..GOOD };
    assert_eq!(
        dropped.problems("leaving"),
        [(
            "refused-offset-keeps-draft",
            "leaving: held draft \"\", field Some(\"1.5x\")".to_owned()
        )]
    );
    for shown in [None, Some("0")] {
        let lost = RefusedOffset { shown, ..GOOD };
        assert_eq!(checks(lost), ["refused-offset-keeps-draft"], "{shown:?}");
    }

    let changed = RefusedOffset {
        design_kept: false,
        ..GOOD
    };
    assert_eq!(
        changed.problems("leaving"),
        [(
            "refused-offset-changes-nothing",
            "leaving: the design changed".to_owned()
        )]
    );
    let solved = RefusedOffset {
        solve_started: true,
        ..GOOD
    };
    assert_eq!(
        solved.problems("leaving"),
        [(
            "refused-offset-runs-no-solve",
            "leaving: a solve was started".to_owned()
        )]
    );

    let all = RefusedOffset {
        said: None,
        draft: "",
        design_kept: false,
        solve_started: true,
        ..GOOD
    };
    assert_eq!(
        checks(all),
        [
            "refused-offset-says-why",
            "refused-offset-keeps-draft",
            "refused-offset-changes-nothing",
            "refused-offset-runs-no-solve",
        ]
    );
}
