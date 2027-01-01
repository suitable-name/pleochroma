//! Tests of the render queue: the Jobs window's rows, the controller's decisions, the script
//! folder and the "Add to Queue" helpers.
//!
//! Only the test of the script facts needs a window, and none needs a graphics card. Some tests
//! open an in-memory library or a temp folder.

use super::{
    capture_video::{VideoFacts, video_label, video_summary},
    execute::{ExecContext, execute_job},
    rows::{FactsMap, JobFacts, queue_view},
    script_export::{BundleOptions, build_bundle, bundle_folder_name, write_bundle},
};
use crate::settings::LocalComputeTarget;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::LightingPreset},
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_net::{
    SceneState,
    messages::{content_hash, hash_hex},
    scene::{HdrEnvironment, SceneEnvironment},
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobColorSpace, JobKind, JobOutcome, JobProgress, JobSink,
    LocalEngines, RenderJobFile, StillJob, TiltVideoJob, TransferChoice, codec,
    job::{DesignInfo, HdrSource, JobCompute, OverlaySelection},
    rows::{LiveProgress, RowFlag, RowView},
    script::{RemoteArgs, ScriptFlavor},
    state::INTERRUPTED_NOTE,
};
use pleochroma_vault::{
    db::sqlite::{RenderJobKind, RenderJobState},
    model::render_job::RenderJobMeta,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

// ---- Fixtures --------------------------------------------------------------------------

fn meta(
    id: i64,
    kind: RenderJobKind,
    state: RenderJobState,
    done: u32,
    total: u32,
) -> RenderJobMeta {
    RenderJobMeta {
        job_id: id,
        position: id,
        kind,
        label: format!("Job {id}"),
        summary: "A summary".to_string(),
        state,
        frames_done: done,
        frames_total: total,
        output_path: "/out/gem.png".to_string(),
        result_path: None,
        error_text: None,
        created_at: 1,
        updated_at: 1,
        started_at: None,
        finished_at: None,
        revision: 0,
    }
}

fn still(id: i64, state: RenderJobState) -> RenderJobMeta {
    meta(id, RenderJobKind::Still, state, 0, 1)
}

fn video(id: i64, state: RenderJobState, done: u32) -> RenderJobMeta {
    meta(id, RenderJobKind::TiltVideo, state, done, 181)
}

fn progress(done: u32, total: u32, fraction: f32, eta: Option<f64>) -> JobProgress {
    JobProgress {
        frames_done: done,
        frames_total: total,
        fraction,
        eta_secs: eta,
        stage: None,
        note: None,
    }
}

/// The buttons of a row as a word list, in the window's order.
fn buttons(row: &RowView) -> Vec<&'static str> {
    [
        (RowFlag::CanRunNext, "run_next"),
        (RowFlag::CanMoveUp, "up"),
        (RowFlag::CanMoveDown, "down"),
        (RowFlag::CanPause, "pause"),
        (RowFlag::CanResume, "resume"),
        (RowFlag::CanRestart, "restart"),
        (RowFlag::CanCancel, "cancel"),
        (RowFlag::CanShow, "show"),
        (RowFlag::CanDelete, "delete"),
    ]
    .into_iter()
    .filter_map(|(flag, word)| row.has(flag).then_some(word))
    .collect()
}

/// The window's row of `meta` when it is the only job (so neither Up nor Down shows), with
/// the progress of its render and the facts the controller read of it.
fn lone_row(meta: &RenderJobMeta, live: Option<&JobProgress>, facts: Option<JobFacts>) -> RowView {
    let live = live.map(|progress| LiveProgress {
        job_id: meta.job_id,
        progress: progress.clone(),
    });
    let facts: FactsMap = facts
        .map(|facts| (meta.job_id, facts))
        .into_iter()
        .collect();
    let mut view = queue_view(std::slice::from_ref(meta), false, live.as_ref(), &facts);
    view.rows.remove(0)
}

/// [`lone_row`] of a job whose facts are not read yet.
fn single(meta: &RenderJobMeta, live: Option<&JobProgress>) -> RowView {
    lone_row(meta, live, None)
}

// ---- Rows --------------------------------------------------------------------------

#[test]
fn a_waiting_still_row() {
    let row = single(&still(7, RenderJobState::Queued), None);
    assert_eq!(row.id, 7);
    assert_eq!(row.label, "Job 7");
    assert_eq!(row.kind_text, "Still Image");
    assert_eq!("queued", row.state_word);
    assert_eq!(row.state_text, "Queued");
    assert_eq!(row.summary, "A summary");
    assert_eq!(row.progress_text, "Waiting");
    assert_eq!(row.progress, -1.0);
    assert_eq!(row.error_text, "");
    assert_eq!(buttons(&row), ["run_next", "pause", "cancel", "delete"]);
}

#[test]
fn a_running_still_row_shows_percent_and_time_left() {
    let live = progress(0, 1, 0.42, Some(190.0));
    let row = single(&still(1, RenderJobState::Running), Some(&live));
    assert_eq!(row.state_text, "Running");
    assert_eq!(row.progress_text, "42% \u{b7} about 3 min left");
    assert_eq!(row.progress, 0.42);
    assert_eq!(buttons(&row), ["pause", "cancel"]);

    let no_estimate = progress(0, 1, 0.42, None);
    assert_eq!(
        single(&still(1, RenderJobState::Running), Some(&no_estimate)).progress_text,
        "42%"
    );
    let starting = single(&still(1, RenderJobState::Running), None);
    assert_eq!(starting.progress_text, "Starting");
    assert_eq!(starting.progress, 0.0);
}

#[test]
fn a_paused_still_starts_again_from_the_beginning() {
    let row = single(&still(1, RenderJobState::Paused), None);
    assert_eq!(
        row.progress_text,
        "Paused \u{b7} starts again from the beginning"
    );
    assert_eq!(row.progress, -1.0);
    assert_eq!(
        buttons(&row),
        ["run_next", "resume", "restart", "cancel", "delete"]
    );

    let mut interrupted = still(1, RenderJobState::Paused);
    interrupted.error_text = Some(INTERRUPTED_NOTE.to_string());
    assert_eq!(
        single(&interrupted, None).progress_text,
        format!("Paused \u{b7} starts again from the beginning \u{b7} {INTERRUPTED_NOTE}")
    );
    assert_eq!(single(&interrupted, None).error_text, "");
}

#[test]
fn a_done_still_names_its_file_and_can_be_shown() {
    let mut done = still(1, RenderJobState::Done);
    done.result_path = Some("/out/gem (2).png".to_string());
    let row = single(&done, None);
    assert_eq!(row.progress_text, "Saved: gem (2).png");
    assert_eq!(row.progress, 1.0);
    assert!(row.has(RowFlag::CanShow));
    assert_eq!(buttons(&row), ["restart", "show", "delete"]);

    // Without a recorded result there is nothing to show.
    assert!(!single(&still(1, RenderJobState::Done), None).has(RowFlag::CanShow));
}

#[test]
fn a_failed_row_carries_the_error_in_red_text() {
    let mut failed = still(1, RenderJobState::Failed);
    failed.error_text = Some("The HDR map is missing.".to_string());
    let row = single(&failed, None);
    assert_eq!(row.state_text, "Failed");
    assert_eq!(row.error_text, "The HDR map is missing.");
    assert_eq!(row.progress_text, "");
    assert_eq!(buttons(&row), ["run_next", "resume", "restart", "delete"]);

    let no_text = single(&still(1, RenderJobState::Failed), None);
    assert_eq!(no_text.error_text, "The job failed.");
}

#[test]
fn a_cancelled_row_can_only_be_restarted_or_deleted() {
    let row = single(&still(1, RenderJobState::Cancelled), None);
    assert_eq!(row.progress_text, "Cancelled");
    assert_eq!(row.progress, -1.0);
    assert_eq!(buttons(&row), ["restart", "delete"]);
}

#[test]
fn tilt_video_rows_speak_in_frames() {
    let live = progress(36, 181, 0.2, Some(720.0));
    let running = single(&video(1, RenderJobState::Running, 36), Some(&live));
    assert_eq!(running.kind_text, "Tilt Video");
    assert_eq!(
        running.progress_text,
        "Frame 37 of 181 \u{b7} about 12 min left"
    );
    assert_eq!(running.progress, 0.2);
    assert_eq!(
        single(&video(1, RenderJobState::Running, 0), None).progress_text,
        "Frame 1 of 181"
    );

    let waiting_fresh = single(&video(1, RenderJobState::Queued, 0), None);
    assert_eq!(waiting_fresh.progress_text, "Waiting");
    assert_eq!(waiting_fresh.progress, -1.0);
    let waiting_partway = single(&video(1, RenderJobState::Queued, 36), None);
    assert_eq!(
        waiting_partway.progress_text,
        "Waiting \u{b7} 36 of 181 frames done"
    );
    assert_eq!(waiting_partway.progress, 36.0_f32 / 181.0_f32);

    let paused = single(&video(1, RenderJobState::Paused, 36), None);
    assert_eq!(paused.progress_text, "Paused at frame 37 of 181");
    assert_eq!(paused.progress, 36.0_f32 / 181.0_f32);
    assert_eq!(
        single(&video(1, RenderJobState::Paused, 0), None).progress_text,
        "Paused at frame 1 of 181"
    );

    let mut failed = video(1, RenderJobState::Failed, 5);
    failed.error_text = Some("A frame failed.".to_string());
    let failed = single(&failed, None);
    assert_eq!(failed.progress_text, "5 of 181 frames done");
    assert_eq!(failed.error_text, "A frame failed.");

    let mut done = video(1, RenderJobState::Done, 181);
    done.result_path = Some("/out/video/tilt.mp4".to_string());
    assert_eq!(single(&done, None).progress_text, "Saved: tilt.mp4");
}

#[test]
fn only_the_first_row_hides_up_and_only_the_last_hides_down() {
    let metas = [
        still(1, RenderJobState::Queued),
        still(2, RenderJobState::Queued),
        still(3, RenderJobState::Queued),
    ];
    let rows = queue_view(&metas, false, None, &FactsMap::new()).rows;
    let [first, middle, last] = rows.as_slice() else {
        panic!("three jobs give three rows, got {rows:?}");
    };
    let arrows = |row: &RowView| (row.has(RowFlag::CanMoveUp), row.has(RowFlag::CanMoveDown));
    assert_eq!(arrows(first), (false, true));
    assert_eq!(arrows(middle), (true, true));
    assert_eq!(arrows(last), (true, false));
}

#[test]
fn the_rows_carry_the_ids_of_their_jobs_in_the_order_of_the_list() {
    let metas = [
        still(5, RenderJobState::Queued),
        still(3, RenderJobState::Queued),
        still(9, RenderJobState::Queued),
    ];
    let rows = queue_view(&metas, false, None, &FactsMap::new()).rows;
    let ids: Vec<i32> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, [5, 3, 9]);
    assert!(!rows[0].has(RowFlag::CanMoveUp));
    assert!(!rows[2].has(RowFlag::CanMoveDown));
}

// ---- The chip and the queue line: the child file `ui_tests/chip_tests.rs` --------------------

mod chip_tests;

// ---- The controller's decisions: the child file `ui_tests/controller_tests.rs` ---------------

mod controller_tests;

// ---- The script folder ----------------------------------------------------------

const TOKEN_A: &str = "9f2c4a7d1e0b48c3a65d2f71c8e4b903";
const TOKEN_B: &str = "1a2b3c4d5e6f47a8b9c0d1e2f3a4b5c6";

fn scene(hash: Option<[u8; 32]>) -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 64,
        height: 48,
        yaw: 0.4,
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: hash.map_or(SceneEnvironment::Studio, |content_hash| {
            SceneEnvironment::Hdr(HdrEnvironment {
                content_hash,
                width: 64,
                height: 32,
            })
        }),
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    }
}

fn file(
    token: &str,
    label: &str,
    output: &str,
    hdr: Option<(&str, [u8; 32])>,
    kind: JobKind,
) -> RenderJobFile {
    RenderJobFile {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        zoning: None,
        format: 1,
        token: token.to_string(),
        label: label.to_string(),
        created_at: 1_791_302_580,
        design: DesignInfo::default(),
        scene: scene(hdr.map(|(_, hash)| hash)),
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr: hdr.map(|(path, hash)| HdrSource {
            path: path.to_string(),
            sha256_hex: hash_hex(&hash),
        }),
        compute: JobCompute {
            target: ComputeChoice::Local,
            transfer: TransferChoice::FullData,
            contribute_local: false,
        },
        output: output.to_string(),
        kind,
    }
}

fn still_kind() -> JobKind {
    JobKind::Still(StillJob {
        samples_per_pixel: 8,
        color_space: JobColorSpace::Srgb,
        preset_label: String::new(),
        accel: pleochroma::renderer::accel::RenderAccel::default(),
    })
}

fn video_kind() -> JobKind {
    JobKind::TiltVideo(TiltVideoJob {
        axis_index: 1,
        more_axes: Vec::new(),
        start_deg: -90.0,
        end_deg: 90.0,
        step_deg: 1.0,
        total_frames: 181,
        fps: 30,
        samples_per_pixel: 8,
        color_space: JobColorSpace::Srgb,
        overlay: OverlaySelection::default(),
        curves: None,
        more_curves: Vec::new(),
        curves_model: pleochroma_render_jobs::job::TILT_CURVES_FIGURE_MODEL,
        keep_frames: false,
        video_name: "round".to_string(),
        accel: pleochroma::renderer::accel::RenderAccel::default(),
        keep_path_cache: false,
    })
}

fn options(outputs_beside: bool, flavors: Vec<ScriptFlavor>) -> BundleOptions {
    BundleOptions {
        flavors,
        engines: LocalEngines::Cpu,
        remote: Some(RemoteArgs {
            address: "render-box.local:7878".to_string(),
            cert_dir: "/certs".to_string(),
            remote_only: false,
        }),
        outputs_beside,
        header_note: "Exported 2026-10-06 14:03 by Pleochroma Cut 0.0.0.".to_string(),
    }
}

/// A still and a video that share one HDR map.
fn two_jobs(hash: [u8; 32]) -> Vec<RenderJobFile> {
    let hdr = Some(("/hdr/studio.hdr", hash));
    vec![
        file(
            TOKEN_A,
            "Round still",
            "/renders/gem.png",
            hdr,
            still_kind(),
        ),
        file(
            TOKEN_B,
            "Round video",
            "/renders/frames-45",
            hdr,
            video_kind(),
        ),
    ]
}

fn text_of<'a>(bundle: &'a super::script_export::Bundle, relative: &str) -> &'a [u8] {
    // `Path` equality ignores the separator, so `jobs/x` finds `jobs\x` on Windows.
    &bundle
        .files
        .iter()
        .find(|(path, _)| path == Path::new(relative))
        .unwrap_or_else(|| panic!("{relative} is not in the bundle"))
        .1
}

// ---- Optical diagnostics in job files ----------------------------------------------------

/// Ignores everything the executor reports.
struct NullSink;

impl JobSink for NullSink {
    fn progress(&mut self, _progress: &JobProgress) {}

    fn frame_finished(&mut self, _frames_done: u32, _frames_total: u32) {}
}

fn diagnostics_style() -> OpticalPresentation {
    OpticalPresentation {
        layers: [true, false, true, true],
        opacity: 0.6,
        map_mode: true,
        high_contrast: true,
        scintillation: true,
    }
}

/// A job file asks for diagnostics under ASET: the executor refuses it as an input problem
/// before it renders anything, and leaves nothing in the folder of its output.
#[test]
fn a_diagnostic_job_under_aset_fails_as_input_before_any_render() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = dir.path().join("out").join("gem.png");
    let output = out.to_str().expect("a UTF-8 temp path");
    let mut job = file(TOKEN_A, "ASET", output, None, still_kind());
    job.scene.lighting_preset = LightingPreset::Aset;
    job.optical_diagnostics = Some(super::convert::job_diagnostics(diagnostics_style()));
    let ctx = ExecContext {
        base_dir: dir.path().to_path_buf(),
        local_compute: LocalComputeTarget::Cpu,
        worker: None,
        compute_override: None,
        transfer_override: None,
        contribute_local_override: None,
        output_override: None,
        restart_frames: false,
    };
    let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut NullSink);
    let JobOutcome::Failed { kind, message, .. } = outcome else {
        panic!("the job must fail, got {outcome:?}");
    };
    assert_eq!(kind, FailureKind::Input);
    assert!(message.contains("ASET"), "{message}");
    let entries = std::fs::read_dir(dir.path()).expect("the temp folder");
    assert_eq!(entries.count(), 0);

    // The same job without the diagnostics renders into that folder.
    job.optical_diagnostics = None;
    let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut NullSink);
    assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
    assert!(out.exists());
}

/// The presentation a job file freezes comes back unchanged, and the model version the file
/// crate accepts is the one the renderer writes.
#[test]
fn diagnostic_presentation_survives_the_job_file() {
    assert_eq!(
        pleochroma::color::metrics::OPTICAL_MODEL_VERSION,
        pleochroma_render_jobs::job::SUPPORTED_OPTICAL_MODEL_VERSION
    );
    let style = diagnostics_style();
    let mut job = file(
        TOKEN_A,
        "Diagnostics",
        "/renders/gem.png",
        None,
        still_kind(),
    );
    job.optical_diagnostics = Some(super::convert::job_diagnostics(style));
    let text = codec::to_text(&job).expect("the job encodes");
    let back = codec::from_text(&text).expect("the job decodes");
    assert!(back.validate().is_ok());
    let frozen = back.optical_diagnostics.expect("the options are kept");
    assert_eq!(super::convert::diagnostic_presentation(frozen), style);
}

/// The figure model the job crate demands of tilt curves is the figures' own.
#[test]
fn the_jobs_curve_model_is_the_figure_model() {
    assert_eq!(
        pleochroma_render_jobs::job::TILT_CURVES_FIGURE_MODEL,
        pleochroma::color::metrics::FIGURE_MODEL_VERSION
    );
}

mod bundle;

// ---- The estimator in job files ----------------------------------------------------------

/// A job records its estimator in its scene only: a branching job writes no key, an exit
/// collection job keeps its estimator through the file, and a file without the key reads as
/// branching, which is what it was rendered with.
#[test]
fn a_job_file_keeps_its_scene_estimator_and_a_keyless_one_reads_branching() {
    use pleochroma::optics::raytracer::Estimator;

    let mut job = file(TOKEN_A, "Estimator", "/renders/gem.png", None, still_kind());
    assert_eq!(job.scene.estimator, Estimator::Branching);
    let text = codec::to_text(&job).expect("the job encodes");
    assert!(!text.contains("\"estimator\""), "{text}");
    let back = codec::from_text(&text).expect("a job without the key decodes");
    assert_eq!(back.scene.estimator, Estimator::Branching);

    job.scene.estimator = Estimator::ExitCollection;
    let text = codec::to_text(&job).expect("the job encodes");
    assert!(text.contains("\"ExitCollection\""), "{text}");
    let back = codec::from_text(&text).expect("the job decodes");
    assert_eq!(back.scene.estimator, Estimator::ExitCollection);
}

/// The scene the app writes into a job records the estimator it is built with (the plain builder
/// asks for the process default).
#[test]
fn the_scene_the_app_writes_into_a_job_records_the_estimator_it_is_built_with() {
    use crate::bridge::{export_thread::SceneSnapshot, render_thread::RenderContext};
    use pleochroma::optics::raytracer::{Estimator, default_estimator};
    use std::sync::Mutex;

    let ctx = Mutex::new(RenderContext::default());
    let snapshot = SceneSnapshot::capture(&ctx).expect("the default material resolves");
    for estimator in [Estimator::Branching, Estimator::ExitCollection] {
        let scene = super::convert::scene_from_snapshot_with(&snapshot, 32, 24, estimator);
        assert_eq!(scene.estimator, estimator);
    }
    let scene = super::convert::scene_from_snapshot(&snapshot, 32, 24);
    assert_eq!(scene.estimator, default_estimator());
}

mod facts_tests;

// ---- The Export Script section -------------------------------------------------

#[test]
fn without_a_coordinator_the_script_renders_here() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        use slint::ComponentHandle as _;

        let ui = crate::MainWindow::new().expect("the window is built");
        let model = ui.global::<crate::RenderJobsModel>();
        let worker = crate::settings::WorkerSettings {
            address: "render-box.local:7878".to_owned(),
            ..crate::settings::WorkerSettings::default()
        };

        super::wiring::publish_script_facts(&ui, 2, Some(&worker));
        model.set_script_target_index(2);
        super::wiring::publish_script_facts(&ui, 2, Some(&worker));
        assert_eq!(model.get_script_remote_label(), "render-box.local:7878");
        assert_eq!(model.get_script_target_index(), 2);
        assert!(model.get_compute_remote_enabled());

        super::wiring::publish_script_facts(&ui, 2, None);
        assert_eq!(model.get_script_remote_label(), "");
        assert_eq!(model.get_script_target_index(), 0);
        assert!(!model.get_compute_remote_enabled());
    });
}
