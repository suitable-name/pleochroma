//! The groups of rows of the Tier form: what leaving a field or Enter does in each, whose error a
//! retyped field clears, and which meet kind a segment stands for.

use pleochroma_cut_ui_units::{
    AccessibleRole, EditorModel, PreferencesModel, TierDraft, click, exists, find, keys,
    on_ui_thread, pump, type_text,
};
use slint::ComponentHandle;

use crate::tier_bench::TierBench;

/// A bench whose inspector shows the whole form.
fn tall_bench() -> TierBench {
    let bench = TierBench::new();
    bench.ui.set_view_height(3000.0);
    bench
        .ui
        .global::<EditorModel>()
        .set_inspector_height(2800.0);
    pump(0);
    bench
}

/// The tall bench with a blank new tier in the form.
fn new_tier() -> TierBench {
    let bench = tall_bench();
    bench.press(AccessibleRole::Button, "+ Add Tier");
    drop(bench.saved.take());
    bench
}

/// Gives the text field labelled `label` the keyboard by a click.
fn focus_field(bench: &TierBench, label: &str) {
    click(&find(&bench.ui, AccessibleRole::TextInput, label));
    pump(0);
}

/// Replaces the text of the field labelled `label` and leaves it.
fn replace_and_leave(bench: &TierBench, label: &str, text: &str) {
    focus_field(bench, label);
    keys(&bench.ui, "Ctrl+A");
    type_text(&bench.ui, text);
    keys(&bench.ui, "Tab");
    pump(0);
}

#[test]
fn a_tier_field_that_is_left_applies_its_text_from_every_group() {
    on_ui_thread(|| {
        let saved_tier = || {
            let bench = tall_bench();
            bench.pick(2);
            drop(bench.saved.take());
            bench
        };
        let only = |angle: &str| [(2, angle.to_owned())];

        let bench = saved_tier();
        bench.type_angle("42.5");
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(bench.saved.take(), only("42.5"), "angle left");
        assert_eq!(bench.angle(2), "42.5");

        let bench = saved_tier();
        bench.press(AccessibleRole::RadioButton, "Cut to Depth (mm)");
        assert_eq!(
            bench.saved.take(),
            [] as [(i32, String); 0],
            "the kind waits"
        );
        let depth = find(&bench.ui, AccessibleRole::TextInput, "Value in Millimeters");
        let depth_hint = depth.accessible_description().unwrap_or_default();
        assert!(depth_hint.contains("depth"), "{depth_hint}");
        focus_field(&bench, "Value in Millimeters");
        type_text(&bench.ui, "0.8");
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(bench.saved.take(), only("35"), "value left");

        for (label, text, hint) in [
            ("Facet Name", "C9", "referenced by other tiers"),
            ("Index Positions", "0, 24", "positions on the index wheel"),
        ] {
            let bench = saved_tier();
            let said = find(&bench.ui, AccessibleRole::TextInput, label)
                .accessible_description()
                .unwrap_or_default();
            assert!(said.contains(hint), "{label}: {said}");
            replace_and_leave(&bench, label, text);
            assert_eq!(bench.saved.take(), only("35"), "{label} left");
        }

        let bench = saved_tier();
        bench.type_angle("42.5");
        keys(&bench.ui, "Return");
        pump(0);
        assert_eq!(bench.saved.take(), only("42.5"), "angle entered");
        assert_eq!(bench.angle(2), "42.5");

        let bench = new_tier();
        bench.type_angle("41");
        keys(&bench.ui, "Tab");
        pump(0);
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0], "a new tier");
        bench.angle_field().invoke_accessible_default_action();
        keys(&bench.ui, "Return");
        pump(0);
        assert_eq!(bench.saved.take(), [(-1, "41".to_owned())]);
    });
}

/// The field whose error is marked, the meet kind chosen before and the field typed into.
struct Retyped {
    marked: &'static str,
    meets: Option<&'static str>,
    typed_into: &'static str,
    cleared: bool,
}

#[test]
fn a_retyped_field_clears_its_own_error_only() {
    const fn case(
        marked: &'static str,
        meets: Option<&'static str>,
        typed_into: &'static str,
        cleared: bool,
    ) -> Retyped {
        Retyped {
            marked,
            meets,
            typed_into,
            cleared,
        }
    }
    on_ui_thread(|| {
        let cases = [
            case("angle", None, "Angle in Degrees", true),
            case("constraint", None, "Angle in Degrees", false),
            case(
                "constraint",
                Some("Exact Scale Value"),
                "Exact Scale Value",
                true,
            ),
            case("name", None, "Facet Name", true),
            case("", None, "Angle in Degrees", false),
        ];
        for (row, case) in cases.into_iter().enumerate() {
            let bench = new_tier();
            if let Some(kind) = case.meets {
                bench.press(AccessibleRole::RadioButton, kind);
            }
            let model = bench.ui.global::<EditorModel>();
            model.set_tier_form_error("Wrong.".into());
            model.set_tier_form_error_field(case.marked.into());
            pump(0);
            if case.typed_into == "Angle in Degrees" {
                bench.angle_field().invoke_accessible_default_action();
            } else {
                focus_field(&bench, case.typed_into);
            }
            type_text(&bench.ui, "1");
            pump(0);

            let (error, field) = if case.cleared {
                ("", "")
            } else {
                ("Wrong.", case.marked)
            };
            assert_eq!(model.get_tier_form_error(), error, "row {row}");
            assert_eq!(model.get_tier_form_error_field(), field, "row {row}");
        }
    });
}

/// Presses the segments of Meets in turn and reads the kind and the unit of the draft.
fn pressed_kinds(bench: &TierBench, labels: &[&str]) -> Vec<i32> {
    labels
        .iter()
        .map(|&label| {
            bench.press(AccessibleRole::RadioButton, label);
            let draft = bench.ui.global::<TierDraft>();
            let kind = draft.get_tier_constraint_kind();
            assert_eq!(
                draft.get_tier_constraint_share(),
                kind == 4 || kind == 5,
                "{label}"
            );
            kind
        })
        .collect()
}

#[test]
fn a_meets_position_and_its_kind_are_not_the_same_number() {
    const GIRDLE: &str = "Girdle Thickness (%)";
    const TABLE: &str = "Table Width (%)";
    on_ui_thread(|| {
        let bench = new_tier();
        assert_eq!(
            pressed_kinds(
                &bench,
                &[
                    "Unspecified Vertex",
                    "Named Facet(s)",
                    "Center Point",
                    "Exact Scale Value",
                    "Cut to Depth (mm)",
                    GIRDLE,
                    TABLE,
                ],
            ),
            [0, 1, 6, 2, 3, 4, 5]
        );

        let draft = bench.ui.global::<TierDraft>();
        draft.set_tier_constraint_kind(0);
        draft.set_tier_constraint_share(false);
        bench.ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(600);
        assert!(!exists(&bench.ui, "Exact Scale Value"));
        assert_eq!(
            pressed_kinds(
                &bench,
                &[
                    "Unspecified Vertex",
                    "Named Facet(s)",
                    "Center Point",
                    "Cut to Depth (mm)",
                    GIRDLE,
                    TABLE,
                ],
            ),
            [0, 1, 6, 3, 4, 5]
        );

        draft.set_tier_constraint_kind(2);
        draft.set_tier_constraint_share(false);
        pump(600);
        drop(find(
            &bench.ui,
            AccessibleRole::RadioButton,
            "Exact Scale Value",
        ));
    });
}
