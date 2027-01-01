//! A design's own lighting, remembered in the library database.
//!
//! The design file holds the design and nothing else, so a lighting set-up the cutter
//! likes for one design lives in the local library, keyed by the design's UUID
//! (`pleochroma_vault`'s `design_lighting` table). Two buttons in the Lighting tab
//! write it ("Use this lighting for this design") and clear it ("Forget for this
//! design"); opening a design that has some shows it in the live view.
//!
//! # The normal lighting is never overwritten
//!
//! A design's lighting is applied to the live view only (the render context and the
//! controls that mirror it), never to the persisted settings. The first time a saved
//! lighting is shown, the app's normal lighting (what the settings file holds, plus the
//! HDR map in use) is remembered; opening a design that has none, or forgetting the
//! lighting, puts it back. The light controls stay wired to the settings as before, so a
//! change made while a design's lighting is showing would otherwise leak into them. Two
//! things undo that: the remembered values are pinned over the lighting fields of every
//! write to the settings file for as long as the design's lighting shows
//! ([`SettingsPersister::set_disk_override`], so closing the app, or killing it, leaves the
//! normal lighting in the file), and the restore writes them back into the in-memory
//! settings too. Applying a named lighting preset is the exception: it is a choice of
//! normal lighting. [`normal_lighting_chosen`] hands back the remembered environment so a failed
//! preset map can keep it; the settings stay pinned until this choice is stored.
//!
//! # A render job's view holds the same session
//!
//! Load Job View (`gui::render_jobs::view`) shows the lighting of a render job in the live view
//! through this session. The first Load remembers the normal lighting (unless a design's own
//! lighting did already) and the settings the job view changes ([`ViewPins`]), and pins both over
//! every write to the settings file in the one [`SettingsPersister::set_disk_override`] closure
//! ([`job_view::job_view_pin`]); a second job's view takes no new snapshot. Back to My View, and every
//! other end of the view, puts the normal lighting and the pinned settings back in memory and
//! drops the pin ([`release_job_view`]). Nothing the job view shows is persisted.
//!
//! # Nothing here waits on the library or the disk
//!
//! A design opens on the UI thread. The saved lighting is read over the vault desk and
//! applied when it lands (see the `lookup` module). An HDR map the lighting names is reused when it is the one already loaded,
//! and decoded on a thread otherwise. Both answers carry the number of the opening they were
//! asked for ([`Session::open_generation`]) and are dropped when another design has opened,
//! or the lighting was forgotten or replaced, since. The dialog keeps showing the earlier map
//! until a decode lands, so "Use this lighting for this design" pressed meanwhile stores the
//! map being decoded ([`Session::pending_env_path`]), not the one on screen. A map the cutter
//! loads or clears by hand in that time is the newer choice ([`env_map_chosen`]): it voids the
//! decode, so the decode does not land over it and the map the dialog shows is the one stored.
//! The same holds earlier, while the lookup itself waits for a busy library: a map chosen by
//! hand since the opening began ([`map_chosen_since_open`]) is kept when the lookup lands, and
//! the saved lighting's map is neither decoded nor allowed to clear it.
//!
//! The saved map the start is still decoding belongs to the normal lighting and waits with it:
//! while another lighting shows, `Normal` holds the wait, the decode's answer goes into it
//! ([`keep_saved_map`]), and the restore hands a wait that is left back to the render context.
//!
//! # What is stored
//!
//! [`LightingValues`] as JSON: the lighting rig, the light's position, exposure, surface
//! glare, backdrop, head shadow, Stone Shadow, Tray Reflection and the HDR environment map
//! path, if one is in use. A browser's map name (`browser-hdr:` and its hash) is no file on
//! this computer: it opens as a missing map. A row without a head-shadow value reads the
//! default for it. The camera is not part of a design's lighting (the shared struct can
//! carry one, and this row never does). The decisions (what a stored row means, what to do
//! when a design opens) are the vault's pure functions, tested without a window; the rest
//! is thin glue over Slint.

mod deferred;
mod job_view;
mod library;
mod lookup;
mod map_line;
mod numbers;
mod opening;
mod stored;
mod writes;

pub(in crate::gui) use deferred::{
    Arrival, MAP_LATER, arrival_of, keep_applied_preset, keep_loaded_map, keep_saved_map,
    opening_mark,
};
use deferred::note_opening;
pub(in crate::gui) use job_view::{
    ViewPins, hold_for_job_view, job_view_held, reapply_design_lighting, release_job_view,
    show_job_env_map, show_job_lighting,
};
// The pin the disk override writes is built in `job_view`; the job view's tests call it directly.
#[cfg(test)]
pub(in crate::gui) use job_view::job_view_pin;
use library::{forget_values, read_lookup, store_values, unix_now};
use lookup::{LookupUse, look_up, void_lookups};
pub(in crate::gui) use map_line::{
    MapLine, last_map_path, remember_map_path, show_map_line, shown_map_line,
};
use writes::{forget_lighting_for_design, use_lighting_for_design};

use crate::{
    DesignLightingModel, MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::{RenderContext, load_env_map},
    gui::background::{Lost, run_in_background},
    gui::{background::Question, show_toast},
    settings::{
        SettingsPersister,
        model::{
            lighting_values_from_app_settings, percent_from_surface_glare,
            percent_from_tray_reflection, write_lighting_into,
        },
    },
};
use crate::gui::messages::MessageKind;
use opening::{
    Lookup, Note, Plan, answer_is_current, decide, first_time_for, message_kind, note_text,
};
use pleochroma::{optics::LightingPreset, renderer::env_map::EnvironmentMap};
use pleochroma_vault::model::design_key::normalize_design_uuid;
use slint::ComponentHandle;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
pub(in crate::gui::render) use stored::from_live;
use stored::{
    EnvSource, LightingValues, PITCH_RANGE_RAD, disk_pin, env_path_for_capture, env_path_to_store,
    env_source_for_opening, missing_map_error, rig,
};

/// How long the notes about opening a design wait, so the "Loaded ..." message the open
/// itself shows can be read first.
const NOTE_DELAY: Duration = Duration::from_millis(1200);

// ---------------------------------------------------------------------------------------
// The window side.
// ---------------------------------------------------------------------------------------

/// The shared handles the callbacks and the open hook work through.
#[derive(Clone)]
struct Handles {
    render_ctx: Arc<Mutex<RenderContext>>,
    settings_store: Arc<SettingsPersister>,
}

/// The app's normal lighting, remembered while a design's own lighting is showing.
struct Normal {
    values: LightingValues,
    /// The decoded HDR map in use, so putting it back needs no file read.
    env_map: Option<Arc<EnvironmentMap>>,
    /// The file `env_map` was decoded from (`RenderContext::env_map_source`).
    env_source: Option<Arc<str>>,
    /// What the HDR map row says about it.
    map_line: MapLine,
    /// The saved map the start is still decoding for this lighting.
    awaited_map: Option<String>,
    /// The sentence for a choice that joined the normal lighting while a design's lighting
    /// was showing and waits behind it (see the `deferred` module).
    later: Option<&'static str>,
}

/// The environment of the lighting being replaced. Holds the disk pin until the choice is stored.
pub(super) struct NormalEnvironment {
    normal: Normal,
    pinned_settings: Option<Arc<SettingsPersister>>,
}

impl NormalEnvironment {
    /// Gives the live view the saved map and wait, and keeps the map's settings in the new look.
    pub(super) fn restore(&self, ctx: &mut RenderContext, values: &mut LightingValues) {
        let normal = &self.normal;
        ctx.restore_env_map(normal.env_map.clone(), normal.env_source.clone());
        if let Some(path) = &normal.awaited_map {
            ctx.begin_saved_env_reload(path);
        } else {
            ctx.end_saved_env_reload();
        }
        values.env_map_path.clone_from(&normal.values.env_map_path);
        values.env_map_yaw_deg = normal.values.env_map_yaw_deg;
        values.env_map_follows_camera = normal.values.env_map_follows_camera;
    }

    /// The map row for the restored environment. Releases the pin when the choice is stored.
    pub(super) fn into_map_line(mut self) -> MapLine {
        std::mem::take(&mut self.normal.map_line)
    }
}

impl Drop for NormalEnvironment {
    fn drop(&mut self) {
        if let Some(settings) = &self.pinned_settings {
            settings.set_disk_override(None);
        }
    }
}

/// What this window remembers between design opens.
#[derive(Default)]
struct Session {
    handles: Option<Handles>,
    /// The open design's UUID (lowercase); `None` when no design is open.
    design: Option<String>,
    /// `Some` while a design's own lighting is showing, or a render job's view holds the
    /// session ([`ViewPins`]).
    normal: Option<Normal>,
    /// `Some` exactly while a render job's view is showing: the settings it changes, as they were
    /// before the first Load.
    job_pins: Option<ViewPins>,
    /// Designs whose unusable saved lighting has been reported already.
    told: HashSet<String>,
    /// The HDR map the lighting now showing names while a thread is still decoding it. The
    /// Lighting tab keeps showing the earlier map until the decode lands, so "Use this
    /// lighting for this design" reads the map from here first ([`env_path_to_store`]).
    /// Cleared when the decode answers, fails to start, or any newer opening or reset begins,
    /// or when the cutter loads or clears a map by hand ([`env_map_chosen`]).
    pending_env_path: Option<String>,
    /// The look-ups of the saved lighting. An opening, save or forget withdraws the one on its
    /// way, so it cannot apply a row that Use for Design has replaced meanwhile. A save or
    /// forget does not move the opening generation, so an HDR decode for the same opening is
    /// kept.
    lookups: Question,
    /// What the look-up of the open design's row was asked for, while it has neither landed
    /// nor been voided.
    lookup_waiting: Option<LookupUse>,
    /// A save or forget is being written on its thread: the next one waits for it, so the
    /// library never receives two writes in the wrong order.
    writing: bool,
    /// What the HDR map row says, without the sentence about a waiting choice.
    shown_map: MapLine,
    /// The file of the HDR map shown last; the file dialog opens in its folder. Clear keeps it.
    last_map: String,
}

crate::gui::window_local::window_local! {
    /// The window's session. Slint callbacks and the editor run on one thread, so a
    /// thread-local needs no lock, the same way the editor's other per-window state works.
    static SESSION: Session, holds: |session| session.handles.is_some();
}

crate::gui::window_local::window_local! {
    /// The open design's usable saved lighting, as last published to the Lighting tab.
    static DESIGN_VALUES: Option<LightingValues>, holds: |_| false;
}

/// Invalidates lighting answers still on their way from the closing window.
pub(in crate::gui) fn release_window_state() {
    void_lookups();
    numbers::move_on();
}

fn handles() -> Option<Handles> {
    SESSION.with(|session| session.handles.clone())
}

fn open_design() -> Option<String> {
    SESSION.with(|session| session.design.clone())
}

fn override_active() -> bool {
    SESSION.with(|session| session.normal.is_some())
}

/// The map file and the turn (degrees) of the remembered normal lighting; `None` while the normal
/// lighting itself is on screen.
#[must_use]
pub(in crate::gui) fn normal_map() -> Option<(Option<String>, f32)> {
    SESSION.with(|session| {
        let values = &session.normal.as_ref()?.values;
        Some((values.env_map_path.clone(), values.env_map_yaw_deg))
    })
}

/// Makes everything still on its way for an earlier opening (a lookup waiting for the
/// library, an HDR map being decoded) stale, and returns the number of what starts now.
fn begin_generation() -> u64 {
    void_lookups();
    set_pending_env_path(None);
    numbers::change(|numbers| {
        numbers.open_generation = numbers.open_generation.wrapping_add(1);
        numbers.env_decode_at_open = numbers.env_decode;
        numbers.open_generation
    })
}

/// Claims the one write lane; `false` when a save or forget is still being written.
fn begin_write() -> bool {
    SESSION.with_mut(|session| !std::mem::replace(&mut session.writing, true))
}

fn end_write() {
    SESSION.with_mut(|session| session.writing = false);
}

/// Whether the cutter loaded or cleared an HDR map by hand ([`env_map_chosen`]) since the
/// latest opening began. Read when the saved lighting lands: a lookup that waited for a busy
/// library finds the cutter's map newer than the saved one.
fn map_chosen_since_open() -> bool {
    let numbers = numbers::read();
    numbers.env_decode != numbers.env_decode_at_open
}

/// The HDR map being decoded for the lighting now showing, if a decode is on its way.
fn pending_env_path() -> Option<String> {
    SESSION.with(|session| session.pending_env_path.clone())
}

/// Remembers (`Some`) or forgets (`None`) the HDR map being decoded, see
/// [`Session::pending_env_path`].
fn set_pending_env_path(path: Option<String>) {
    SESSION.with_mut(|session| session.pending_env_path = path);
}

/// Starts the books on a decode of the HDR map at `path`: it is the map being decoded now, and
/// the returned number is what its answer must still match when it lands.
fn begin_env_decode(path: &str) -> u64 {
    set_pending_env_path(Some(path.to_owned()));
    numbers::change(|numbers| {
        numbers.env_decode = numbers.env_decode.wrapping_add(1);
        // A decode requested by the opening does not count as a manual map change.
        numbers.env_decode_at_open = numbers.env_decode;
        numbers.env_decode
    })
}

/// Whether a decode started under number `asked` is still the newest map action.
fn env_decode_is_current(asked: u64) -> bool {
    answer_is_current(asked, numbers::read().env_decode)
}

/// The cutter loaded an HDR map by hand, or cleared it: that is the newest word on which map is
/// in use. A decode for the design's saved lighting that is still on its way is void (it would
/// land over the cutter's choice), and so is the map it was decoding, so "Use this lighting for
/// this design" stores the map the dialog shows. The rest of the design's lighting, and a lookup
/// still waiting for the library, are not affected.
pub(in crate::gui) fn env_map_chosen() {
    numbers::change(|numbers| numbers.env_decode = numbers.env_decode.wrapping_add(1));
    set_pending_env_path(None);
}

/// Whether an answer asked for under `asked` still counts.
fn generation_is_current(asked: u64) -> bool {
    answer_is_current(asked, current_generation())
}

/// The number of the latest opening, forget or normal-lighting choice.
fn current_generation() -> u64 {
    numbers::read().open_generation
}

/// Wires the Lighting tab's two buttons and remembers the handles the open hook
/// ([`design_opened`]) needs. Called once, when the window is built.
pub(in crate::gui) fn setup_design_lighting_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    SESSION.with_mut(|session| {
        session.handles = Some(Handles {
            render_ctx: Arc::clone(render_ctx),
            settings_store: Arc::clone(settings_store),
        });
    });

    let weak = ui.as_weak();
    ui.global::<DesignLightingModel>()
        .on_use_for_design(move || {
            if let Some(ui) = weak.upgrade() {
                use_lighting_for_design(&ui);
            }
        });
    let weak = ui.as_weak();
    ui.global::<DesignLightingModel>()
        .on_forget_for_design(move || {
            if let Some(ui) = weak.upgrade() {
                forget_lighting_for_design(&ui);
            }
        });
}

/// The hook a design replacement calls once the new design is in place: shows the
/// design's saved lighting if it has some, or brings the normal lighting back.
///
/// `design_uuid` is the design's UUID (`EditorState::design_uuid`); `has_design` is false
/// for the empty startup placeholder, which has nothing to save lighting for. Does
/// nothing before [`setup_design_lighting_callbacks`] has run.
pub(in crate::gui) fn design_opened(ui: &MainWindow, design_uuid: &str, has_design: bool) {
    let Some(handles) = handles() else {
        return;
    };
    let uuid = if has_design {
        normalize_design_uuid(design_uuid)
    } else {
        None
    };
    // Whatever is still on its way for the design before this one is void now.
    let generation = begin_generation();
    note_opening();
    SESSION.with_mut(|session| session.design.clone_from(&uuid));
    let Some(uuid) = uuid else {
        finish_open(ui, &handles, None, &Lookup::NoRow, generation);
        return;
    };
    look_up(ui, uuid, generation, LookupUse::Open);
}

/// The second half of [`design_opened`], once what the library holds for the design is known:
/// does what [`decide`] says, tells the dialog, and announces it.
fn finish_open(
    ui: &MainWindow,
    handles: &Handles,
    uuid: Option<&str>,
    lookup: &Lookup,
    generation: u64,
) {
    let showing_own = override_active();
    let decision = decide(lookup, showing_own);
    match decision.plan {
        Plan::Keep => {}
        Plan::Apply(values) => {
            if !showing_own {
                begin_override(ui, handles);
            }
            apply_values(ui, handles, &values, generation);
        }
        Plan::Restore => restore_normal_lighting(ui, handles),
    }
    publish_model(ui, uuid.is_some(), lookup);

    let announce = decision
        .note
        .as_ref()
        .filter(|note| should_announce(note, uuid));
    if let Some(note) = announce {
        let (text, kind) = note_text(note);
        toast_after_open(ui, text, message_kind(kind));
    }
}

/// Whether `note` is to be shown now: a problem is shown once per design and session, the
/// ordinary notes every time.
fn should_announce(note: &Note, design_uuid: Option<&str>) -> bool {
    match (note, design_uuid) {
        (Note::UnknownRig(_) | Note::Unreadable(_), Some(uuid)) => {
            SESSION.with_mut(|session| first_time_for(&mut session.told, uuid))
        }
        _ => true,
    }
}

/// Lets go of a design's own lighting that is showing, without changing what is on screen:
/// the lighting now in the settings is the normal lighting.
///
/// Called when the cutter applies a named lighting preset, which is a choice of normal
/// lighting (it is written to the settings) and so must not be undone the next time a
/// design without saved lighting opens. The design's saved lighting stays saved.
///
/// A look-up on its way is asked again, only to describe the design's row. Keep the answer
/// until the new lighting is stored, even when its map does not need the remembered one.
pub(super) fn normal_lighting_chosen(ui: &MainWindow) -> Option<NormalEnvironment> {
    let (cut_off, environment) = let_go_of_own_lighting();
    if let Some((uuid, generation)) = cut_off {
        look_up(ui, uuid, generation, LookupUse::Describe);
    }
    environment
}

/// Begins a new number. The answer is the look-up it cut off, if one was waiting: the open
/// design and the number to ask under.
fn cut_off_lookup() -> Option<(String, u64)> {
    // Asked first: `begin_generation` voids too and drops the answer.
    let waited = void_lookups().is_some();
    let generation = begin_generation();
    waited
        .then(open_design)
        .flatten()
        .map(|uuid| (uuid, generation))
}

/// Lets go of a design's own lighting and hands back the normal environment. Also gives the
/// look-up it cut off, if one was waiting: the open design and the number to ask under.
fn let_go_of_own_lighting() -> (Option<(String, u64)>, Option<NormalEnvironment>) {
    // A lookup or an HDR decode on its way for the design may not change the picture: the
    // cutter chose.
    let cut_off = cut_off_lookup();
    let normal = SESSION.with_mut(|session| session.normal.take());
    let environment = normal.map(|normal| NormalEnvironment {
        normal,
        pinned_settings: handles().map(|handles| handles.settings_store),
    });
    (cut_off, environment)
}

/// Puts the app's normal lighting back, if a design's own is showing.
fn restore_normal_lighting(ui: &MainWindow, handles: &Handles) {
    // A lookup or an HDR decode on its way for the design is void now.
    begin_generation();
    let normal = SESSION.with_mut(|session| session.normal.take());
    if let Some(normal) = normal {
        restore_normal(ui, handles, &normal);
        // The settings hold the normal lighting again: let the file take what they hold.
        handles.settings_store.set_disk_override(None);
    }
}

/// Starts showing a design's own lighting: remembers the normal lighting for when it ends, and
/// pins it over the lighting fields of every write to the settings file until then
/// ([`SettingsPersister::set_disk_override`]), so the light controls, which write the
/// settings as they are moved, cannot leave the design's values there.
fn begin_override(ui: &MainWindow, handles: &Handles) {
    let normal = capture_normal(handles);
    let waits = normal.awaited_map.is_some();
    handles
        .settings_store
        .set_disk_override(Some(disk_pin(&normal.values)));
    SESSION.with_mut(|session| session.normal = Some(normal));
    // The map on its way is not for the lighting that shows now.
    if waits {
        show_map_line(ui, MapLine::Studio);
    }
}

/// Reads the app's normal lighting: the settings file's values, the HDR map in use and
/// what the HDR map row says. A wait for the start's saved map moves out of the render context
/// into the answer.
fn capture_normal(handles: &Handles) -> Normal {
    let values = lighting_values_from_app_settings(&handles.settings_store.snapshot().settings);
    let (env_map, env_source, awaited_map) = {
        let mut ctx = RenderContext::lock(&handles.render_ctx);
        (
            ctx.env_map.clone(),
            ctx.env_map_source.clone(),
            ctx.take_saved_env_reload(),
        )
    };
    Normal {
        values,
        env_map,
        env_source,
        map_line: shown_map_line(),
        awaited_map,
        later: None,
    }
}

/// Shows `values` in the live view: the render context and the controls that mirror it.
/// The settings file is not touched.
///
/// The HDR map the lighting names is never decoded here. When it is the map already loaded,
/// it stays as it is; when it is another file, the old environment stays until a thread has
/// decoded the new one ([`start_env_decode`]); when the lighting names none, the studio rig
/// comes back.
fn apply_values(ui: &MainWindow, handles: &Handles, values: &LightingValues, generation: u64) {
    let rig = rig(values).unwrap_or_default();
    let loaded = loaded_env_path(handles);
    let source = env_source_for_opening(
        map_chosen_since_open(),
        values.env_map_path.as_deref(),
        loaded.as_deref(),
    );
    {
        let mut ctx = RenderContext::lock(&handles.render_ctx);
        push_values_to_context(&mut ctx, values, rig);
        if source == EnvSource::Studio {
            ctx.clear_env_map();
        }
        ctx.dirty = true;
    }
    push_values_to_controls(ui, values, rig);
    match source {
        EnvSource::Studio => show_map_line(ui, MapLine::Studio),
        // The controls already show this map, or the cutter's own choice stays (the rest of
        // the saved lighting is applied either way).
        EnvSource::AlreadyLoaded | EnvSource::ChosenByHand => {}
        EnvSource::Decode(path) => start_env_decode(ui, path, generation),
        EnvSource::Missing(path) => {
            toast_after_open(
                ui,
                env_load_failed_note(&missing_map_error(&path)),
                MessageKind::Warning,
            );
        }
    }
}

/// The file of the HDR map in use, `None` for the studio rig.
fn loaded_env_path(handles: &Handles) -> Option<String> {
    let ctx = RenderContext::lock(&handles.render_ctx);
    env_path_for_capture(
        ctx.shown_env_source().is_some(),
        ctx.shown_env_source().unwrap_or_default(),
    )
}

/// Decodes the HDR map at `path` on a thread and applies it when it lands, unless the opening
/// it was started for is over by then. A map that cannot be read is said so, and the
/// environment in use is kept.
fn start_env_decode(ui: &MainWindow, path: String, generation: u64) {
    // Until the map lands the dialog still shows the earlier one: saving the lighting in the
    // meantime must store this path, not that one. Unless the cutter picks a map of their own
    // meanwhile ([`env_map_chosen`]), which voids this decode.
    let (decode, shown) = (begin_env_decode(&path), path.clone());
    run_in_background(
        "design-lighting-hdr",
        ui,
        move || load_env_map(&path),
        move |ui, answer| env_decoded(ui, &shown, decoded_or_why(answer), generation, decode),
    );
}

fn decoded_or_why<T>(answer: Result<Result<T, String>, Lost>) -> Result<T, String> {
    match answer {
        Ok(decoded) => decoded,
        Err(Lost::NotStarted(_)) => Err("the program could not start the work".to_owned()),
        Err(Lost::Panicked) => Err("the file could not be decoded".to_owned()),
        Err(Lost::Closed) => Err("the work was stopped".to_owned()),
    }
}

/// [`start_env_decode`]'s answer, back on the UI thread: shows the map, or says it could not
/// be loaded. Dropped when the design's lighting is not showing any more, another design
/// opened since the decode started, or the cutter chose a map by hand since ([`env_map_chosen`]):
/// the newest choice wins.
fn env_decoded(
    ui: &MainWindow,
    path: &str,
    decoded: Result<Arc<EnvironmentMap>, String>,
    generation: u64,
    decode: u64,
) {
    if !generation_is_current(generation) || !env_decode_is_current(decode) {
        return;
    }
    // The decode this answer belongs to is over, whatever it brought.
    set_pending_env_path(None);
    if !override_active() {
        return;
    }
    let Some(handles) = handles() else {
        return;
    };
    match decoded {
        Ok(map) => {
            {
                let mut ctx = RenderContext::lock(&handles.render_ctx);
                ctx.set_env_map(Arc::clone(&map), path);
                ctx.dirty = true;
            }
            show_map_line(ui, MapLine::loaded(&map, path));
        }
        Err(err) => toast_after_open(ui, env_load_failed_note(&err), MessageKind::Warning),
    }
}

/// The note shown when a design's saved lighting names an HDR map that could not be loaded.
///
/// `error` says why: a missing file, a decode failure, or no thread to run the work.
fn env_load_failed_note(error: &str) -> String {
    format!(
        "This design's saved lighting uses an HDR map that could not be \
         loaded ({error}). The current environment is kept."
    )
}

/// Puts `normal` back: the render context, the controls, and the settings file.
fn restore_normal(ui: &MainWindow, handles: &Handles, normal: &Normal) {
    let values = &normal.values;
    let rig = crate::gui::optics::offered_lighting::offered_from_label(&values.lighting_rig);
    {
        let mut ctx = RenderContext::lock(&handles.render_ctx);
        push_values_to_context(&mut ctx, values, rig);
        ctx.restore_env_map(normal.env_map.clone(), normal.env_source.clone());
        if let Some(path) = &normal.awaited_map {
            ctx.begin_saved_env_reload(path);
        }
        ctx.dirty = true;
    }
    // Anything the light controls wrote while a design's own lighting was showing is
    // undone here, so the normal lighting is exactly what it was.
    handles
        .settings_store
        .update(|file| write_lighting_into(values, &mut file.settings));
    push_values_to_controls(ui, values, rig);
    show_map_line(ui, normal.map_line.clone());
}

/// The render-context half of showing `values`.
const fn push_values_to_context(
    ctx: &mut RenderContext,
    values: &LightingValues,
    rig: LightingPreset,
) {
    ctx.light_yaw = values.light_yaw_deg.to_radians();
    ctx.light_pitch = values
        .light_pitch_deg
        .to_radians()
        .clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1);
    ctx.exposure = values.exposure;
    ctx.lighting_preset = rig;
    ctx.surface_glare = values.surface_glare;
    ctx.backdrop = values.backdrop;
    ctx.head_shadow_deg = values.head_shadow_deg;
    ctx.switches.stone_shadow = values.stone_shadow;
    ctx.tray_reflection = values.tray_reflection;
    ctx.hdr_yaw = values.env_map_yaw_deg.to_radians();
    ctx.follows.hdr_follows_camera = values.env_map_follows_camera;
}

/// The controls half of showing `values`: the sliders, the backdrop pills and the
/// lighting drop-down. Setting a property from Rust does not fire the control's own
/// "changed" callback, so nothing is written to the settings file by this.
fn push_values_to_controls(ui: &MainWindow, values: &LightingValues, rig: LightingPreset) {
    crate::gui::render::look_angles::drop_typed(ui, &crate::gui::render::look_angles::LIGHT_ANGLES);
    let settings = ui.global::<SettingsModel>();
    settings.set_light_yaw_deg(values.light_yaw_deg);
    settings.set_light_pitch_deg(values.light_pitch_deg);
    settings.set_exposure_val(values.exposure);
    settings.set_surface_glare_pct(percent_from_surface_glare(values.surface_glare));
    settings.set_backdrop_index(values.backdrop.index());
    settings.set_head_shadow_deg(values.head_shadow_deg);
    settings.set_stone_shadow(values.stone_shadow);
    settings.set_tray_reflection_pct(percent_from_tray_reflection(values.tray_reflection));
    settings.set_env_map_yaw_deg(values.env_map_yaw_deg);
    settings.set_env_map_follows_camera(values.env_map_follows_camera);
    ui.global::<ViewportModel>()
        .set_selected_lighting_index(rig.index());
}

/// Tells the Lighting tab what it may offer for the open design.
fn publish_model(ui: &MainWindow, design_open: bool, lookup: &Lookup) {
    let model = ui.global::<DesignLightingModel>();
    model.set_available(design_open);
    model.set_has_saved(design_open && lookup.has_row());
    model.set_summary(lookup.summary_text().into());
    // The saved lighting, if usable, also marks the matching saved lighting with a star
    // (`ViewportModel.design_lighting_preset`).
    let values = match lookup {
        Lookup::Row(values) if design_open => Some(values.clone()),
        _ => None,
    };
    DESIGN_VALUES.with_mut(|cell| cell.clone_from(&values));
    let index = match (values, handles()) {
        (Some(values), Some(handles)) => crate::gui::startup_settings::design_preset_index(
            &handles.settings_store.snapshot().presets,
            &values,
        ),
        _ => -1,
    };
    ui.global::<ViewportModel>()
        .set_design_lighting_preset(index);
}

/// The open design's usable saved lighting, or `None`. `refresh_lighting_preset_options` reads
/// it to re-mark the starred saved lighting when the saved lightings change.
pub(in crate::gui) fn design_values() -> Option<LightingValues> {
    DESIGN_VALUES.with(Clone::clone)
}

/// Gives the open's own message time to be read, then shows the lighting note
/// while the same design opening is current.
fn toast_after_open(ui: &MainWindow, text: String, kind: MessageKind) {
    let weak = ui.as_weak();
    let opening = opening_mark();
    slint::Timer::single_shot(NOTE_DELAY, move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if opening_mark() == opening {
            show_toast(&ui, &text, kind);
        }
    });
}

#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_tests;
