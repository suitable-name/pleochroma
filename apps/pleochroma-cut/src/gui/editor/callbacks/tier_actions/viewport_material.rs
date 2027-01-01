//! The Stone tab's design-side wiring.
//!
//! It covers "Back to Design" after a material preview, the one
//! stone width (the design's girdle width, one undoable edit), the per-design render effects
//! (debounced commit, reset, one-shot migration of the legacy app-level values).

use crate::gui::messages::MessageKind;
use std::{
    cell::{Cell, Ref, RefCell, RefMut},
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use pleochroma_cut_core::{Edit, StoneRenderEffects};
use pleochroma_editor::{
    guide::viewing_events as events, scratch::ScratchGroups, stone_look::effects_edit,
};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use super::{
    misc::refresh_after_size_edit,
    settle::{BUSY_EDIT_TEXT, Settled},
};
use crate::{
    CrystalAxisModel, EditorModel, MainWindow, ParametersModel, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            verdict::material_moved,
            view::{
                SolidLastSolved, push_stone_fields, refresh_design_settings,
                refresh_editor_panel_finish_only, submit_preview_replan, sync_viewport_material_link,
                traced_c_axis_available, traced_stone,
            },
        },
        render::{render_body_color, stone_effects},
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
        startup_settings::show_traced_material,
        tutorial_events::raise,
    },
    settings::SettingsPersister,
};

/// How long a Stone-tab control must rest before its value is written to the design.
const EFFECTS_COMMIT_DELAY: Duration = Duration::from_millis(350);
/// How long to wait before trying again when the editor state is busy.
const EFFECTS_RETRY_DELAY: Duration = Duration::from_millis(200);

struct EffectsRequest {
    id: u64,
    epoch: u64,
    effects: stone_effects::CapturedEffects,
}

struct EffectsCommit {
    ui_weak: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    epoch: Arc<AtomicU64>,
    next_id: Cell<u64>,
    pending: RefCell<Option<EffectsRequest>>,
}

const fn commit_still_applies(captured: u64, current: u64) -> bool {
    captured == current
}

/// Writes the effects a captured request asks for into `st`'s design, only while the request's
/// document epoch is still `current_epoch`. `Ok(true)` when an edit was applied, `Ok(false)` when
/// the request is stale or changes nothing.
fn apply_effects_request(
    st: &mut EditorState,
    request_epoch: u64,
    current_epoch: u64,
    target: impl FnOnce(&StoneRenderEffects) -> StoneRenderEffects,
) -> Result<bool, String> {
    let before = st.design.render_effects;
    let edit = commit_still_applies(request_epoch, current_epoch)
        .then(|| effects_edit(&st.design, target(&before)))
        .flatten();
    edit.map_or(Ok(false), |edit| {
        st.apply(edit)
            .map(|()| true)
            .map_err(|error| error.to_string())
    })
}

/// Commits the values captured by the control callback.
fn commit_effects(commit: &EffectsCommit, request_id: u64) -> Settled {
    let pending = commit.pending.borrow();
    let Some(request) = pending.as_ref().filter(|request| request.id == request_id) else {
        return Settled::Done;
    };
    let Some(ui) = commit.ui_weak.upgrade() else {
        return Settled::Done;
    };
    if ui.global::<CrystalAxisModel>().get_dragging() {
        return Settled::Busy;
    }
    let Ok(mut st) = commit.state.try_borrow_mut() else {
        return Settled::Busy;
    };
    let before = st.design.render_effects;
    let applied = apply_effects_request(
        &mut st,
        request.epoch,
        commit.epoch.load(Ordering::Relaxed),
        |base| request.effects.to_effects(base),
    );
    drop(pending);
    land_effects(commit, &ui, st, &before, applied)
}

/// Ends the request with what the design answered: `Ok(true)` applied, `Ok(false)` nothing to
/// change, `Err` refused. A request that changes nothing leaves the solve state alone.
fn land_effects(
    commit: &EffectsCommit,
    ui: &MainWindow,
    mut st: RefMut<'_, EditorState>,
    before: &StoneRenderEffects,
    applied: Result<bool, String>,
) -> Settled {
    commit.pending.borrow_mut().take();
    stone_effects::clear_live_edit_pending(ui);
    match applied {
        Ok(true) => {
            refresh_editor_panel_finish_only(ui, &commit.render_ctx, &mut st);
            let after = st.design.render_effects;
            drop(st);
            stone_effects::raise_effect_events(ui, before, &after);
            Settled::Done
        }
        Ok(false) => {
            // Nothing was edited, or the design was replaced while the request waited: only
            // the Stone tab and the picture follow the design.
            push_stone_fields(ui, &commit.render_ctx, &st.design);
            Settled::Done
        }
        Err(error) => {
            // The design refused: the controls show what it holds again.
            push_stone_fields(ui, &commit.render_ctx, &st.design);
            drop(st);
            show_toast(ui, &error, MessageKind::Error);
            Settled::Refused
        }
    }
}

/// Whether the answer ends a captured request; a busy one keeps it for another try.
const fn ends_request(outcome: &Settled) -> bool {
    matches!(outcome, Settled::Done | Settled::Refused)
}

fn commit_or_retry(commit: &Rc<EffectsCommit>, request_id: u64) {
    let current_request = commit
        .pending
        .borrow()
        .as_ref()
        .is_some_and(|request| request.id == request_id);
    let Some(ui) = commit.ui_weak.upgrade().filter(|_| current_request) else {
        return;
    };
    let status = if super::nudge::flush_pending_nudges(&ui) {
        commit_effects(commit, request_id)
    } else {
        Settled::Busy
    };
    if !ends_request(&status) {
        let weak = Rc::downgrade(commit);
        Timer::single_shot(EFFECTS_RETRY_DELAY, move || {
            if let Some(commit) = weak.upgrade() {
                commit_or_retry(&commit, request_id);
            }
        });
    }
}

/// Sets the design's girdle width from a typed value (arithmetic allowed, blank clears): one
/// undoable edit, nothing when it already is that value. `Err` is the sentence why not.
fn set_stone_width(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    text: &str,
) -> Result<(), String> {
    let Ok(mut st) = state.try_borrow_mut() else {
        return Err(BUSY_EDIT_TEXT.to_owned());
    };
    let (girdle_diameter_mm, _) =
        pleochroma_editor::material::parse_yield_form(text, "", &st.design.material)?;
    if girdle_diameter_mm.map(f64::to_bits) == st.design.girdle_diameter_mm.map(f64::to_bits) {
        return Ok(());
    }
    st.apply(Edit::SetGirdleDiameterMm { girdle_diameter_mm })
        .map_err(|error| error.to_string())?;
    refresh_after_size_edit(ui, render_ctx, preview_state, solid_last_solved, &st);
    drop(st);
    if girdle_diameter_mm.is_some() {
        raise(ui, events::STONE_WIDTH_SET);
    }
    Ok(())
}

/// The Stone tab's callbacks that need the open design: "Back to Design", the girdle width, the
/// effects commit and reset, and the one-shot migration.
pub(in crate::gui::editor) fn setup_stone_tab_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    setup_back_to_design_callback(ui, state, render_ctx);
    setup_resync_material_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    setup_stone_width_callback(ui, state, render_ctx, preview_state, solid_last_solved);
    let commit = Rc::new(EffectsCommit {
        ui_weak: ui.as_weak(),
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        epoch: Arc::clone(&state.borrow().design_epoch),
        next_id: Cell::new(0),
        pending: RefCell::new(None),
    });
    setup_effects_commit_callback(ui, &commit);
    setup_effects_reset_callback(ui, &commit);
    setup_stone_migration_callback(ui, commit, preview_state, solid_last_solved);
}

/// "Back to Design": the view follows the design's material again and any preview color is
/// forgotten. The material sync runs at once so the picture does not wait for an edit.
fn setup_back_to_design_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state_back = Rc::clone(state);
    let render_ctx_back = Arc::clone(render_ctx);
    let ui_weak_back = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_preview_back_to_design(move || {
            let Some(ui) = ui_weak_back.upgrade() else {
                return;
            };
            let followed = with_free_state(&state_back, |st| {
                // Linked first: the material sync does nothing while the view is not.
                ui.global::<ViewportModel>()
                    .set_viewport_material_linked(true);
                render_body_color::clear_view_color(&render_ctx_back);
                follow_design_material(&ui, st, &render_ctx_back);
            });
            if !followed {
                show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Error);
                return;
            }
            ui.global::<ViewportModel>().invoke_render_color_refresh();
            show_toast(&ui, "Back to the design's own material.", MessageKind::Info);
        });
}

/// Runs `act` with the editor state, or answers `false` and runs nothing while it is in use.
fn with_free_state(state: &RefCell<EditorState>, act: impl FnOnce(Ref<'_, EditorState>)) -> bool {
    state.try_borrow().map(act).is_ok()
}

/// Publishes the open design's material to the view. The editor state is released before the
/// panel models are set, whose handlers may borrow it.
fn follow_design_material(
    ui: &MainWindow,
    st: Ref<'_, EditorState>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let custom = RenderContext::custom_catalog(render_ctx);
    let stone = traced_stone(&st.design, &custom);
    let (traced_name, c_axis_available) = {
        let mut ctx = RenderContext::lock(render_ctx);
        let traced_name = sync_viewport_material_link(ui, &mut ctx, &st.design, &stone);
        let c_axis_available = traced_c_axis_available(&ctx);
        drop(ctx);
        (traced_name, c_axis_available)
    };
    drop(st);
    ui.global::<SettingsModel>()
        .set_c_axis_override_available(c_axis_available);
    // Set only after the `render_ctx` guard above is dropped -- see
    // `sync_viewport_material_link`'s own doc comment.
    if let Some(name) = traced_name {
        show_traced_material(ui, &name);
    }
}

/// `EditorModel.resync_render_material`: derives the view's material and the Stone tab's
/// material figures (refractive index, critical angle, Gem Data card) from the open design
/// again, after the material lists changed. Nothing happens without an open design, and the
/// sync itself leaves a preview, a library design and a job's stone alone. No form field is
/// seeded again: the design did not change.
///
/// When the custom material the design is cut in changed, the design is also replanned: the
/// weight, the margins, the chips, the verdict and the RI range come from that replan.
fn setup_resync_material_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_resync_render_material(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            // Busy: the next refresh of the panel derives the material anyway.
            let Ok(st) = state.try_borrow() else {
                return;
            };
            if !st.has_design {
                return;
            }
            let moved = material_moved(&st.design);
            let _ = refresh_design_settings(&ui, &render_ctx, &st, ScratchGroups::default());
            if moved {
                submit_preview_replan(
                    &ui,
                    &render_ctx,
                    &preview_state,
                    &solid_last_solved,
                    &st,
                    BTreeSet::new(),
                    false,
                );
            }
            drop(st);
            ui.global::<ViewportModel>().invoke_render_color_refresh();
        });
}

/// The one girdle width: the fields of the Stone tab and the Preform tab commit it as text
/// through `EditorModel.commit_stone_width`.
fn setup_stone_width_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let (state_width, ctx_width, preview_width, solved_width) = (
        Rc::clone(state),
        Arc::clone(render_ctx),
        Arc::clone(preview_state),
        Arc::clone(solid_last_solved),
    );
    let ui_weak_width = ui.as_weak();
    ui.global::<EditorModel>()
        .on_commit_stone_width(move |text: SharedString| -> SharedString {
            let Some(ui) = ui_weak_width.upgrade() else {
                return SharedString::default();
            };
            if !crate::gui::editor::drain_queued_edits(&ui) {
                return BUSY_EDIT_TEXT.into();
            }
            set_stone_width(
                &ui,
                &state_width,
                &ctx_width,
                &preview_width,
                &solved_width,
                &text,
            )
            .err()
            .map_or_else(SharedString::default, SharedString::from)
        });
}

/// Commits the Stone tab edit `ui` has captured but not yet written to the design. A window
/// without the handler has none captured.
pub(super) fn flush_pending_effects_commit(ui: &MainWindow) -> Settled {
    Settled::from_code(ui.global::<SettingsModel>().invoke_flush_pending_effects())
}

/// [`flush_pending_effects_commit`]'s handler: commits `commit`'s captured request now.
fn flush_captured_effects(commit: &EffectsCommit) -> Settled {
    let id = commit.pending.borrow().as_ref().map(|request| request.id);
    id.map_or(Settled::Done, |id| commit_effects(commit, id))
}

/// The one place that decides what a changed control of the Stone tab means: with the open
/// design on the picture the controls are held off the editor's refresh
/// (`mark_live_edit_pending`) and the edit is committed after a short pause; a library design
/// has nothing to write, its effects are view-only values of the session.
fn setup_effects_commit_callback(ui: &MainWindow, commit: &Rc<EffectsCommit>) {
    // The captured request is owned by this window's handlers, so a second window has its own.
    let flush = Rc::clone(commit);
    ui.global::<SettingsModel>()
        .on_flush_pending_effects(move || flush_captured_effects(&flush).code());
    let timer = Timer::default();
    let commit = Rc::clone(commit);
    ui.global::<SettingsModel>()
        .on_stone_effects_edited(move || {
            let Some(ui) = commit.ui_weak.upgrade() else {
                return;
            };
            if !ui.global::<ViewportModel>().get_shows_editor_design() {
                return;
            }
            let epoch = commit.epoch.load(Ordering::Relaxed);
            let id = commit.next_id.get().wrapping_add(1);
            commit.next_id.set(id);
            *commit.pending.borrow_mut() = Some(EffectsRequest {
                id,
                epoch,
                effects: stone_effects::CapturedEffects::read(&ui),
            });
            stone_effects::mark_live_edit_pending(&ui);
            let weak = Rc::downgrade(&commit);
            timer.start(TimerMode::SingleShot, EFFECTS_COMMIT_DELAY, move || {
                if let Some(commit) = weak.upgrade() {
                    commit_or_retry(&commit, id);
                }
            });
        });
}

/// "Reset this tab" of the Stone tab (`ParametersModel.reset_stone_effects`): the default
/// effects as ONE undoable edit; material and geometry are never touched.
fn setup_effects_reset_callback(ui: &MainWindow, commit: &Rc<EffectsCommit>) {
    let reset = Rc::clone(commit);
    ui.global::<ParametersModel>()
        .on_reset_stone_effects(move || {
            let Some(ui) = reset.ui_weak.upgrade() else {
                return;
            };
            if ui.global::<CrystalAxisModel>().get_dragging() {
                ui.global::<CrystalAxisModel>().invoke_drag_cancel();
            }
            if !super::nudge::flush_pending_nudges(&ui) {
                show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Error);
                return;
            }
            let defaults = StoneRenderEffects::default();
            // A library design on the viewport has no design to write: its view-only effects
            // simply go back to the defaults below.
            if ui.global::<ViewportModel>().get_shows_editor_design() {
                let Ok(mut st) = reset.state.try_borrow_mut() else {
                    show_toast(&ui, BUSY_EDIT_TEXT, MessageKind::Error);
                    return;
                };
                stone_effects::clear_live_edit_pending(&ui);
                reset.pending.borrow_mut().take();
                if let Some(edit) = effects_edit(&st.design, defaults) {
                    if let Err(error) = st.apply(edit) {
                        show_toast(&ui, &error.to_string(), MessageKind::Error);
                        return;
                    }
                    refresh_editor_panel_finish_only(&ui, &reset.render_ctx, &mut st);
                }
            }
            // Also undo a drag that never reached the design.
            {
                let mut ctx = RenderContext::lock(&reset.render_ctx);
                if !stone_effects::context_matches(&ctx, &defaults) {
                    stone_effects::apply_effects_to_context(&mut ctx, &defaults);
                }
            }
            stone_effects::push_effects_to_controls(&ui, &defaults);
            show_toast(&ui, "Stone effects reset.", MessageKind::Info);
        });
}

/// One-shot migration: carries the legacy app-level stone size and effects onto the first
/// design opened, as one undoable edit. The settings flag then stops it from running again.
fn setup_stone_migration_callback(
    ui: &MainWindow,
    migrate: Rc<EffectsCommit>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    ui.global::<EditorModel>().on_stone_design_opened(move || {
        let Some(persister) = SettingsPersister::installed_for_this_thread() else {
            return;
        };
        let settings = persister.snapshot().settings;
        if settings.stone_flags.migrated_stone_effects {
            return;
        }
        let Some(ui) = migrate.ui_weak.upgrade() else {
            return;
        };
        let Ok(mut st) = migrate.state.try_borrow_mut() else {
            return;
        };
        if !st.has_design {
            return;
        }
        if let Some(legacy) = settings.legacy_stone_defaults() {
            match migrate_legacy_settings(&mut st, &legacy) {
                Ok(Some(carried)) => {
                    match carried {
                        Carried::Look => {
                            refresh_editor_panel_finish_only(&ui, &migrate.render_ctx, &mut st);
                        }
                        Carried::Size => refresh_after_size_edit(
                            &ui,
                            &migrate.render_ctx,
                            &preview_state,
                            &solid_last_solved,
                            &st,
                        ),
                    }
                    show_toast(&ui, "Your earlier stone size and effects were carried onto this design.", MessageKind::Info);
                }
                Ok(None) => {}
                Err(error) => {
                    show_toast(
                        &ui,
                        &format!("Could not migrate your earlier stone settings. They can be retried on the next open. {error}"),
                        MessageKind::Error,
                    );
                    return;
                }
            }
        }
        persister.update(|file| file.settings.mark_stone_effects_migrated());
    });
}

/// What the earlier stone settings carried onto a design: only its look, or a new width too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carried {
    Look,
    Size,
}

/// Writes the earlier stone settings into `state`'s design as one edit and says what it
/// carried; `None` when there is nothing to write.
fn migrate_legacy_settings(
    state: &mut EditorState,
    legacy: &crate::settings::model::LegacyStoneDefaults,
) -> Result<Option<Carried>, pleochroma_cut_core::EditError> {
    let edits = stone_effects::legacy_migration_edits(&state.design, legacy);
    if edits.is_empty() {
        return Ok(None);
    }
    let edit = Edit::Batch(edits);
    let carried = if edit.keeps_masts() {
        Carried::Look
    } else {
        Carried::Size
    };
    state.apply(edit)?;
    Ok(Some(carried))
}

#[cfg(test)]
mod tests;
