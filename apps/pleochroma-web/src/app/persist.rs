//! Persistence of the session: settings and the current design.
//!
//! Where things live (`crate::storage` holds the mechanics):
//! - [`SETTINGS_KEY`] (`pleochroma.settings.v1`, `localStorage`, JSON): a
//!   [`SessionPayload`] (`pleochroma_web_core::settings`, where its format is tested) --
//!   the render settings, the Preferences dialog's choices and the Faceting Machine
//!   preference, shared by every tab. While a design's own lighting shows, the stored
//!   render settings keep the app's normal lighting
//!   (`render::design_lighting::normal_payload_settings`). The guide's state (`editor::guide`) uses
//!   the same small-key API ([`read`] / [`write`] / [`discard`]). A value found only in
//!   `sessionStorage` is moved to `localStorage` on first read; with `localStorage`
//!   blocked, the keys stay in `sessionStorage`.
//! - [`TAB_KEY`] (`pleochroma.tab.v1`, `sessionStorage`, JSON): the two facts about the
//!   design the design file cannot carry (its recorded `.asc` name, and whether it had
//!   unsaved changes). They are per tab, so they are not in the shared payload; the
//!   payload's legacy `design_name` / `design_unsaved` fields supply them when the tab has
//!   no entry of its own.
//! - [`DESIGN_KEY`] (`pleochroma.design.v1`, `sessionStorage`): the current design as a
//!   `.psdd` design file (`pleochroma_cut_core::native::design_to_string`), the
//!   same format "Save design" downloads, `[meta]` table and attachments included
//!   (unstamped: the autosave does not change the modification time). Same-tab reloads
//!   restore from here first, synchronously. [`ATTACHMENTS_DROPPED_KEY`] marks
//!   an entry stored without its attachments (they did not fit in `sessionStorage`).
//! - `IndexedDB` (`storage::idb`, record `designs/current`): the same design file, always
//!   with its attachments, plus a meta record, written [`IDB_DEBOUNCE`] after the last
//!   change. At start-up, when `sessionStorage` holds no design, this one is restored
//!   (toast "Restored your last design", with the loader's notes on the record when it has
//!   any); a record that is not a valid design file is ignored with a console warning.
//!
//! Every change calls [`schedule_save`], which writes `sessionStorage` after
//! [`PERSIST_DEBOUNCE`] of quiet and `IndexedDB` after [`IDB_DEBOUNCE`]. Start-up
//! restores silently (apart from the `IndexedDB` toast); a `sessionStorage` entry that does
//! not parse is removed, with a console note, and the app falls back to `IndexedDB`.
//!
//! Every state change funnels through [`schedule_save`], so it is also where the
//! renderer hears about one: it asks `crate::render::request_sync` to compare the
//! scene it would render now with the one it is rendering.

use super::{
    Ctx,
    diagnostics::{console_note, console_warn},
    push::{MessageKind, push_all, show_message},
    settings::{RenderSettings, SessionPayload, WebPreferences},
    solve::auto_solve,
    state::{DesignSource, DesignState, WebApp},
};
use crate::{
    platform,
    storage::{self, LocalFuture, idb},
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_cut_core::native::{
    AttachmentBlob, DesignExtras, design_from_str, design_to_string_remembering, load_notes_suffix,
};
use pleochroma_formats::native::design::{FileKind, detect_kind};
use pleochroma_web_core::{document_material::file_material, tab_state::TabState};
use slint::{Timer, TimerMode};
use std::time::Duration;

/// The settings key (JSON).
pub const SETTINGS_KEY: &str = "pleochroma.settings.v1";
/// This tab's design name and unsaved flag (`sessionStorage`, JSON, a `TabState`).
pub const TAB_KEY: &str = "pleochroma.tab.v1";
/// The design key (design file text).
pub const DESIGN_KEY: &str = "pleochroma.design.v1";
/// Set (to `1`) while the stored design is missing the attachments of the file it came
/// from because they did not fit in `sessionStorage`.
pub const ATTACHMENTS_DROPPED_KEY: &str = "pleochroma.design.attachments_dropped.v1";
/// Quiet time before a change is written to `sessionStorage` and the settings key.
pub const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);
/// Quiet time before a change is written to `IndexedDB`.
pub const IDB_DEBOUNCE: Duration = Duration::from_secs(2);

thread_local! {
    /// Debounces the `IndexedDB` write (restarting the same timer is the debounce).
    static IDB_TIMER: Timer = Timer::default();
}

/// Reads a small key (settings, guide state): `localStorage`, else `sessionStorage`
/// (migrating an old `sessionStorage` entry once). `None` when absent or unavailable.
#[must_use]
pub fn read(key: &str) -> Option<String> {
    storage::small_get(key)
}

/// Writes a small key. Storage failures are console notes, never user errors.
pub fn write(key: &str, value: &str) {
    if !storage::small_set(key, value) {
        console_warn(&format!("could not store {key} in the browser storage"));
    }
}

/// Removes a corrupt small `key` and says so on the console.
pub fn discard(key: &str, why: &str) {
    console_warn(&format!(
        "ignoring the stored {key} ({why}); it has been removed"
    ));
    storage::small_remove(key);
}

/// The stored session payload after its one-time migrations
/// (`SessionPayload::migrated`: a record from before settings version 1 gets GPU rendering
/// switched on, one from before version 2 gets a camera pitch at the old drag stop as
/// table-up or table-down, each once; the next save writes the version, so a later "off" or
/// a later pitch stays), or the defaults (GPU rendering on) when nothing is stored or it is
/// corrupt.
fn restore_payload() -> SessionPayload {
    let Some(text) = read(SETTINGS_KEY) else {
        return SessionPayload::default().migrated();
    };
    match SessionPayload::from_json(&text) {
        Ok(payload) => payload.migrated(),
        Err(e) => {
            discard(SETTINGS_KEY, &e);
            SessionPayload::default().migrated()
        }
    }
}

/// This tab's design name and unsaved flag: its own `sessionStorage` entry
/// ([`TAB_KEY`]), else (a tab that has none yet) the legacy fields of the settings payload.
fn restore_tab_state() -> TabState {
    if let Some(text) = storage::session::get(TAB_KEY) {
        match TabState::from_json(&text) {
            Ok(state) => return state,
            Err(e) => {
                console_warn(&format!(
                    "ignoring the stored {TAB_KEY} ({e}); it has been removed"
                ));
                storage::session::remove(TAB_KEY);
            }
        }
    }
    TabState::from_payload(&restore_payload())
}

/// The stored render settings (sanitized), or the defaults.
#[must_use]
pub fn restore_settings() -> RenderSettings {
    restore_payload().render.sanitized()
}

/// The stored auto-solve budget in milliseconds (`0` is off), or the desktop's 300 ms.
#[must_use]
pub fn restore_auto_solve_budget() -> u32 {
    restore_payload().auto_solve_budget()
}

/// The stored Preferences dialog choices, or the defaults.
#[must_use]
pub fn restore_preferences() -> WebPreferences {
    restore_payload().preferences
}

/// The stored Faceting Machine preference, rebuilt through the editor's rules on load, or the
/// plain machine.
#[must_use]
pub fn restore_faceting_machine() -> FacetingMachine {
    restore_payload().faceting_machine.to_machine()
}

/// Installs `design` as the current one, marking it unsaved when it had unsaved changes.
fn install_restored(ctx: &Ctx, design: DesignState, unsaved: bool) {
    {
        let mut app = ctx.state.borrow_mut();
        app.replace_design(design);
        if unsaved && let Some(design) = app.design.as_mut() {
            // `replace_design` marks the replacement saved; a design that had unsaved
            // changes before the reload still has them, until the next save.
            design.session.mark_unsaved_without_edit();
        }
    }
    // Apply the lighting the library remembers for the restored design.
    crate::render::design_lighting::design_opened(ctx);
}

/// Restores the stored design, if any, into `ctx.state`.
///
/// The same-tab copy in `sessionStorage` is restored synchronously (no UI push; the
/// caller pushes everything once). When there is none, or it does not parse, the
/// `IndexedDB` autosave is read in the background; it pushes the UI itself when it lands,
/// and only if no design has been created or opened in the meantime.
pub fn restore_design(ctx: &Ctx) {
    if let Some(text) = storage::session::get(DESIGN_KEY)
        && restore_from_session(ctx, &text)
    {
        return;
    }
    let ctx = ctx.clone();
    platform::spawn_local(async move { restore_from_idb(&ctx).await });
}

/// Restores the `sessionStorage` design `text`; `false` when it did not parse (and was
/// removed).
fn restore_from_session(ctx: &Ctx, text: &str) -> bool {
    let tab = restore_tab_state();
    match restored_design(ctx, text, tab.design_name.clone()) {
        // The tab wrote this text itself and its open message named the notes: the reload
        // is silent.
        Ok((design, _notes)) => {
            install_restored(ctx, design, tab.design_unsaved);
            console_note("restored the design from this tab's session");
            if storage::session::get(ATTACHMENTS_DROPPED_KEY).is_some() {
                show_message(
                    ctx,
                    MessageKind::Warning,
                    "The design's attachments (PDF, original files, images) were too large to keep \
                     across a page reload. Open the original .psdd file again before saving \
                     if you want to keep them.",
                );
            }
            true
        }
        Err(e) => {
            console_warn(&format!(
                "ignoring the stored {DESIGN_KEY} ({e}); it has been removed"
            ));
            storage::session::remove(DESIGN_KEY);
            false
        }
    }
}

/// Restores the `IndexedDB` autosave into an app that has no design yet, then refreshes
/// everything. A missing record, an unavailable `IndexedDB` and a record that is not a
/// valid design file all leave the app untouched (the last two with a console warning).
fn restore_from_idb(ctx: &Ctx) -> LocalFuture<'_, ()> {
    Box::pin(async move {
        let stored = match idb::load_design().await {
            Ok(Some(stored)) => stored,
            Ok(None) => return,
            Err(e) => {
                console_warn(&format!("could not read the autosaved design: {e}"));
                return;
            }
        };
        let Ok(text) = String::from_utf8(stored.bytes) else {
            console_warn("ignoring the autosaved design (not UTF-8 text)");
            return;
        };
        if detect_kind(text.as_bytes()) != FileKind::Design {
            console_warn("ignoring the autosaved design (not a design file)");
            return;
        }
        let (name, unsaved) = stored.meta.map_or_else(
            || {
                let tab = restore_tab_state();
                (tab.design_name, tab.design_unsaved)
            },
            |meta| (meta.design_name, meta.unsaved),
        );
        // Nothing awaits from here to the end: the check and the install are one step, so a
        // design the user opened while the read was pending is never replaced.
        if ctx.state.borrow().design.is_some() {
            return;
        }
        let notes = match restored_design(ctx, &text, name) {
            Ok((design, notes)) => {
                install_restored(ctx, design, unsaved);
                notes
            }
            Err(e) => {
                console_warn(&format!("ignoring the autosaved design ({e})"));
                return;
            }
        };
        if let Some(ui) = ctx.ui.upgrade() {
            push_all(&ui, &ctx.state.borrow());
        }
        crate::editor::guide::check_progress(ctx);
        auto_solve(ctx);
        if notes.is_empty() {
            show_message(ctx, MessageKind::Info, "Restored your last design");
        } else {
            let text = format!("Restored your last design.{notes}");
            show_message(ctx, MessageKind::Warning, &text);
        }
    })
}

/// The design stored under [`DESIGN_KEY`] (a design file, the text this build writes) and the
/// loader's notes on it as [`load_notes_suffix`] words them.
fn restored_design(
    ctx: &Ctx,
    text: &str,
    design_name: Option<String>,
) -> Result<(DesignState, String), String> {
    let app = ctx.state.borrow();
    let loaded = design_from_str(text).map_err(|e| e.to_string())?;
    let file_notes = load_notes_suffix(&loaded.load_notes);
    let (design, _notes, _attention) =
        crate::io::load::design_from_design_file(&app, loaded, design_name, DesignSource::Restored);
    let design = design.with_design_uuid(None, || {
        pleochroma_web_core::design_meta::uuid_v4_from_bytes(crate::platform::random_bytes())
    });
    Ok((design, file_notes))
}

/// Writes both keys now. Storage failures (quota, privacy mode) are console notes,
/// never user errors: persistence is a convenience.
fn save_now(app: &WebApp) {
    // The design's name and unsaved flag are this tab's own (`sessionStorage`); the
    // shared settings payload leaves its legacy fields empty so another tab never reads
    // them.
    let tab = TabState {
        design_name: app.design.as_ref().and_then(|d| d.asc_filename.clone()),
        design_unsaved: app.design.as_ref().is_some_and(|d| d.session.is_dirty()),
    };
    match tab.to_json() {
        Ok(json) => {
            storage::session::set(TAB_KEY, &json);
        }
        Err(e) => console_warn(&format!("could not serialize the tab state: {e}")),
    }
    // While a job's view shows, the person's own values are stored, not the job's.
    let own = app
        .job_view
        .as_ref()
        .map(|view| view.own_settings(&app.settings));
    let payload = SessionPayload {
        // While a design's own lighting shows, the stored settings keep the normal lighting.
        render: pleochroma_web_core::design_lighting::normal_payload_settings(
            own.as_ref().unwrap_or(&app.settings),
            crate::render::design_lighting::normal_lighting().as_ref(),
        ),
        design_name: None,
        design_unsaved: false,
        auto_solve_budget_ms: app.auto_solve_budget_ms,
        // The migrations ran when the payload was restored; the version records that. A
        // record of a newer build keeps its version, so that build does not migrate it
        // a second time.
        settings_version: restore_payload().settings_version,
        preferences: app.preferences.clone(),
        faceting_machine: app.faceting_machine.into(),
    };
    match payload.to_json() {
        Ok(json) => write(SETTINGS_KEY, &json),
        Err(e) => console_warn(&format!("could not serialize the settings: {e}")),
    }
    let Some(design) = &app.design else {
        storage::session::remove(DESIGN_KEY);
        storage::session::remove(ATTACHMENTS_DROPPED_KEY);
        return;
    };
    store_design(app, design);
}

/// Writes the current design to `IndexedDB` in the background (the text is built now, on
/// the caller's stack, so the async write holds no borrow of the state). Does nothing
/// without a design: the previous autosave is kept, so a start-up whose `IndexedDB`
/// restore is still pending cannot erase it.
fn save_idb(app: &WebApp) {
    let Some(design) = &app.design else {
        return;
    };
    let text = match design_text(app, design, true) {
        Ok(text) => text,
        Err(e) => {
            console_warn(&format!("could not serialize the design: {e}"));
            return;
        }
    };
    let title = if design.metadata.title.is_empty() {
        design.display_name()
    } else {
        design.metadata.title.clone()
    };
    let meta = idb::DesignMeta {
        title,
        saved_at_ms: platform::epoch_ms(),
        generation: design.session.current_generation(),
        design_name: design.asc_filename.clone(),
        unsaved: design.session.is_dirty(),
    };
    platform::spawn_local(async move {
        if let Err(e) = idb::save_design(text.as_bytes(), &meta).await {
            console_warn(&format!("could not autosave the design to IndexedDB: {e}"));
        }
    });
}

/// The design as the text stored under [`DESIGN_KEY`], with or without its attachments.
fn design_text(
    app: &WebApp,
    design: &DesignState,
    with_attachments: bool,
) -> Result<String, String> {
    let file = file_material(
        &design.session.design,
        design.embedded(),
        &app.custom_records,
    )?;
    let history = design.session.history().description_log().to_vec();
    let attachments: &[AttachmentBlob] = if with_attachments {
        &design.attachments
    } else {
        &[]
    };
    design_to_string_remembering(
        &file.design,
        design.session.printed_proportions().as_ref(),
        &DesignExtras {
            custom_material: file.snapshot.as_ref(),
            history_entries: &history,
            metadata: Some(&design.metadata),
            attachments,
        },
        false,
        &design.compat_color,
    )
    .map_err(|e| e.to_string())
}

/// Writes the design under [`DESIGN_KEY`]. `sessionStorage` holds a few megabytes at most,
/// and attachments are base64 text of files that can be tens of megabytes, so when the
/// full text does not fit the design is stored again without its attachments (the
/// metadata stays). That drop is recorded under [`ATTACHMENTS_DROPPED_KEY`] so a restore
/// can say so; the attachments are still in the opened file, and `IndexedDB` ([`save_idb`])
/// keeps them regardless.
fn store_design(app: &WebApp, design: &DesignState) {
    let full = match design_text(app, design, true) {
        Ok(text) => text,
        Err(e) => {
            console_warn(&format!("could not serialize the design: {e}"));
            return;
        }
    };
    if storage::session::set(DESIGN_KEY, &full) {
        storage::session::remove(ATTACHMENTS_DROPPED_KEY);
        return;
    }
    if design.attachments.is_empty() {
        console_warn("could not store the design in sessionStorage (too large?)");
        return;
    }
    let stored =
        design_text(app, design, false).is_ok_and(|text| storage::session::set(DESIGN_KEY, &text));
    if stored {
        storage::session::set(ATTACHMENTS_DROPPED_KEY, "1");
        console_warn("stored the design in sessionStorage without its attachments (too large)");
    } else {
        console_warn("could not store the design in sessionStorage (too large?)");
    }
}

/// Writes the settings and the `sessionStorage` design after [`PERSIST_DEBOUNCE`] of
/// quiet, and the `IndexedDB` autosave after [`IDB_DEBOUNCE`] (restarting the same timers
/// on every call, so a burst of changes writes once).
pub fn schedule_save(ctx: &Ctx) {
    // An edit of the design ends a job's view.
    crate::render::job_view::follow_design(ctx);
    let state = ctx.state.clone();
    ctx.timers
        .persist
        .start(TimerMode::SingleShot, PERSIST_DEBOUNCE, move || {
            save_now(&state.borrow());
        });
    let state = ctx.state.clone();
    IDB_TIMER.with(|timer| {
        timer.start(TimerMode::SingleShot, IDB_DEBOUNCE, move || {
            save_idb(&state.borrow());
        });
    });
    crate::render::request_sync(ctx);
}
