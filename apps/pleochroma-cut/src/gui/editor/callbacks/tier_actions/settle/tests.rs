//! Tests of the settle step, and the wired window the tests of the Tier form, the typed drafts
//! and the angle commit share.

use std::{
    cell::Cell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, Model};

use super::*;
use crate::{
    EditorModel, LibrarySessionModel, SettingsModel, TierCommit, TierDraft, TypedDrafts,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::{
                setup_inline_set_angle_callback, setup_save_tier_callback,
                test_window::{TestWindow, round_brilliant},
            },
            view::refresh_editor_panel_stale,
        },
        optics::draft_session::DraftSession,
    },
    settings::SettingsPersister,
};

/// The tier callbacks and the typed drafts over the standard round brilliant: rows 0 to 7 are
/// Table 0, Star 15, Crown Main 34.5, Upper Girdle 41, Girdle 90, Pavilion Main -41, Lower
/// Girdle -42.5, Culet -0. No solve runs in the background.
pub(in crate::gui::editor) fn wired() -> TestWindow {
    let w = TestWindow::on(round_brilliant());
    setup_save_tier_callback(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    setup_inline_set_angle_callback(
        &w.ui,
        &w.state,
        &w.render_ctx,
        &w.preview_state,
        &w.solid_last_solved,
    );
    super::super::typed_drafts::setup_typed_drafts(&w.ui);
    refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
    w
}

/// Loads row `row` into the Tier form's draft as the inspector does, clean.
pub(in crate::gui::editor) fn load(ui: &MainWindow, row: i32) {
    let item = ui
        .global::<EditorModel>()
        .get_tiers()
        .row_data(usize::try_from(row).expect("a row"))
        .expect("the row is in the table");
    let draft = ui.global::<TierDraft>();
    draft.set_tier_angle(item.angle_full);
    draft.set_tier_constraint_kind(item.constraint_kind);
    draft.set_tier_constraint_text(item.constraint_text);
    draft.set_tier_constraint_share(item.constraint_share);
    draft.set_tier_name(item.name);
    draft.set_tier_indices(item.indices_full);
    draft.set_loaded_tier_index(row);
    ui.global::<TierCommit>().invoke_snapshot_form();
}

/// The id of the typed angle of tier `row`.
fn angle_id(w: &TestWindow, row: usize) -> String {
    format!("tier-angle:{}", w.state.borrow().tier_form_identity(row))
}

fn stage(w: &TestWindow, row: usize, text: &str, saved: &str) {
    w.ui.global::<TypedDrafts>().invoke_stage(
        angle_id(w, row).into(),
        text.into(),
        saved.into(),
    );
}

fn assert_angle(w: &TestWindow, row: usize, expected: f64) {
    let angle = w.state.borrow().design.tiers[row].angle_deg;
    assert_eq!(angle.to_bits(), expected.to_bits(), "row {row}");
}

const PREFORM: &str = "The Preform tab holds sizes that were not applied.";
const NEW_TIER: &str = "The form for a new tier is filled in, but the tier was not added.";

#[test]
fn replacing_a_clean_design_asks_while_a_form_is_filled_in() {
    const S: &str = "Opening a file will discard the current design's unsaved changes.";
    assert_eq!(question(false, None, S), None);
    assert_eq!(question(true, None, S), Some(S.to_owned()));
    assert_eq!(question(false, Some(PREFORM), S), Some(PREFORM.to_owned()));
    assert_eq!(
        question(true, Some(PREFORM), S),
        Some(format!("{S} {PREFORM}"))
    );
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        assert_eq!(unapplied_form(&ui), None);
        editor.set_preform_edit_pending(true);
        assert_eq!(unapplied_form(&ui), Some(PREFORM));
        editor.set_preform_edit_pending(false);
        ui.global::<TierCommit>().invoke_snapshot_form();
        ui.global::<TierDraft>().set_tier_name("P9".into());
        assert_eq!(unapplied_form(&ui), Some(NEW_TIER));
        editor.set_preform_edit_pending(true);
        assert_eq!(unapplied_form(&ui), Some(PREFORM), "the Preform tab is asked first");
        assert_eq!(
            unsaved_question(&ui, true, S),
            Some(format!("{S} {PREFORM}"))
        );

        // A design was replaced while the inspector was away: its form is not named.
        editor.set_preform_edit_pending(false);
        editor.set_form_reset_pulse(1);
        assert_eq!(unapplied_form(&ui), None);
        assert!(!ui.global::<TierCommit>().get_new_form_started());

        ask_unsaved(&ui, "m", false);
        assert!(editor.get_unsaved_dialog_open());
        assert_eq!(editor.get_unsaved_dialog_message().as_str(), "m");
        assert!(!editor.get_unsaved_dialog_can_save());
        ask_unsaved(&ui, "n", true);
        assert_eq!(editor.get_unsaved_dialog_message().as_str(), "n");
        assert!(editor.get_unsaved_dialog_can_save());
    });
}

#[test]
fn discard_drops_what_was_typed_and_is_not_stopped_by_it() {
    on_ui_thread(|| {
        // 1: a typed text and a saved tier's pending change go; nothing is applied.
        let w = wired();
        stage(&w, 2, "95", "34.5");
        load(&w.ui, 3);
        w.ui.global::<TierDraft>().set_tier_angle("42".into());
        discard_typed_edits(&w.ui);
        assert_eq!(settle_edits(&w.ui), Settled::Done);
        assert_angle(&w, 2, 34.5);
        assert_angle(&w, 3, 41.0);
        assert_eq!(w.state.borrow().history().len_undo(), 0);
        assert_eq!(w.ui.global::<TierDraft>().get_tier_angle().as_str(), "41");

        crate::gui::messages::dismiss_test_window(&w.ui);
        assert!(discard_then_drain(&w.ui));
        assert_eq!(w.message().0, "");
        w.ui.global::<EditorModel>().on_flush_pending_nudges(|| true);
        assert!(!discard_then_drain(&w.ui));
        assert_eq!(
            w.message(),
            (BUSY_EDIT_TEXT.to_owned(), "warning".to_owned())
        );
    });
    on_ui_thread(|| {
        // 1b: a form that is only named is left as it is, and the window closes at once.
        let w = wired();
        let folder = tempfile::tempdir().expect("a folder");
        let settings = Arc::new(
            SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings load")
                .0,
        );
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        crate::gui::window_close::setup(&w.ui, &render_ctx, &settings, &DraftSession::default());
        w.ui.global::<TierCommit>().invoke_snapshot_form();
        w.ui.global::<TierDraft>().set_tier_name("P9".into());
        w.ui.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        assert!(w.ui.get_close_confirm_open());
        let question = w.ui.get_close_question();
        assert_eq!(question.message.as_str(), NEW_TIER);
        assert_eq!(question.save_label.as_str(), "");
        w.ui.global::<LibrarySessionModel>().set_busy(true);
        w.ui.invoke_close_confirm_discard();
        assert!(!w.ui.get_close_confirm_open());
        assert_eq!(
            w.message().0,
            "Finish or cancel the temporary library export first."
        );
        assert_eq!(w.ui.global::<TierDraft>().get_tier_name().as_str(), "P9");
    });
}

#[test]
fn a_drag_starts_only_on_the_design_the_cutter_sees() {
    on_ui_thread(|| {
        let w = wired();
        assert!(settle_in_place(&w.ui, &w.state));
        stage(&w, 2, "35.25", "34.5");
        assert!(!settle_in_place(&w.ui, &w.state), "the design moved");
        assert_angle(&w, 2, 35.25);
        assert!(settle_in_place(&w.ui, &w.state));
        stage(&w, 2, "95", "35.25");
        assert!(!settle_in_place(&w.ui, &w.state));
        assert!(w.message().0.contains("exceeds 90"), "{}", w.message().0);
        let held = w.state.borrow_mut();
        assert!(!settle_in_place(&w.ui, &w.state));
        drop(held);
    });
}

#[test]
fn the_settle_step_asks_in_order_and_says_busy_once() {
    for outcome in [Settled::Done, Settled::Busy, Settled::Refused] {
        assert_eq!(Settled::from_code(outcome.code()), outcome);
    }
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let nudges_busy = Rc::new(Cell::new(false));
        let effects_code = Rc::new(Cell::new(0));
        let typed_code = Rc::new(Cell::new(0));
        let effects_asked = Rc::new(Cell::new(0));
        let typed_asked = Rc::new(Cell::new(0));
        let busy = Rc::clone(&nudges_busy);
        ui.global::<EditorModel>()
            .on_flush_pending_nudges(move || busy.get());
        let (code, asked) = (Rc::clone(&effects_code), Rc::clone(&effects_asked));
        ui.global::<SettingsModel>()
            .on_flush_pending_effects(move || {
                asked.set(asked.get() + 1);
                code.get()
            });
        let (code, asked) = (Rc::clone(&typed_code), Rc::clone(&typed_asked));
        ui.global::<TypedDrafts>().on_settle(move || {
            asked.set(asked.get() + 1);
            code.get()
        });

        // (nudges busy, effects, typed text) then what `settle_edits` answers, how often the
        // effects and the typed text are asked by it, and `drain_queued_edits`.
        let rows = [
            (false, 0, 0, Settled::Done, 1, 1, true),
            (true, 0, 0, Settled::Busy, 0, 0, false),
            (false, 1, 0, Settled::Busy, 1, 0, false),
            (false, 2, 0, Settled::Refused, 1, 0, false),
            (false, 0, 2, Settled::Refused, 1, 1, true),
            (false, 0, 1, Settled::Busy, 1, 1, true),
            (false, 7, 0, Settled::Busy, 1, 0, false),
        ];
        for (nudges, effects, typed, outcome, effects_times, typed_times, queued) in rows {
            let row = format!("({nudges}, {effects}, {typed})");
            nudges_busy.set(nudges);
            effects_code.set(effects);
            typed_code.set(typed);
            let message = || ui.get_toast_message().to_string();

            crate::gui::messages::dismiss_test_window(&ui);
            effects_asked.set(0);
            typed_asked.set(0);
            assert_eq!(settle_edits(&ui), outcome, "{row}");
            assert_eq!(effects_asked.get(), effects_times, "{row}");
            assert_eq!(typed_asked.get(), typed_times, "{row}");
            assert_eq!(message(), "", "{row}");

            assert_eq!(drain_pending_edits(&ui), outcome == Settled::Done, "{row}");
            if outcome == Settled::Busy {
                assert_eq!(message(), BUSY_EDIT_TEXT, "{row}");
                assert_eq!(ui.get_toast_type().as_str(), "warning", "{row}");
            } else {
                assert_eq!(message(), "", "{row}");
            }

            crate::gui::messages::dismiss_test_window(&ui);
            typed_asked.set(0);
            assert_eq!(drain_queued_edits(&ui), queued, "{row}");
            assert_eq!(typed_asked.get(), 0, "{row}");
            assert_eq!(message(), "", "{row}");
        }
    });
}
