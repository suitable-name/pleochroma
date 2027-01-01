//! Every start of a new tier opens the form it names.

use pleochroma_cut_ui_units::{
    AccessibleRole, EditorModel, TierDraft, TierDraftWarningsUnit, exists, find, on_ui_thread, pump,
};
use slint::ComponentHandle;

use super::{
    ANGLE, EditorInspectorUnit, blank_unit, empty_unit, enter, field, loaded_unit, notice_up, pick,
    press, selected,
};

const CONCAVE_TITLE: &str = "Add Concave Tier";
const REFUSED: &str = "Your change to Tier #1 cannot be applied (see the marked field). The table's selection has moved on, but this form still shows your draft.";
const NEW_DRAFT: &str = "You have unsaved changes to the new tier draft.";

fn begin(ui: &EditorInspectorUnit, concave: bool) {
    ui.global::<EditorModel>().invoke_begin_new_tier(concave);
    pump(0);
}

fn concave_form(ui: &EditorInspectorUnit) -> bool {
    exists(ui, CONCAVE_TITLE)
}

#[test]
fn every_flat_start_opens_the_flat_form_after_a_concave_one() {
    on_ui_thread(|| {
        // After a concave tier was added, so its row is selected.
        let (ui, tiers) = blank_unit();
        begin(&ui, true);
        enter(&ui, ANGLE, "-42");
        enter(&ui, "Index Positions", "0, 24");
        enter(&ui, "D/W, Tool Diameter over Girdle Width", "0.25");
        press(&ui, "Add Concave Tier");
        assert_eq!(tiers.saves().1, 1);
        assert_eq!(selected(&ui), 3);
        begin(&ui, false);
        assert!(!concave_form(&ui));
        assert_eq!(field(&ui, ANGLE), "0.0");
        assert!(!ui.global::<EditorModel>().get_inspector_concave_mode());
        assert_eq!(selected(&ui), -1);

        // With no row selected.
        let (ui, _tiers) = blank_unit();
        begin(&ui, true);
        assert!(concave_form(&ui));
        begin(&ui, false);
        assert!(!concave_form(&ui));
        begin(&ui, true);
        assert!(concave_form(&ui));

        // A second start of the same kind keeps the draft.
        enter(&ui, "Facet Name", "A");
        begin(&ui, true);
        assert_eq!(field(&ui, "Facet Name"), "A");
        assert_eq!(
            ui.global::<TierDraft>().get_new_tier_seen(),
            ui.global::<EditorModel>().get_new_tier_pulse()
        );
    });
}

#[test]
fn a_dirty_draft_answers_a_start_by_its_kind() {
    on_ui_thread(|| {
        // A saved tier's change is applied, then the blank form opens.
        let (ui, tiers) = loaded_unit();
        enter(&ui, ANGLE, "45");
        begin(&ui, false);
        assert_eq!(tiers.angle(0), "45");
        assert_eq!(field(&ui, ANGLE), "0.0");

        // A refused change is asked about, and applied once it was corrected.
        let (ui, tiers) = loaded_unit();
        enter(&ui, ANGLE, "95");
        begin(&ui, true);
        let draft = ui.global::<TierDraft>();
        assert!(exists(&ui, REFUSED));
        assert_eq!(field(&ui, ANGLE), "95");
        assert!(draft.get_pending_concave());
        assert_eq!(draft.get_pending_load_index(), -1);
        enter(&ui, ANGLE, "45");
        begin(&ui, true);
        assert_eq!(tiers.angle(0), "45");
        assert!(!notice_up(&ui));
        assert!(concave_form(&ui));
        assert!(ui.global::<EditorModel>().get_inspector_concave_mode());

        // A new draft of the other kind is asked about, once.
        let asked = || {
            let (ui, tiers) = blank_unit();
            begin(&ui, true);
            enter(&ui, "Facet Name", "Groove");
            begin(&ui, false);
            (ui, tiers)
        };
        let (ui, tiers) = asked();
        assert!(exists(&ui, NEW_DRAFT));
        assert_eq!(field(&ui, "Facet Name"), "Groove");
        begin(&ui, false);
        assert!(exists(&ui, "Discard Draft, Start New"));
        assert_eq!(tiers.saves(), (0, 0));
        press(&ui, "Discard Draft, Start New");
        assert!(!concave_form(&ui));
        assert_eq!(field(&ui, "Facet Name"), "");

        let (ui, _tiers) = asked();
        press(&ui, "Keep Draft");
        assert!(concave_form(&ui));
        assert_eq!(field(&ui, "Facet Name"), "Groove");
        assert!(!notice_up(&ui));

        // The same kind is open already.
        let (ui, _tiers) = blank_unit();
        enter(&ui, "Facet Name", "P9");
        begin(&ui, false);
        assert_eq!(field(&ui, "Facet Name"), "P9");
        assert!(!notice_up(&ui));
    });
}

#[test]
fn discarding_after_a_refused_start_opens_the_form_that_was_asked_for() {
    on_ui_thread(|| {
        for concave in [true, false] {
            let (ui, _tiers) = loaded_unit();
            enter(&ui, ANGLE, "95");
            begin(&ui, concave);
            press(&ui, "Discard Draft, Start New");
            assert_eq!(concave_form(&ui), concave);
            assert!(!notice_up(&ui));
        }

        // A move to "no selection" that is no start asks for the flat form.
        let (ui, tiers) = empty_unit();
        tiers.push_concave(&ui, "-42");
        pump(0);
        pick(&ui, 0);
        ui.global::<EditorModel>().set_selected_tier_index(-1);
        pump(0);
        assert!(!concave_form(&ui));
        assert_eq!(field(&ui, ANGLE), "0.0");

        let (ui, tiers) = empty_unit();
        tiers.push_concave(&ui, "-42");
        pump(0);
        pick(&ui, 0);
        enter(&ui, ANGLE, "-40");
        ui.global::<EditorModel>().set_selected_tier_index(-1);
        pump(0);
        assert!(notice_up(&ui));
        press(&ui, "Discard Draft, Start New");
        assert!(!concave_form(&ui));
        assert!(!ui.global::<TierDraft>().get_pending_concave());
    });
}

#[test]
fn a_start_before_the_inspector_is_there_is_answered_when_it_mounts() {
    on_ui_thread(|| {
        let (ui, _tiers) = empty_unit();
        ui.set_mounted(false);
        pump(0);
        begin(&ui, true);
        ui.set_mounted(true);
        pump(0);
        assert!(concave_form(&ui));

        // A row picked meanwhile wins.
        let (ui, tiers) = empty_unit();
        ui.set_mounted(false);
        tiers.push_flat(&ui, "41");
        tiers.push_flat(&ui, "42");
        pump(0);
        begin(&ui, true);
        ui.global::<EditorModel>().set_selected_tier_index(1);
        ui.set_mounted(true);
        pump(0);
        assert!(!concave_form(&ui));
        assert_eq!(field(&ui, ANGLE), "42");
    });
}

#[test]
fn the_notice_says_whether_the_table_has_moved_on() {
    on_ui_thread(|| {
        let ui = TierDraftWarningsUnit::new().expect("the unit is built");
        let rows = [
            (true, 0, 1, REFUSED),
            (
                false,
                0,
                1,
                "You have unsaved changes to Tier #1. The table's selection has moved on, but this form still shows your draft.",
            ),
            (
                false,
                -1,
                1,
                "You have unsaved changes to the new tier draft. The table's selection has moved on, but this form still shows your draft.",
            ),
            (false, -1, -1, NEW_DRAFT),
        ];
        for (refused, loaded, pending, sentence) in rows {
            ui.set_refused(refused);
            ui.set_loaded(loaded);
            ui.set_pending(pending);
            ui.set_unlocked(true);
            pump(0);
            assert!(exists(&ui, sentence), "{sentence}");
            let discard = if pending < 0 {
                "Discard Draft, Start New"
            } else {
                "Discard Draft, Load #2"
            };
            assert!(exists(&ui, discard), "{discard}");
            ui.set_unlocked(false);
            pump(0);
            for label in [discard, "Keep Draft"] {
                let button = find(&ui, AccessibleRole::Button, label);
                assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            }
        }
    });
}
