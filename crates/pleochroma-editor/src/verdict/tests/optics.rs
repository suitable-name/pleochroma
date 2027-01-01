//! Tests for the measured-optics sentences: what the windowing and extinction figures say
//! about the face.

use super::{closed, column, sound_optics};
use crate::{
    guide::{GuideCatalog, STEPS},
    retarget::metrics::MetricColumn,
    solve_policy::gpu_planes,
    verdict::{Level, ReasonKind, TiltWindowing, evaluate, measured::optics_reasons_with},
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{
        FinishedStone, GemOpticalMetrics, Head, MetricsWanted, Sky, evaluate_pose_figures,
    },
    geometry::{GpuFacetPlane, StoneGeometry},
    optics::materials::GemMaterial,
};
use std::{
    f64::consts::FRAC_1_SQRT_2,
    path::{Path, PathBuf},
};

/// The Extinction sentence of a face that is `total` percent dark, `by_head` of it under the
/// viewer's head.
fn extinction_text(total: f32, by_head: Option<f32>) -> String {
    let optics = MetricColumn {
        extinct_by_head_pct: by_head,
        ..column(4.0, 70.0, total)
    };
    let reasons = optics_reasons_with(&optics, None, false);
    let [reason] = reasons.as_slice() else {
        panic!("one reason: {reasons:?}");
    };
    assert_eq!(reason.kind, ReasonKind::OpticalExtinction);
    reason.text.clone()
}

#[test]
fn the_extinction_reason_names_its_two_causes() {
    assert_eq!(
        extinction_text(62.0, Some(41.0)),
        "About 62 % of the face reads dark (extinction): 41 % shows the viewer's own shadow, \
         21 % reads dark for other reasons."
    );
    // Half points round to even, as the whole does: 62.5 is 62 and 40.5 is 40; 63.5 is 64
    // and 41.5 is 42. The parts add up to the rounded whole.
    assert_eq!(
        extinction_text(62.5, Some(40.5)),
        "About 62 % of the face reads dark (extinction): 40 % shows the viewer's own shadow, \
         22 % reads dark for other reasons."
    );
    assert_eq!(
        extinction_text(63.5, Some(41.5)),
        "About 64 % of the face reads dark (extinction): 42 % shows the viewer's own shadow, \
         22 % reads dark for other reasons."
    );
    // The head's share rounds to 63, above the whole of 62.
    assert_eq!(
        extinction_text(62.4, Some(62.6)),
        "About 62 % of the face reads dark (extinction): 62 % shows the viewer's own shadow, \
         0 % reads dark for other reasons."
    );
    assert_eq!(
        extinction_text(41.0, Some(0.0)),
        "About 41 % of the face reads dark (extinction): 0 % shows the viewer's own shadow, \
         41 % reads dark for other reasons."
    );
    // Without the cause, or with one that is no part of the whole, the whole stands alone.
    for unknown in [None, Some(80.0), Some(-1.0), Some(f32::NAN)] {
        assert_eq!(
            extinction_text(62.0, unknown),
            "About 62 % of the face reads dark (extinction).",
            "{unknown:?}"
        );
    }
}

/// The Roof: a table 2 wide over two facets at 45 degrees that meet in a ridge along z.
/// Light that enters its table comes back out of it after two total reflections.
fn roof() -> Vec<GpuFacetPlane> {
    let part = FRAC_1_SQRT_2;
    gpu_planes(&[
        (DVec3::Y, 0.5),
        (DVec3::new(-part, -part, 0.0), 0.5 * part),
        (DVec3::new(part, -part, 0.0), 0.5 * part),
        (DVec3::Z, 2.0),
        (DVec3::NEG_Z, 2.0),
    ])
    .expect("usable planes")
}

/// The Plate: 8 wide and 1 thick, which is looked straight through.
fn plate() -> Vec<GpuFacetPlane> {
    gpu_planes(&[
        (DVec3::Y, 0.5),
        (DVec3::NEG_Y, 0.5),
        (DVec3::X, 4.0),
        (DVec3::NEG_X, 4.0),
        (DVec3::Z, 4.0),
        (DVec3::NEG_Z, 4.0),
    ])
    .expect("usable planes")
}

/// The figures of a colorless stone of index 1.54, its table turned `tilt_deg` from the view
/// along the z axis, under `sky` and `head`.
fn seen(planes: &[GpuFacetPlane], tilt_deg: f32, sky: &Sky, head: Head) -> GemOpticalMetrics {
    let material = GemMaterial::new_custom("analytic", 1.54, 0.0, 0.0, [0.0; 3]);
    let figures = evaluate_pose_figures(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        &material,
        (0.0, std::f32::consts::FRAC_PI_2 - tilt_deg.to_radians()),
        48,
        sky,
        head,
        MetricsWanted::CONSUMED_ONLY,
    )
    .into_display();
    assert!(figures.measured);
    figures
}

/// Fails when a cell that sends a little light through the stone is not dark, when the
/// head is named for a cell it takes nothing of, or when a window counts as dark.
///
/// The Roof turned by `a` along its ridge sends all its light back at `2 a` beside the eye.
/// Under the dome that is brightest at 45 degrees from the eye, the light of that direction is
/// `2 cos 2a sin 2a = sin 4a`. The table of index 1.54 mirrors `R = (0.54 / 2.54)^2 = 0.0452`,
/// so `1 - R = 0.9548` of the light leaves through the stone, over all rounds inside it. At
/// 1.5 degrees the eye gets `0.9548 sin 6 = 0.0998`, below the 0.18 of a lit cell; at 4
/// degrees `0.9548 sin 16 = 0.263`, above it.
#[test]
fn partial_light_is_dark_without_being_black() {
    let dim = seen(&roof(), 1.5, &Sky::mid_dome(), Head::none());
    let areas = dim.appearance.expect("a measured face has areas");
    // The end walls take a sliver of the grid; the face is dark.
    assert!(areas.extinct_pct > 90.0, "{areas:?}");
    assert_eq!(areas.extinct_by_head_pct.to_bits(), 0.0_f32.to_bits());
    assert!(
        dim.brilliance_pct > 8.0 && dim.brilliance_pct < 12.0,
        "dark, not black: {}",
        dim.brilliance_pct
    );
    let whole = areas.extinct_pct.round_ties_even();
    assert_eq!(
        extinction_text(areas.extinct_pct, Some(areas.extinct_by_head_pct)),
        format!(
            "About {whole:.0} % of the face reads dark (extinction): 0 % shows the viewer's \
             own shadow, {whole:.0} % reads dark for other reasons."
        )
    );

    let lit = seen(&roof(), 4.0, &Sky::mid_dome(), Head::none());
    let areas = lit.appearance.expect("areas");
    assert!(areas.lit_pct > 90.0, "{areas:?}");

    let window = seen(&plate(), 0.0, &Sky::standard(), Head::none());
    let areas = window.appearance.expect("areas");
    assert_eq!(areas.window_pct.to_bits(), 100.0_f32.to_bits(), "{areas:?}");
    assert_eq!(areas.extinct_pct.to_bits(), 0.0_f32.to_bits(), "{areas:?}");

    let shadowed = seen(&roof(), 0.0, &Sky::standard(), Head::soft(16.0));
    let areas = shadowed.appearance.expect("areas");
    assert_eq!(
        areas.extinct_pct.to_bits(),
        100.0_f32.to_bits(),
        "{areas:?}"
    );
    assert_eq!(
        areas.extinct_by_head_pct.to_bits(),
        100.0_f32.to_bits(),
        "{areas:?}"
    );
    assert_eq!(
        extinction_text(areas.extinct_pct, Some(areas.extinct_by_head_pct)),
        "About 100 % of the face reads dark (extinction): 100 % shows the viewer's own shadow, \
         0 % reads dark for other reasons."
    );
}

/// The worked example separates a closed solve from appearance, and the limits lesson
/// uses the same meaning of extinction.
#[test]
fn the_guide_says_that_the_face_reads_dark() {
    let example = STEPS
        .iter()
        .find(|step| step.title == "You have a working design")
        .expect("the last step of the worked example");
    assert_eq!(
        example.actions.get(1).copied(),
        Some(
            "The verdict measures extinction with the table up under Grading Tray lighting. \
             Extinction is the part of the face that reads dark and can include the viewer's shadow. \
             The verdict can flag it even when the solve produces a closed stone. \
             Try refining the angles or adding tiers, then solve again and compare the figures."
        )
    );
    let catalog = GuideCatalog::new();
    let lesson = catalog.get("solving-verdict").expect("the verdict lesson");
    let limits = lesson
        .steps
        .iter()
        .find(|step| step.title == "Where the limits come from")
        .expect("the step on the limits");
    // The lesson names no limit values (`tests/lesson_figure_texts.rs` pins the whole line);
    // what stays true is what Extinction is called.
    assert!(
        limits
            .actions
            .iter()
            .any(|action| action.starts_with("Extinction, the part of the face that reads dark:")),
        "{:?}",
        limits.actions
    );
    let lost = |action: &str| action.to_lowercase().contains("lost");
    assert!(!example.actions.iter().any(|action| lost(action)));
    assert!(!limits.actions.iter().any(|action| lost(action)));
}

/// The Rust files under `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a source folder") {
        let path = entry.expect("a source entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// `source` as one line without its comment marks and line continuations, so that a phrase
/// broken over two lines is found.
fn flattened(source: &str) -> String {
    source
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches('/')
                .trim_start_matches('!')
                .trim_end_matches('\\')
                .trim()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Fails when a text or a comment of the editor crate describes a figure the old way.
#[test]
fn no_editor_text_says_light_is_lost_or_leaks() {
    let needles = [
        concat!("lost ", "inside"),
        concat!("leaks straight ", "out"),
        concat!("trapped or ", "lost"),
        concat!("leaking ", "straight"),
    ];
    // The control: a phrase broken over two comment lines is still seen.
    let broken = concat!("/// trapped or\n", "/// lost");
    assert!(flattened(broken).contains(needles[2]));
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 100, "{} source files", files.len());
    let mut found = Vec::new();
    for file in files {
        let text = flattened(&std::fs::read_to_string(&file).expect("a readable source"));
        for needle in needles {
            if text.contains(needle) {
                found.push((file.clone(), needle));
            }
        }
    }
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn the_tilted_sentence_names_the_angle_it_was_measured_at() {
    let tilted = TiltWindowing {
        tilt_deg: 15.0,
        pct: 40.0,
    };
    let reasons = optics_reasons_with(&column(10.0, 70.0, 12.0), Some(tilted), true);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert_eq!(reasons[0].kind, ReasonKind::OpticalWindowing);
    assert_eq!(reasons[0].level, Level::Problem);
    assert!(
        reasons[0].text.contains("tilted by 15\u{b0}"),
        "{}",
        reasons[0].text
    );
    assert_eq!(
        reasons[0].text,
        "About 40 % of the face is a window when the stone is tilted by 15\u{b0}: you look \
         straight through it (windowing). Table up it is about 10 %."
    );
}

/// A figure that cannot be measured as a finite number counts as not measured: the verdict has
/// no optics, no optical reason and the unmeasured headline.
#[test]
fn non_finite_figures_count_as_not_measured() {
    for bad in [
        column(f32::NAN, 70.0, 12.0),
        column(4.0, f32::NAN, 12.0),
        column(4.0, 70.0, f32::NAN),
        column(4.0, 70.0, f32::INFINITY),
    ] {
        let inputs = closed().with_optics(Some(bad));
        assert_eq!(inputs.optics, None, "{bad:?}");
        let verdict = evaluate(&inputs);
        assert_eq!(verdict.level, Level::Good, "{bad:?}");
        assert!(verdict.reasons.is_empty(), "{bad:?}: {:?}", verdict.reasons);
        assert_eq!(verdict.headline, "Looks good: closes, no warnings.");
    }
    // A struct literal that bypasses the builder is judged the same way.
    let mut direct = closed();
    direct.optics = Some(column(f32::NAN, 70.0, 12.0));
    let verdict = evaluate(&direct);
    assert_eq!(verdict.level, Level::Good);
    assert!(verdict.reasons.is_empty(), "{:?}", verdict.reasons);
    assert_eq!(verdict.headline, "Looks good: closes, no warnings.");

    // Finite figures still count as measured.
    let measured = evaluate(&closed().with_optics(Some(sound_optics())));
    assert_eq!(measured.level, Level::Good);
    assert_eq!(
        measured.headline,
        "Looks good: closes, no warnings, little windowing."
    );
}
