//! The geometry and lighting groups run with a recording implementation of
//! their checks, through the harness's own group runner, and the run summary is read back.

use std::cell::RefCell;

use glam::Vec3;
use pleochroma::{
    optics::raytracer::environment::TrayMirror,
    renderer::gpu::{
        camera_check, determinism_check, environment_check, estimator_check, furnace_check,
        polyhedron_check, rng_check,
        self_check_error::{SelfCheck, SelfCheckError},
        tool_check,
    },
};
use serde_json::Value;

use super::{GeometryChecks, Image, Layout, LightingChecks, StoneShadowChecks, Ulp};
use crate::{
    lighting_and_pipeline_checks::run_lighting_model_checks,
    phase0_1_geometry_environment::run_phase0_and_phase1_checks,
    summary::{Recorder, RunHeader, group, report_text, run_groups},
};

/// Records the name of every check the groups dispatch and answers with a passing result.
struct Recording {
    calls: RefCell<Vec<String>>,
    stone_shadow: bool,
    /// The one check that cannot produce a measurement.
    failing: Option<&'static str>,
}

impl Recording {
    fn new(stone_shadow: bool, failing: Option<&'static str>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            stone_shadow,
            failing,
        }
    }

    fn note(&self, name: &str) -> SelfCheck<()> {
        self.calls.borrow_mut().push(name.to_owned());
        if self.failing == Some(name) {
            return Err(SelfCheckError::new(format!("{name}: the dispatch failed")));
        }
        Ok(())
    }

    fn layout(&self, name: &str) -> SelfCheck<Layout> {
        self.note(name)?;
        Ok(Layout {
            input_bytes: vec![1; 16],
            output_bytes: vec![1; 16],
            mismatches: Vec::new(),
        })
    }

    fn ulp<Case: Clone>(&self, name: &str) -> SelfCheck<Ulp<Case>> {
        self.note(name)?;
        Ok(Ulp {
            label: "recorded",
            total_comparisons: 5,
            budget: 4,
            abs_floor: 0.0,
            max_ulp: 0,
            max_raw_ulp: 0,
            over_budget_count: 0,
            exempted_count: 0,
            argmax: None,
        })
    }

    /// An 8 x 8 comparison of 50 samples per pixel in which both sides saw the same values.
    fn image(&self, name: &str) -> SelfCheck<Image> {
        self.note(name)?;
        let mut cpu = Vec::new();
        let mut gpu = Vec::new();
        for pixel in 0..64_usize {
            for sample in 0..50_usize {
                let value = 0.1_f32.mul_add(((sample * 7 + pixel * 3) % 5) as f32, 1.0);
                cpu.push(Vec3::splat(value));
                gpu.extend_from_slice(&[value; 3]);
            }
        }
        Ok(estimator_check::compute_image_comparison_result(
            8, 8, 50, 50, &cpu, &gpu,
        ))
    }
}

impl GeometryChecks for Recording {
    fn layout_material(&self) -> SelfCheck<Layout> {
        self.layout("layout_material")
    }
    fn layout_facet_plane(&self) -> SelfCheck<Layout> {
        self.layout("layout_facet_plane")
    }
    fn layout_camera_params(&self) -> SelfCheck<Layout> {
        self.layout("layout_camera_params")
    }
    fn layout_ray(&self) -> SelfCheck<Layout> {
        self.layout("layout_ray")
    }
    fn layout_facet_finish(&self) -> SelfCheck<Layout> {
        self.layout("layout_facet_finish")
    }
    fn rng(&self, pixels: u32, samples: u32) -> SelfCheck<rng_check::RngCheckResult> {
        self.note("rng")?;
        Ok(rng_check::RngCheckResult {
            total_records: (pixels * samples) as usize,
            mismatches: Vec::new(),
            float_ulp: rng_check::FloatUlpResult {
                budget: 4,
                max_ulp: 0,
                max_raw_ulp: 0,
                argmax: None,
                over_budget_count: 0,
                exempted_count: 0,
                total_values_compared: 11,
                max_abs_draw: 0.0,
                max_abs_wavelength: 0.0,
            },
        })
    }
    fn determinism(
        &self,
        pixels: u32,
        samples: u32,
    ) -> SelfCheck<determinism_check::DeterminismCheckResult> {
        self.note("determinism")?;
        Ok(determinism_check::DeterminismCheckResult {
            num_pixels: pixels,
            num_samples: samples,
            mismatches: Vec::new(),
        })
    }
    fn camera(&self) -> SelfCheck<camera_check::CameraRayCheckResult> {
        self.note("camera")?;
        Ok(camera_check::CameraRayCheckResult {
            total_cases: 3,
            budget: 4,
            max_ulp: 0,
            max_raw_ulp: 0,
            argmax: None,
            over_budget_count: 0,
            exempted_count: 0,
            max_abs_dir: 0.0,
            max_abs_origin: 0.0,
            max_abs_origin_scale: 0.0,
            max_tolerance_ratio: 0.0,
        })
    }
    fn polyhedron(&self) -> SelfCheck<polyhedron_check::PolyhedronCheckResult> {
        self.note("polyhedron")?;
        Ok(polyhedron_check::PolyhedronCheckResult {
            total_cases: 7,
            whitelisted_ties: 0,
            tie_capable_cases: 0,
            total_mismatches: 0,
            mismatches: Vec::new(),
        })
    }
    fn tool(&self) -> SelfCheck<tool_check::ToolCheckResult> {
        self.note("tool")?;
        Ok(tool_check::ToolCheckResult {
            compared: 9,
            ..tool_check::ToolCheckResult::default()
        })
    }
    fn concave_image(&self) -> SelfCheck<Image> {
        self.image("concave_image")
    }
    fn cmf(&self) -> SelfCheck<Ulp<f32>> {
        self.ulp("cmf")
    }
    fn d65(&self) -> SelfCheck<Ulp<f32>> {
        self.ulp("d65")
    }
    fn blackbody(&self) -> SelfCheck<Ulp<environment_check::BlackbodyCase>> {
        self.ulp("blackbody")
    }
    fn studio_env(&self) -> SelfCheck<Ulp<environment_check::StudioEnvCase>> {
        self.ulp("studio_env")
    }
    fn sun_nee(&self) -> SelfCheck<Ulp<environment_check::SunNeeCase>> {
        self.ulp("sun_nee")
    }
    fn hdr_env(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>> {
        self.ulp("hdr_env")
    }
    fn hdr_env_zero_width(&self) -> SelfCheck<Ulp<environment_check::HdrEnvCase>> {
        self.ulp("hdr_env_zero_width")
    }
    fn mirror_floor(
        &self,
        _mirror: TrayMirror,
    ) -> SelfCheck<Ulp<environment_check::TrayMirrorCase>> {
        self.ulp("mirror_floor")
    }
    fn furnace(&self) -> SelfCheck<furnace_check::FurnaceCheckResult> {
        self.note("furnace")?;
        Ok(furnace_check::FurnaceCheckResult {
            total_tuples: 2,
            analytic_target: Vec3::ONE,
            per_tuple_ulp_budget: 4,
            per_tuple_abs_floor: 0.0,
            per_tuple_max_ulp: 0,
            per_tuple_comparisons: 6,
            per_tuple_over_budget_count: 0,
            per_tuple_max_genuine_ulp: 0,
            per_tuple_max_raw_ulp: 0,
            per_tuple_exempted_count: 0,
            per_tuple_argmax: None,
            cpu_mean: Vec3::ONE,
            gpu_mean: Vec3::ONE,
            cpu_relative_error: 0.0,
            gpu_relative_error: 0.0,
            determinism_mismatches: 0,
            determinism_value_count: 3,
        })
    }
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        self.stone_shadow.then_some(self as &dyn StoneShadowChecks)
    }
}

impl LightingChecks for Recording {
    fn iso_hemisphere(&self) -> SelfCheck<Image> {
        self.image("iso_hemisphere")
    }
    fn light_tent(&self) -> SelfCheck<Image> {
        self.image("light_tent")
    }
    fn daylight_dome(&self) -> SelfCheck<Image> {
        self.image("daylight_dome")
    }
    fn daylight_sun(&self) -> SelfCheck<Image> {
        self.image("daylight_sun")
    }
    fn daylight_sun_frosted_girdle(&self) -> SelfCheck<Image> {
        self.image("daylight_sun_frosted_girdle")
    }
    fn aset(&self) -> SelfCheck<Image> {
        self.image("aset")
    }
    fn surface_glare(&self, glare: f32) -> SelfCheck<Image> {
        self.image(&format!("surface_glare {glare}"))
    }
    fn tray_mirror(&self, _mirror: TrayMirror) -> SelfCheck<Image> {
        self.image("tray_mirror")
    }
    fn stone_shadow(&self) -> Option<&dyn StoneShadowChecks> {
        self.stone_shadow.then_some(self as &dyn StoneShadowChecks)
    }
}

impl StoneShadowChecks for Recording {
    fn lookup(&self) -> SelfCheck<Ulp<environment_check::TrayShadowCase>> {
        self.ulp("shadow_lookup")
    }
    fn image(&self) -> SelfCheck<Image> {
        Self::image(self, "shadow_image")
    }
    fn mirror_image(&self) -> SelfCheck<Image> {
        Self::image(self, "shadow_mirror_image")
    }
}

/// The two real groups on `recording`, and the run summary as parsed JSON.
fn run(recording: &Recording) -> (bool, Value) {
    let mut recorder = Recorder::new();
    let passed = run_groups(
        &mut recorder,
        vec![
            group("phase0_and_phase1", |rec| {
                run_phase0_and_phase1_checks(rec, recording)
            }),
            group("lighting_models", |rec| {
                run_lighting_model_checks(rec, recording)
            }),
        ],
    );
    let header = RunHeader {
        suite: "full",
        date: "2026-12-22",
        build_id: "fixture",
        adapter: "fixture",
        driver: "fixture",
        driver_info: "fixture",
        features: &[],
    };
    let document = serde_json::from_str(&report_text(&recorder, &header, passed))
        .expect("the summary is JSON");
    (passed, document)
}

/// The text member `key` of every element of the array `document[array]`.
fn texts<'a>(document: &'a Value, array: &str, key: &str) -> Vec<&'a str> {
    document[array]
        .as_array()
        .expect("an array")
        .iter()
        .map(|row| row[key].as_str().expect("a string"))
        .collect()
}

/// The comparison count of the row `label` in `document[array]`, `None` without the row.
fn count(document: &Value, array: &str, label: &str, key: &str) -> Option<u64> {
    document[array]
        .as_array()
        .expect("an array")
        .iter()
        .find(|row| row["label"] == label)
        .map(|row| row[key].as_u64().expect("a count"))
}

const GEOMETRY_BEFORE_SHADOW: [&str; 18] = [
    "layout_material",
    "rng",
    "determinism",
    "layout_facet_plane",
    "layout_camera_params",
    "layout_ray",
    "layout_facet_finish",
    "camera",
    "polyhedron",
    "tool",
    "concave_image",
    "cmf",
    "d65",
    "blackbody",
    "studio_env",
    "sun_nee",
    "hdr_env",
    "hdr_env_zero_width",
];

const LIGHTING_BEFORE_SHADOW: [&str; 8] = [
    "iso_hemisphere",
    "light_tent",
    "daylight_dome",
    "daylight_sun",
    "daylight_sun_frosted_girdle",
    "aset",
    "surface_glare 0",
    "surface_glare 0.5",
];

/// With the stone shadow the three checks are dispatched and recorded with a
/// non-zero count; without it they are exactly the three skips and have no other row. The HDR
/// lookup runs in both. Fails when a group stops dispatching one of the checks (the call list
/// and the row are then missing) or records a check it could not run as passed.
#[test]
fn both_stone_shadow_states_dispatch_and_report_every_check() {
    for stone_shadow in [true, false] {
        let recording = Recording::new(stone_shadow, None);
        let (passed, document) = run(&recording);
        assert_eq!(passed, stone_shadow);

        let mut expected: Vec<&str> = GEOMETRY_BEFORE_SHADOW.to_vec();
        if stone_shadow {
            expected.push("shadow_lookup");
        }
        expected.extend(["mirror_floor", "furnace"]);
        expected.extend(LIGHTING_BEFORE_SHADOW);
        if stone_shadow {
            expected.extend(["shadow_image", "tray_mirror", "shadow_mirror_image"]);
        } else {
            expected.push("tray_mirror");
        }
        assert_eq!(*recording.calls.borrow(), expected);

        let skipped = texts(&document, "skipped_checks", "name");
        let lookup = count(&document, "ulp_checks", "tray shadow lookup", "comparisons");
        let image = count(
            &document,
            "image_comparisons",
            "Diamond, Stone Shadow",
            "total_pixels",
        );
        let mirror = count(
            &document,
            "image_comparisons",
            "Diamond, Tray Reflection 4 % with Stone Shadow",
            "total_pixels",
        );
        if stone_shadow {
            assert_eq!(skipped, [] as [&str; 0]);
            assert_eq!((lookup, image, mirror), (Some(5), Some(64), Some(64)));
        } else {
            assert_eq!(
                skipped,
                [
                    "tray shadow lookup",
                    "Diamond, Stone Shadow",
                    "Diamond, Tray Reflection + Stone Shadow",
                ]
            );
            assert_eq!((lookup, image, mirror), (None, None, None));
        }
        assert_eq!(
            count(
                &document,
                "ulp_checks",
                "hdr_env_radiance_at",
                "comparisons"
            ),
            Some(5)
        );
    }
}

/// A group whose check cannot run is recorded as failed with its error and
/// the next group still runs and reports. Fails when the runner stops at the first error or
/// records the group as passed.
#[test]
fn a_failed_group_is_reported_and_the_next_group_still_runs() {
    let recording = Recording::new(true, Some("rng"));
    let (passed, document) = run(&recording);
    assert!(!passed);
    assert_eq!(
        texts(&document, "groups", "name"),
        ["phase0_and_phase1", "lighting_models"]
    );
    assert_eq!(document["groups"][0]["passed"], false);
    assert_eq!(document["groups"][0]["error"], "rng: the dispatch failed");
    assert_eq!(document["groups"][1]["passed"], true);

    let mut expected: Vec<&str> = vec!["layout_material", "rng"];
    expected.extend(LIGHTING_BEFORE_SHADOW);
    expected.extend(["shadow_image", "tray_mirror", "shadow_mirror_image"]);
    assert_eq!(*recording.calls.borrow(), expected);
}
