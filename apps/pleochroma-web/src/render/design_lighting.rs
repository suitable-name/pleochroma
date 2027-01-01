//! A design's own lighting in the browser: the Render Settings group "Lighting This Design
//! Opens With", saving and forgetting the open design's lighting, and applying it when a design
//! opens.
//!
//! The stored lighting row lives in the library's `IndexedDB` store, keyed by the design's UUID
//! (`storage::library::design_lighting`, `set_design_lighting`, `clear_design_lighting`). An HDR
//! map the lighting names lives once per hash in the library's side store
//! (`storage::library::lighting_hdr`, written with the row in one transaction). The pure rules
//! -- what a stored row means, what opening a design does, and the status texts -- are
//! `pleochroma_vault::model::design_lighting`; the conversion to and from the browser's
//! [`RenderSettings`](pleochroma_web_core::settings::RenderSettings) is
//! `pleochroma_web_core::design_lighting`.
//!
//! # The normal lighting is kept
//!
//! While a design's own lighting shows, the app's normal lighting is remembered in [`Session`]'s
//! `normal`. The settings payload `app::persist::save_now` writes to `localStorage` keeps that
//! normal lighting (`normal_payload_settings`), and opening a design without saved lighting, or
//! forgetting the design's lighting, puts it back into the live settings. Choosing a rig from
//! the Lighting list makes the new choice the normal lighting ([`normal_lighting_chosen`]).
//!
//! # Order
//!
//! The saves, forgets and reads of one design run one after another, in the order they were
//! asked for (`queue`). A lighting that is read or fetched lands as one step (`apply`), only
//! while no other design has opened and no save or forget has been asked for since.
//!
//! The browser has no Stone Shadow or Tray Reflection: a saved row carries their defaults and
//! applying one ignores them. A saved HDR map that is no longer in this browser's store shows a
//! missing-map note, and the lighting rig is applied without the map.

mod apply;
mod queue;

use crate::{
    AppWindow, DesignLightingModel,
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, push_settings, show_message},
        state::{HdrUpload, WebApp},
    },
    editor::guide,
    storage::library,
};
use pleochroma_editor::guide::viewing_events;
use pleochroma_render_jobs::job_view::EndReason;
use pleochroma_vault::model::design_lighting::{
    BROWSER_HDR_PREFIX, DesignLighting, LightingValues, Lookup, Note, NoteKind, answer_is_current,
    first_time_for, lookup_from_row, note_text,
};
use pleochroma_web_core::{
    design_lighting::{MAP_LATER, MapOrder, PickedMap, known_rig, values_from_settings},
    storage_keys::sha256_hex,
};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::HashSet};

/// What this page remembers between design opens and lighting saves.
#[derive(Default)]
struct Session {
    /// The open design's UUID (`metadata.id`); empty when no design is open.
    design_id: String,
    /// The open design's usable saved lighting, as last read or saved.
    saved: Option<LightingValues>,
    /// `Some` while a design's own lighting shows: the app's normal lighting.
    normal: Option<LightingValues>,
    /// The design openings and the user's map picks since.
    order: MapOrder,
    /// The hash and bytes of a map of the normal lighting that the library's side store may
    /// not hold, so restoring it does not depend on the store.
    kept_map: Option<(String, Vec<u8>)>,
    /// Counts the openings, saves and forgets: a lighting on its way for an earlier one is
    /// dropped when it lands.
    turn: u64,
    /// Counts the rigs picked from the Lighting list.
    rig_choices: u64,
    /// The turn of the opening or forget whose lighting has not landed yet.
    pending: Option<u64>,
    /// The library work waiting, per design.
    lanes: queue::Lanes,
}

/// One opening, save or forget, as the session stood when it was asked for.
#[derive(Clone, Copy)]
struct Asked {
    turn: u64,
    rig_choices: u64,
}

impl Session {
    /// A newer word on the lighting: whatever is still on its way is void.
    const fn begin(&mut self) -> Asked {
        self.turn = self.turn.wrapping_add(1);
        self.pending = None;
        Asked {
            turn: self.turn,
            rig_choices: self.rig_choices,
        }
    }

    /// [`Self::begin`] for an opening or a forget, whose lighting is still to land.
    const fn begin_pending(&mut self) -> Asked {
        let asked = self.begin();
        self.pending = Some(asked.turn);
        asked
    }
}

/// What the Render Settings group shows besides the two buttons.
#[derive(Default)]
struct Panel {
    /// Whether the library holds a lighting row for the open design (usable or not).
    has_saved: bool,
    /// The row as `Lookup::summary_text` writes it; empty when there is none.
    summary: String,
}

/// The lighting "Use This Lighting for This Design" saves: the open design's UUID, its lighting
/// values and, when an HDR map lights the scene, the map's hash and bytes to keep.
struct ToSave {
    design_id: String,
    values: LightingValues,
    hdr: Option<(String, Vec<u8>)>,
}

thread_local! {
    /// The page's session; Slint callbacks all run on the one UI thread.
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
    /// Designs whose unusable saved lighting has been reported already.
    static TOLD: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// The Render Settings group's last published status.
    static PANEL: RefCell<Panel> = RefCell::new(Panel::default());
}

// ---------------------------------------------------------------------------------------
// State helpers
// ---------------------------------------------------------------------------------------

/// Whether the lighting asked for as `asked` still counts.
fn is_current(asked: Asked) -> bool {
    SESSION.with_borrow(|session| answer_is_current(asked.turn, session.turn))
}

/// Whether design `design_id` is the open one.
fn is_open_design(ctx: &Ctx, design_id: &str) -> bool {
    ctx.state
        .borrow()
        .design
        .as_ref()
        .is_some_and(|design| design.metadata.id == design_id)
}

/// The SHA-256 of the uploaded HDR map, when one is loaded.
fn uploaded_hdr_sha(app: &WebApp) -> Option<String> {
    app.hdr.as_ref().map(|upload| sha256_hex(&upload.bytes))
}

/// What the group shows for the lookup of the open design.
fn update_panel(design_id: &str, lookup: &Lookup) {
    let has_design = !design_id.is_empty();
    let summary = if has_design {
        lookup.summary_text()
    } else {
        String::new()
    };
    PANEL.with_borrow_mut(|panel| {
        panel.has_saved = has_design && lookup.has_row();
        panel.summary = summary;
    });
    SESSION.with_borrow_mut(|session| {
        session.saved = match lookup {
            Lookup::Row(values) if has_design => Some(values.clone()),
            _ => None,
        };
    });
}

/// Empties the group: nothing is known to be saved for the open design.
fn clear_panel() {
    update_panel("", &Lookup::NoRow);
}

/// Pushes the group's state to the Render Settings panel.
fn publish(ui: &AppWindow) {
    let model = ui.global::<DesignLightingModel>();
    let design_open = SESSION.with_borrow(|session| !session.design_id.is_empty());
    let available = design_open && guide::library_available();
    let (has_saved, stored_summary) =
        PANEL.with_borrow(|panel| (panel.has_saved, panel.summary.clone()));
    let summary = SESSION.with_borrow(|session| {
        session
            .saved
            .as_ref()
            .map_or(stored_summary, LightingValues::summary)
    });
    model.set_available(available);
    model.set_has_saved(available && has_saved);
    model.set_summary(summary.into());
}

/// Copies the changed settings to the Render panel's controls and the header.
fn push_lighting(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let app = ctx.state.borrow();
    push_settings(&ui, &app);
    super::panel::push_panel(&ui, &app);
}

/// Shows `note`'s text as a message: a problem note once per design in this page, the ordinary
/// notes every time.
fn show_note(ctx: &Ctx, note: &Note, design_id: &str) {
    let problem = matches!(note, Note::UnknownRig(_) | Note::Unreadable(_));
    if problem && !TOLD.with_borrow_mut(|told| first_time_for(told, design_id)) {
        return;
    }
    let (text, kind) = note_text(note);
    let kind = match kind {
        NoteKind::Warning => MessageKind::Warning,
        NoteKind::Info => MessageKind::Info,
    };
    show_message(ctx, kind, &text);
}

/// Unix seconds now, from the millisecond clock `platform::epoch_ms` gives.
fn unix_now() -> i64 {
    let millis = crate::platform::epoch_ms().max(0.0);
    let seconds = std::time::Duration::from_secs_f64(millis / 1000.0).as_secs();
    i64::try_from(seconds).unwrap_or(i64::MAX)
}

/// Reads what the library holds for design `design_id`.
fn read_lookup(design_id: &str) -> crate::storage::LocalFuture<'_, Lookup> {
    Box::pin(async move {
        match library::design_lighting(design_id).await {
            Ok(row) => lookup_from_row(
                row.as_ref().map(|row| row.settings_json.as_str()),
                known_rig,
            ),
            Err(error) => Lookup::Unreadable(error.user_text()),
        }
    })
}

// ---------------------------------------------------------------------------------------
// Callers: design installs, the Lighting list, the group's buttons
// ---------------------------------------------------------------------------------------

/// A design was installed: reads what the library holds for it and applies the lighting it
/// opens with. Call it from every place that installs a `DesignState`.
pub fn design_opened(ctx: &Ctx) {
    // A new, opened or restored design ends a job's view before its own lighting lands.
    super::job_view::end(ctx, EndReason::DesignOpened);
    let design_id = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .map_or_default(|design| design.metadata.id.clone());
    let asked = SESSION.with_borrow_mut(|session| {
        session.design_id.clone_from(&design_id);
        session.order.design_opened();
        session.begin_pending()
    });
    // The group must not offer the earlier design's row while this one's is being read.
    clear_panel();
    refresh(ctx);
    let ctx = ctx.clone();
    if design_id.is_empty() {
        crate::platform::spawn_local(async move {
            apply::finish_open(&ctx, "", &Lookup::NoRow, asked).await;
        });
        return;
    }
    let lane = design_id.clone();
    queue::run(&lane, move || async move {
        let lookup = read_lookup(&design_id).await;
        // The lighting's own fetches must not hold the design's lane.
        crate::platform::spawn_local(async move {
            apply::finish_open(&ctx, &design_id, &lookup, asked).await;
        });
    });
}

/// The open design's UUID, its lighting as [`LightingValues`] and the uploaded HDR map's hash
/// and bytes to keep beside it; `None` when no design is open.
fn lighting_to_save(ctx: &Ctx) -> Option<ToSave> {
    let app = ctx.state.borrow();
    let design = app.design.as_ref()?;
    let design_id = design.metadata.id.clone();
    let hdr_sha = uploaded_hdr_sha(&app);
    let values = values_from_settings(&app.settings, hdr_sha.as_deref());
    let hdr = if values.env_map_path.is_some() {
        hdr_sha.zip(app.hdr.as_ref().map(|upload| upload.bytes.clone()))
    } else {
        None
    };
    Some(ToSave {
        design_id,
        values,
        hdr,
    })
}

/// The message of a save or forget the library refused.
fn show_failure(ctx: &Ctx, what: &str, reason: &str) {
    show_message(
        ctx,
        MessageKind::Error,
        &format!("Could not {what} the lighting for this design: {reason}"),
    );
}

/// The "Use This Lighting for This Design" button: stores the live lighting for the open
/// design and its HDR map once per hash in the library's side store.
pub fn use_for_design(ctx: &Ctx) {
    let Some(save) = lighting_to_save(ctx) else {
        show_message(
            ctx,
            MessageKind::Info,
            "Open or create a design first, then save its lighting.",
        );
        return;
    };
    let json = match save.values.to_json() {
        Ok(json) => json,
        Err(error) => {
            show_failure(ctx, "save", &error);
            return;
        }
    };
    let record = DesignLighting {
        preset_name: save.values.lighting_rig.clone(),
        settings_json: json,
        updated_at: unix_now(),
    };
    let asked = SESSION.with_borrow_mut(Session::begin);
    let ctx = ctx.clone();
    let lane = save.design_id.clone();
    queue::run(&lane, move || async move {
        let map = save
            .hdr
            .as_ref()
            .map(|(sha, bytes)| (sha.as_str(), bytes.as_slice()));
        match library::set_design_lighting(&save.design_id, &record, map).await {
            Ok(()) => saved_for_design(&ctx, &save, asked),
            Err(error) => {
                show_failure(&ctx, "save", &error.user_text());
                // The save voided whatever was on its way, so say what is stored.
                let lookup = read_lookup(&save.design_id).await;
                if is_open_design(&ctx, &save.design_id) {
                    update_panel(&save.design_id, &lookup);
                    refresh(&ctx);
                }
            }
        }
    });
}

/// The row of `save` is written.
fn saved_for_design(ctx: &Ctx, save: &ToSave, asked: Asked) {
    TOLD.with_borrow_mut(|told| {
        told.remove(&save.design_id);
    });
    if !is_open_design(ctx, &save.design_id) {
        // Another design opened while the row was written: nothing on screen belongs to it.
        show_message(
            ctx,
            MessageKind::Success,
            "Saved for the design that was open.",
        );
        return;
    }
    // Writes land in the order they were asked for, so this is the row as of now.
    update_panel(&save.design_id, &Lookup::Row(save.values.clone()));
    // The normal lighting is remembered now, for when this design's lighting ends; a newer
    // opening, forget or rig choice decides that itself. While a job's view shows, the
    // lighting on screen is the job's, not the normal one.
    let job_view = ctx.state.borrow().job_view.is_some();
    SESSION.with_borrow_mut(|session| {
        if !job_view
            && session.turn == asked.turn
            && session.rig_choices == asked.rig_choices
            && session.normal.is_none()
        {
            session.normal = Some(save.values.clone());
        }
    });
    show_message(
        ctx,
        MessageKind::Success,
        "Saved. This design will open with this lighting.",
    );
    guide::raise(ctx, viewing_events::DESIGN_LIGHTING_SAVED);
    refresh(ctx);
}

/// The "Forget for This Design" button: clears the stored lighting and puts the normal
/// lighting back.
pub fn forget_for_design(ctx: &Ctx) {
    let Some((design_id, asked)) = SESSION.with_borrow_mut(|session| {
        // A forget still on its way answers this press too.
        if session.design_id.is_empty() || session.pending.is_some() {
            return None;
        }
        session.order.restore_started();
        Some((session.design_id.clone(), session.begin_pending()))
    }) else {
        return;
    };
    let ctx = ctx.clone();
    let lane = design_id.clone();
    queue::run(&lane, move || async move {
        if let Err(error) = library::clear_design_lighting(&design_id).await {
            SESSION.with_borrow_mut(|session| {
                if session.pending == Some(asked.turn) {
                    session.pending = None;
                }
            });
            show_failure(&ctx, "forget", &error.user_text());
            return;
        }
        // The lighting's own fetches must not hold the design's lane.
        crate::platform::spawn_local(async move {
            apply::finish_forget(&ctx, asked).await;
        });
    });
}

/// A job's view is about to take the picture: whatever saved lighting is still on its way for
/// the design is dropped, so it cannot land over the job's. Returns whether one was.
#[must_use]
pub fn hold_for_job_view() -> bool {
    SESSION.with_borrow_mut(|session| {
        let waiting = session.pending.is_some();
        if waiting {
            session.begin();
        }
        waiting
    })
}

/// Reads the open design's saved lighting again for the group alone, without applying it.
pub fn reread_panel(ctx: &Ctx) {
    let design_id = SESSION.with_borrow(|session| session.design_id.clone());
    if design_id.is_empty() {
        return;
    }
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let lookup = read_lookup(&design_id).await;
        if is_open_design(&ctx, &design_id) {
            update_panel(&design_id, &lookup);
            refresh(&ctx);
        }
    });
}

/// The number of the latest design opening, taken when the user starts picking a map.
pub fn opening_mark() -> u64 {
    SESSION.with_borrow(|session| session.order.mark())
}

/// What a map picked at [`opening_mark`] `asked` does now that it has been read.
pub fn picked_map(asked: u64) -> PickedMap {
    SESSION.with_borrow_mut(|session| {
        let shows = session.normal.is_some();
        session.order.picked(asked, shows)
    })
}

/// Makes a map picked before the design now showing its own lighting the normal lighting's
/// map, without showing it: kept in the library's side store, so leaving the design's
/// lighting loads it, and unturned when it is another map.
pub fn keep_picked_map(ctx: &Ctx, upload: HdrUpload) {
    let sha = sha256_hex(&upload.bytes);
    let path = format!("{BROWSER_HDR_PREFIX}{sha}");
    SESSION.with_borrow_mut(|session| {
        if let Some(normal) = session.normal.as_mut() {
            if normal.env_map_path.as_deref() != Some(path.as_str()) {
                normal.env_map_yaw_deg = 0.0;
            }
            normal.env_map_path = Some(path);
        }
        session.kept_map = Some((sha.clone(), upload.bytes.clone()));
    });
    schedule_save(ctx);
    show_message(ctx, MessageKind::Info, MAP_LATER);
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        if let Err(error) = library::set_lighting_hdr(&sha, &upload.bytes).await {
            show_message(
                &ctx,
                MessageKind::Error,
                &format!(
                    "Could not keep the loaded HDR map: {}",
                    error.user_text()
                ),
            );
        }
    });
}

/// The rig `rig` was picked from the Lighting list: the new choice is the normal lighting
/// now, so a design's own lighting is no longer held as an override.
///
/// While an opening or a forget is still on its way, the choice replaces the rig of the
/// normal lighting that is about to come back, and no saved lighting lands over it.
pub fn normal_lighting_chosen(rig: &str) {
    SESSION.with_borrow_mut(|session| {
        session.rig_choices = session.rig_choices.wrapping_add(1);
        if session.pending.is_none() {
            session.normal = None;
        } else if let Some(normal) = session.normal.as_mut() {
            rig.clone_into(&mut normal.lighting_rig);
        }
    });
}

/// The app's normal lighting while a design's own lighting shows, for the settings payload
/// `app::persist::save_now` writes to `localStorage`.
#[must_use]
pub fn normal_lighting() -> Option<LightingValues> {
    SESSION.with_borrow(|session| session.normal.clone())
}

/// Pushes the group's state again (for example once the library store became available after
/// the design was opened).
pub fn refresh(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        publish(&ui);
    }
}

/// Registers the group's two callbacks. Called once at start-up from `render::wire`.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let c = ctx.clone();
    ui.global::<DesignLightingModel>()
        .on_use_for_design(move || use_for_design(&c));
    let c = ctx.clone();
    ui.global::<DesignLightingModel>()
        .on_forget_for_design(move || forget_for_design(&c));
}
