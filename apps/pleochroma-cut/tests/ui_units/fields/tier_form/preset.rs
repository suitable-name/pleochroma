//! "Girdle Facet Preset" from the Add Tier menu and from the button of a new tier's form.

use pleochroma_cut_ui_units::{
    AccessibleRole, EditorModel, TierDraft, exists, find, on_ui_thread, pump,
};
use slint::ComponentHandle;

use crate::tier_bench::TierBench;

const FORM_BUTTON: &str = "Girdle Facet Preset (90\u{b0}, Scale = 1)";

fn angle_reads(bench: &TierBench) -> String {
    bench
        .angle_field()
        .accessible_value()
        .unwrap_or_default()
        .to_string()
}

/// The bench with tier C1 (row 2) picked and `text` typed into its Angle field, not entered.
fn typed_angle(text: &str) -> TierBench {
    let bench = TierBench::new();
    bench.pick(2);
    bench.type_angle(text);
    bench
}

/// A bench whose inspector is tall enough to show the whole form.
fn tall_bench() -> TierBench {
    let bench = TierBench::new();
    bench.ui.global::<EditorModel>().set_inspector_height(1200.0);
    pump(0);
    bench
}

fn button(bench: &TierBench, label: &str) {
    bench.press(AccessibleRole::Button, label);
}

/// The draft of the form: angle, kind, value and whether the value is a share.
fn draft(bench: &TierBench) -> (String, i32, String, bool) {
    let draft = bench.ui.global::<TierDraft>();
    (
        draft.get_tier_angle().to_string(),
        draft.get_tier_constraint_kind(),
        draft.get_tier_constraint_text().to_string(),
        draft.get_tier_constraint_share(),
    )
}

fn preset_draft() -> (String, i32, String, bool) {
    ("90".to_owned(), 2, "1".to_owned(), false)
}

fn blank_draft() -> (String, i32, String, bool) {
    ("0.0".to_owned(), 0, String::new(), false)
}

fn loaded(bench: &TierBench) -> i32 {
    bench.ui.global::<TierDraft>().get_loaded_tier_index()
}

fn waits(bench: &TierBench) -> bool {
    bench.ui.global::<TierDraft>().get_pending_girdle_preset()
}

#[test]
fn the_girdle_preset_never_changes_a_saved_tier() {
    on_ui_thread(|| {
        type Start = fn(&EditorModel<'_>);
        let rows: [(&str, Start); 5] = [
            ("Preform", |model| model.set_inspector_tab(1)),
            ("Optimize", |model| model.set_inspector_tab(2)),
            ("History", |model| model.set_inspector_tab(4)),
            ("folded", |model| model.set_inspector_collapsed(true)),
            ("the Tier tab", |_| {}),
        ];
        for (name, start) in rows {
            let bench = TierBench::new();
            bench.pick(2);
            start(&bench.ui.global::<EditorModel>());
            pump(0);
            bench.preset_from_menu();

            assert!(bench.saved.take().is_empty(), "{name}");
            assert_eq!(bench.rows(), 5, "{name}");
            assert_eq!(bench.angle(2), "35", "{name}");
            assert_eq!(loaded(&bench), -1, "{name}");
            assert_eq!(draft(&bench), preset_draft(), "{name}");
            let model = bench.ui.global::<EditorModel>();
            assert_eq!(model.get_inspector_tab(), 0, "{name}");
            assert!(!model.get_inspector_collapsed(), "{name}");
            assert!(model.get_new_tier_preset(), "{name}");
            assert_eq!(angle_reads(&bench), "90", "{name}");
        }
    });
}

#[test]
fn a_refused_draft_survives_the_girdle_preset() {
    on_ui_thread(|| {
        let bench = typed_angle("95");
        bench.preset_from_menu();
        assert_eq!(angle_reads(&bench), "95");
        assert!(exists(&bench.ui, "Keep Draft"));
        assert!(waits(&bench));
        assert_eq!(loaded(&bench), 2);
        assert_eq!(bench.angle(2), "35");

        button(&bench, "Keep Draft");
        assert_eq!(angle_reads(&bench), "95");
        assert!(!exists(&bench.ui, "Keep Draft"));
        assert!(!waits(&bench));

        bench.preset_from_menu();
        button(&bench, "Discard Draft, Start New");
        assert_eq!(loaded(&bench), -1);
        assert_eq!(angle_reads(&bench), "90");
        assert_eq!(draft(&bench), preset_draft());
        assert!(!waits(&bench));
        assert_eq!(bench.angle(2), "35");
        assert_eq!(bench.rows(), 5);
    });
}

#[test]
fn a_plain_new_tier_after_a_dropped_preset_is_blank() {
    on_ui_thread(|| {
        let bench = typed_angle("95");
        bench.preset_from_menu();
        button(&bench, "Keep Draft");
        button(&bench, "+ Add Tier");
        button(&bench, "Discard Draft, Start New");
        assert_eq!(loaded(&bench), -1);
        assert_eq!(draft(&bench), blank_draft());
        assert!(!bench.ui.global::<EditorModel>().get_new_tier_preset());
        assert!(!waits(&bench));
    });
}

#[test]
fn the_girdle_preset_leaves_the_concave_form() {
    on_ui_thread(|| {
        let bench = TierBench::new();
        let model = bench.ui.global::<EditorModel>();
        model.invoke_add_concave_tier();
        pump(0);
        assert!(model.get_inspector_concave_mode());

        bench.preset_from_menu();
        assert!(!model.get_inspector_concave_mode());
        assert_eq!(loaded(&bench), -1);
        assert_eq!(angle_reads(&bench), "90");

        bench.pick(0);
        assert_eq!(angle_reads(&bench), "90");
        assert!(exists(&bench.ui, "Keep Draft"));

        button(&bench, "Discard Draft, Load #1");
        assert_eq!(angle_reads(&bench), "41");
        assert_eq!(loaded(&bench), 0);
        assert_eq!(bench.saved.take(), [] as [(i32, String); 0]);
        assert_eq!(bench.angle(0), "41");
    });
}

#[test]
fn the_preset_fills_an_open_new_tier_and_keeps_name_and_indices() {
    on_ui_thread(|| {
        type Way = fn(&TierBench);
        let rows: [(&str, Way, &str); 3] = [
            (
                "the menu entry",
                |bench| {
                    bench.ui.global::<EditorModel>().invoke_begin_girdle_facet();
                    pump(0);
                },
                "90",
            ),
            ("the button", |bench| button(bench, FORM_BUTTON), "90"),
            ("a plain start", |bench| button(bench, "+ Add Tier"), "12"),
        ];
        for (name, way, angle) in rows {
            let bench = tall_bench();
            button(&bench, "+ Add Tier");
            let form = bench.ui.global::<TierDraft>();
            form.set_tier_name("G2".into());
            form.set_tier_indices("0, 48".into());
            bench.type_angle("12");
            way(&bench);

            assert_eq!(form.get_tier_angle(), angle, "{name}");
            if angle == "90" {
                assert_eq!(draft(&bench), preset_draft(), "{name}");
                assert_eq!(loaded(&bench), -1, "{name}");
            }
            assert_eq!(form.get_tier_name(), "G2", "{name}");
            assert_eq!(form.get_tier_indices(), "0, 48", "{name}");
            assert!(bench.saved.take().is_empty(), "{name}");
        }
    });
}

#[test]
fn a_waiting_preset_ends_with_the_next_refused_move() {
    on_ui_thread(|| {
        let bench = typed_angle("95");
        let pending = || bench.ui.global::<TierDraft>().get_pending_load_index();
        bench.preset_from_menu();

        bench.pick(0);
        assert!(!waits(&bench));
        assert_eq!(pending(), 0);
        assert_eq!(bench.angle(2), "35");

        bench.pick(-1);
        assert_eq!(pending(), -1);
        assert!(!waits(&bench));

        button(&bench, "Discard Draft, Start New");
        assert_eq!(loaded(&bench), -1);
        assert_eq!(draft(&bench), blank_draft());
        assert_eq!(bench.angle(2), "35");
    });
}

#[test]
fn the_preset_keeps_the_mark_of_a_field_it_does_not_fill() {
    on_ui_thread(|| {
        for (field, stays) in [
            ("angle", false),
            ("constraint", false),
            ("indices", true),
            ("name", true),
        ] {
            let bench = tall_bench();
            button(&bench, "+ Add Tier");
            let model = bench.ui.global::<EditorModel>();
            model.set_tier_form_error("x".into());
            model.set_tier_form_error_field(field.into());
            pump(0);
            find(&bench.ui, AccessibleRole::Button, FORM_BUTTON).invoke_accessible_default_action();
            pump(0);

            let (error, marked) = if stays { ("x", field) } else { ("", "") };
            assert_eq!(model.get_tier_form_error(), error, "{field}");
            assert_eq!(model.get_tier_form_error_field(), marked, "{field}");
            assert_eq!(draft(&bench).0, "90", "{field}");
        }
    });
}
