//! What the Color Pattern window's callbacks do.
//!
//! Every callback turns into a `PatternAction` of the shared editing session: [`act`] applies it
//! at the host's clock, shows the outcome's message, solves the colors it asks for in the
//! background, redraws and raises the outcome's guide event. The session records the undo step,
//! fills the colors the solver already knows and keeps the hidden zones on their zones.
//!
//! The layer list shows the top layer first. A callback about a layer names it by its id, and the
//! row it stands in is looked up here, at the moment of the action; the shared session maps the
//! row to the stored index.

use crate::gui::messages::MessageKind;
use super::{
    colors::{SolveFor, Solved},
    picker, preview, rename,
    session::{Host, Session, with_session},
    view,
};
use crate::{
    ColorPatternModel, GuideModel, Zoning,
    gui::{messages::tell_in, tutorial_events::raise},
};
use pleochroma_editor::color_pattern::{
    layer_actions::{layer_action, reorder_action},
    model::f64_of,
    session::{Close, NoticeKind, Outcome, PatternAction, PatternSession},
};
use slint::ComponentHandle;

/// Whether the Advanced controls are shown right now (`GuideModel.shows_advanced()`).
fn advanced(host: &Host) -> bool {
    host.main
        .upgrade()
        .is_some_and(|ui| ui.global::<GuideModel>().invoke_shows_advanced())
}

/// Pushes the session to the window.
pub(super) fn present(host: &Host) {
    let advanced = advanced(host);
    if let Ok(guard) = host.session.try_borrow()
        && let Some(session) = guard.as_ref()
    {
        view::present(&host.window, session, advanced);
    }
}

/// Pushes the session and redraws the stage.
pub(super) fn refresh_all(host: &Host) {
    present(host);
    preview::refresh(host);
}

/// A sentence for the cutter, in this window.
pub(super) fn notify(host: &Host, text: &str, kind: MessageKind) {
    tell_in(&host.window, text, kind);
}

/// Solves the colors that no solve has covered yet, in the background.
pub(super) fn ensure_solved(host: &Host) {
    let work = with_session(host, |session| {
        session.with_core(PatternSession::ensure_solved)
    });
    if let Some(missing) = work
        && !missing.is_empty()
    {
        solve(host, missing, SolveFor::Pattern);
    }
}

/// What a solve that ran and failed says.
pub(super) const COLOR_FAILED: &str = "A color could not be worked out. Pick it again.";

/// Solves `colors` in the background for `purpose`; a refused solve ends at once with its
/// sentence. No borrow of the session may be held around this call.
pub(super) fn solve(host: &Host, colors: Vec<[f64; 3]>, purpose: SolveFor) {
    let Some(path_mm) = with_session(host, |session| session.path_mm) else {
        return;
    };
    if let Err(sentence) = host.solver.submit(colors, path_mm, purpose) {
        solve_ended(host, Solved::new(), purpose, Some(sentence));
    }
}

/// A solve ended: it remembers the colors and fills the pattern.
///
/// It goes on if more colors are missing. With a `failure` it stops (no endless retry); the
/// pattern's failure is told as a message, the picker's color says it in its popover. The
/// picker reads its color from the same cache. The stage is only redrawn when the pattern got a
/// color or a solve failed.
pub(super) fn solve_ended(host: &Host, solved: Solved, purpose: SolveFor, failure: Option<String>) {
    host.solver.ended();
    let failed = failure.is_some();
    let patterns_failed = failed && purpose == SolveFor::Pattern;
    let filled = with_session(host, |session| {
        session.with_core(|core, ctx| core.take_solved(solved, patterns_failed, ctx))
    })
    .unwrap_or(false);
    match failure {
        Some(sentence) => {
            if patterns_failed {
                notify(host, &sentence, MessageKind::Error);
            }
        }
        None => ensure_solved(host),
    }
    picker::after_solve(host, purpose, failed);
    if filled || failed {
        refresh_all(host);
    } else {
        present(host);
    }
}

/// Applies `action` to the open session at the host's clock; `None` when no editor is open.
pub(super) fn apply(host: &Host, action: PatternAction) -> Option<Outcome> {
    let now_ms = host.now_ms();
    with_session(host, |session| session.apply(action, now_ms))
}

/// Shows the message of `outcome`, when it has one.
pub(super) fn report(host: &Host, outcome: &Outcome) {
    if let Some((kind, message)) = outcome.notice() {
        let kind = match kind {
            NoticeKind::Info => MessageKind::Info,
            NoticeKind::Warning => MessageKind::Warning,
        };
        notify(host, message, kind);
    }
}

/// [`apply`], then what the outcome asks of the window: the message, the solve, the redraw (a
/// reading that changed nothing is pushed back too) and the guide event.
pub(super) fn act(host: &Host, action: PatternAction) {
    // A name that is still in its field is applied first.
    rename::settle_typed(host);
    let Some(outcome) = apply(host, action) else {
        return;
    };
    report(host, &outcome);
    if outcome.changed {
        if !outcome.needs_colors.is_empty() {
            solve(host, outcome.needs_colors, SolveFor::Pattern);
        }
        refresh_all(host);
    } else {
        present(host);
    }
    if let Some(event) = outcome.event
        && let Some(ui) = host.main.upgrade()
    {
        raise(&ui, event);
    }
}

/// [`act`] on the action `of` makes from the index or list row `value`; a negative one does
/// nothing.
fn act_at_index(host: &Host, value: i32, of: impl FnOnce(usize) -> PatternAction) {
    if let Ok(index) = usize::try_from(value) {
        act(host, of(index));
    }
}

// ---- gallery: templates, typical patterns, presets --------------------------------------------

pub(super) use super::gallery_actions::{
    close_gallery, open_gallery, preset_delete, preset_delete_cancelled, preset_delete_confirmed,
    preset_name_cancelled, preset_name_committed, preset_name_edited, save_preset,
};

/// A template tile was picked (an index into the Templates section).
pub(super) fn template_picked(host: &Host, index: i32) {
    act_at_index(host, index, PatternAction::TemplatePicked);
}

/// A tile of the "Typical for ..." section was picked.
pub(super) fn typical_picked(host: &Host, index: i32) {
    act_at_index(host, index, PatternAction::TypicalPicked);
}

/// A tile of My Presets was picked.
pub(super) fn preset_picked(host: &Host, index: i32) {
    act_at_index(host, index, PatternAction::PresetPicked);
}

// ---- layers -----------------------------------------------------------------------------------

/// [`act`] on the action `of` finds in the session; nothing when it finds none.
fn act_on_layer(host: &Host, of: impl FnOnce(&Session) -> Option<PatternAction>) {
    rename::settle_typed(host);
    let action = with_session(host, |session| of(session)).flatten();
    if let Some(action) = action {
        act(host, action);
    }
}

/// A layer was picked.
pub(super) fn select_layer(host: &Host, id: i32) {
    act_on_layer(host, |session| {
        layer_action(&session.core, id, PatternAction::SelectRow)
    });
}

/// "Add" with the shape at `shape_index` of the menu: the new layer goes on top and is selected.
pub(super) fn add_zone(host: &Host, shape_index: i32) {
    act_at_index(host, shape_index, PatternAction::AddZone);
}

/// The duplicate of the layer `id`, which goes right above it and is selected.
pub(super) fn duplicate_layer(host: &Host, id: i32) {
    act_on_layer(host, |session| {
        layer_action(&session.core, id, PatternAction::DuplicateRow)
    });
}

/// "Delete" of the layer `id`.
pub(super) fn delete_layer(host: &Host, id: i32) {
    act_on_layer(host, |session| {
        layer_action(&session.core, id, PatternAction::DeleteRow)
    });
}

/// Moves the layer `id` one place: `delta` -1 up the list (toward the top), +1 down.
pub(super) fn move_layer(host: &Host, id: i32, delta: i32) {
    act_on_layer(host, |session| {
        layer_action(&session.core, id, |row| PatternAction::MoveRow(row, delta))
    });
}

/// The drag of a card: the layer `id` ends up in list row `to`.
pub(super) fn reorder_layer(host: &Host, id: i32, to: i32) {
    act_on_layer(host, |session| reorder_action(&session.core, id, to));
}

/// The eye of the layer `id`.
pub(super) fn toggle_layer(host: &Host, id: i32) {
    act_on_layer(host, |session| {
        layer_action(&session.core, id, PatternAction::ToggleHidden)
    });
}

/// The Shape icons of the selected zone (Advanced).
pub(super) fn shape_changed(host: &Host, index: i32) {
    act_at_index(host, index, PatternAction::ShapeChanged);
}

/// A parameter slider of the selected zone (Advanced).
pub(super) fn param_changed(host: &Host, row: i32, value: f32) {
    act_at_index(host, row, |row| {
        PatternAction::ParamChanged(row, f64_of(value))
    });
}

/// The Size slider of the selected zone.
pub(super) fn size_changed(host: &Host, value: f32) {
    act(host, PatternAction::SizeChanged(f64_of(value)));
}

// ---- colors -----------------------------------------------------------------------------------

/// "Convert" of a legacy one-color zone.
pub(super) fn convert_legacy(host: &Host) {
    act(host, PatternAction::ConvertLegacy);
}

/// The From Variant menu of the selected zone: entry 0 is Custom Color.
pub(super) fn variant_picked(host: &Host, index: i32) {
    let index = usize::try_from(index).unwrap_or(0);
    act(host, PatternAction::VariantPicked(index));
}

// ---- pattern-wide settings ---------------------------------------------------------------------

/// The axis menu.
pub(super) fn axis_changed(host: &Host, index: i32) {
    act(host, PatternAction::AxisChanged(index));
}

/// The Tilt and Turn sliders of the Custom axis (Advanced).
pub(super) fn tilt_turn_changed(host: &Host, tilt: f32, turn: f32) {
    act(
        host,
        PatternAction::TiltTurnChanged(f64_of(tilt), f64_of(turn)),
    );
}

/// "Scales With Stone" (`true`) or "Fixed in mm".
pub(super) fn scale_mode_changed(host: &Host, relative: bool) {
    act(host, PatternAction::ScaleModeChanged(relative));
}

/// The boundary slider (0 sharp to 1 soft).
pub(super) fn softness_changed(host: &Host, slider: f32) {
    act(host, PatternAction::SoftnessChanged(f64::from(slider)));
}

// ---- the stage ----------------------------------------------------------------------------

/// The view switch (0 Stone, 1 Slice, 2 Crystal).
pub(super) fn view_changed(host: &Host, view: i32) {
    act(host, PatternAction::ViewChanged(view));
}

/// The inset was clicked: the other picture becomes the main one.
pub(super) fn swap_views(host: &Host) {
    act(host, PatternAction::SwapViews);
}

/// The slice rail.
pub(super) fn slice_changed(host: &Host, position: f32) {
    let outcome = apply(host, PatternAction::SliceChanged(f64::from(position)));
    if !outcome.is_some_and(|outcome| outcome.changed) {
        return;
    }
    let position = with_session(host, |session| {
        preview::redraw_slice(host, session);
        session.core.slice_pos()
    });
    // The rail reads its value (and its screen-reader text) from the model: the clamped position
    // is written back, so the model also follows a caller that invokes the callback directly
    // rather than through the stage's local write.
    if let Some(position) = position {
        host.window
            .global::<ColorPatternModel>()
            .set_slice_pos(position);
    }
}

pub(super) use super::pointer_actions::{pointer, stage_resized};

// ---- the buttons ---------------------------------------------------------------------------

/// Takes the last step back.
pub(super) fn undo(host: &Host) {
    act(host, PatternAction::Undo);
}

/// Brings the step back that Undo took.
pub(super) fn redo(host: &Host) {
    act(host, PatternAction::Redo);
}

/// Closes the window; the session and its workers are let go.
pub(super) fn close(host: &Host) {
    host.solver.cancel();
    host.preview.next_ticket();
    host.preview.painter.cancel();
    host.render_timer.stop();
    host.picker_timer.stop();
    if let Ok(mut guard) = host.session.try_borrow_mut() {
        *guard = None;
    }
    preview::clear_pictures(&host.window);
    // The next editor may number its layers alike, so an open name field goes with this one.
    host.window.global::<ColorPatternModel>().set_rename_id(-1);
    host.window.global::<ColorPatternModel>().set_drag_id(-1);
    crate::gui::keyboard_home::hidden(&host.window);
    let _ = host.window.hide();
    if let Some(ui) = host.main.upgrade() {
        ui.global::<Zoning>().set_pattern_editor_open(false);
    }
}

/// Cancel (and Escape and the title bar): closes the picker first, then the gallery, then the
/// window when nothing changed, else asks first.
pub(super) fn cancel(host: &Host) {
    // The answer of a save closes the window or says why it stays.
    if host.window.global::<ColorPatternModel>().get_saving() {
        return;
    }
    // A typed name is an unsaved change, so the discard question has to come.
    rename::settle_typed(host);
    let picker = with_session(host, |session| session.picker.take().is_some()).unwrap_or(false);
    if picker {
        present(host);
        return;
    }
    let stays =
        apply(host, PatternAction::Cancel).is_some_and(|outcome| outcome.close != Some(Close::Now));
    if stays {
        present(host);
    } else {
        close(host);
    }
}

/// "Discard" in the discard bar.
pub(super) fn discard_confirmed(host: &Host) {
    close(host);
}

/// "Keep Editing" in the discard bar.
pub(super) fn discard_declined(host: &Host) {
    let _ = apply(host, PatternAction::DiscardDeclined);
    present(host);
}

#[cfg(test)]
mod tests {
    use super::super::gallery_actions::land_name_check;
    use super::*;
    use crate::{
        MessageModel,
        gui::color_pattern::{
            colors::SolveWorker, preview::PreviewWorker, session::Session, test_host,
        },
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::material::pattern::{OwnColor, PatternAxis, TemplateId, template};
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use pleochroma_editor::color_pattern::{
        presets::gallery_templates, session::NARROW_BANDS_NOTE,
    };

    fn outcome(message: Option<&str>) -> Outcome {
        Outcome {
            changed: false,
            ends_pick: false,
            needs_colors: Vec::new(),
            message: message.map(str::to_owned),
            event: None,
            save_event: None,
            close: None,
            save: None,
        }
    }

    #[test]
    fn closing_the_editor_drops_an_open_name_field() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            t.model().set_rename_id(0);
            close(&t.host);
            assert_eq!(t.model().get_rename_id(), -1);
        });
    }

    #[test]
    fn a_refused_preset_name_is_answered_in_the_pattern_window() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let window = t.host.window.global::<MessageModel>();
            let shown = || (window.get_text().to_string(), window.get_kind().to_string());
            let told = |text: &str, kind: &str| (text.to_owned(), kind.to_owned());

            notify(&t.host, "A sentence.", MessageKind::Error);
            assert_eq!(shown(), told("A sentence.", "error"));
            report(&t.host, &outcome(Some("Give the preset a name.")));
            assert_eq!(shown(), told("Give the preset a name.", "warning"));
            report(&t.host, &outcome(Some(NARROW_BANDS_NOTE)));
            assert_eq!(shown(), told(NARROW_BANDS_NOTE, "info"));
            report(&t.host, &outcome(None));
            assert_eq!(shown(), told(NARROW_BANDS_NOTE, "info"));

            let _ = apply(&t.host, PatternAction::OpenGallery);
            t.model().invoke_save_preset();
            land_name_check(Some(&t.host), "  ", Ok(Ok((Vec::new(), Vec::new()))));
            assert_eq!(
                t.model().get_preset_name_problem(),
                "Give the preset a name."
            );
            assert_eq!(shown(), told(NARROW_BANDS_NOTE, "info"));
            assert!(!t.main().get_toast_visible());

            close(&t.host);
            notify(&t.host, "A late one.", MessageKind::Info);
            assert!(!t.main().get_toast_visible());
        });
    }

    /// The window on `session` with a solver whose thread is refused and pictures that are
    /// never answered, so only the solve speaks.
    fn refusing(session: Session) -> test_host::TestHost {
        test_host::open_with(session, |_| {
            (
                SolveWorker::without_thread(),
                PreviewWorker::with_idle_pictures(),
            )
        })
    }

    #[test]
    fn a_refused_color_solve_ends_the_busy_state() {
        on_ui_thread(|| {
            const SENTENCE: &str = "The colors could not be worked out: \
                                    the worker thread could not be created";
            let t = refusing(test_host::solved_session());
            let m = t.model();
            let message = t.host.window.global::<MessageModel>();
            let at = gallery_templates("Sapphire")
                .iter()
                .position(|id| *id == TemplateId::Watermelon)
                .and_then(|at| i32::try_from(at).ok())
                .expect("a watermelon tile");
            m.invoke_template_picked(at);
            assert!(!m.get_solving_colors());
            assert!(message.get_text().starts_with(SENTENCE));
            assert_eq!(message.get_kind(), "error");
            assert_ne!(m.get_message(), "Solving colors. This takes a moment.");
            let asked = t.host.solver.asked.get();
            m.invoke_undo();
            m.invoke_template_picked(at);
            assert!(t.host.solver.asked.get() > asked);
            assert!(!m.get_solving_colors());

            let unsolved = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
            let t = refusing(Session::blank(
                unsolved,
                GemMaterial::sapphire(),
                OwnColor::single([50.0, 30.0, 100.0]),
            ));
            let message = t.host.window.global::<MessageModel>();
            ensure_solved(&t.host);
            assert!(!t.model().get_solving_colors());
            assert!(message.get_text().starts_with(SENTENCE));
            assert_eq!(message.get_kind(), "error");

            let t = refusing(test_host::solved_session());
            let m = t.model();
            m.invoke_open_picker(0);
            m.invoke_picker_lch_changed(45.0, 55.0, 20.0);
            pump(150);
            assert!(!m.get_picker_solving());
            assert_eq!(
                m.get_picker_result_text(),
                "This color could not be worked out. Pick another one."
            );
            assert_eq!(t.host.window.global::<MessageModel>().get_text(), "");
        });
    }
}
