//! The material check set: twelve queued stills of the open design that a cutter judges by eye.
//!
//! The design's own material is shot four times: table up and tilted 10 degrees (through the Stone
//! Pose), each in the Light Tent and in Daylight. Every one of those four stills is a normal queued
//! still, frozen by the same job builder as "Add to Queue" in the export dialog, with the size,
//! samples, bounces, color space and compute the dialog remembers. Quartz and Cubic Zirconia are
//! made from each of the four with the material edit of Copy to Materials, so the set is 12 jobs,
//! or 8 when the design's own material is one of the two. There is no second copy mechanism, and
//! nothing is written to the export defaults.
//!
//! Each file is named after its shot: design, pose, light and material. The jobs are built in
//! memory and added together, so the set is complete or not there.
//!
//! Every picture looks straight down on the whole stone, whatever the camera on screen shows.

use crate::gui::messages::MessageKind;
use super::{
    add::add_in_background,
    controller::unix_now,
    convert::{StillJobInputs, build_still_job},
    edit::copy::copies_of,
};
use crate::{
    ExportModel, MainWindow, OpticalModel, RiChartModel,
    bridge::{
        export_thread::{self, ExportParams, RemoteSelection, SceneSnapshot, StoneLook},
        render_thread::{DesignNames, RenderContext},
    },
    gui::{
        render::{
            output_defaults::{seed_still_dialog, still_adaptive, still_engine, still_path_cache},
            render_export::{
                queue::{
                    apply_export_bounce_cap, compute_target_from_index, framed_distance,
                    light_scene,
                },
                stone_measures::{StoneMeasures, Wanted, measure_then},
                wiring::{design_naming, resolve_export_dir_then},
            },
        },
        show_toast,
    },
    settings::{
        ExportTransfer, SettingsPersister,
        model::{built_in_presets, still_samples},
    },
};
use pleochroma::{
    color::{ColorSpace, metrics::PROFILE_AZIMUTHS_DEG},
    optics::raytracer::camera::FACE_UP_PITCH,
    render_setup::StonePose,
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};
use pleochroma_render_jobs::{RenderJobFile, job::DesignInfo, paths::path_text};
use slint::ComponentHandle as _;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// The materials the design is also shot in; its own is shot first.
pub(super) const EXTRA_MATERIALS: [&str; 2] = ["Quartz", "Cubic Zirconia"];

/// How far the tilted pose leans the stone, in degrees.
const TILT_DEG: f32 = 10.0;

/// The least part of a file name that is left for the design's name.
const DESIGN_CHARS: usize = 24;

/// What the toast says when the set cannot be queued for lack of a design.
const NO_DESIGN: &str = "Open a design to queue its material check set.";

/// One still of the design's own material: a pose and a lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shot {
    /// Whether the stone leans 10 degrees; otherwise the table is up.
    pub(super) tilted: bool,
    /// The built-in lighting preset that lights it.
    pub(super) preset: &'static str,
    /// The lighting as the label names it.
    pub(super) light: &'static str,
}

/// The four stills: table up then tilted, each in the Light Tent then in Daylight.
pub(super) const SHOTS: [Shot; 4] = [
    Shot {
        tilted: false,
        preset: "Light Tent",
        light: "Light Tent",
    },
    Shot {
        tilted: false,
        preset: "Daylight Bright",
        light: "Daylight",
    },
    Shot {
        tilted: true,
        preset: "Light Tent",
        light: "Light Tent",
    },
    Shot {
        tilted: true,
        preset: "Daylight Bright",
        light: "Daylight",
    },
];

impl Shot {
    /// The pose as the label names it.
    pub(super) const fn pose_word(self) -> &'static str {
        if self.tilted {
            "tilted 10\u{b0}"
        } else {
            "table up"
        }
    }

    /// The pose as a file name says it, without the degree sign.
    pub(super) const fn pose_file_word(self) -> &'static str {
        if self.tilted {
            "tilted 10 deg"
        } else {
            "table up"
        }
    }

    /// The Stone Pose of the shot: the table up, or leaned 10 degrees on the first profile axis.
    pub(super) const fn pose(self) -> StonePose {
        if self.tilted {
            StonePose {
                tilt_deg: TILT_DEG,
                turn_deg: PROFILE_AZIMUTHS_DEG[0],
                spin_deg: 0.0,
            }
        } else {
            StonePose::IDENTITY
        }
    }
}

/// The label of a check job: `<design> · check · <pose> · <light> · <material>`.
///
/// The material comes last so that Copy to Materials replaces it, and does not append a second one.
pub(super) fn check_label(design: &str, shot: Shot, material: &str) -> String {
    format!(
        "{design} \u{b7} check \u{b7} {} \u{b7} {} \u{b7} {material}",
        shot.pose_word(),
        shot.light
    )
}

/// `<design> - check - <pose> - <light> - <material>.png`, safe on every system.
///
/// A long design name is cut; the part that tells the files apart stays.
pub(super) fn check_file_name(design: &str, shot: Shot, material: &str) -> String {
    let tail = portable_file_stem(
        &format!(
            "- check - {} - {} - {material}",
            shot.pose_file_word(),
            shot.light
        ),
        MAX_FILE_STEM_CHARS - DESIGN_CHARS - 1,
    );
    let mut stem = portable_file_stem(design, MAX_FILE_STEM_CHARS - 1 - tail.chars().count());
    if stem.is_empty() {
        "Untitled design".clone_into(&mut stem);
    }
    format!("{stem} {tail}.png")
}

/// The materials the copies are made in: the extra materials, without the design's own.
pub(super) fn extra_materials(own: &str) -> Vec<String> {
    EXTRA_MATERIALS
        .iter()
        .filter(|name| !name.eq_ignore_ascii_case(own))
        .map(|name| (*name).to_string())
        .collect()
}

/// How "Queue Material Check Set" ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SetEnd {
    /// This many check renders were added.
    Queued(usize),
    /// Nothing was started; the sentence says what is in the way.
    NotStarted(String),
    /// The set could not be made; the sentence says why.
    Failed(String),
}

/// The message of an ending and its kind.
pub(super) fn told(ended: &SetEnd) -> (String, MessageKind) {
    match ended {
        SetEnd::Queued(count) => (
            format!("{count} check renders queued."),
            MessageKind::Success,
        ),
        SetEnd::NotStarted(sentence) => (sentence.clone(), MessageKind::Warning),
        SetEnd::Failed(sentence) => (sentence.clone(), MessageKind::Error),
    }
}

/// Shows how the set ended.
fn tell(ui: &MainWindow, ended: &SetEnd) {
    let (message, kind) = told(ended);
    show_toast(ui, &message, kind);
}

/// What the set needs from the app, kept by [`setup`].
#[derive(Clone)]
struct Handles {
    render_ctx: Arc<Mutex<RenderContext>>,
    settings_store: Arc<SettingsPersister>,
}

crate::gui::window_local::window_local! {
    /// The shared handles (set by [`setup`]; the UI thread only).
    static HANDLES: Option<Handles>, holds: Option::is_some;

    /// Whether a set is being queued: the folder picker or the finished stone is still pending.
    static BUSY: bool, holds: |_| false;
}

/// The remembered export choices, as one still of the queue takes them.
struct Request {
    params: ExportParams,
    adaptive: Option<AdaptiveSettings>,
    path_cache: Option<PathCacheSettings>,
    color_space: ColorSpace,
    remote: RemoteSelection,
    export_dir: PathBuf,
}

/// Registers `RiChartModel.queue_check_set`.
pub(in crate::gui) fn setup(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    HANDLES.with_mut(|slot| {
        *slot = Some(Handles {
            render_ctx: Arc::clone(render_ctx),
            settings_store: Arc::clone(settings_store),
        });
    });
    let weak = ui.as_weak();
    ui.global::<RiChartModel>().on_queue_check_set(move || {
        if let Some(ui) = weak.upgrade()
            && let Err(ended) = queue_check_set(&ui)
        {
            tell(&ui, &ended);
        }
    });
}

/// Queues the material check set of the open design.
///
/// The set is built once the finished stone and the export folder are known, which can take a moment
/// (a solve, or the folder picker); the toast "12 check renders queued." says when it is done.
/// A design edit that cannot be applied has said why, and nothing is queued.
///
/// # Errors
///
/// How the set ended when it could not start: no design is open, a set is already being queued,
/// there is no render queue, or the remembered export choices are not valid.
pub(super) fn queue_check_set(ui: &MainWindow) -> Result<(), SetEnd> {
    let handles = HANDLES
        .with(Clone::clone)
        .ok_or_else(|| SetEnd::Failed("The render queue is not available.".to_string()))?;
    if !ui.global::<RiChartModel>().get_can_queue_check_set() {
        return Err(SetEnd::NotStarted(NO_DESIGN.to_string()));
    }
    if BUSY.with(|busy| *busy) {
        let sentence = "The check set is already being queued.";
        return Err(SetEnd::NotStarted(sentence.to_string()));
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return Ok(());
    }
    let request = remembered(ui, &handles.settings_store).map_err(SetEnd::Failed)?;
    BUSY.set(true);
    let store = Arc::clone(&handles.settings_store);
    resolve_export_dir_then(ui, &store, move |ui, dir| {
        let Some(export_dir) = dir else {
            BUSY.set(false);
            let model = ui.global::<crate::ExportModel>();
            model.set_has_error(false);
            model.set_status_message("Nothing was added.".into());
            return;
        };
        if !crate::gui::editor::drain_pending_edits(ui) {
            BUSY.set(false);
            return;
        }
        let request = Request {
            export_dir,
            ..request
        };
        let render_ctx = Arc::clone(&handles.render_ctx);
        crate::gui::editor::finished_stone_then(
            ui,
            &render_ctx,
            |_| {},
            move |ui, finished| {
                let taken = match finished {
                    Ok(finished) => take_scene(ui, &handles, &request, finished.as_ref()),
                    Err(withheld) => {
                        Err(withheld.message(crate::gui::editor::Refused::AddToQueue))
                    }
                };
                match taken {
                    Ok(taken) => measure_stone(ui, request, taken),
                    Err(message) => end_set(ui, &SetEnd::Failed(message)),
                }
            },
        );
    });
    Ok(())
}

/// The finished stone of the click and the names of its design.
struct SetScene {
    base: SceneSnapshot,
    names: DesignNames,
}

/// Captures what the set shows, so that an edit made afterwards changes nothing of it.
fn take_scene(
    ui: &MainWindow,
    handles: &Handles,
    request: &Request,
    finished: Option<&pleochroma_solid::preview::StoneGeometryBuf>,
) -> Result<SetScene, String> {
    let mut base = SceneSnapshot::capture_finished_for_engine(
        &handles.render_ctx,
        finished,
        request.params.engine,
    )
    .map(|scene| apply_export_bounce_cap(scene, request.params.max_bounces))?;
    base.engine = request.params.engine;
    if !base.engine.is_ray() && ui.global::<OpticalModel>().get_include_still() {
        base.optical_diagnostics = Some(crate::bridge::optical_overlay::presentation(ui));
    }
    Ok(SetScene {
        base,
        names: design_naming(ui, &handles.render_ctx),
    })
}

/// Measures the stone of `taken` on a worker, then builds the set.
fn measure_stone(ui: &MainWindow, request: Request, taken: SetScene) {
    let wanted = Wanted {
        corners: false,
        radius: true,
        look: true,
    };
    let stone = taken.base.clone();
    measure_then(ui, &stone, wanted, move |ui, measures| {
        stone_measured(ui, &request, taken, measures);
    });
}

/// The stone is measured: builds the set and adds it at once, or says why it cannot be.
fn stone_measured(
    ui: &MainWindow,
    request: &Request,
    taken: SetScene,
    measures: Result<StoneMeasures, String>,
) {
    let built = measures.and_then(move |measures| build_set(request, &taken, &measures));
    match built {
        Ok(jobs) => add_in_background(ui, jobs, unix_now(), |ui, added| {
            let ended = match added {
                Ok(ids) => SetEnd::Queued(ids.len()),
                Err(sentence) => SetEnd::Failed(format!("Nothing was added. {sentence}")),
            };
            end_set(ui, &ended);
        }),
        Err(message) => end_set(ui, &SetEnd::Failed(message)),
    }
}

/// Frees the button and tells how the set ended.
fn end_set(ui: &MainWindow, ended: &SetEnd) {
    BUSY.set(false);
    tell(ui, ended);
}

/// The export dialog's remembered choices, with the export folder still empty.
///
/// The dialog's controls take the remembered values, as they do each time the dialog opens, and the
/// settings themselves are not written.
fn remembered(ui: &MainWindow, store: &SettingsPersister) -> Result<Request, String> {
    let snapshot = store.snapshot();
    seed_still_dialog(ui, &snapshot.settings);
    let still = snapshot.settings.output.clone().sanitised().still;
    let (width, height) = still.picture_size();
    let width = i32::try_from(width).unwrap_or(i32::MAX);
    let height = i32::try_from(height).unwrap_or(i32::MAX);
    let engine = still_engine(ui);
    let samples =
        i32::try_from(still_samples(engine, still.sample_exponent)).unwrap_or(i32::MAX);
    let bounces = i32::try_from(still.bounces).unwrap_or(i32::MAX);
    let mut params = export_thread::validate_export_params(width, height, samples, bounces)?;
    params.engine = engine;
    params.samples_per_pixel = engine.target_samples(params.samples_per_pixel);
    let remote = RemoteSelection {
        compute_target: if crate::bridge::render_thread::remote_allowed(engine) {
            compute_target_from_index(still.compute.index())
        } else {
            export_thread::ComputeTarget::LocalOnly
        },
        worker: snapshot.settings.remote_worker(),
        transfer: ExportTransfer::from_index(ui.global::<ExportModel>().get_transfer_index()),
        contribute_local: snapshot.settings.remote_flags.contribute_to_final_picture,
    };
    Ok(Request {
        adaptive: still_adaptive(ui, engine, params.samples_per_pixel),
        path_cache: still_path_cache(ui, engine),
        color_space: crate::gui::color_space_from_index(still.color_space_index),
        params,
        remote,
        export_dir: PathBuf::new(),
    })
}

/// The whole set in memory: the four stills and their copies, a still, then its copies, and so
/// on.
fn build_set(
    request: &Request,
    taken: &SetScene,
    measures: &StoneMeasures,
) -> Result<Vec<RenderJobFile>, String> {
    let distance = set_distance(measures.radius, request.params.width, request.params.height)?;
    let mut stills = Vec::with_capacity(SHOTS.len());
    for shot in SHOTS {
        let scene = shot_scene(&taken.base, shot, distance, measures.look)?;
        let size = [request.params.width, request.params.height];
        if let Some(reason) = crate::bridge::optical_overlay::export::still_refusal(&scene, size) {
            return Err(reason);
        }
        stills.push((shot, base_job(request, &taken.names, shot, &scene)?));
    }
    set_of(stills, &request.export_dir, &taken.names.title, copies_of)
}

/// Each still followed by its copies, every job with the place its shot gives it.
///
/// # Errors
///
/// The sentence of `copies`, or that a file name in `export_dir` is not Unicode.
pub(super) fn set_of(
    stills: Vec<(Shot, RenderJobFile)>,
    export_dir: &Path,
    design: &str,
    copies: impl Fn(&RenderJobFile, &[String]) -> Result<Vec<RenderJobFile>, String>,
) -> Result<Vec<RenderJobFile>, String> {
    let mut jobs = Vec::new();
    for (shot, still) in stills {
        let made = copies(&still, &extra_materials(&still.scene.material.name))?;
        for mut job in std::iter::once(still).chain(made) {
            let name = check_file_name(design, shot, &job.scene.material.name);
            job.output = path_text(&export_dir.join(name))?;
            jobs.push(job);
        }
    }
    Ok(jobs)
}

/// The camera distance of every picture of the set: the whole stone in `width` x `height`.
///
/// # Errors
///
/// A sentence for a stone without an outline.
pub(super) fn set_distance(radius: Option<f64>, width: u32, height: u32) -> Result<f32, String> {
    framed_distance(radius, width as f32 / height as f32)
        .ok_or_else(|| "The stone has no outline to frame.".to_string())
}

/// The scene of `shot`: `base` lit by the shot's preset, the stone posed, the camera looking down
/// from `distance`. `look` is the measured look at the stone, `None` to look again.
pub(super) fn shot_scene(
    base: &SceneSnapshot,
    shot: Shot,
    distance: f32,
    look: Option<StoneLook>,
) -> Result<SceneSnapshot, String> {
    let preset = built_in_presets()
        .into_iter()
        .find(|preset| preset.name == shot.preset)
        .ok_or_else(|| format!("The lighting \"{}\" is not available.", shot.preset))?;
    let mut scene = light_scene(base.clone(), &preset.values().sanitised(), look);
    scene.distance = distance;
    scene.stone_pose = shot.pose();
    scene.yaw = 0.0;
    scene.pitch = FACE_UP_PITCH;
    scene.camera_roll = 0.0;
    scene.camera_pan = [0.0, 0.0];
    Ok(scene)
}

/// The still job of `shot` in the design's own material; [`set_of`] gives it its file name.
fn base_job(
    request: &Request,
    names: &DesignNames,
    shot: Shot,
    scene: &SceneSnapshot,
) -> Result<RenderJobFile, String> {
    let placeholder = request.export_dir.join("check.png");
    build_still_job(
        &StillJobInputs {
            scene,
            params: request.params,
            color_space: request.color_space,
            remote: &request.remote,
            output: &placeholder,
            label: check_label(&names.title, shot, &scene.material.name),
            design: DesignInfo {
                title: names.title.clone(),
                designer: names.designer.clone(),
                shape: names.shape.clone(),
                ri: names.ri.clone(),
                material: scene.material.name.clone(),
            },
            preset_label: shot.preset.to_string(),
            adaptive: request.adaptive,
            path_cache: request.path_cache,
        },
        unix_now(),
    )
}

#[cfg(test)]
mod tests;
