//! The Contrast view is rated as the Grading tray, on six stones: a round brilliant, an emerald
//! cut, a grooved round brilliant, a frosted-girdle round brilliant, a sapphire with a tilted
//! optic axis and a fully frosted round brilliant.

use std::f32::consts::FRAC_PI_2;

use glam::Vec3;

use crate::{
    color::metrics::{
        FaceUpTone, FinishedStone, GemOpticalMetrics,
        evaluate_gem_optical_metrics_with_tone_finished,
    },
    geometry::{cuts::StandardGemCuts, girdle_facet_finishes, plane::GpuFacetPlane, tool},
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset},
    },
};

/// The poses the stones are rated at, as `(name, yaw, pitch)`: table-up, a tilt toward one side
/// and a steeper tilt from the other side.
const POSES: [(&str, f32, f32); 3] = [
    ("yaw 0 pitch 90", 0.0, FRAC_PI_2),
    ("yaw 0.6 pitch 0.45", 0.6, 0.45),
    ("yaw 2.1 pitch 0.9", 2.1, 0.9),
];

/// One stone: its planes, tools, finishes and material.
struct Case {
    /// The name a failure gives.
    name: &'static str,
    /// The facet planes.
    planes: Vec<GpuFacetPlane>,
    /// The concave tools (empty for a flat stone).
    tools: Vec<tool::ToolPrimitive>,
    /// The per-facet finishes (empty for a polished stone).
    finishes: Vec<FacetFinish>,
    /// The material the stone is traced in.
    material: GemMaterial,
}

/// A sapphire whose optic axis is tilted off the stone's vertical axis, so the two modes differ.
fn tilted_sapphire() -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.c_axis = Vec3::new(0.3, 0.9, 0.2).normalize();
    material
}

/// The six stones, in a fixed order.
fn cases() -> Vec<Case> {
    let round = StandardGemCuts::standard_round_brilliant();
    let girdle_frosted = girdle_facet_finishes(&round);
    vec![
        Case {
            name: "round brilliant",
            planes: round.clone(),
            tools: Vec::new(),
            finishes: Vec::new(),
            material: GemMaterial::diamond(),
        },
        Case {
            name: "emerald cut",
            planes: StandardGemCuts::emerald_cut(),
            tools: Vec::new(),
            finishes: Vec::new(),
            material: GemMaterial::diamond(),
        },
        Case {
            name: "concave round brilliant",
            planes: round.clone(),
            tools: vec![tool::ToolPrimitive::cylinder(
                Vec3::new(0.0, 0.44, 0.0),
                Vec3::X,
                0.3,
                2.0,
            )],
            finishes: Vec::new(),
            material: GemMaterial::diamond(),
        },
        Case {
            name: "frosted girdle round brilliant",
            planes: round.clone(),
            tools: Vec::new(),
            finishes: girdle_frosted,
            material: GemMaterial::diamond(),
        },
        Case {
            name: "sapphire with an axis",
            planes: round.clone(),
            tools: Vec::new(),
            finishes: Vec::new(),
            material: tilted_sapphire(),
        },
        Case {
            name: "fully frosted round brilliant",
            finishes: vec![FacetFinish::Frosted; round.len()],
            planes: round,
            tools: Vec::new(),
            material: GemMaterial::diamond(),
        },
    ]
}

/// The six figures of `m` as bit patterns, in declaration order.
fn metric_bits(m: GemOpticalMetrics) -> [u32; 6] {
    [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
        m.doubling_arcmin.to_bits(),
    ]
}

/// The six fields of `tone` as bit patterns, in declaration order (the swatch packed as one word).
fn tone_bits(tone: FaceUpTone) -> [u32; 6] {
    let [r, g, b] = tone.srgb;
    [
        tone.l_star.to_bits(),
        tone.chroma.to_bits(),
        tone.hue_deg.to_bits(),
        u32::from_be_bytes([0, r, g, b]),
        tone.mean_path_units.to_bits(),
        tone.returned_fraction.to_bits(),
    ]
}

/// The stones of [`cases`] as `(name, tools, frosted facets)`, written down independently.
/// `usize::MAX` frosted facets means every facet; `1` means some but not all.
const CASE_IDENTITIES: [(&str, usize, usize); 6] = [
    ("round brilliant", 0, 0),
    ("emerald cut", 0, 0),
    ("concave round brilliant", 1, 0),
    ("frosted girdle round brilliant", 0, 1),
    ("sapphire with an axis", 0, 0),
    ("fully frosted round brilliant", 0, usize::MAX),
];

/// The Contrast view (`Aset`) scores exactly as the Grading tray (`IsoHemisphere`):
/// figures and tone are bit-identical.
///
/// Every stone, at every pose, with its own tools, finishes and
/// material. Fails when a case, pose or preset is not scored, when a stone stands in for
/// another, or when the two presets score one of them differently.
#[test]
fn the_contrast_view_scores_as_the_grading_tray() {
    let cases = cases();
    let identities: Vec<_> = cases
        .iter()
        .map(|case| {
            let frosted = case
                .finishes
                .iter()
                .filter(|finish| **finish == FacetFinish::Frosted)
                .count();
            let frosted = if frosted == case.planes.len() {
                usize::MAX
            } else {
                usize::from(frosted > 0)
            };
            (case.name, case.tools.len(), frosted)
        })
        .collect();
    assert_eq!(identities, CASE_IDENTITIES);
    assert_eq!(cases[4].material.c_axis, tilted_sapphire().c_axis);

    let mut calls = Vec::new();
    let mut scores = Vec::new();
    for case in &cases {
        let stone = FinishedStone::new(
            tool::StoneGeometry {
                planes: &case.planes,
                tools: &case.tools,
            },
            &case.finishes,
        );
        for (pose_name, yaw, pitch) in POSES {
            let mut score = |preset: LightingPreset| {
                calls.push((case.name, pose_name, preset));
                let (metrics, tone) = evaluate_gem_optical_metrics_with_tone_finished(
                    stone,
                    &case.material,
                    yaw,
                    pitch,
                    preset.studio(1.0, 0.85, 0.95),
                );
                (
                    metric_bits(metrics),
                    tone_bits(tone.value.expect("measured")),
                )
            };
            let contrast = score(LightingPreset::Aset);
            let grading = score(LightingPreset::IsoHemisphere);
            assert_eq!(contrast, grading, "{} at {pose_name}", case.name);
            scores.push((pose_name, grading));
        }
    }

    let mut expected = Vec::new();
    for (name, ..) in CASE_IDENTITIES {
        for (pose_name, ..) in POSES {
            expected.push((name, pose_name, LightingPreset::Aset));
            expected.push((name, pose_name, LightingPreset::IsoHemisphere));
        }
    }
    assert_eq!(calls, expected);
    // Six different stones give six different results at each pose.
    for (pose_name, ..) in POSES {
        let distinct: std::collections::HashSet<_> = scores
            .iter()
            .filter(|(pose, _)| *pose == pose_name)
            .map(|(_, score)| *score)
            .collect();
        assert_eq!(distinct.len(), CASE_IDENTITIES.len(), "{pose_name}");
    }
}
