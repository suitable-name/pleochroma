//! Use for Design and Forget for this design: the library writes and their completions.

use crate::gui::messages::MessageKind;
use super::{
    LightingValues, Lookup, LookupUse, MainWindow, RenderContext, SESSION, begin_override,
    begin_write, current_generation, end_write, env_path_to_store, forget_values, from_live,
    generation_is_current, handles, job_view_held, look_up, open_design, override_active,
    pending_env_path, publish_model, restore_normal_lighting, show_toast, store_values, unix_now,
    void_lookups,
};
use crate::gui::{
    background::Lost,
    render_jobs::view::session::{EndReason, end},
    tutorial_events::raise,
    vault_desk,
};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_vault::db::sqlite::Database;

/// The "Use this lighting for this design" button: stores what the live view shows.
pub(super) fn use_lighting_for_design(ui: &MainWindow) {
    // What is typed in a degree box is part of the lighting on screen.
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let (Some(handles), Some(uuid)) = (handles(), open_design()) else {
        show_toast(
            ui,
            "Open or create a design first, then save its lighting.",
            MessageKind::Info,
        );
        return;
    };
    let values = {
        let ctx = RenderContext::lock(&handles.render_ctx);
        // A map still being decoded for the lighting on screen counts as the map in use; else
        // the file of the map that is shown.
        let env_path = env_path_to_store(
            pending_env_path().as_deref(),
            ctx.loaded_env_source().is_some(),
            ctx.loaded_env_source().unwrap_or_default(),
        );
        let values = from_live(&ctx, env_path);
        drop(ctx);
        values
    };
    // The library write may wait for its lock, so it runs over the vault desk; the answer
    // finishes the save on the UI thread.
    let stored = values.clone();
    let stored_uuid = uuid.clone();
    run_write(
        ui,
        move |db| store_values(db, &stored_uuid, &stored, unix_now()),
        move |ui, answer| {
            let problem = write_problem("Could not save the lighting for this design", answer);
            design_saved(ui, &uuid, values, problem);
        },
    );
}

/// The look-up a write has voided: for which design, under which number, and what it was for.
pub(super) struct Waited {
    pub(super) uuid: String,
    pub(super) generation: u64,
    pub(super) what: LookupUse,
}

/// Runs the library write `work` over the vault desk and `done` with its answer on the UI
/// thread. Only one write is in flight at a time ([`begin_write`]), so two quick saves or a
/// save and a forget reach the library in the order they were pressed. A look-up that waits is
/// older than this write and is void. When the write fails, the row is still what it was, so
/// the look-up starts again and finishes the opening.
fn run_write(
    ui: &MainWindow,
    work: impl FnOnce(&Database) -> Result<(), String> + Send + 'static,
    done: impl FnOnce(&MainWindow, Result<Result<(), String>, Lost>) + 'static,
) {
    if !begin_write() {
        show_toast(
            ui,
            "The previous change to this design's lighting is still being saved. Try again in a moment.",
            MessageKind::Info,
        );
        return;
    }
    let waited = void_lookups().and_then(|what| {
        Some(Waited {
            uuid: open_design()?,
            generation: current_generation(),
            what,
        })
    });
    vault_desk::write(
        ui,
        move |vault| vault.write(work),
        move |ui: &MainWindow, answer| land_write(ui, answer, waited, done),
    );
}

/// The answer of a write: frees the lane, tells the cutter, and after a failure finishes the
/// opening whose look-up the write had voided.
pub(super) fn land_write(
    ui: &MainWindow,
    answer: Result<Result<(), String>, Lost>,
    waited: Option<Waited>,
    done: impl FnOnce(&MainWindow, Result<Result<(), String>, Lost>),
) {
    end_write();
    let failed = !matches!(answer, Ok(Ok(())));
    done(ui, answer);
    if let Some(again) = opening_to_finish(failed, waited) {
        look_up(ui, again.uuid, again.generation, again.what);
    }
}

/// The look-up to ask after a write. A lighting chosen since the press leaves only the
/// description.
pub(super) fn opening_to_finish(failed: bool, waited: Option<Waited>) -> Option<Waited> {
    let waited = waited
        .filter(|waited| failed && open_design().as_deref() == Some(waited.uuid.as_str()))?;
    if generation_is_current(waited.generation) {
        Some(waited)
    } else {
        Some(Waited {
            generation: current_generation(),
            what: LookupUse::Describe,
            ..waited
        })
    }
}

/// What the cutter reads when a write did not happen; `what` says which one.
pub(super) fn write_problem(what: &str, answer: Result<Result<(), String>, Lost>) -> Option<String> {
    match answer {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(format!("{what}: {error}")),
        Err(lost) => Some(lost.sentence(what)),
    }
}

/// The second half of Use for Design, once the library has answered.
fn design_saved(ui: &MainWindow, uuid: &str, values: LightingValues, problem: Option<String>) {
    if let Some(problem) = problem {
        show_toast(ui, &problem, MessageKind::Error);
        return;
    }
    if open_design().as_deref() != Some(uuid) {
        // Another design opened while the row was written: the row is stored for the design it
        // was saved for, and nothing on screen belongs to it.
        show_toast(ui, "Saved for the design that was open.", MessageKind::Success);
        return;
    }
    let Some(handles) = handles() else {
        return;
    };
    // The normal lighting is remembered now, for when this design's lighting ends. Nothing
    // changes if it was already remembered.
    if !override_active() {
        begin_override(ui, &handles);
    }
    SESSION.with_mut(|session| session.told.remove(uuid));
    publish_model(ui, true, &Lookup::Row(values));
    show_toast(
        ui,
        "Saved. This design will open with this lighting.",
        MessageKind::Success,
    );
    // A tutorial step may wait for the lighting to be saved.
    raise(ui, events::DESIGN_LIGHTING_SAVED);
}

/// The "Forget for this design" button: clears the stored lighting and puts the normal
/// lighting back.
pub(super) fn forget_lighting_for_design(ui: &MainWindow) {
    let (Some(_), Some(uuid)) = (handles(), open_design()) else {
        return;
    };
    let forgotten = uuid.clone();
    run_write(
        ui,
        move |db| forget_values(db, &forgotten),
        move |ui, answer| {
            let problem = write_problem("Could not forget the lighting for this design", answer);
            design_forgotten(ui, &uuid, problem);
        },
    );
}

/// The second half of Forget for this design, once the library has answered.
fn design_forgotten(ui: &MainWindow, uuid: &str, problem: Option<String>) {
    if let Some(problem) = problem {
        show_toast(ui, &problem, MessageKind::Error);
        return;
    }
    let (Some(handles), true) = (handles(), open_design().as_deref() == Some(uuid)) else {
        // Another design opened meanwhile: its own lighting is on screen, not this one's.
        return;
    };
    if job_view_held() {
        // The view of a render job holds the normal lighting: ending it puts that back.
        end(ui, EndReason::LightingChosen);
    } else {
        restore_normal_lighting(ui, &handles);
    }
    publish_model(ui, true, &Lookup::NoRow);
    show_toast(ui, "This design now uses your normal lighting.", MessageKind::Info);
    // A tutorial step may wait for the lighting to be forgotten.
    raise(ui, events::DESIGN_LIGHTING_FORGOTTEN);
}
