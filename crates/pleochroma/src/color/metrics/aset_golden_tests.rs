//! Golden face-up figures, pinned bit for bit.
//!
//! Six stones (a round brilliant, an emerald cut, a grooved round brilliant, a frosted-girdle
//! round brilliant, a sapphire with a tilted optic axis and a fully frosted round brilliant) are
//! evaluated under four lightings (Ring Lights, the Grading tray, the Light tent and the Contrast
//! view) at three poses (yaw 0 looking straight down the table, yaw 0.6 with pitch 0.45, and yaw
//! 2.1 with pitch 0.9). Every case records the six figures of [`GemOpticalMetrics`] and the six
//! fields of [`FaceUpTone`] as the hexadecimal bit pattern of each value, so a change to the
//! face-up pass that moves any figure shows up as a differing bit, not as a tolerance that
//! happened to hold. Each stone also records one `pattern` line: the figures of its screening
//! pattern stack under Ring Lights.
//!
//! The recorded file is `tests/data/metrics_golden_0_11_1.txt` under the crate root. Each pose
//! line holds `stone`, `lighting`, `pose` and then the twelve bit patterns, separated by tabs.
//!
//! To record the file, run the writer once on a tree whose face-up pass is the one to pin. The
//! writer refuses to run unless `PLEOCHROMA_WRITE_METRICS_GOLDEN=1` is set, so a re-pin is
//! always an explicit act:
//!
//! ```text
//! PLEOCHROMA_WRITE_METRICS_GOLDEN=1 cargo test -p pleochroma --lib -- --ignored write_metrics_golden
//! ```
//!
//! The reader test fails while the file does not exist.
//!
//! The file is written on x86_64 Windows with the MSVC toolchain, the platform every bit golden
//! of the crate is pinned on. The lines of a stone with frosted facets go through the platform's
//! libm (see [`libm_dependent_stones`]), so they are compared bit for bit only there; on other
//! platforms the test prints how they compare and checks every other line bit for bit.

use super::{
    FaceUpTone, FinishedStone, GemOpticalMetrics, PatternRequest,
    evaluate_gem_optical_metrics_with_tone_finished, evaluate_pattern_stack_finished,
    pattern_figures,
};
use crate::{
    geometry::{cuts::StandardGemCuts, girdle_facet_finishes, plane::GpuFacetPlane, tool},
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, LightingPreset},
    },
};
use glam::Vec3;
use std::{f32::consts::FRAC_PI_2, fmt::Write as _, fs, path::PathBuf};

/// The recorded file, `tests/data/metrics_golden_0_11_1.txt` under the crate root.
fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("metrics_golden_0_11_1.txt")
}

/// The lightings the golden covers, as `(name, preset)`.
const LIGHTINGS: [(&str, LightingPreset); 4] = [
    ("Ring Lights", LightingPreset::RingLights),
    ("Grading tray", LightingPreset::IsoHemisphere),
    ("Light tent", LightingPreset::LightTent),
    ("Contrast view", LightingPreset::Aset),
];

/// The poses the golden covers, as `(name, yaw, pitch)`: table-up, a tilt toward one side and a
/// steeper tilt from the other side.
const POSES: [(&str, f32, f32); 3] = [
    ("yaw 0 pitch 90", 0.0, FRAC_PI_2),
    ("yaw 0.6 pitch 0.45", 0.6, 0.45),
    ("yaw 2.1 pitch 0.9", 2.1, 0.9),
];

/// One stone of the golden: its planes, tools, finishes and material.
struct Case {
    /// The name the golden file records.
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

/// Every stone the golden covers, in a fixed order.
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

/// Chroma below this is the rounding noise of a colorless stone (about 1e-13), which differs
/// between the math libraries of Linux and Windows; the golden records it as zero.
const NEUTRAL_CHROMA: f32 = 1e-6;

/// The six fields of `tone` as bit patterns, in declaration order (the swatch packed as one word).
///
/// A chroma below [`NEUTRAL_CHROMA`] is recorded as zero, so the file is the same on every
/// platform.
fn tone_bits(tone: FaceUpTone) -> [u32; 6] {
    let [r, g, b] = tone.srgb;
    let chroma = if tone.chroma < NEUTRAL_CHROMA {
        0.0
    } else {
        tone.chroma
    };
    [
        tone.l_star.to_bits(),
        chroma.to_bits(),
        tone.hue_deg.to_bits(),
        u32::from_be_bytes([0, r, g, b]),
        tone.mean_path_units.to_bits(),
        tone.returned_fraction.to_bits(),
    ]
}

/// The golden text for the current face-up pass: one line per stone, lighting and pose.
fn golden_text() -> String {
    let mut text = String::new();
    for case in cases() {
        let geom = tool::StoneGeometry {
            planes: &case.planes,
            tools: &case.tools,
        };
        let stone = FinishedStone::new(geom, &case.finishes);
        for (lighting_name, preset) in LIGHTINGS {
            for (pose_name, yaw, pitch) in POSES {
                let (metrics, tone) = evaluate_gem_optical_metrics_with_tone_finished(
                    stone,
                    &case.material,
                    yaw,
                    pitch,
                    preset.studio(1.0, 0.85, 0.95),
                );
                write!(text, "{}\t{lighting_name}\t{pose_name}", case.name)
                    .expect("writing to a String cannot fail");
                for bits in metric_bits(metrics).into_iter().chain(tone_bits(tone)) {
                    write!(text, "\t{bits:08x}").expect("writing to a String cannot fail");
                }
                text.push('\n');
            }
        }
        // The pattern figures of the same stone under the first lighting: the screening stack
        // (grid 40, rock 4 degrees), one thread; `{:?}` of a float is its shortest exact form.
        let (lighting_name, preset) = LIGHTINGS[0];
        let stack = evaluate_pattern_stack_finished(
            stone,
            &case.material,
            preset.studio(1.0, 0.85, 0.95),
            &PatternRequest::screening(),
            Some(1),
            &|| false,
        )
        .expect("a stack nothing cancels is complete");
        writeln!(
            text,
            "pattern\t{}\t{lighting_name}\t{:?}",
            case.name,
            pattern_figures(&stack)
        )
        .expect("writing to a String cannot fail");
    }
    text
}

/// Writes the golden file from the current face-up pass. Run it once on the tree whose figures
/// are to be pinned, with `PLEOCHROMA_WRITE_METRICS_GOLDEN=1`; the reader test then guards every
/// later change.
#[test]
#[ignore = "writes tests/data/metrics_golden_0_11_1.txt; needs PLEOCHROMA_WRITE_METRICS_GOLDEN=1"]
fn write_metrics_golden() {
    assert!(
        std::env::var("PLEOCHROMA_WRITE_METRICS_GOLDEN").is_ok_and(|value| value == "1"),
        "re-pinning the golden is explicit: set PLEOCHROMA_WRITE_METRICS_GOLDEN=1"
    );
    let path = golden_path();
    let dir = path.parent().expect("the golden path has a directory");
    fs::create_dir_all(dir).expect("the data directory can be created");
    let text = golden_text();
    assert!(!text.is_empty(), "no case was evaluated");
    fs::write(&path, text).expect("the golden file can be written");
}

/// Whether this build runs on the platform the golden is written on: x86_64 Windows with the MSVC
/// toolchain, as for the crate's other bit goldens (`GOLDENS_PINNED_HERE` in
/// `tests/raytracer_tests/fixtures.rs`).
const GOLDEN_PINNED_HERE: bool = cfg!(all(
    target_arch = "x86_64",
    target_os = "windows",
    target_env = "msvc"
));

/// The stones whose figures depend on the platform's libm: a frosted facet draws its micro-normal
/// with `f32::sin_cos` (`GgxLobe::sample_visible`), which the math libraries of Linux and Windows
/// round a few ULP apart, and the stone's ray fan turns that into a few rays that leave elsewhere.
/// Their lines are compared bit for bit only where [`GOLDEN_PINNED_HERE`] holds.
fn libm_dependent_stones() -> Vec<&'static str> {
    cases()
        .into_iter()
        .filter(|case| case.finishes.contains(&FacetFinish::Frosted))
        .map(|case| case.name)
        .collect()
}

/// The stone a golden line belongs to: the first field of a pose line, the second of a `pattern`
/// line.
fn stone_of(line: &str) -> &str {
    let mut fields = line.split('\t');
    let first = fields.next().unwrap_or_default();
    if first == "pattern" {
        fields.next().unwrap_or_default()
    } else {
        first
    }
}

/// Every golden case evaluates to the recorded figures and tone, bit for bit (the stones of
/// [`libm_dependent_stones`] only on the pinned platform).
#[test]
fn face_up_figures_match_the_golden_bit_for_bit() {
    let path = golden_path();
    let recorded = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read {}: {error}; run the ignored test `write_metrics_golden` with \
             PLEOCHROMA_WRITE_METRICS_GOLDEN=1 once on the unchanged metrics to record it",
            path.display()
        )
    });
    let current = golden_text();
    let recorded_lines: Vec<&str> = recorded.lines().collect();
    let current_lines: Vec<&str> = current.lines().collect();
    let libm_dependent = libm_dependent_stones();
    let mut differences = Vec::new();
    let mut skipped = Vec::new();
    for line in 0..recorded_lines.len().max(current_lines.len()) {
        let want = recorded_lines.get(line).copied().unwrap_or("<missing>");
        let got = current_lines.get(line).copied().unwrap_or("<missing>");
        if want != got {
            let difference = format!("line {}: recorded `{want}`, evaluated `{got}`", line + 1);
            if !GOLDEN_PINNED_HERE && libm_dependent.contains(&stone_of(want)) {
                skipped.push(difference);
            } else {
                differences.push(difference);
            }
        }
    }
    if !skipped.is_empty() {
        println!(
            "the golden is pinned on x86_64-windows-msvc; {} lines of frosted stones differ here \
             and are not compared:\n{}",
            skipped.len(),
            skipped.join("\n")
        );
    }
    assert!(
        differences.is_empty(),
        "{} of {} golden lines differ:\n{}",
        differences.len(),
        recorded_lines.len(),
        differences
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
