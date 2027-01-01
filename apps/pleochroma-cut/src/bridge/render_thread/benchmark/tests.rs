//! Tests of the benchmark run loop with a fake renderer session and a counting report sink.

use super::{
    Case, Config, PassNumber, ReportSink, StageRunner, config::HELP, event, new_report, run_cases,
    scene::Scene,
};
use anyhow::Result;
use pleochroma::optics::materials::GemMaterial;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

thread_local! {
    /// The log lines of this thread's benchmark stages, for the tests that read them.
    pub(super) static LINES: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

/// What a save saw: the stages run so far and the case entries in the report.
type SaveRecord = (usize, usize, Value);

struct CountingSink {
    runs: Rc<Cell<usize>>,
    saves: Rc<RefCell<Vec<SaveRecord>>>,
}

impl ReportSink for CountingSink {
    fn save(self, report: &Value) -> Result<()> {
        assert!(report.get("active_stage").is_none());
        let entries = report["cases"].as_array().map_or(0, Vec::len);
        self.saves
            .borrow_mut()
            .push((self.runs.get(), entries, report["status"].clone()));
        Ok(())
    }
}

struct FakeSession {
    runs: Rc<Cell<usize>>,
    fail_at: Option<usize>,
}

impl StageRunner for FakeSession {
    fn run_stage(
        &mut self,
        _config: &Config,
        _case: &Case,
        _material: &GemMaterial,
        _second: bool,
        _id: usize,
    ) -> Result<Value> {
        let run = self.runs.get();
        self.runs.set(run + 1);
        anyhow::ensure!(self.fail_at != Some(run), "fake stage {run} failed");
        Ok(json!({ "first_image_ready_ms": 1.0 }))
    }

    fn drain(&mut self) {}
}

/// Runs `repeats` cases of three stages each through `run_cases`.
fn run(repeats: u32, fail_at: Option<usize>) -> (Result<()>, Vec<SaveRecord>, usize) {
    let config = Config {
        repeats,
        ..Config::default()
    };
    let material = GemMaterial::by_name(&config.material).expect("the default material exists");
    let runs = Rc::new(Cell::new(0));
    let saves = Rc::new(RefCell::new(Vec::new()));
    let sink = CountingSink {
        runs: Rc::clone(&runs),
        saves: Rc::clone(&saves),
    };
    let session_runs = Rc::clone(&runs);
    let outcome = run_cases(
        &config,
        &material,
        new_report(&config, "test"),
        sink,
        move || FakeSession {
            runs: Rc::clone(&session_runs),
            fail_at,
        },
    );
    let recorded = saves.borrow().clone();
    (outcome, recorded, runs.get())
}

/// The run saves the report exactly once, after the last stage, whatever the number of cases;
/// a save moved into the stage loop saves once per stage and fails this test.
#[test]
fn a_run_saves_the_report_once_after_the_last_stage() {
    for repeats in [2_u32, 4] {
        let stages = repeats as usize * 3;
        let (outcome, saves, runs) = run(repeats, None);
        outcome.expect("the fake run succeeds");
        assert_eq!(runs, stages);
        assert_eq!(
            saves,
            vec![(stages, stages, json!("complete"))],
            "{repeats} cases: one save, after every stage, holding every stage"
        );
    }
}

#[test]
fn the_built_in_scenes_need_no_file() {
    for (second, label) in [
        (false, "builtin:round-brilliant"),
        (true, "builtin:emerald"),
    ] {
        let scene = Scene::load(None, second).expect("a built-in scene");
        assert_eq!(scene.label, label);
        assert!(!scene.planes.is_empty(), "{label}");
        assert!(scene.tools.is_empty(), "{label}");
    }
}

#[test]
fn only_the_file_types_of_the_help_text_are_read() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let failure = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "{}").expect("the input is written");
        let error = Scene::load(Some(&path), false)
            .err()
            .expect("no file of this test is a design");
        format!("{error:#}")
    };
    for name in ["x.pleochroma", "x.json"] {
        let error = failure(name);
        assert!(error.contains("expected .asc or .psdd"), "{name}: {error}");
    }
    let error = failure("X.ASC");
    assert!(!error.contains("expected .asc or .psdd"), "{error}");
    assert!(HELP.contains(".asc/.psdd"));
    assert!(!HELP.contains(".pleochroma"));
}

#[test]
fn passes_are_counted_from_zero_and_a_stage_outside_has_no_number() {
    let first = PassNumber::FIRST;
    assert_eq!(
        json!([first, first.next(), first.next().next()]),
        json!([0, 1, 2])
    );
    assert_eq!(
        event(4, Some(first.next()), "trace", None),
        json!({ "case_id": 4, "pass": 1, "stage": "trace", "event": "begin" })
    );
    assert_eq!(
        event(4, None, "drain", Some(1.5)),
        json!({ "case_id": 4, "pass": null, "stage": "drain", "event": "end", "elapsed_ms": 1.5 })
    );

    LINES.with_borrow_mut(Vec::clear);
    let (outcome, _, _) = run(1, None);
    outcome.expect("the fake run succeeds");
    let lines = LINES.with_borrow(Clone::clone);
    let stages: Vec<_> = lines
        .iter()
        .map(|line| (line["stage"].as_str(), line["event"].as_str()))
        .collect();
    assert_eq!(
        stages,
        [
            (Some("session_acquire"), Some("begin")),
            (Some("session_acquire"), Some("end")),
            (Some("drain_background_preparation"), Some("begin")),
            (Some("drain_background_preparation"), Some("end")),
        ]
    );
    assert!(
        lines
            .iter()
            .all(|line| line.get("pass") == Some(&Value::Null))
    );
}

#[cfg(feature = "render-bench")]
mod renderer_tests {
    use super::super::{cancellation::with_deadline, cases, session::Session};
    use super::{Case, Config, GemMaterial, LINES, Scene, Value, json};
    use crate::{
        bridge::render_thread::{context::wake::LoopWake, gpu_backend::GuideDemand},
        settings::model::LocalComputeTarget,
    };
    use glam::Vec3;
    use pleochroma::{
        optics::raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset},
        renderer::engine::{EngineSpec, RayOptions, RenderEngine},
    };
    use std::{
        sync::atomic::{AtomicBool, Ordering},
        time::Instant,
    };

    /// The render bench's frame is lit about its camera. At a tilt of 40 degrees under the
    /// Grading tray and in the Contrast view the frame's axis is `(cos p sin y, sin p, cos p cos y)`;
    /// under the Light Tent and the previews' White Tray it is `+Y`. Fails when the bench keeps the
    /// lighting fixed to the stone.
    #[test]
    fn a_tilted_frame_is_lit_about_its_camera() {
        let (yaw, pitch) = (1.1_f32, std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians());
        let camera = Camera::new(yaw, pitch, 4.0, DEFAULT_FOV_DEG).expect("a valid pose");
        let eye = Vec3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        );
        let scene = Scene {
            label: "sky axis".into(),
            planes: pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant(),
            tools: Vec::new(),
        };
        let material = GemMaterial::diamond();
        let mut session = Session::new();
        for (preset, turns) in [
            (LightingPreset::IsoHemisphere, true),
            (LightingPreset::Aset, true),
            (LightingPreset::LightTent, false),
            (LightingPreset::WhiteTray, false),
        ] {
            session.defaults.lighting_preset = preset;
            let frame = session.frame(&scene, &material, &camera, (1, 0), 4);
            assert_eq!(frame.environment.lighting_preset(), Some(preset));
            let axis = frame.environment.sky_axis();
            if turns {
                assert!(
                    (axis - eye).length() < 1e-6,
                    "{preset:?}: {axis} against {eye}"
                );
            } else {
                assert_eq!(axis, Vec3::Y, "{preset:?}");
            }
        }
    }

    /// The raised flag is followed by a notify, or a waiting pass would sleep on.
    #[test]
    fn a_deadline_of_the_benchmark_wakes_the_loop() {
        let cancel = AtomicBool::new(false);
        let wake = LoopWake::default();
        let (cancelled, latency) = with_deadline(&cancel, &wake, Some(0), || {
            wake.wait_after(0);
            cancel.load(Ordering::Acquire)
        })
        .expect("the timer starts");
        assert!(cancelled);
        assert!(latency.is_some());
        let seen = wake.epoch();
        let (value, latency) = with_deadline(&cancel, &wake, None, || 5).expect("no timer");
        assert_eq!((value, latency), (5, None));
        assert_eq!(wake.epoch(), seen);
    }

    /// The benchmark gives the two answers about the guides that the live loop gives.
    #[test]
    fn a_second_pass_of_a_case_asks_for_no_guides() {
        let mut session = Session::new();
        let scene = Scene::load(None, false).expect("a built-in scene");
        let material = GemMaterial::diamond();
        for (passes, denoise, wanted) in [(2, true, true), (1, false, false)] {
            let config = Config {
                passes,
                case_seconds: 0.0,
                backend: LocalComputeTarget::Cpu,
                ..Config::default()
            };
            let case = Case {
                engine: EngineSpec {
                    engine: RenderEngine::PathTraced,
                    ray: RayOptions::default(),
                },
                width: 8,
                height: 8,
                path_target: 8,
                denoise,
                repeat: 0,
            };
            session
                .run_case(&config, &case, &scene, &material, 0, Instant::now())
                .expect("the case renders");
            assert_eq!(
                session.guide_demand(),
                GuideDemand {
                    path_sig_wanted: wanted,
                    guides_valid: wanted,
                }
            );
        }
    }

    #[test]
    fn a_log_line_and_the_report_entry_of_a_pass_carry_one_number() {
        let path = EngineSpec {
            engine: RenderEngine::PathTraced,
            ray: RayOptions::default(),
        };
        let config = Config {
            engines: vec![path],
            resolutions: vec![(8, 8)],
            path_targets: vec![7],
            backend: LocalComputeTarget::Cpu,
            denoise: vec![false],
            full_convergence: true,
            case_seconds: 0.0,
            ..Config::default()
        };
        let cases = cases(&config);
        assert_eq!(cases.len(), 1);
        let scene = Scene::load(None, false).expect("a built-in scene");
        LINES.with_borrow_mut(Vec::clear);
        let result = Session::new()
            .run_case(
                &config,
                &cases[0],
                &scene,
                &GemMaterial::diamond(),
                0,
                Instant::now(),
            )
            .expect("the case renders");
        let lines = LINES.with_borrow(Clone::clone);

        let passes = result["passes"].as_array().expect("the passes of the case");
        assert!(passes.len() >= 3, "{passes:?}");
        let expected: Vec<Value> = (0..passes.len()).map(|number| json!(number)).collect();
        let entries: Vec<Value> = passes.iter().map(|pass| pass["pass"].clone()).collect();
        assert_eq!(entries, expected);
        let traced: Vec<Value> = lines
            .iter()
            .filter(|line| {
                line["stage"] == "trace_including_prepare_and_guides" && line["event"] == "begin"
            })
            .map(|line| line["pass"].clone())
            .collect();
        assert_eq!(traced, expected);
        let resets: Vec<_> = lines
            .iter()
            .filter(|line| line["stage"] == "accumulation_buffer_reset")
            .collect();
        assert_ne!(resets, [] as [&Value; 0]);
        assert!(resets.iter().all(|line| line["pass"].is_null()));
    }
}

/// A failed stage is recorded and still saves exactly once before the run reports failure.
#[test]
fn a_failed_stage_still_saves_the_report_once() {
    let (outcome, saves, runs) = run(2, Some(1));
    assert!(outcome.is_err());
    assert_eq!(runs, 6);
    assert_eq!(saves, vec![(6, 6, json!("completed_with_errors"))]);
}
