use super::*;

/// The restored ids, the planned ids and the sentence.
type Replanned = (&'static [i32], &'static [i32], Option<&'static str>);

#[test]
fn a_restored_design_must_be_in_the_new_plan() {
    let none = "the plan's first layout names no design";
    let cases: [Replanned; 5] = [
        (&[3, 5, 8], &[5], None),
        (&[3, 5, 8], &[8, 3], None),
        (&[3, 5, 8], &[], Some(none)),
        (&[3, 5], &[5, 9], Some("design 9 was never excluded")),
        (&[], &[5], Some("design 5 was never excluded")),
    ];
    for (restored, planned, expected) in cases {
        assert_eq!(
            replanned_problem(restored, planned).as_deref(),
            expected,
            "{restored:?} {planned:?}"
        );
    }
}

#[test]
fn a_forgotten_size_is_a_finding() {
    let widths = [
        ("Block 42 \u{d7} 30 \u{d7} 25 mm \u{b7} Quartz", None),
        (
            "Block 40 \u{d7} 30 \u{d7} 25 mm",
            Some("Save: the rough reads \"Block 40 \u{d7} 30 \u{d7} 25 mm\", not 42 mm"),
        ),
        (
            "Block 42.5 \u{d7} 30 \u{d7} 25 mm",
            Some("Save: the rough reads \"Block 42.5 \u{d7} 30 \u{d7} 25 mm\", not 42 mm"),
        ),
        ("", Some("Save: the rough reads \"\", not 42 mm")),
    ];
    for (summary, expected) in widths {
        assert_eq!(
            width_problem("Save", summary, "42").as_deref(),
            expected,
            "{summary:?}"
        );
    }

    let stored = [
        (44.0, None),
        (44.0 + 1e-12, None),
        (42.0, Some("Plan: the stored rough is 42 mm wide, not 44")),
        (f64::NAN, Some("Plan: the stored rough is NaN mm wide, not 44")),
    ];
    for (width, expected) in stored {
        assert_eq!(
            stored_width_problem("Plan", width, 44.0).as_deref(),
            expected,
            "{width}"
        );
    }
}
