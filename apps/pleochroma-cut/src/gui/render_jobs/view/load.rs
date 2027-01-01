//! Load Job View: a render job's stone, material, camera and lighting on the live view.
//!
//! The job's resolved scene carries everything a view needs. The stone is claimed as
//! `PlanesOwner::Job` (the editor document and the library selection are not touched); the material
//! goes in as the material override, with the stone size read back from its absorption scale; the
//! frozen exposure is divided by the meter's factor and the frozen tray radiance is matched to the
//! nearest tray; the lighting goes through the design-lighting session
//! (`gui::render::design_lighting`), which pins the cutter's normal look on disk while the view
//! shows. What the cutter had is remembered once, at the first Load ([`super::session`]).
//!
//! A press of Load only asks: the row is read, decoded and worked out ([`look_from_job`]) on the
//! library's reader, and the view appears when the answer lands. A newer Load, or another picture
//! asked for meanwhile, drops the older answer.
//!
//! The decisions ([`look_from_job`], [`exposure_shown`], [`backdrop_shown`]) are pure functions,
//! tested without a window; the rest is thin glue over Slint and the render context.

use crate::gui::messages::MessageKind;
use super::{
    hdr_state,
    session::{self, EndReason, HdrState, Loaded},
    stone_effects::split_effects,
};
use crate::{
    CrystalAxisModel, GuideModel, MainWindow, RenderJobsModel, SettingsModel, SolidPreviewModel,
    ViewportModel,
    bridge::{
        remote::hdr_asset::{MapUse, queue_hdr_work},
        render_thread::{DesignNames, JobStone, PlanesOwner, RenderContext},
    },
    gui::{
        background::{Lost, Question},
        commands,
        editor::{BUSY_EDIT_TEXT, push_viewport_owner},
        is_c_axis_override_available,
        optics::offered_lighting::offered,
        render::{design_lighting, stone_effects, stone_pose::push_stone_pose_to_controls},
        render_jobs::{convert, edit::load::load_from},
        show_toast,
        startup_settings::push_bounce_controls,
        tilt::{
            tilt_hover_preview::camera_pose_for_axis_tilt,
            video_export::frames::{axis_roll, video_distance},
        },
        vault_desk,
        view_modes::EditViewMode,
        window_local::window_local,
    },
    settings::{
        SettingsPersister,
        model::{AppSettings, Backdrop, EXPOSURE_RANGE, LightingValues, QualityPreset},
    },
};
use pleochroma::{
    cast::f64_to_f32,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    render_setup::{StonePose, measure_model_width, stone_width_for_scale},
    renderer::{engine::EngineSpec, env_map::EnvironmentMap},
};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    job_view::{subtitle_text, title_text},
};
use pleochroma_vault::model::render_job::RenderJobMeta;
use slint::ComponentHandle as _;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// The exposure the job froze is outside the Exposure slider's range.
const EXPOSURE_NOTE: &str = "The exposure of this job is outside the range of the Exposure slider, so the view shows the nearest value.";
/// The tray the job froze is none of the three trays.
const BACKDROP_NOTE: &str =
    "The tray of this job is not one of the usual trays, so the view shows the nearest one.";
/// The HDR map of the job changed or cannot be read.
const HDR_UNUSABLE_NOTE: &str = "The HDR map of this job changed since the job was added or could not be read. The view uses your current map.";
/// The guide's current step keeps the view tabs locked, so a job's view cannot be shown.
pub(super) const VIEW_LOCKED_BY_GUIDE: &str =
    "Load Job View is not available right now. Locked by the guide.";
/// The window has no live picture to show a job in.
const LIVE_VIEW_NOT_READY: &str = "The live view is not ready.";
/// How far a frozen tray radiance may be from a tray's own, relative, to count as that tray.
const BACKDROP_TOLERANCE: f32 = 1e-4;
/// The exposure is shown to four decimals: the meter's division leaves only rounding noise.
const EXPOSURE_ROUNDING: f32 = 10_000.0;

/// What the Exposure control shows for a frozen exposure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ExposureShown {
    /// The control's value, inside the slider's range.
    pub value: f32,
    /// The job's value was outside the range and is shown clamped.
    pub clamped: bool,
}

/// The exact inverse of the meter: `frozen` divided by the rig's `factor` (1 for a preset of the
/// `physical-color` feature and for an HDR map, which is unmetered), rounded to four decimals, inside the slider's range.
#[must_use]
pub(super) fn exposure_shown(frozen: f32, factor: f32) -> ExposureShown {
    let divided = if factor.is_finite() && factor > 0.0 {
        frozen / factor
    } else {
        frozen
    };
    let rounded = if divided.is_finite() {
        (divided * EXPOSURE_ROUNDING).round() / EXPOSURE_ROUNDING
    } else {
        1.0
    };
    let value = rounded.clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
    ExposureShown {
        value,
        clamped: rounded < EXPOSURE_RANGE.0 || rounded > EXPOSURE_RANGE.1,
    }
}

/// The tray choice a frozen tray radiance stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BackdropShown {
    /// The tray the view shows.
    pub choice: Backdrop,
    /// The radiance is that tray's own (not a literal value that only came near it).
    pub exact: bool,
}

/// The tray whose radiance, under `preset` at the light pose, is nearest to the frozen `radiance`.
///
/// `0.0` is As Lit, which is a real choice; any other value picks the nearest of Grey, White and
/// Black, never As Lit. A value that is not a number shows White, flagged as not exact.
#[must_use]
pub(super) fn backdrop_shown(
    radiance: f32,
    preset: LightingPreset,
    light_yaw: f32,
    light_pitch: f32,
) -> BackdropShown {
    if radiance.is_finite() && radiance <= 0.0 {
        return BackdropShown {
            choice: Backdrop::AsLit,
            exact: true,
        };
    }
    if !radiance.is_finite() {
        return BackdropShown {
            choice: Backdrop::White,
            exact: false,
        };
    }
    let mut best = (Backdrop::White, f32::INFINITY);
    for choice in [Backdrop::Grey, Backdrop::White, Backdrop::Black] {
        let level = choice.resolve(preset, light_yaw, light_pitch);
        let distance = (level - radiance).abs();
        if distance < best.1 {
            best = (choice, distance);
        }
    }
    BackdropShown {
        choice: best.0,
        exact: best.1 <= radiance * BACKDROP_TOLERANCE,
    }
}

/// Everything a job view puts on the live view, worked out from the job file alone.
pub(super) struct JobLook {
    /// The lighting the controls show.
    pub lighting: LightingValues,
    /// The light pose as the scene froze it (radians), so the render context holds it exactly.
    pub light_pose: (f32, f32),
    /// The exposure the control shows, exactly as it goes into the context.
    pub exposure: f32,
    /// Exact exposure and tray radiance of the queued render.
    pub frozen_light: (f32, f32),
    /// The HDR map's turn as the scene froze it (radians).
    pub hdr_yaw: f32,
    /// The job is lit by the studio rig (no HDR map).
    pub studio: bool,
    /// Camera yaw, pitch and roll (radians).
    pub camera: (f32, f32, f32),
    /// The stone's place in the picture.
    pub camera_pan: [f32; 2],
    /// The camera distance.
    pub distance: f32,
    /// The Stone Pose.
    pub stone_pose: StonePose,
    /// The resolved material, with the job's color zones.
    pub material: GemMaterial,
    /// The stone width that reproduces the material's absorption scale (`0.0` when it cannot be
    /// read back).
    pub stone_width_mm: f32,
    /// What the Stone tab's controls show; the haze and the edge rounding are not in `material`.
    pub effects: StoneRenderEffects,
    /// The bounce cap.
    pub max_bounces: u32,
    /// The engine and its options.
    pub engine: EngineSpec,
    /// What the engine pill of the live view shows.
    pub view_mode: i32,
    /// The banner's title.
    pub title: String,
    /// The banner's subtitle.
    pub subtitle: String,
    /// The banner's notes.
    pub notes: Vec<String>,
}

/// The lighting of a job's view.
struct LightingLook {
    values: LightingValues,
    exposure: f32,
    studio: bool,
    notes: Vec<String>,
}

/// The lighting job `job` froze, as the controls show it.
fn lighting_look(job: &RenderJobFile) -> LightingLook {
    let scene = &job.scene;
    let mut notes = Vec::new();
    let studio = scene.hdr().is_none();
    // The rig on the controls is the rig of this view: the label, the meter and the tray.
    let preset = offered(scene.lighting_preset);
    if studio && preset != scene.lighting_preset {
        notes.push(format!(
            "This program does not offer the lighting of this job. The view shows {} instead; the job itself is rendered under its own lighting.",
            preset.title()
        ));
    }
    // An HDR map is unmetered: its exposure is the control's value as it is.
    let factor = if studio {
        pleochroma::optics::raytracer::metered_exposure(
            1.0,
            preset,
            scene.light_yaw,
            scene.light_pitch,
        )
    } else {
        1.0
    };
    let exposure = exposure_shown(scene.exposure, factor);
    if exposure.clamped {
        notes.push(EXPOSURE_NOTE.to_owned());
    }
    let tray = backdrop_shown(
        scene.backdrop,
        preset,
        scene.light_yaw,
        scene.light_pitch,
    );
    if studio && !tray.exact {
        notes.push(BACKDROP_NOTE.to_owned());
    }
    let values = LightingValues {
        lighting_rig: preset.label().to_string(),
        light_yaw_deg: scene.light_yaw.to_degrees(),
        light_pitch_deg: scene.light_pitch.to_degrees(),
        exposure: exposure.value,
        surface_glare: scene.surface_glare,
        backdrop: tray.choice,
        head_shadow_deg: scene.head_shadow_deg,
        stone_shadow: scene.stone_shadow,
        tray_reflection: scene.tray_reflection,
        env_map_path: None,
        env_map_yaw_deg: scene.hdr_orientation.yaw.to_degrees(),
        env_map_follows_camera: scene.hdr_orientation.follows_camera,
        ..LightingValues::default()
    }
    .sanitised();
    LightingLook {
        values,
        exposure: exposure.value,
        studio,
        notes,
    }
}

/// Works out what job `id` shows on the live view.
#[must_use]
pub(super) fn look_from_job(job: &RenderJobFile, id: i64) -> JobLook {
    let scene = &job.scene;
    let LightingLook {
        values: lighting,
        exposure,
        studio,
        notes,
    } = lighting_look(job);
    let mut material = scene.material.clone();
    if material.zoning.is_none() {
        material.zoning.clone_from(&job.zoning);
    }
    let stone_width_mm = stone_width_for_scale(
        material.absorption_unit,
        material.absorption_path_scale,
        measure_model_width(&scene.planes),
    )
    .unwrap_or(0.0);
    let effects = split_effects(&mut material, &scene.effects, scene.girdle_frosted);
    let (camera, camera_pan, distance, stone_pose) = job_camera(job);
    let video = matches!(job.kind, JobKind::TiltVideo(_));
    let engine = EngineSpec {
        engine: scene.engine.engine,
        ray: scene.engine.ray.sanitized(),
    };
    JobLook {
        light_pose: (scene.light_yaw, scene.light_pitch),
        exposure,
        hdr_yaw: scene.hdr_orientation.yaw,
        frozen_light: (scene.exposure, scene.backdrop),
        studio,
        camera,
        camera_pan,
        distance,
        stone_pose,
        stone_width_mm,
        effects,
        max_bounces: scene.max_bounces,
        view_mode: if engine.is_ray() {
            EditViewMode::RayTraced.raw()
        } else {
            EditViewMode::PathTraced.raw()
        },
        engine,
        title: title_text(id),
        subtitle: subtitle_text(&job.design.title, &material.name, video),
        material,
        lighting,
        notes,
    }
}

/// The zero-angle video pose uses the same axis, roll and fit as the video frame loop.
fn job_camera(job: &RenderJobFile) -> ((f32, f32, f32), [f32; 2], f32, StonePose) {
    let scene = &job.scene;
    if let JobKind::TiltVideo(video) = &job.kind {
        let (axis, roll_offset) = first_video_axis(video);
        let (yaw, pitch) = camera_pose_for_axis_tilt(axis, 0.0);
        let roll = scene.camera_roll + roll_offset;
        let distance = video_distance(&scene.planes, scene.width, scene.height);
        return ((yaw, pitch, roll), [0.0; 2], distance, StonePose::default());
    }
    (
        (scene.yaw, scene.pitch, scene.camera_roll),
        scene.camera_pan,
        scene.distance,
        StonePose::from_array(scene.stone_pose).clamped(),
    )
}

fn first_video_axis(video: &pleochroma_render_jobs::TiltVideoJob) -> (usize, f32) {
    let listed: Vec<_> = video.axes_iter().map(|axis| axis as usize).collect();
    let first = listed.first().copied().unwrap_or_default();
    (first, axis_roll(&listed, first))
}

pub(super) fn video_roll_for_storage(job: &RenderJobFile, visible_roll: f32) -> f32 {
    let JobKind::TiltVideo(video) = &job.kind else {
        return visible_roll;
    };
    let (_, roll_offset) = first_video_axis(video);
    let original = job.scene.camera_roll;
    if visible_roll.to_bits() == (original + roll_offset).to_bits() {
        original
    } else {
        visible_roll - roll_offset
    }
}

/// Puts the job's stone, material, camera and render settings in the context. Returns whether the
/// claim of the stone was accepted (nothing is changed when it was not).
pub(super) fn apply_to_context(
    ctx: &mut RenderContext,
    id: i64,
    job: &RenderJobFile,
    look: &JobLook,
) -> bool {
    let scene = &job.scene;
    let stone = JobStone {
        planes: Arc::new(scene.planes.clone()),
        tools: Arc::new(scene.tools.clone()),
        placements: Vec::new(),
        // A job file stores the plane list without the preform split, so the plain
        // ownership rule is used; the job's picture is the traced one, where face
        // ownership is not shown.
        preform_planes: 0,
        frosted: scene.frosted_planes.clone(),
        effects: scene.effects.clone(),
        design: DesignNames {
            title: job.design.title.clone(),
            designer: job.design.designer.clone(),
            shape: job.design.shape.clone(),
            ri: job.design.ri.clone(),
        },
    };
    if !ctx.claim_job_geometry(id, stone) {
        return false;
    }
    // The haze and the edge rounding are laid on by the context, so that a slider at 0 takes them
    // away; everything else is in the material. The stone size only sets the absorption scale from
    // the width read back.
    ctx.material_name.clone_from(&look.material.name);
    ctx.material_override = Some(look.material.clone());
    ctx.job_fluorescence = Some(Arc::new(scene.fluorescence.clone()));
    ctx.job_material_width = Some(look.stone_width_mm);
    ctx.material_unresolved = None;
    ctx.view_body_color = None;
    ctx.inclusion_sigma_s = f64_to_f32(look.effects.inclusion_sigma_s);
    ctx.c_axis_override = None;
    ctx.alpha_axis_override = None;
    ctx.switches.girdle_frosted = look.effects.girdle_frosted;
    ctx.edge_rounding_radius = f64_to_f32(look.effects.edge_rounding_radius);
    ctx.stone_width_mm = look.stone_width_mm;
    (ctx.yaw, ctx.pitch, ctx.camera_roll) = look.camera;
    ctx.camera_pan = look.camera_pan;
    // The job's own framing, not the app's shift of the editor's picture.
    ctx.frame_shift = 0.0;
    ctx.distance = look.distance;
    ctx.stone_pose = look.stone_pose;
    ctx.max_bounces = look.max_bounces;
    ctx.engine = look.engine;
    ctx.dirty = true;
    true
}

/// Puts the frozen light pose, exposure and HDR turn in the context exactly (the lighting
/// session's degrees would round them), and returns the owner for the viewport pill.
pub(super) const fn apply_exact_light(ctx: &mut RenderContext, look: &JobLook) -> PlanesOwner {
    (ctx.light_yaw, ctx.light_pitch) = look.light_pose;
    ctx.exposure = look.exposure;
    ctx.hdr_yaw = look.hdr_yaw;
    ctx.freeze_job_light(look.frozen_light.0, look.frozen_light.1, !look.studio);
    ctx.dirty = true;
    ctx.planes_owner
}

/// The preset the quality control names while a job with `bounces` shows: the cutter's own when
/// the job has its count, else Custom.
fn preset_for_job(app: &AppSettings, bounces: u32) -> QualityPreset {
    let mut shown = app.clone();
    shown.max_bounces = bounces;
    shown.quality_preset_shown()
}

/// Shows the controls of the job's view. No lock of the render context may be held.
pub(super) fn show_controls(ui: &MainWindow, look: &JobLook, material_name: &str) {
    let settings = ui.global::<SettingsModel>();
    push_bounce_controls(ui, look.max_bounces);
    if let Some(store) = SettingsPersister::installed_for_this_thread() {
        let preset = preset_for_job(&store.snapshot().settings, look.max_bounces);
        settings.set_quality_preset_index(preset.index());
    }
    stone_effects::push_effects_to_controls(ui, &look.effects);
    settings.set_c_axis_override_available(is_c_axis_override_available(&look.material));
    // Works out the preset rows and notes of the effect groups for the job's material.
    ui.global::<CrystalAxisModel>().invoke_overlay_changed();
    crate::gui::render::stone_width::push_shown_width(ui, look.stone_width_mm);
    if look.engine.is_ray() {
        settings.set_ray_taps(i32::from(look.engine.ray.aa_taps));
        settings.set_ray_fire(look.engine.ray.fire);
    }
    push_stone_pose_to_controls(ui, look.stone_pose, false);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_job_material_name(material_name.into());
    // Setting the mode runs the view mode's own handler, which switches the engine.
    ui.global::<SolidPreviewModel>()
        .set_view_mode(look.view_mode);
    viewport.invoke_render_color_refresh();
    session::invalidate_tilt(ui);
}

pub(super) type HdrAnswer = Result<(Arc<EnvironmentMap>, String), String>;

/// Loads the exact source frozen with the row on the bounded HDR worker.
fn start_hdr(ui: &MainWindow, loaded: &Loaded) {
    if loaded.hdr != HdrState::Pending {
        return;
    }
    let job = Arc::clone(&loaded.job);
    let weak = ui.as_weak();
    let completion = loaded.clone();
    #[cfg(feature = "ui-harness")]
    crate::harness_support::JOB_HDR_ANSWERS.opened(loaded.generation);
    let queued = queue_hdr_work(
        MapUse::JobView,
        move || {
            let base = Path::new(&job.output)
                .parent()
                .unwrap_or_else(|| Path::new(""));
            let path = job
                .hdr_path(base)
                .ok_or_else(|| HDR_UNUSABLE_NOTE.to_string())?;
            let map = convert::load_hdr(&job, base)
                .map_err(|(_, sentence)| sentence)?
                .ok_or_else(|| HDR_UNUSABLE_NOTE.to_string())?;
            Ok((map, path.to_string_lossy().into_owned()))
        },
        move |answer| {
            let _ = weak.upgrade_in_event_loop(move |ui| {
                #[cfg(feature = "ui-harness")]
                let request = completion.generation;
                let land = move |ui: &MainWindow| hdr_landed(ui, &completion, answer);
                #[cfg(feature = "ui-harness")]
                crate::harness_support::JOB_HDR_ANSWERS.deliver(request, &ui, land);
                #[cfg(not(feature = "ui-harness"))]
                land(&ui);
            });
        },
    );
    if let Err(refusal) = queued {
        hdr_landed(ui, loaded, Err(refusal));
    }
}

/// Puts the job's map on the view. Returns `false`, without a word, when a newer view or a newer
/// choice of a map has taken over.
pub(super) fn hdr_landed(ui: &MainWindow, asked: &Loaded, answer: HdrAnswer) -> bool {
    if !session::owns_view(ui)
        || !session::set_hdr(asked, hdr_state::landed(answer.is_ok()))
    {
        return false;
    }
    let note = |text: &str| session::add_note(ui, asked.generation, asked.id, text);
    match answer {
        Ok((map, path)) => design_lighting::show_job_env_map(ui, &map, &path),
        Err(error) => {
            note(&error);
            note("The view uses its current lighting.");
        }
    }
    super::update::refresh_can_update(ui);
    true
}

window_local! {
    /// The newest Load of a job view.
    pub(super) static LOADING: Question, holds: |_| false;
}

/// A job as the library's reader hands it to the window: read, decoded and worked out.
pub(super) struct Ready {
    /// The row's metadata.
    pub meta: RenderJobMeta,
    /// The job file.
    pub job: Arc<RenderJobFile>,
    /// What the view puts on the live view.
    pub look: JobLook,
}

/// Shows the view of job `id` on the live view; a second job's view replaces the first.
///
/// The editor document and the library selection are untouched, and nothing is persisted. The
/// job is read off the window thread and [`land_load`] shows it. While a guide step locks the view
/// tabs the load is refused, from the Jobs window's buttons as from the palette
/// (`JOBS_LOAD_VIEW`).
pub(in crate::gui) fn load_job_view(ui: &MainWindow, id: i64) {
    if id <= 0 {
        return;
    }
    if !ui.global::<GuideModel>().invoke_allows_view_tabs() {
        show_toast(ui, VIEW_LOCKED_BY_GUIDE, MessageKind::Info);
        return;
    }
    if session::render_ctx(ui).is_none() {
        show_toast(ui, LIVE_VIEW_NOT_READY, MessageKind::Error);
        return;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    vault_desk::read(
        ui,
        LOADING.with(Question::ask),
        move |vault| -> Result<Ready, String> {
            let (meta, job) = vault.read(|db| load_from(db, id))?;
            let look = look_from_job(&job, id);
            Ok(Ready {
                meta,
                job: Arc::new(job),
                look,
            })
        },
        land_load,
    );
}

/// Takes the answer of a Load: shows the job's view, or says why not.
///
/// A job that cannot be read changes nothing and leaves the cutter on the page they were on.
pub(super) fn land_load(ui: &MainWindow, answer: Result<Result<Ready, String>, Lost>) {
    let ready = match answer {
        Ok(Ok(ready)) => ready,
        Ok(Err(sentence)) => return show_toast(ui, &sentence, MessageKind::Error),
        Err(lost) => {
            let sentence = lost.sentence("The job could not be read");
            return show_toast(ui, &sentence, MessageKind::Error);
        }
    };
    if !ui.global::<GuideModel>().invoke_allows_view_tabs() {
        show_toast(ui, VIEW_LOCKED_BY_GUIDE, MessageKind::Info);
        return;
    }
    // A waiting nudge would otherwise end the view it is about to get.
    if !crate::gui::editor::drain_queued_edits(ui) {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
        return;
    }
    show_loaded(ui, ready);
}

/// Puts the job that was read on the live view and shows the banner.
///
/// The Design place is shown once the live view is ready.
fn show_loaded(ui: &MainWindow, ready: Ready) {
    let Ready { meta, job, look } = ready;
    let id = meta.job_id;
    let Some(render_ctx) = session::render_ctx(ui) else {
        show_toast(ui, LIVE_VIEW_NOT_READY, MessageKind::Error);
        return;
    };
    if !design_lighting::hold_for_job_view(ui) {
        show_toast(ui, LIVE_VIEW_NOT_READY, MessageKind::Error);
        return;
    }
    // The job can be read and the live view is ready: show the Design place, where the job's
    // view appears, and leave the picture's owner alone. Before `session::begin` below, which
    // remembers the cutter's own look as the picture shows it (the engine follows the view on
    // screen), for Back to My View.
    commands::show_design_picture(ui);
    // In the short one-pane layout a design shows its side panel, and the job's view is a
    // picture: the picture's pane comes up.
    commands::request_pane(ui, commands::PANE_3D);
    let (loaded, claimed) = {
        let mut ctx = RenderContext::lock(&render_ctx);
        let loaded = session::begin(
            ui,
            &mut ctx,
            id,
            meta.revision,
            Arc::clone(&job),
        );
        let claimed = apply_to_context(&mut ctx, id, &job, &look);
        drop(ctx);
        (loaded, claimed)
    };
    if !claimed {
        session::end(ui, EndReason::BackToMyView);
        show_toast(ui, "The view of this job could not be shown.", MessageKind::Error);
        return;
    }
    design_lighting::show_job_lighting(ui, &look.lighting, look.studio);
    let owner = apply_exact_light(&mut RenderContext::lock(&render_ctx), &look);
    push_viewport_owner(ui, owner);
    show_controls(ui, &look, &look.material.name);
    session::redraw_picture(ui);
    session::publish_banner(ui, id, &look.title, &look.subtitle, &look.notes);
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_pick_view_mode(false);
    jobs.set_panel_open(false);
    super::update::refresh_can_update(ui);
    start_hdr(ui, &loaded);
}

/// Gives up a Load that is on its way: its answer is dropped.
pub(super) fn withdraw_load() {
    LOADING.with(Question::withdraw);
}

/// Whether an ending for `reason` also gives up a Load that is on its way.
///
/// It does when the cutter asked for another picture after the Load. An edit of the design also
/// comes from the app's own refresh, and a chosen lighting or a deleted job say nothing about
/// the picture that was asked for.
pub(super) const fn gives_up_a_load(reason: EndReason) -> bool {
    match reason {
        EndReason::BackToMyView | EndReason::DesignOpened | EndReason::LibrarySelected => true,
        EndReason::EditorEdit | EndReason::LightingChosen | EndReason::JobDeleted => false,
    }
}

/// Registers `RenderJobsModel.load_job_view` and `back_to_my_view`, and hands the view the render
/// context.
pub(in crate::gui) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    session::install(ui, render_ctx);
    let rows = ui.global::<RenderJobsModel>();
    let weak = ui.as_weak();
    rows.on_load_job_view(move |id| {
        if let Some(ui) = weak.upgrade() {
            load_job_view(&ui, i64::from(id));
        }
    });
    let weak = ui.as_weak();
    rows.on_back_to_my_view(move || {
        if let Some(ui) = weak.upgrade() {
            session::end(&ui, EndReason::BackToMyView);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{LOADING, gives_up_a_load, preset_for_job, withdraw_load};
    use crate::{
        gui::{background::Question, window_local::release_all},
        settings::model::{AppSettings, QualityPreset},
    };
    use pleochroma_render_jobs::job_view::EndReason;

    #[test]
    fn the_last_question_counts() {
        let first = LOADING.with(Question::ask);
        assert!(first.still_wanted());
        let second = LOADING.with(Question::ask);
        assert!(!first.still_wanted());
        assert!(second.still_wanted());
        withdraw_load();
        assert!(!first.still_wanted());
        assert!(!second.still_wanted());
        release_all();
    }

    #[test]
    fn only_another_picture_gives_up_a_load() {
        for (reason, gives_up) in [
            (EndReason::BackToMyView, true),
            (EndReason::DesignOpened, true),
            (EndReason::LibrarySelected, true),
            (EndReason::EditorEdit, false),
            (EndReason::LightingChosen, false),
            (EndReason::JobDeleted, false),
        ] {
            assert_eq!(gives_up_a_load(reason), gives_up, "{reason:?}");
        }
    }

    /// One case of the preset table.
    struct Row {
        picked: QualityPreset,
        bounces: u32,
        shown: QualityPreset,
    }

    #[test]
    fn a_job_with_other_bounces_shows_the_preset_custom() {
        let row = |picked, bounces, shown| Row {
            picked,
            bounces,
            shown,
        };
        for Row {
            picked,
            bounces,
            shown,
        } in [
            row(QualityPreset::Balanced, 12, QualityPreset::Balanced),
            row(QualityPreset::Balanced, 13, QualityPreset::Custom),
            row(QualityPreset::Balanced, 24, QualityPreset::Custom),
            row(QualityPreset::Draft, 12, QualityPreset::Draft),
            row(QualityPreset::High, 24, QualityPreset::High),
            row(QualityPreset::Custom, 12, QualityPreset::Custom),
        ] {
            let mut app = AppSettings::default();
            app.select_quality_preset(picked);
            let before = app.clone();
            assert_eq!(preset_for_job(&app, bounces), shown, "{picked:?} with {bounces}");
            assert_eq!(app, before);
        }
    }
}
