//! The view of a render job in the live view: what is showing, and the ways it ends.
//!
//! Load Job View ([`super::load`]) puts a job's stone, material, camera and lighting on the live
//! view. This module remembers what the cutter had before the first Load (the render context and
//! the controls; the lighting, the quality and the settings are the design-lighting session's,
//! `gui::render::design_lighting`), keeps the banner's texts, and puts everything back when the
//! view ends. Nothing is persisted: the settings file is pinned for as long as the view shows
//! (`design_lighting::job_view_pin`), so closing or killing the app leaves the cutter's own look
//! in it.
//!
//! [`end`] does nothing when no job view shows, so the hooks of the other modules call it
//! unconditionally. The view ends when a design opens, a library row is selected, the editor
//! changes the design, a saved lighting is applied, the job is deleted, or the cutter goes back.

use super::hdr_state;
use crate::{
    CrystalAxisModel, EditorModel, MainWindow, RenderJobsModel, SettingsModel, SolidPreviewModel,
    TiltModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::push_viewport_owner,
        render::{
            design_lighting, stone_effects, stone_pose::push_stone_pose_to_controls,
            stone_width::push_shown_width,
        },
        startup_settings::show_traced_material,
    },
};
use pleochroma::render_setup::StonePose;
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_render_jobs::RenderJobFile;
/// Why a job view ends (shared with the browser).
pub(in crate::gui) use pleochroma_render_jobs::job_view::EndReason;
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use std::{
    cell::Cell,
    sync::{Arc, Mutex, Weak},
};

/// A closure that writes one remembered part of the render context back.
type Restore = Box<dyn FnOnce(&mut RenderContext)>;

/// The render context as the cutter had it before the first Load.
///
/// The stone (planes, tools, frosting, effects, owner, the editor's stashed material), the
/// material and its overrides, the camera, the Stone Pose, the live quality (samples, size,
/// bounces) and the engine. The lighting is not in it: the design-lighting session holds that.
pub(super) struct CtxLook {
    restores: Vec<Restore>,
}

impl CtxLook {
    /// Remembers `ctx`. The view color pattern is taken out of it (it cannot be copied); the
    /// restore puts it back.
    pub(super) fn capture(ctx: &mut RenderContext) -> Self {
        Self {
            restores: vec![
                capture_stone(ctx),
                capture_material(ctx),
                capture_camera(ctx),
            ],
        }
    }

    /// Writes everything back and asks for a new frame.
    pub(super) fn restore(self, ctx: &mut RenderContext) {
        for restore in self.restores {
            restore(ctx);
        }
        ctx.dirty = true;
    }
}

/// The stone, as one restore.
fn capture_stone(ctx: &mut RenderContext) -> Restore {
    let held = ctx.hold_stone();
    Box::new(move |ctx| ctx.put_stone_back(held))
}

/// The material and the overrides the job view sets, as one restore.
fn capture_material(ctx: &RenderContext) -> Restore {
    let name = ctx.material_name.clone();
    let material = ctx.material_override.clone();
    let job_fluorescence = ctx.job_fluorescence.clone();
    let job_material_width = ctx.job_material_width;
    let job_light = ctx.job_light;
    let unresolved = ctx.material_unresolved.clone();
    let body_color = ctx.view_body_color.clone();
    let sigma = ctx.inclusion_sigma_s;
    let c_axis = ctx.c_axis_override;
    let alpha_axis = ctx.alpha_axis_override;
    let frosted = ctx.switches.girdle_frosted;
    let rounding = ctx.edge_rounding_radius;
    let width = ctx.stone_width_mm;
    Box::new(move |ctx| {
        ctx.material_name = name;
        ctx.material_override = material;
        ctx.job_fluorescence = job_fluorescence;
        ctx.job_material_width = job_material_width;
        ctx.job_light = job_light;
        ctx.material_unresolved = unresolved;
        ctx.view_body_color = body_color;
        ctx.inclusion_sigma_s = sigma;
        ctx.c_axis_override = c_axis;
        ctx.alpha_axis_override = alpha_axis;
        ctx.switches.girdle_frosted = frosted;
        ctx.edge_rounding_radius = rounding;
        ctx.stone_width_mm = width;
    })
}

/// The camera, the Stone Pose, the live quality (samples, size, bounces) and the engine, as one
/// restore.
fn capture_camera(ctx: &RenderContext) -> Restore {
    let (yaw, pitch, roll) = (ctx.yaw, ctx.pitch, ctx.camera_roll);
    let pan = ctx.camera_pan;
    let shift = ctx.frame_shift;
    let distance = ctx.distance;
    let pose = ctx.stone_pose;
    let bounces = ctx.max_bounces;
    let (width, height) = (ctx.width, ctx.height);
    let samples = ctx.target_samples;
    let engine = ctx.engine;
    Box::new(move |ctx| {
        ctx.yaw = yaw;
        ctx.pitch = pitch;
        ctx.camera_roll = roll;
        ctx.camera_pan = pan;
        ctx.frame_shift = shift;
        ctx.distance = distance;
        ctx.stone_pose = pose;
        ctx.max_bounces = bounces;
        (ctx.width, ctx.height) = (width, height);
        ctx.target_samples = samples;
        ctx.engine = engine;
    })
}

/// The controls the job view changes, as the cutter had them before the first Load.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ControlsLook {
    /// `SolidPreviewModel.view_mode` (the engine pill of the picture).
    pub view_mode: i32,
    /// The material the picture traced, by name: the list may change during the view.
    pub material_name: SharedString,
    /// The effects of the Stone tab's controls.
    pub effects: StoneRenderEffects,
    /// `CrystalAxisModel.second_deg`, which keeps its value while the Second Axis is not set.
    pub second_axis_deg: f32,
    /// `SettingsModel.c_axis_override_available`.
    pub axis_available: bool,
    /// `SettingsModel.ray_taps`.
    pub ray_taps: i32,
    /// `SettingsModel.ray_fire`.
    pub ray_fire: bool,
    /// The Stone Pose the pose controls showed.
    pub stone_pose: [f32; 3],
}

impl ControlsLook {
    /// Reads the controls; `pose` is the context's Stone Pose.
    pub(super) fn read(ui: &MainWindow, pose: StonePose) -> Self {
        let settings = ui.global::<SettingsModel>();
        let viewport = ui.global::<ViewportModel>();
        Self {
            view_mode: ui.global::<SolidPreviewModel>().get_view_mode(),
            material_name: viewport.get_view_material_name(),
            effects: stone_effects::effects_from_controls(ui, &StoneRenderEffects::default()),
            second_axis_deg: ui.global::<CrystalAxisModel>().get_second_deg(),
            axis_available: settings.get_c_axis_override_available(),
            ray_taps: settings.get_ray_taps(),
            ray_fire: settings.get_ray_fire(),
            stone_pose: pose.to_array(),
        }
    }

    /// Shows these values. Setting a property from Rust fires no control callback, except the
    /// view mode's own `changed` handler, which is what switches the engine.
    pub(super) fn write(&self, ui: &MainWindow) {
        let settings = ui.global::<SettingsModel>();
        let viewport = ui.global::<ViewportModel>();
        stone_effects::push_effects_to_controls(ui, &self.effects);
        ui.global::<CrystalAxisModel>()
            .set_second_deg(self.second_axis_deg);
        settings.set_c_axis_override_available(self.axis_available);
        settings.set_ray_taps(self.ray_taps);
        settings.set_ray_fire(self.ray_fire);
        push_stone_pose_to_controls(ui, StonePose::from_array(self.stone_pose), false);
        viewport.set_job_material_name("".into());
        show_traced_material(ui, &self.material_name);
        ui.global::<SolidPreviewModel>()
            .set_view_mode(self.view_mode);
    }
}

/// Whether the picture has the frozen map or somewhere else to get its light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HdrState {
    Studio,
    Pending,
    Verified,
    Unresolved,
    Removed,
    Replaced,
}

#[derive(Clone)]
pub(super) struct Loaded {
    pub id: i64,
    pub generation: u64,
    /// The revision of the row when its content was last known to be `job`. Every start and stop
    /// raises it, so another number only says: look again.
    pub revision: u32,
    pub job: Arc<RenderJobFile>,
    /// The stored job differs from the one the view shows.
    pub row_changed: bool,
    pub hdr: HdrState,
    pub hdr_request: u64,
}

impl Loaded {
    /// Whether work asked for under `self` still belongs to `current`. Only a save replaces the
    /// job of a view, so the job is compared by identity.
    pub(super) fn same_request(&self, current: &Self) -> bool {
        self.id == current.id
            && self.generation == current.generation
            && self.hdr_request == current.hdr_request
            && Arc::ptr_eq(&self.job, &current.job)
    }
}

/// What the view remembers while a job's view shows.
struct ViewState {
    loaded: Loaded,
    window: slint::Weak<MainWindow>,
    ctx_look: CtxLook,
    controls: ControlsLook,
    /// The banner's notes, so one that lands later (a missing HDR map) joins the list.
    notes: Vec<String>,
}

crate::gui::window_local::window_local! {
    /// The job view that shows, if any (UI thread only).
    static VIEW: Option<ViewState>, holds: |_| false;

    /// The render context (held weakly, so a released window state is not kept alive).
    static RENDER_CTX: Weak<Mutex<RenderContext>>, holds: |_| false;

    static WINDOW: slint::Weak<MainWindow>, holds: |_| false;
}

thread_local! {
    /// Counts every Load and every end; an answer that was asked for an older number is stale.
    static GENERATION: Cell<u64> = const { Cell::new(0) };

    /// Counts the map choices the cutter made: a map the loader took, a Clear, a reset, a
    /// lighting without a map. An answer asked for under an older number is dropped.
    static MAP_CHOICES: Cell<u64> = const { Cell::new(0) };
}

/// The id of the job whose view shows, or `None`.
#[must_use]
pub(in crate::gui) fn active_job() -> Option<i64> {
    VIEW.with(|view| view.as_ref().map(|state| state.loaded.id))
}

pub(super) fn loaded() -> Option<Loaded> {
    VIEW.with(|view| view.as_ref().map(|state| state.loaded.clone()))
}

/// The callbacks of a previously released (or replacement) window have no claim on this view.
pub(in crate::gui) fn owns_view(ui: &MainWindow) -> bool {
    VIEW.with(|view| {
        view
            .as_ref()
            .is_some_and(|state| same_window(&state.window, ui))
    })
}

fn same_window(window: &slint::Weak<MainWindow>, ui: &MainWindow) -> bool {
    window
        .upgrade()
        .is_some_and(|owner| std::ptr::eq(owner.window(), ui.window()))
}

/// Changes the view while it is still the one `asked` belongs to, and says whether it did.
fn change_view(asked: &Loaded, change: impl FnOnce(&mut Loaded)) -> bool {
    VIEW.with_mut(|view| {
        let Some(state) = view
            .as_mut()
            .filter(|state| asked.same_request(&state.loaded))
        else {
            return false;
        };
        change(&mut state.loaded);
        true
    })
}

pub(super) fn set_hdr(asked: &Loaded, hdr: HdrState) -> bool {
    change_view(asked, |loaded| loaded.hdr = hdr)
}

/// Remembers that the stored job differs from the one the view shows.
pub(super) fn mark_row_changed(asked: &Loaded) {
    change_view(asked, |loaded| loaded.row_changed = true);
}

/// Stores the revision under which the row was found to hold the job of the view.
pub(super) fn note_revision(asked: &Loaded, revision: u32) {
    change_view(asked, |loaded| loaded.revision = revision);
}

/// A manual choice invalidates the load and any Update waiting on this choice.
pub(in crate::gui) fn hdr_chosen(ui: &MainWindow, loaded_map: bool) {
    next_map_choice();
    if !owns_view(ui) {
        return;
    }
    VIEW.with_mut(|view| {
        if let Some(state) = view.as_mut() {
            state.loaded.hdr_request = state.loaded.hdr_request.wrapping_add(1);
            state.loaded.hdr = hdr_state::after_choice(loaded_map);
        }
    });
    super::update::refresh_can_update(ui);
}

pub(in crate::gui) fn next_map_choice() -> (u64, u64) {
    let choice = MAP_CHOICES.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    });
    (generation(), choice)
}

pub(in crate::gui) fn map_choice_is_current(stamp: (u64, u64)) -> bool {
    map_stamp_is_current(stamp, (generation(), MAP_CHOICES.with(Cell::get)))
}

/// A choice's stamp holds only while neither the view (generation) nor the map choice moved
/// on since it was taken.
pub(super) fn map_stamp_is_current(stamp: (u64, u64), now: (u64, u64)) -> bool {
    stamp == now
}

pub(in crate::gui) struct HdrChoice {
    asked: Loaded,
    previous: HdrState,
}

pub(in crate::gui) fn begin_hdr_choice(ui: &MainWindow) -> Option<HdrChoice> {
    next_map_choice();
    if !owns_view(ui) {
        return None;
    }
    let choice = VIEW.with_mut(|view| {
        let state = view.as_mut()?;
        let previous = hdr_state::choice_previous(state.loaded.hdr);
        state.loaded.hdr_request = state.loaded.hdr_request.wrapping_add(1);
        state.loaded.hdr = HdrState::Pending;
        Some(HdrChoice {
            asked: state.loaded.clone(),
            previous,
        })
    });
    super::update::refresh_can_update(ui);
    choice
}

/// Ends a choice. Returns whether it is still the newest one of this view, so that its answer
/// is applied to the live view.
pub(in crate::gui) fn finish_hdr_choice(
    ui: &MainWindow,
    choice: &HdrChoice,
    success: bool,
) -> bool {
    if !owns_view(ui) || !set_hdr(&choice.asked, hdr_state::choice_end(choice.previous, success)) {
        return false;
    }
    super::update::refresh_can_update(ui);
    true
}

/// The row was written with `job` under `revision`: the view shows that job.
pub(super) fn saved(asked: &Loaded, revision: u32, job: RenderJobFile) {
    change_view(asked, |loaded| {
        loaded.revision = revision;
        loaded.row_changed = false;
        loaded.hdr = if job.hdr.is_some() {
            HdrState::Verified
        } else {
            HdrState::Studio
        };
        loaded.job = Arc::new(job);
    });
}

/// Remembers the render context the view works on. Called once from `view::setup`.
pub(super) fn install(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    WINDOW.set(ui.as_weak());
    RENDER_CTX.set(Arc::downgrade(render_ctx));
}

/// The render context, or `None` before `view::setup` or after the window state was released.
pub(super) fn render_ctx(ui: &MainWindow) -> Option<Arc<Mutex<RenderContext>>> {
    if !WINDOW.with(|cell| same_window(cell, ui)) {
        return None;
    }
    RENDER_CTX.with(std::sync::Weak::upgrade)
}

/// Forgets what a previous main window left behind. See `gui::window_release`.
pub(in crate::gui) fn release_window_state() {
    bump_generation();
}

/// The number of the latest Load or end.
pub(super) fn generation() -> u64 {
    GENERATION.with(Cell::get)
}

fn bump_generation() -> u64 {
    GENERATION.with(|cell| {
        let next = cell.get().wrapping_add(1);
        cell.set(next);
        next
    })
}

/// Whether an answer asked for under `asked` still belongs to the view of job `id`.
pub(super) fn is_current(asked: u64, id: i64) -> bool {
    asked == generation() && active_job() == Some(id)
}

/// Marks job `id` as the one that shows, and returns the number its answers must carry.
///
/// Only the first Load (no job view showing) remembers the cutter's look, from `ctx` and `ui`; a
/// second Load replaces the first without taking a new snapshot.
pub(super) fn begin(
    ui: &MainWindow,
    ctx: &mut RenderContext,
    id: i64,
    revision: u32,
    job: Arc<RenderJobFile>,
) -> Loaded {
    let loaded = Loaded {
        id,
        generation: bump_generation(),
        revision,
        row_changed: false,
        hdr: if job.hdr.is_some() {
            HdrState::Pending
        } else {
            HdrState::Studio
        },
        job,
        hdr_request: 0,
    };
    VIEW.with_mut(|view| {
        if let Some(state) = view.as_mut().filter(|state| same_window(&state.window, ui)) {
            state.loaded = loaded.clone();
            state.notes.clear();
        } else {
            *view = Some(ViewState {
                loaded: loaded.clone(),
                window: ui.as_weak(),
                ctx_look: CtxLook::capture(ctx),
                controls: ControlsLook::read(ui, ctx.stone_pose),
                notes: Vec::new(),
            });
        }
    });
    loaded
}

/// Shows the banner: the title and subtitle, and the notes of the view.
pub(super) fn publish_banner(
    ui: &MainWindow,
    id: i64,
    title: &str,
    subtitle: &str,
    notes: &[String],
) {
    VIEW.with_mut(|view| {
        if let Some(state) = view.as_mut() {
            state.notes = notes.to_vec();
        }
    });
    let model = ui.global::<RenderJobsModel>();
    model.set_job_view_id(i32::try_from(id).unwrap_or(i32::MAX));
    model.set_job_view_title(title.into());
    model.set_job_view_subtitle(subtitle.into());
    model.set_job_view_notes(notes_model(notes));
    ui.global::<ViewportModel>()
        .set_view_only_reason(VIEW_ONLY_JOB_VIEW);
}

/// Adds `note` to the banner when the answer it belongs to is still current.
pub(super) fn add_note(ui: &MainWindow, asked: u64, id: i64, note: &str) {
    if !is_current(asked, id) {
        return;
    }
    let notes = VIEW.with_mut(|view| {
        let state = view.as_mut()?;
        state.notes.push(note.to_owned());
        Some(state.notes.clone())
    });
    if let Some(notes) = notes {
        ui.global::<RenderJobsModel>()
            .set_job_view_notes(notes_model(&notes));
    }
}

fn notes_model(notes: &[String]) -> ModelRc<SharedString> {
    let rows: Vec<SharedString> = notes
        .iter()
        .map(|note| SharedString::from(note.as_str()))
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Hides the banner and forgets the Update state the banner showed.
fn clear_banner(ui: &MainWindow) {
    let model = ui.global::<RenderJobsModel>();
    model.set_job_view_id(-1);
    model.set_job_view_title(SharedString::new());
    model.set_job_view_subtitle(SharedString::new());
    model.set_job_view_notes(ModelRc::default());
    model.set_job_view_can_update(false);
    model.set_job_view_update_reason(SharedString::new());
    // Only this view's own reason goes: a reason a library click set meanwhile stays.
    let viewport = ui.global::<ViewportModel>();
    if viewport.get_view_only_reason() == VIEW_ONLY_JOB_VIEW {
        viewport.set_view_only_reason(0);
    }
}

/// `ViewportModel.view_only_reason` while a render job's view shows.
const VIEW_ONLY_JOB_VIEW: i32 = 4;

/// Recheck the resolved stone, including optics changes under the same material name.
pub(super) fn invalidate_tilt(ui: &MainWindow) {
    let tilt = ui.global::<TiltModel>();
    tilt.set_curves_stale(true);
    if tilt.get_dialog_open() {
        tilt.invoke_request_tilt_profile_axes();
    }
}

/// Ends the view of a render job: restores the normal look and hides the banner.
///
/// Does nothing when no job view shows. The render context, the controls, the lighting and the
/// settings return to what the first Load found; the settings file was never changed. Back to my
/// view, a deleted job, an editor edit and a library selection then show the open design's saved
/// lighting again ([`EndReason::shows_design_lighting_again`]).
///
/// A Load that is still on its way is given up when `reason` asks for another picture, also
/// where no view shows yet.
pub(in crate::gui) fn end(ui: &MainWindow, reason: EndReason) {
    if super::load::gives_up_a_load(reason) {
        super::load::withdraw_load();
    }
    if !owns_view(ui) {
        return;
    }
    let Some(state) = VIEW.take() else {
        return;
    };
    bump_generation();
    if let Some(render_ctx) = render_ctx(ui) {
        put_look_back(ui, &render_ctx, state.ctx_look);
    }
    state.controls.write(ui);
    // The preset rows and notes of the effect groups follow the material that is back.
    ui.global::<CrystalAxisModel>().invoke_overlay_changed();
    // The open design derives its material again: the list may have changed during the view.
    ui.global::<EditorModel>().invoke_resync_render_material();
    design_lighting::release_job_view(ui);
    clear_banner(ui);
    // The color controls read the material and the owner that are back now.
    ui.global::<ViewportModel>().invoke_render_color_refresh();
    invalidate_tilt(ui);
    if reason.shows_design_lighting_again() {
        design_lighting::reapply_design_lighting(ui);
    }
    // A library row and an edit draw their own stone; these two leave that to the view.
    if matches!(reason, EndReason::BackToMyView | EndReason::JobDeleted) {
        redraw_picture(ui);
    }
    // A resize during the view was ignored for it: frame the cutter's picture for the layout.
    ui.global::<SolidPreviewModel>().invoke_viewport_resized();
}

/// Puts the remembered look back into the context and tells the window what the picture is now.
fn put_look_back(ui: &MainWindow, render_ctx: &Mutex<RenderContext>, look: CtxLook) {
    let (owner, width) = {
        let mut ctx = RenderContext::lock(render_ctx);
        give_back(look, &mut ctx);
        (ctx.planes_owner, ctx.stone_width_mm)
    };
    push_viewport_owner(ui, owner);
    push_shown_width(ui, width);
}

/// Puts the cutter's look back into `ctx` with the material list as it is now: a material may
/// have been saved while the job was on view.
pub(super) fn give_back(look: CtxLook, ctx: &mut RenderContext) {
    look.restore(ctx);
    // A material saved during the view sized the list for the job's stone.
    crate::gui::rough_colour::material_zones::size_relative_materials(ctx);
    crate::gui::library::detail::refresh_row_material(ctx);
}

/// Asks for the Solid layer again, so that it shows the stone the render context names and is
/// taken for that stone's owner: a view mode that stays the same runs no handler of its own.
pub(super) fn redraw_picture(ui: &MainWindow) {
    let preview = ui.global::<SolidPreviewModel>();
    preview.invoke_view_mode_changed(preview.get_view_mode());
}

#[cfg(test)]
mod tests {
    use super::{CtxLook, put_look_back};
    use crate::{
        MainWindow, SettingsModel,
        bridge::render_thread::RenderContext,
        gui::render::stone_width::{push_shown_width, shown_width},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle as _;
    use std::sync::Mutex;

    /// The end of a job view shows the width the context holds again, with its sentence.
    #[test]
    fn the_width_after_a_job_view_is_the_one_before_it() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            for (width, sentence) in [
                (
                    9.0_f32,
                    "9 mm, from the design file. Open the design for editing to change it.",
                ),
                (
                    0.0,
                    "7 mm, the default for a library design. Open the design for editing to \
                     set its width.",
                ),
            ] {
                let ctx = Mutex::new(RenderContext {
                    stone_width_mm: width,
                    ..RenderContext::default()
                });
                let look = CtxLook::capture(&mut RenderContext::lock(&ctx));
                RenderContext::lock(&ctx).stone_width_mm = 11.0;
                push_shown_width(&ui, 11.0);

                put_look_back(&ui, &ctx, look);

                assert_eq!(shown_width(&ctx).to_bits(), width.to_bits(), "{width}");
                let note = ui.global::<SettingsModel>().get_library_width_note();
                assert_eq!(note.as_str(), sentence, "{width}");
            }
        });
    }
}
