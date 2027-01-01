//! The metrics and tilt handlers against direct calls of the functions the desktop calls,
//! on the built-in template designs -- bit for bit.

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::{
    color::metrics::{
        AsetAreaShares, GemOpticalMetrics, PROFILE_AZIMUTHS_DEG,
        evaluate_full_axis_profile_at_azimuth,
        evaluate_full_axis_profile_at_azimuth_finished_threaded, evaluate_gem_optical_metrics,
        evaluate_gem_optical_metrics_finished,
    },
    optics::materials::GemMaterial,
    render_setup::{MaterialOverrides, apply_material_overrides, find_material},
};
use pleochroma_cut_core::{
    Design, FreshDesignSpec, MaterialSelection, PreformSpec, templates::TEMPLATES,
};
use pleochroma_editor::{EditorSession, solve_policy::design_to_gpu_planes_from_solved};

use super::*;
use crate::{
    scene::{CameraSpec, FinishSpec, LightingSpec, planes_to_data},
    solve::SolveRequest,
};
use pleochroma::{
    observation::ObservationReason, optics::raytracer::LightingPreset, render_setup::Backdrop,
};
use pleochroma_editor::tilt_to_window::tilt_to_window_text;

mod figures;
mod host_readings;
mod unmeasured;

fn template_design(template_index: i32) -> Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        template_index,
    )
    .design
}

/// The frame the browser app renders for `design`: solved planes, the given material and
/// overrides, and a camera/light pose.
fn scene_of(design: &Design, material: MaterialSpec) -> (SceneSpec, Vec<GpuFacetPlane>) {
    let solved = design.solve().expect("every template solves");
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::FrostedGirdle,
        material,
        camera: CameraSpec {
            yaw: 0.61,
            pitch: 0.47,
            distance: 2.4,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.7,
            0.84,
            0.93,
            Backdrop::White,
            16.0,
        ),
        max_bounces: 24,
        width: 1600,
        height: 1200,
        hdr_id: None,
    };
    (spec, planes)
}

fn metric_bits(m: &GemOpticalMetrics) -> [u32; 5] {
    [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
    ]
}

fn result_bits(m: &MetricsResultData) -> [u32; 5] {
    [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
    ]
}

fn metrics_of(response: SolveResponse) -> MetricsResultData {
    match response {
        SolveResponse::Metrics(m) => m,
        other => panic!("expected metrics, got {other:?}"),
    }
}

/// The desktop's pose call for a stone with the facet `finishes` a scene states: the finished
/// twin of `evaluate_gem_optical_metrics`, which the Worker's metrics must equal bit for bit.
fn direct_metrics(
    planes: &[GpuFacetPlane],
    finishes: &FinishSpec,
    material: &GemMaterial,
    yaw: f32,
    pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    let finishes = resolve_finishes(finishes, planes).expect("the list fits the planes");
    evaluate_gem_optical_metrics_finished(
        FinishedStone::new(StoneGeometry::planes_only(planes), &finishes),
        material,
        yaw,
        pitch,
        environment,
    )
}

fn no_hooks<R>(f: impl FnOnce(&SolveHooks<'_>) -> R) -> R {
    let cancel = AtomicBool::new(false);
    f(&SolveHooks::quiet(&cancel))
}

/// The metrics are `evaluate_gem_optical_metrics_finished` for the frame's pose, with the
/// material the desktop renders (`find_material` + `apply_material_overrides`)
/// and the scene's facet finishes (the fixture frosts the girdle). Covers every template, with
/// the render-time overrides on.
#[test]
fn metrics_equal_the_desktop_call_on_every_template() {
    let overrides = MaterialOverridesSpec {
        inclusion_sigma_s: 1.2,
        c_axis_override: None,
        edge_rounding_radius: 0.01,
        stone_width_mm: 0.0,
        c_axis_second: None,
    };
    for (i, template) in TEMPLATES.iter().enumerate() {
        let design = template_design(i32::try_from(i).expect("few templates") + 1);
        for name in ["Diamond", "Sapphire"] {
            let material_spec = MaterialSpec {
                overrides,
                ..MaterialSpec::catalogue(name)
            };
            let (spec, planes) = scene_of(&design, material_spec);
            let got = metrics_of(run_metrics(&mut None, &MetricsParams::from_scene(&spec)));

            let base = find_material(&[], name).cloned().expect("built-in");
            let material = apply_material_overrides(
                base,
                &MaterialOverrides {
                    inclusion_sigma_s: 1.2,
                    c_axis_override: None,
                    alpha_axis_override: None,
                    edge_rounding_radius: 0.01,
                    stone_width_mm: 0.0,
                },
                None,
            );
            let direct = direct_metrics(
                &planes,
                &spec.finishes,
                &material,
                0.61,
                0.47,
                LightingPreset::LightTent.studio(1.0, 0.84, 0.93),
            );
            assert_eq!(
                result_bits(&got),
                metric_bits(&direct),
                "{} / {name}",
                template.name
            );
        }
    }
}

/// A cache the Worker keeps answers a repeated pose without changing the number, and a
/// moved camera or light computes a fresh one.
#[test]
fn a_cached_pose_and_a_moved_pose_both_match_the_direct_call() {
    let design = template_design(1);
    let (spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let params = MetricsParams::from_scene(&spec);
    let material = GemMaterial::diamond();
    let mut cache = None;
    let first = metrics_of(run_metrics(&mut cache, &params));
    let again = metrics_of(run_metrics(&mut cache, &params));
    assert_eq!(result_bits(&first), result_bits(&again));

    let moved = MetricsParams {
        pitch: 0.9,
        light_yaw: 0.2,
        ..params
    };
    let got = metrics_of(run_metrics(&mut cache, &moved));
    let direct = direct_metrics(
        &planes,
        &spec.finishes,
        &material,
        0.61,
        0.9,
        LightingPreset::LightTent.studio(1.0, 0.2, 0.93),
    );
    assert_eq!(result_bits(&got), metric_bits(&direct));
    assert_ne!(result_bits(&got), result_bits(&first));
}

/// An all-polished scene is the plain `evaluate_gem_optical_metrics`, bit for bit (an empty
/// finish list changes nothing), through a Worker cache too.
#[test]
fn a_polished_scene_is_the_plain_pose_metrics_bit_for_bit() {
    let design = template_design(1);
    let (mut spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    spec.finishes = FinishSpec::AllPolished;
    let params = MetricsParams::from_scene(&spec);
    assert_eq!(params.finishes, FinishSpec::AllPolished);
    let direct = evaluate_gem_optical_metrics(
        &planes,
        &GemMaterial::diamond(),
        0.61,
        0.47,
        LightingPreset::LightTent.studio(1.0, 0.84, 0.93),
    );
    let mut cache = None;
    for _ in 0..2 {
        let got = metrics_of(run_metrics(&mut cache, &params));
        assert_eq!(result_bits(&got), metric_bits(&direct));
    }
}

/// The request's finishes reach the pose metrics: a frosted stone scores differently from the
/// polished one and equals the direct finished call. One cache serves each correctly across a
/// frosting edit and back, so a pose is never served stale.
#[test]
fn a_frosting_edit_changes_the_pose_metrics_and_the_cache_follows_it() {
    let design = template_design(1);
    let (spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let mut polished = spec.clone();
    polished.finishes = FinishSpec::AllPolished;
    let mut frosted = spec;
    frosted.finishes = FinishSpec::PerFacet(vec![true; planes.len()]);

    let mut cache = None;
    let first = metrics_of(run_metrics(
        &mut cache,
        &MetricsParams::from_scene(&polished),
    ));
    let second = metrics_of(run_metrics(
        &mut cache,
        &MetricsParams::from_scene(&frosted),
    ));
    let third = metrics_of(run_metrics(
        &mut cache,
        &MetricsParams::from_scene(&polished),
    ));
    assert_ne!(
        result_bits(&first),
        result_bits(&second),
        "frosting every facet moves the figures"
    );
    assert_eq!(
        result_bits(&first),
        result_bits(&third),
        "unfrosting returns the polished numbers"
    );
    let direct = direct_metrics(
        &planes,
        &frosted.finishes,
        &GemMaterial::diamond(),
        0.61,
        0.47,
        LightingPreset::LightTent.studio(1.0, 0.84, 0.93),
    );
    assert_eq!(result_bits(&second), metric_bits(&direct));
    // A cold cache gives the frosted numbers too.
    let cold = metrics_of(run_metrics(&mut None, &MetricsParams::from_scene(&frosted)));
    assert_eq!(result_bits(&cold), result_bits(&second));
}

/// A finish list longer than the planes is a failed request, not a flat answer.
#[test]
fn a_finish_list_longer_than_the_planes_fails_the_metrics_request() {
    let design = template_design(1);
    let (mut spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    spec.finishes = FinishSpec::PerFacet(vec![true; planes.len() + 1]);
    assert!(matches!(
        run_metrics(&mut None, &MetricsParams::from_scene(&spec)),
        SolveResponse::AnalysisFailed {
            missing_anchor: false,
            ..
        }
    ));
}

#[test]
fn metrics_params_ignore_everything_that_does_not_change_the_numbers() {
    let design = template_design(1);
    let (spec, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let mut other = spec.clone();
    other.lighting.exposure = 0.5;
    other.lighting.backdrop_index = 0;
    other.width = 320;
    other.max_bounces = 4;
    other.camera.distance = 9.0;
    assert_eq!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&other)
    );
    other.camera.yaw += 0.01;
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&other)
    );
    // The render-time overrides change the pose metrics but not the tilt sweep.
    let mut overridden = spec.clone();
    overridden.material.overrides.edge_rounding_radius = 0.02;
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&overridden)
    );
    assert_eq!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&overridden)
    );
    // The camera is not a tilt input. The facet finishes are an input of both, since a frosted
    // facet scatters light.
    let mut polished = spec.clone();
    polished.finishes = FinishSpec::AllPolished;
    assert_ne!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&polished),
        "frosting the girdle changes the tilt request"
    );
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&polished),
        "frosting the girdle changes the metrics request"
    );
    let mut per_facet = spec.clone();
    per_facet.finishes = FinishSpec::PerFacet(vec![true, false]);
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&per_facet),
        "so does another finish list"
    );
    // The scene's other changes (exposure, size, bounces, distance, yaw) leave the tilt
    // request alone.
    assert_eq!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&other)
    );
}

/// The lighting preset is an input of the metrics request: changing it changes the params (so
/// a cached result is not reused), and the metrics then equal the direct call under the new
/// preset's rig. The tilt request does not change: its curves are scored under the tilt
/// standard.
#[test]
fn the_lighting_preset_is_an_input_of_the_metrics_but_not_of_the_tilt_sweep() {
    let design = template_design(1);
    let (spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let mut other = spec.clone();
    other.lighting.preset_index = LightingPreset::RingLights.index();
    assert_ne!(spec.lighting.preset_index, other.lighting.preset_index);
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&other)
    );
    assert_eq!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&other)
    );
    let mut moved_light = spec.clone();
    moved_light.lighting.light_yaw += 0.3;
    moved_light.lighting.light_pitch -= 0.2;
    assert_eq!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&moved_light),
        "the light position is not an input of the tilt sweep either"
    );

    let mut cache = None;
    let first = metrics_of(run_metrics(&mut cache, &MetricsParams::from_scene(&spec)));
    let second = metrics_of(run_metrics(&mut cache, &MetricsParams::from_scene(&other)));
    let direct = direct_metrics(
        &planes,
        &spec.finishes,
        &GemMaterial::diamond(),
        0.61,
        0.47,
        LightingPreset::RingLights.studio(1.0, 0.84, 0.93),
    );
    assert_eq!(result_bits(&second), metric_bits(&direct));
    assert_ne!(result_bits(&first), result_bits(&second));
}

/// A synthetic 8 x 4 map: `bright` on the top row (row 0 is the north pole) and a dim
/// grey elsewhere.
fn map_bright_on(row: usize, bright: f32) -> EnvironmentMap {
    let mut pixels = vec![[0.05; 3]; 8 * 4];
    pixels[row * 8..(row + 1) * 8].fill([bright; 3]);
    EnvironmentMap::from_rgb(8, 4, pixels).expect("a consistent buffer")
}

/// A held map the request names is what the metrics are scored under: the desktop's call
/// with `EnvironmentSource::HdrMap`, bit for bit, and not the preset's number.
#[test]
fn metrics_under_a_held_map_equal_the_desktop_call_under_that_map() {
    let design = template_design(1);
    let (mut spec, planes) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    spec.hdr_id = Some(9);
    let params = MetricsParams::from_scene(&spec);
    let map = map_bright_on(0, 12.0);
    let got = metrics_of(run_metrics_with_map(&mut None, &params, Some((9, &map))));
    assert_eq!(got.scored_under, ScoredUnder::HdrMap(9));
    let direct = direct_metrics(
        &planes,
        &spec.finishes,
        &GemMaterial::diamond(),
        0.61,
        0.47,
        EnvironmentSource::hdr(&map),
    );
    assert_eq!(result_bits(&got), metric_bits(&direct));

    let preset = metrics_of(run_metrics(&mut None, &params));
    assert_eq!(
        preset.scored_under,
        ScoredUnder::Preset(params.preset_index)
    );
    assert_ne!(result_bits(&got), result_bits(&preset));
}

/// The Worker's cache is keyed on the map: the same pose under the preset, under another
/// map, and under the first map again each give their own numbers (the first and last
/// equal), so a new map never serves another's metrics.
#[test]
fn the_metrics_cache_tells_one_map_from_another_and_from_the_preset() {
    let design = template_design(1);
    let (mut spec, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    spec.hdr_id = Some(9);
    let params = MetricsParams::from_scene(&spec);
    let above = map_bright_on(0, 12.0);
    let below = map_bright_on(3, 12.0);
    let mut cache = None;
    let mut score = |params: &MetricsParams, held: Option<(u64, &EnvironmentMap)>| {
        metrics_of(run_metrics_with_map(&mut cache, params, held))
    };
    let first = score(&params, Some((9, &above)));
    let other_map = score(&params, Some((9, &below)));
    let preset = score(&params, None);
    let again = score(&params, Some((9, &above)));
    assert_eq!(result_bits(&first), result_bits(&again));
    assert_ne!(result_bits(&first), result_bits(&other_map));
    assert_ne!(result_bits(&first), result_bits(&preset));
    assert_ne!(result_bits(&other_map), result_bits(&preset));
}

/// The HDR map is an input of the metrics (a new map recomputes them) and not of the tilt
/// sweep, which is scored under the tilt standard.
#[test]
fn the_hdr_map_is_an_input_of_the_metrics_but_not_of_the_tilt_sweep() {
    let design = template_design(1);
    let (spec, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let with_map = |id| SceneSpec {
        hdr_id: Some(id),
        ..spec.clone()
    };
    assert_eq!(MetricsParams::from_scene(&spec).hdr_id, None);
    assert_eq!(MetricsParams::from_scene(&with_map(3)).hdr_id, Some(3));
    assert_ne!(
        MetricsParams::from_scene(&spec),
        MetricsParams::from_scene(&with_map(3))
    );
    assert_ne!(
        MetricsParams::from_scene(&with_map(3)),
        MetricsParams::from_scene(&with_map(4))
    );
    assert_eq!(
        TiltParams::from_scene(&spec),
        TiltParams::from_scene(&with_map(3))
    );
}

/// The read-out's line is the cards' caption of the result's own lighting and head.
///
/// Fails when a preset has no line, when a held map is not named by its file, when a map the
/// Worker did not hold loses the ending, or when the ending appears without a map asked for.
#[test]
fn the_read_out_names_lighting_and_head() {
    use pleochroma_editor::rating::scored_under_caption;

    let tent = LightingPreset::LightTent.index();
    let result = |scored_under, head_deg| MetricsResultData {
        brilliance_pct: 40.0,
        fire_index: 1.0,
        scintillation_pct: 2.0,
        windowing_pct: 3.0,
        extinction_pct: 4.0,
        scored_under,
        doubling_arcmin: 0.0,
        aset: None,
        measurement: MeasurementData::Measured,
        fire_measured: true,
        scintillation_measured: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        head_deg,
        table_up: true,
    };
    for (scored_under, head_deg, asked_map, map_name, want) in [
        (
            ScoredUnder::Preset(tent),
            Some(16.0),
            false,
            None,
            "Under Light Tent, head shadow 16\u{b0}",
        ),
        (
            ScoredUnder::HdrMap(9),
            None,
            true,
            Some("studio.hdr"),
            "Under studio.hdr, no head shadow",
        ),
        (
            ScoredUnder::Preset(tent),
            Some(16.0),
            true,
            Some("studio.hdr"),
            "Under Light Tent, head shadow 16\u{b0}, map not loaded",
        ),
    ] {
        let result = result(scored_under, head_deg);
        let line = result.read_out_caption(asked_map, map_name);
        assert_eq!(line, want);
        // Nothing but the ending is added to the cards' caption.
        let card = scored_under_caption(&scored_under.label(map_name), head_deg);
        let ending = line.strip_prefix(&card).expect("the cards' caption first");
        assert!(
            ending.is_empty() || ending == ", map not loaded",
            "{ending}"
        );
    }
}

/// What the Tilt dialog says it was scored under.
#[test]
fn the_tilt_note_says_what_the_curves_were_scored_under() {
    assert!(tilt_lighting_note().starts_with("Scored under the Grading tray"));
    assert!(tilt_lighting_note().contains("16\u{b0} head shadow"));
}

/// The badge of both tilt dialogs, from the answer as the Worker sends it.
///
/// Fails when the number decides between the two texts (a crossing at 90, or one that rounds
/// to 90, reading "No window"), when 89.6 is rounded to a whole degree, when a whole value
/// gets a decimal, or when an unavailable answer has a badge.
#[test]
fn the_tilt_badge_distinguishes_never_from_ninety() {
    use TiltToWindowStateData::{Crossed, Never, Unavailable};
    for (state, degrees, want) in [
        (Crossed, Some(0.0), Some("Tilt to Window 0\u{b0}")),
        (Crossed, Some(37.0), Some("Tilt to Window 37\u{b0}")),
        (Crossed, Some(89.6), Some("Tilt to Window 89.6\u{b0}")),
        // 899.6 tenths round to 900.
        (Crossed, Some(89.96), Some("Tilt to Window 90\u{b0}")),
        (Crossed, Some(90.0), Some("Tilt to Window 90\u{b0}")),
        (Never, None, Some("No window to 90\u{b0}")),
        (Unavailable, None, None),
    ] {
        let answer = TiltResultData {
            axes: Vec::new(),
            tilt_to_window_state: state,
            tilt_to_window_deg: degrees,
        };
        assert_eq!(
            tilt_to_window_text(answer.tilt_to_window()).as_deref(),
            want,
            "{state:?} {degrees:?}"
        );
    }
}

#[test]
fn an_unknown_material_or_an_empty_stone_is_an_analysis_failure() {
    let design = template_design(1);
    let (spec, _) = scene_of(&design, MaterialSpec::catalogue("Unobtainium"));
    for response in [
        run_metrics(&mut None, &MetricsParams::from_scene(&spec)),
        no_hooks(|hooks| run_tilt(&TiltParams::from_scene(&spec), hooks)),
    ] {
        assert!(matches!(
            response,
            SolveResponse::AnalysisFailed {
                missing_anchor: false,
                ..
            }
        ));
    }
    let (mut empty, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    empty.planes.clear();
    assert!(matches!(
        run_metrics(&mut None, &MetricsParams::from_scene(&empty)),
        SolveResponse::AnalysisFailed { .. }
    ));
}

/// `handle_solve` routes both requests without a design (the message's TOML is empty).
#[test]
fn the_requests_need_no_design() {
    let design = template_design(1);
    let (spec, _) = scene_of(&design, MaterialSpec::catalogue("Diamond"));
    let response = crate::solve::handle_solve(
        "",
        &SolveRequest::Metrics {
            params: MetricsParams::from_scene(&spec),
        },
    );
    assert!(matches!(response, SolveResponse::Metrics(_)));
}

mod tilt;
