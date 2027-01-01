//! Seeding the edit dialog from a job, and reading its controls back into a `JobEdit`.
//!
//! The dialog's values are plain data ([`Controls`]) so the mapping is tested without a window.
//! A value that is not on the dialog's ladder (samples or bounces from the command line) shows
//! as "from job" and is written back only when the person moves the control.

use super::{
    curve_state::CurveState,
    naming::JobKindTag,
    output::{destination, output_changed, typed_name, wanted_output},
    save_gates::Armed,
};
use crate::{
    JobEditModel, MainWindow,
    gui::{
        background::{Lost, Question},
        tilt::video_export::params::{self, resolve_fps},
    },
    settings::model::{
        BOUNCE_LADDER, EXPORT_SAMPLES_EXPONENT_RANGE, RemoteAvailability, SET_UP_COORDINATOR,
        STILL_SIZES, bounce_index, clamp_exponent, nearest_bounce_cap, still_size,
        still_size_preset,
    },
};
use pleochroma::{color::metrics::FIGURE_MODEL_VERSION, renderer::engine::AA_TAP_CHOICES};
use pleochroma_render_jobs::{
    ComputeChoice, JobColorSpace, JobKind, RenderJobFile, TransferChoice,
    edit::JobEdit,
    job::OverlaySelection,
    state::JobState,
};
use pleochroma_vault::db::sqlite::ExpectedRow;
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_DIALOG_GENERATION: AtomicU64 = AtomicU64::new(1);

crate::gui::window_local::window_local! {
    /// The edit that is open (UI thread only).
    pub(super) static SESSION: Option<Seed>, holds: |_| false;
}

/// The sentence under the size when a product-shot job changes its aspect.
const ASPECT_NOTE: &str =
    "The stone was framed for the old aspect. Load Job View to frame it again.";

/// The fixed hint under the renderer line.
const RENDERER_HINT: &str =
    "To change it: Load Job View, switch the renderer, then Update Job from This View.";

/// Which slider ladders the person picked a step on while the job's own count is off the
/// ladder: the nearest step then replaces that count, even when it is the step the slider
/// already showed. False while the job's own count is untouched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PickedSteps {
    /// The samples slider.
    pub(super) samples: bool,
    /// The bounce ladder.
    pub(super) bounces: bool,
}

/// The dialog's editable values.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Controls {
    pub(super) compute_index: i32,
    pub(super) transfer_index: i32,
    pub(super) size_preset: i32,
    pub(super) custom_width: i32,
    pub(super) custom_height: i32,
    pub(super) sample_exponent: i32,
    pub(super) bounce_index: i32,
    /// The ladders the person picked a step on while the job's own count was off them.
    pub(super) picked: PickedSteps,
    pub(super) color_space_index: i32,
    pub(super) ray_taps_index: i32,
    pub(super) ray_fire: bool,
    pub(super) output_folder: String,
    pub(super) file_name: String,
    pub(super) label: String,
    pub(super) material_index: i32,
    pub(super) fps_index: i32,
    pub(super) keep_frames: bool,
    pub(super) video_name: String,
    pub(super) start_deg: i32,
    pub(super) end_deg: i32,
    pub(super) step_text: String,
    pub(super) axes: [bool; 4],
    pub(super) overlay: [bool; 5],
}

/// Whether the HDR map the job names is where it says, as the last look found it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum HdrFile {
    /// There, or not looked at yet.
    #[default]
    Present,
    /// Not there.
    Missing,
}

/// Everything the open dialog remembers about the job it edits.
pub(super) struct Seed {
    pub(super) id: i64,
    pub(super) generation: u64,
    /// The state and finished frames the dialog was seeded with.
    pub(super) expected: ExpectedRow,
    pub(super) state: JobState,
    /// The job as it was loaded.
    pub(super) job: RenderJobFile,
    /// The dialog's values at seeding.
    pub(super) controls: Controls,
    /// The material list the combo shows.
    pub(super) materials: Vec<String>,
    /// The material index the pending change was resolved for.
    pub(super) material_index: i32,
    /// The material fields of a chosen material, as the resolver made them.
    pub(super) material_edit: Option<JobEdit>,
    /// The line under the material row.
    pub(super) material_note: String,
    /// The place of a located HDR map.
    pub(super) hdr_path: Option<PathBuf>,
    /// What the look at the job's own HDR map found when the dialog opened.
    pub(super) hdr_file: HdrFile,
    /// Which check of a picked map is the newest.
    pub(super) hdr_question: Question,
    /// A picked map is being checked.
    pub(super) hdr_checking: bool,
    /// A save of this dialog is out on the worker.
    pub(super) saving: bool,
    /// The tilt curves measured for the chosen material, and the sweep that runs.
    pub(super) curves: CurveState,
    /// The chosen material could not be resolved: Save stays off.
    pub(super) material_blocked: bool,
    /// A sentence about the last action (a refused HDR file, a failed material).
    pub(super) message: String,
    /// Set when the row changed under the dialog: the sentence shown in place of saving.
    pub(super) refused: Option<String>,
    /// The long-run confirmation the last save press armed: which action and for which
    /// settings. Dropped when the settings change, when the other action is pressed and when
    /// the confirmed save attempt ends without saving.
    pub(super) armed_long_run: Option<Armed>,
}

impl Seed {
    /// The seed of job `id` as read from the list.
    pub(super) fn new(
        id: i64,
        expected: ExpectedRow,
        state: JobState,
        job: RenderJobFile,
        materials: Vec<String>,
    ) -> Self {
        let controls = controls_of(&job, &materials);
        Self {
            id,
            generation: NEXT_DIALOG_GENERATION.fetch_add(1, Ordering::Relaxed),
            expected,
            state,
            job,
            material_index: controls.material_index,
            controls,
            materials,
            material_edit: None,
            material_note: String::new(),
            hdr_path: None,
            hdr_file: HdrFile::default(),
            hdr_question: Question::default(),
            hdr_checking: false,
            saving: false,
            curves: CurveState::default(),
            material_blocked: false,
            message: String::new(),
            refused: None,
            armed_long_run: None,
        }
    }

    /// Takes the answer of the one look at the job's HDR map; a lost look is said.
    pub(super) fn note_hdr_file(&mut self, answer: Result<bool, Lost>) {
        match answer {
            Ok(true) => self.hdr_file = HdrFile::Present,
            Ok(false) => self.hdr_file = HdrFile::Missing,
            Err(lost) => self.message = lost.sentence("The HDR map could not be checked"),
        }
    }

    /// Whether the job is a tilt video.
    pub(super) const fn is_video(&self) -> bool {
        matches!(self.job.kind, JobKind::TiltVideo(_))
    }
}

fn to_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The slider exponent nearest to `samples`, inside the export range.
fn exponent_for(samples: u32) -> u32 {
    let samples = samples.max(1);
    let low = samples.ilog2();
    let low_value = 1_u64 << low;
    let nearest = if u64::from(samples) - low_value <= low_value * 2 - u64::from(samples) {
        low
    } else {
        low + 1
    };
    clamp_exponent(nearest, EXPORT_SAMPLES_EXPONENT_RANGE)
}

/// Whether a job's own value that is off its slider's ladder is still the one the job keeps: it
/// is kept until the person picks a step (`picked`), whichever step that is.
const fn custom_count_kept(on_ladder: bool, picked: bool) -> bool {
    !on_ladder && !picked
}

/// Whether the picked step replaces the job's own off-ladder value, though the step is the one
/// the slider or pills already showed.
const fn replaces_custom_count(on_ladder: bool, picked: bool) -> bool {
    !on_ladder && picked
}

/// Whether the job's samples sit on the slider (a power of two inside the export range).
fn samples_on_ladder(samples: u32) -> bool {
    samples.is_power_of_two()
        && (1_u32 << EXPORT_SAMPLES_EXPONENT_RANGE.0..=1_u32 << EXPORT_SAMPLES_EXPONENT_RANGE.1)
            .contains(&samples)
}

/// The whole degrees a dialog field shows for `value` (rounded half away from zero; 0 for a
/// value that is not finite, the nearest bound for one that does not fit).
pub(super) fn whole_degrees(value: f64) -> i32 {
    if value.is_finite() {
        pleochroma::cast::f64_to_i32(value.round())
    } else {
        0
    }
}

/// The dialog's Transfer pick for `choice`: 0 Full Data, 1 Final Picture Only.
pub(super) const fn transfer_index_of(choice: TransferChoice) -> i32 {
    match choice {
        TransferChoice::FullData => 0,
        TransferChoice::FinalPicture => 1,
    }
}

/// The transfer a dialog pick stands for (the inverse of [`transfer_index_of`]); any pick
/// other than 1 is Full Data.
pub(super) const fn transfer_choice_of(index: i32) -> TransferChoice {
    if index == 1 {
        TransferChoice::FinalPicture
    } else {
        TransferChoice::FullData
    }
}

/// The dialog's values for `job`.
pub(super) fn controls_of(job: &RenderJobFile, materials: &[String]) -> Controls {
    let (width, height) = (job.scene.width, job.scene.height);
    let size_preset = still_size_preset((width, height));
    let output = Path::new(&job.output);
    let folder = output
        .parent()
        .map_or_default(|parent| parent.to_string_lossy().into_owned());
    let own_name = output
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let mut controls = Controls {
        compute_index: match job.compute.target {
            ComputeChoice::Local => 0,
            ComputeChoice::Remote => 1,
            ComputeChoice::Both => 2,
        },
        transfer_index: transfer_index_of(job.compute.transfer),
        size_preset,
        custom_width: to_i32(width),
        custom_height: to_i32(height),
        sample_exponent: to_i32(exponent_for(job.samples_per_pixel())),
        picked: PickedSteps::default(),
        bounce_index: i32::try_from(bounce_index(job.scene.max_bounces)).unwrap_or(0),
        color_space_index: match job.color_space() {
            JobColorSpace::Srgb => 0,
            JobColorSpace::DisplayP3 => 1,
            JobColorSpace::Rec2020 => 2,
        },
        ray_taps_index: AA_TAP_CHOICES
            .iter()
            .position(|taps| *taps == job.engine.ray.aa_taps)
            .and_then(|at| i32::try_from(at).ok())
            .unwrap_or(0),
        ray_fire: job.engine.ray.fire,
        output_folder: folder,
        file_name: own_name,
        label: job.label.clone(),
        material_index: materials
            .iter()
            .position(|name| *name == job.scene.material.name)
            .and_then(|at| i32::try_from(at).ok())
            .unwrap_or(0),
        fps_index: 1,
        keep_frames: false,
        video_name: String::new(),
        start_deg: 0,
        end_deg: 0,
        step_text: "1".to_owned(),
        axes: [false; 4],
        overlay: [false; 5],
    };
    if let JobKind::TiltVideo(video) = &job.kind {
        // A rate that no pill names selects none.
        controls.fps_index = match video.fps {
            24 => 0,
            30 => 1,
            60 => 2,
            _ => -1,
        };
        controls.keep_frames = video.keep_frames;
        controls.video_name.clone_from(&video.video_name);
        controls.start_deg = whole_degrees(video.start_deg);
        controls.end_deg = whole_degrees(video.end_deg);
        controls.step_text = params::step_text(video.step_deg);
        for axis in video.axes_iter() {
            if let Some(slot) = controls.axes.get_mut(axis as usize) {
                *slot = true;
            }
        }
        controls.overlay = video.overlay.flags();
    }
    controls
}

/// The dialog's current values.
pub(super) fn read_controls(ui: &MainWindow) -> Controls {
    let m = ui.global::<JobEditModel>();
    Controls {
        compute_index: m.get_compute_index(),
        transfer_index: m.get_transfer_index(),
        size_preset: m.get_size_preset(),
        custom_width: m.get_custom_width(),
        custom_height: m.get_custom_height(),
        sample_exponent: m.get_sample_exponent(),
        picked: PickedSteps {
            samples: m.get_samples_picked(),
            bounces: m.get_bounces_picked(),
        },
        bounce_index: m.get_bounce_index(),
        color_space_index: m.get_color_space_index(),
        ray_taps_index: m.get_ray_taps_index(),
        ray_fire: m.get_ray_fire(),
        output_folder: m.get_output_folder().to_string(),
        file_name: m.get_file_name().to_string(),
        label: m.get_label().to_string(),
        material_index: m.get_material_index(),
        fps_index: m.get_fps_index(),
        keep_frames: m.get_keep_frames(),
        video_name: m.get_video_name().to_string(),
        start_deg: m.get_start_deg(),
        end_deg: m.get_end_deg(),
        step_text: m.get_step_text().to_string(),
        axes: [
            m.get_axis_0(),
            m.get_axis_1(),
            m.get_axis_2(),
            m.get_axis_3(),
        ],
        overlay: [
            m.get_overlay_brilliance(),
            m.get_overlay_windowing(),
            m.get_overlay_extinction(),
            m.get_overlay_tilt_brilliance(),
            m.get_overlay_angle(),
        ],
    }
}

/// Writes `c` into the dialog's controls.
pub(super) fn write_controls(ui: &MainWindow, c: &Controls) {
    let m = ui.global::<JobEditModel>();
    m.set_compute_index(c.compute_index);
    m.set_transfer_index(c.transfer_index);
    m.set_size_preset(c.size_preset);
    m.set_custom_width(c.custom_width);
    m.set_custom_height(c.custom_height);
    m.set_sample_exponent(c.sample_exponent);
    m.set_samples_picked(c.picked.samples);
    m.set_bounces_picked(c.picked.bounces);
    m.set_bounce_index(c.bounce_index);
    m.set_color_space_index(c.color_space_index);
    m.set_ray_taps_index(c.ray_taps_index);
    m.set_ray_fire(c.ray_fire);
    m.set_output_folder(c.output_folder.as_str().into());
    m.set_file_name(c.file_name.as_str().into());
    m.set_label(c.label.as_str().into());
    m.set_material_index(c.material_index);
    m.set_fps_index(c.fps_index);
    m.set_keep_frames(c.keep_frames);
    m.set_video_name(c.video_name.as_str().into());
    m.set_start_deg(c.start_deg);
    m.set_end_deg(c.end_deg);
    m.set_step_text(c.step_text.as_str().into());
    m.set_axis_0(c.axes[0]);
    m.set_axis_1(c.axes[1]);
    m.set_axis_2(c.axes[2]);
    m.set_axis_3(c.axes[3]);
    m.set_overlay_brilliance(c.overlay[0]);
    m.set_overlay_windowing(c.overlay[1]);
    m.set_overlay_extinction(c.overlay[2]);
    m.set_overlay_tilt_brilliance(c.overlay[3]);
    m.set_overlay_angle(c.overlay[4]);
}

/// Publishes what does not change while the dialog is open: the frame, the material list and
/// the renderer lines.
pub(super) fn publish_static(ui: &MainWindow, seed: &Seed) {
    let m = ui.global::<JobEditModel>();
    m.set_title(format!("Job {}", seed.id).into());
    m.set_is_video(seed.is_video());
    m.set_is_ray(seed.job.engine.is_ray());
    m.set_contribute_local(seed.job.compute.contribute_local);
    m.set_state_word(seed.state.label().into());
    let names: Vec<SharedString> = seed.materials.iter().map(|n| n.as_str().into()).collect();
    m.set_materials(ModelRc::new(VecModel::from(names)));
    m.set_renderer_hint(RENDERER_HINT.into());
    m.set_message("".into());
    m.set_refused(false);
    m.set_measuring_curves(false);
    m.set_requeue_question_open(false);
    m.set_long_run_note("".into());
    m.set_save_needs_confirmation(false);
    m.set_save_as_new_needs_confirmation(false);
}

/// What the compute choice means for the job while no coordinator is set up; empty with one.
pub(super) const fn remote_note(compute_index: i32, configured: bool) -> &'static str {
    match (configured, compute_index) {
        (true, _) => "",
        (false, 0) => SET_UP_COORDINATOR,
        (false, 1) => {
            "No coordinator is set up, so this job fails when it runs. Set one up in File > Remote Rendering..., or choose Local Only."
        }
        (false, _) => "No coordinator is set up, so this computer renders the job alone.",
    }
}

/// The samples per pixel of the tap pill at `taps_index`; 1 for an index off the table.
pub(super) fn ray_samples_of(taps_index: i32) -> i32 {
    usize::try_from(taps_index)
        .ok()
        .and_then(|at| AA_TAP_CHOICES.get(at))
        .map_or(1, |taps| i32::from(*taps))
}

/// The line about the job's HDR map `name`, `located` anew or `missing`; "" for a job without
/// a map.
pub(super) fn hdr_line(name: Option<&str>, missing: bool, located: Option<&Path>) -> String {
    match (name, missing, located) {
        (Some(name), true, _) => format!("The HDR map {name} is missing."),
        (Some(_), false, Some(path)) => format!(
            "HDR map: {}",
            path.file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned())
        ),
        (Some(name), false, None) => format!("HDR map: {name}"),
        (None, _, _) => String::new(),
    }
}

/// Publishes the notes that follow the controls: the remote note, the aspect note, the "from
/// job" values, the HDR line, the material note and the frames line.
pub(super) fn publish_notes(
    ui: &MainWindow,
    seed: &Seed,
    now: &Controls,
    availability: RemoteAvailability,
    total_frames: u32,
) {
    let m = ui.global::<JobEditModel>();
    m.set_remote_configured(availability.configured);
    m.set_remote_note(remote_note(now.compute_index, availability.configured).into());

    let (w, h) = (
        i64::from(seed.job.scene.width),
        i64::from(seed.job.scene.height),
    );
    let custom = (
        u32::try_from(now.custom_width.max(1)).unwrap_or(1),
        u32::try_from(now.custom_height.max(1)).unwrap_or(1),
    );
    let (nw, nh) = still_size(now.size_preset, custom);
    let (nw, nh) = (i64::from(nw), i64::from(nh));
    let framed = matches!(&seed.job.kind, JobKind::Still(still) if !still.preset_label.is_empty());
    m.set_aspect_note(if framed && w * nh != h * nw {
        ASPECT_NOTE.into()
    } else {
        "".into()
    });

    let samples = seed.job.samples_per_pixel();
    let samples_from_job = custom_count_kept(samples_on_ladder(samples), now.picked.samples);
    m.set_samples_from_job(samples_from_job);
    m.set_job_samples(to_i32(samples));
    let bounces = seed.job.scene.max_bounces;
    let bounces_from_job = custom_count_kept(BOUNCE_LADDER.contains(&bounces), now.picked.bounces);
    m.set_bounces_from_job(bounces_from_job);
    m.set_job_bounces(to_i32(bounces));
    m.set_ray_samples(ray_samples_of(now.ray_taps_index));

    let hdr_name = seed.job.hdr.as_ref().and_then(|hdr| {
        Path::new(&hdr.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    });
    let missing = seed.hdr_file == HdrFile::Missing && seed.hdr_path.is_none();
    m.set_hdr_missing(missing);
    m.set_hdr_text(hdr_line(hdr_name.as_deref(), missing, seed.hdr_path.as_deref()).into());
    m.set_material_note(seed.material_note.as_str().into());
    m.set_frames_text(if seed.is_video() {
        format!("{total_frames} frames in all").into()
    } else {
        "".into()
    });
    m.set_saves_to(destination(seed, now).into());
}

pub(super) fn size_of(c: &Controls, is_video: bool) -> Result<(u32, u32), String> {
    // A fixed size does not read the custom fields.
    let fixed = usize::try_from(c.size_preset).is_ok_and(|at| at < STILL_SIZES.len());
    let custom = if fixed {
        (0, 0)
    } else {
        (
            u32::try_from(c.custom_width).map_err(|_| "The size must be a positive number.")?,
            u32::try_from(c.custom_height).map_err(|_| "The size must be a positive number.")?,
        )
    };
    let (w, h) = still_size(c.size_preset, custom);
    // A video needs an even size.
    let (w, h) = if is_video { (w & !1, h & !1) } else { (w, h) };
    // The direct export's verdict, so the editor and the export agree on what is too small or big.
    crate::settings::model::output_size_problem(w, h, is_video).map_or(Ok((w, h)), Err)
}

/// The axes in play order after the checkboxes changed: the kept ones in their old order, then
/// the new ones in ascending order.
fn axes_of(now: &Controls, job: &RenderJobFile) -> Vec<u32> {
    let old: Vec<u32> = job
        .video()
        .map_or_default(|video| video.axes_iter().collect());
    let on = |axis: u32| now.axes.get(axis as usize).copied().unwrap_or(false);
    let mut axes: Vec<u32> = old.iter().copied().filter(|axis| on(*axis)).collect();
    for axis in 0..4_u32 {
        if on(axis) && !axes.contains(&axis) {
            axes.push(axis);
        }
    }
    axes
}

/// The axes the video has after the edit.
pub(super) fn effective_axes(seed: &Seed, now: &Controls) -> Vec<u32> {
    if now.axes == seed.controls.axes {
        seed.job
            .video()
            .map_or_default(|video| video.axes_iter().collect())
    } else {
        axes_of(now, &seed.job)
    }
}

/// The edit the dialog describes: only the fields the person moved. An output that changed is
/// returned as asked for, not yet reserved.
///
/// # Errors
///
/// A sentence for a value that cannot be a job setting.
pub(super) fn edit_from_controls(seed: &Seed, now: &Controls) -> Result<JobEdit, String> {
    let s = &seed.controls;
    let job = &seed.job;
    let is_video = seed.is_video();
    let is_ray = job.engine.is_ray();
    let mut edit = JobEdit::default();
    if now.compute_index != s.compute_index {
        edit.target = Some(match now.compute_index {
            0 => ComputeChoice::Local,
            1 => ComputeChoice::Remote,
            _ => ComputeChoice::Both,
        });
    }
    if now.transfer_index != s.transfer_index {
        edit.transfer = Some(transfer_choice_of(now.transfer_index));
    }
    if (now.size_preset, now.custom_width, now.custom_height)
        != (s.size_preset, s.custom_width, s.custom_height)
    {
        edit.size = Some(size_of(now, is_video)?);
    }
    if !is_ray
        && (now.sample_exponent != s.sample_exponent
            || replaces_custom_count(
                samples_on_ladder(job.samples_per_pixel()),
                now.picked.samples,
            ))
    {
        let exponent = clamp_exponent(
            u32::try_from(now.sample_exponent).unwrap_or(0),
            EXPORT_SAMPLES_EXPONENT_RANGE,
        );
        edit.samples_per_pixel = Some(1_u32 << exponent);
    }
    if now.bounce_index != s.bounce_index
        || replaces_custom_count(
            BOUNCE_LADDER.contains(&job.scene.max_bounces),
            now.picked.bounces,
        )
    {
        edit.max_bounces = Some(nearest_bounce_cap(now.bounce_index));
    }
    if now.color_space_index != s.color_space_index {
        edit.color_space = Some(match now.color_space_index {
            1 => JobColorSpace::DisplayP3,
            2 => JobColorSpace::Rec2020,
            _ => JobColorSpace::Srgb,
        });
    }
    if is_ray {
        if now.ray_taps_index != s.ray_taps_index {
            edit.ray_taps = usize::try_from(now.ray_taps_index)
                .ok()
                .and_then(|at| AA_TAP_CHOICES.get(at))
                .map(|taps| u32::from(*taps));
        }
        if now.ray_fire != s.ray_fire {
            edit.ray_fire = Some(now.ray_fire);
        }
    }
    if now.label != s.label {
        edit.label = Some(now.label.trim().to_string());
    }
    edit_output(seed, now, &mut edit)?;
    if is_video {
        edit_video(seed, now, &mut edit)?;
    }
    if let Some(material) = &seed.material_edit {
        edit.material.clone_from(&material.material);
        edit.effects_material_inclusions
            .clone_from(&material.effects_material_inclusions);
        edit.fluorescence.clone_from(&material.fluorescence);
    }
    edit.hdr_path.clone_from(&seed.hdr_path);
    if edit.needs_curves(&seed.job) {
        edit.curves = seed.curves.for_axes(&effective_axes(seed, now));
        if edit.curves.is_some() {
            edit.curves_model = FIGURE_MODEL_VERSION;
        }
    }
    Ok(edit)
}

fn edit_output(seed: &Seed, now: &Controls, edit: &mut JobEdit) -> Result<(), String> {
    if seed.is_video() && now.video_name != seed.controls.video_name {
        edit.video_name = Some(typed_name(&now.video_name, JobKindTag::TiltVideo)?);
    }
    if output_changed(seed, now) {
        edit.output = Some(wanted_output(seed, now)?);
    }
    Ok(())
}

fn edit_video(seed: &Seed, now: &Controls, edit: &mut JobEdit) -> Result<(), String> {
    let s = &seed.controls;
    if now.fps_index != s.fps_index {
        edit.fps = Some(resolve_fps(now.fps_index));
    }
    if now.keep_frames != s.keep_frames {
        edit.keep_frames = Some(now.keep_frames);
    }
    let same_step = params::same_step(&now.step_text, &s.step_text);
    if (now.start_deg, now.end_deg) != (s.start_deg, s.end_deg) || !same_step {
        // Another spelling of the stored step keeps the stored value, to the last bit.
        let step = match seed.job.video() {
            Some(video) if same_step => video.step_deg,
            _ => params::step_of_text(&now.step_text)?.degrees(),
        };
        // An angle whose field did not move keeps the stored value, which the whole degrees of
        // the field may not hold.
        let stored = seed.job.video();
        let start = stored
            .filter(|_| now.start_deg == s.start_deg)
            .map_or_else(|| f64::from(now.start_deg), |video| video.start_deg);
        let end = stored
            .filter(|_| now.end_deg == s.end_deg)
            .map_or_else(|| f64::from(now.end_deg), |video| video.end_deg);
        edit.sweep = Some((start, end, step));
    }
    if now.axes != s.axes {
        let axes = axes_of(now, &seed.job);
        if axes.is_empty() {
            return Err("Choose at least one tilt axis.".to_string());
        }
        edit.axes = Some(axes);
    }
    if now.overlay != s.overlay {
        edit.overlay = Some(OverlaySelection::from_flags(now.overlay));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// Whether `refusal` is only about a step that is still being typed: nothing red is shown for it.
/// `held`: the step field has the keyboard.
pub(super) fn step_pending(now: &Controls, held: bool, refusal: Option<&str>) -> bool {
    held && params::step_unfinished(&now.step_text)
        && refusal
            .is_some_and(|said| params::step_of_text(&now.step_text).err().as_deref() == Some(said))
}
