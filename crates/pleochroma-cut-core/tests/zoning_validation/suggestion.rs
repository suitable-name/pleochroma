//! The zone suggestion on a stone shaped like a prismatic crystal (a hexagonal prism with a rough
//! skin), the case of the review finding CN-4.
//!
//! A stone with a prismatic skin and NO zones must not be offered zones. The photos alone cannot
//! promise that: the prism's faces bend the backlight into regions of different brightness, and
//! a clustering of the photos reads them as zones (six were offered, with a score of 0.9). So the
//! application suggests only from what a fit leaves unexplained, with the fit's own verdict as
//! the evidence, and these tests go the same way: the photos are fitted as ONE color, and the
//! suggestion reads the residual maps of that fit.
//!
//! The first test is the finding's confirmation on that path (uniform truth, RAW noise, the
//! eight-camera ring, default options): the fit sees no structure and nothing is offered. The
//! second shows that the same mesh still gets its boundary suggested when the stone is really
//! zoned. Both run at the size of the boundary tests, with the quick fit settings.

use std::sync::atomic::AtomicBool;

use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::rough_plan::colour_fit::{
    forward::ForwardRecords,
    solve::{ColourFit, FitConfig, ObservedView, fit_records},
    zones::{NO_LABEL, Segmentation, SuggestOptions, SuggestReport, SuggestView, suggest_zones},
};

use crate::synth::{
    ColourCase, NoiseSpec, POSITIONS, Setup, SetupSpec, hexagonal_prism_mesh, photos_forward,
    plane_error_mm, quick_fit_config,
};

/// The distance from the axis of the prism to a corner, mm.
const CIRCUMRADIUS_MM: f64 = 5.0;
/// The half height of the prism, mm.
const HALF_HEIGHT_MM: f64 = 5.0;
/// The roughness of the skin, mm: vertices move by up to this much along their outward direction,
/// which tilts the triangles by about ten degrees, inside the angle the suggestion counts as
/// tangent to a fitted shape.
const ROUGHNESS_MM: f64 = 0.04;
/// The seed of the roughness.
const MESH_SEED: u64 = 0x4E8A_6011;

/// The setup of `spec` with its cube replaced by the rough hexagonal prism: the rig, the lighting
/// and the truth are those of `spec`.
fn hexagonal_setup(spec: &SetupSpec) -> Setup {
    let mut setup = Setup::new(spec);
    setup.rough.mesh =
        hexagonal_prism_mesh(CIRCUMRADIUS_MM, HALF_HEIGHT_MM, ROUGHNESS_MM, MESH_SEED);
    setup
}

/// The segmentation as text, one block per view: a digit per working pixel (its cluster, 0 the
/// darkest) and a dot for a pixel that is not used. A failure prints it, so that the log shows
/// what the clusters follow: the thickness of the stone, or a color.
fn label_maps(segmentation: &Segmentation) -> String {
    segmentation
        .views
        .iter()
        .map(|labels| {
            let rows: Vec<String> = labels
                .labels
                .chunks(labels.width.max(1))
                .map(|row| {
                    row.iter()
                        .map(|label| {
                            if *label == NO_LABEL {
                                '.'
                            } else {
                                char::from(b'0' + *label)
                            }
                        })
                        .collect()
                })
                .collect();
            format!("view {}:\n{}", labels.view, rows.join("\n"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_hexagonal_prism_mesh_has_the_stated_size_and_a_fine_skin() {
    let mesh = hexagonal_prism_mesh(CIRCUMRADIUS_MM, HALF_HEIGHT_MM, ROUGHNESS_MM, MESH_SEED);
    let (lo, hi) = mesh.bounds();
    let apothem = CIRCUMRADIUS_MM * 3.0_f64.sqrt() / 2.0;
    let slack = 2.0 * ROUGHNESS_MM;
    assert!((hi.x - CIRCUMRADIUS_MM).abs() <= slack, "x extent {hi:?}");
    assert!((lo.x + CIRCUMRADIUS_MM).abs() <= slack, "x extent {lo:?}");
    assert!((hi.y - apothem).abs() <= slack, "y extent {hi:?}");
    assert!((lo.y + apothem).abs() <= slack, "y extent {lo:?}");
    assert!((hi.z - HALF_HEIGHT_MM).abs() <= slack, "z extent {hi:?}");
    assert!((lo.z + HALF_HEIGHT_MM).abs() <= slack, "z extent {lo:?}");
    assert!(
        mesh.triangles().len() > 4000,
        "{} triangles: the skin is too coarse",
        mesh.triangles().len()
    );
    let same = hexagonal_prism_mesh(CIRCUMRADIUS_MM, HALF_HEIGHT_MM, ROUGHNESS_MM, MESH_SEED);
    assert_eq!(
        mesh.vertices(),
        same.vertices(),
        "the mesh is deterministic"
    );
    let smooth = hexagonal_prism_mesh(CIRCUMRADIUS_MM, HALF_HEIGHT_MM, 0.0, MESH_SEED);
    assert_ne!(
        mesh.vertices(),
        smooth.vertices(),
        "the roughness moves vertices"
    );
}

/// The fit of `photos` on `records`, with the quick settings of the validation. The photos are
/// computed from records of the same rays, so the records' own Monte-Carlo variance is left out
/// of the weights (as in `recovery::fit_photos`).
fn fit_of(records: &ForwardRecords, photos: &[ObservedView], label: &str) -> ColourFit {
    let config = FitConfig {
        mc_variance_scale: 0.0,
        ..quick_fit_config(2)
    };
    fit_records(
        records,
        photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("{label}: the fit failed: {error}"))
}

/// The suggestion as the application asks for it after a fit: the residual maps of `fit` are the
/// views and the fit's own verdict is the evidence. `k` fixes the number of clusters.
fn suggest_after(setup: &Setup, fit: &ColourFit, k: Option<usize>) -> SuggestReport {
    let grid = setup.views[0].grid;
    let views: Vec<SuggestView> = fit
        .residuals
        .iter()
        .map(|map| SuggestView::from_residual(grid, map))
        .collect();
    let options = SuggestOptions {
        structure_evidence: Some(fit.suggest_zoning),
        k,
        ..SuggestOptions::default()
    };
    suggest_zones(&setup.scene(), &views, &options).expect("a suggestion report")
}

/// An UNZONED stone of the rough hexagonal prism, photographed by the ring of eight cameras with
/// the RAW sensor noise and fitted as one color, gets no zone suggestion with the default options:
/// the fit explains the prism's faces, its residual is noise, and its verdict is "no structure".
#[test]
fn an_unzoned_hexagonal_prism_gets_no_zone_suggestion_after_its_fit() {
    for colour in [ColourCase::UniformPale, ColourCase::UniformSaturated] {
        let setup = hexagonal_setup(&SetupSpec {
            colour,
            views: 8,
            grid_px: 10,
            samples: 64,
            ..SetupSpec::default()
        });
        let records = setup.trace();
        let photos = photos_forward(&records, &setup.truth, &NoiseSpec::RAW, 11);
        let fit = fit_of(&records, &photos, colour.label());
        assert!(
            !fit.suggest_zoning,
            "{}: the fit of the unzoned stone asks whether it is zoned (structured score {}, \
             residual rms {})",
            colour.label(),
            fit.structured_score,
            fit.residual_rms
        );
        let report = suggest_after(&setup, &fit, None);
        assert!(
            report.suggestions.is_empty(),
            "{}: the unzoned stone is offered zones (segmentation k = {}): {:?}\n{}",
            colour.label(),
            report.segmentation.k,
            report.suggestions,
            label_maps(&report.segmentation)
        );
    }
}

/// The same mesh with a real zone, the bicolour stone (the half space `x >= 0` against the rest),
/// still gets its boundary suggested. Its photos are fitted as ONE color (the records of the fit
/// are traced without the zone), the fit's residual shows the two halves, and the suggestion
/// reads them. The three cameras look along directions inside the boundary plane, the case the
/// suggestion's back-projection is exact for, as in `suggested_boundary_is_within_0_2_mm`.
#[test]
fn a_bicolour_hexagonal_prism_gets_its_boundary_suggested_after_a_fit_of_one_colour() {
    let spec = SetupSpec {
        colour: ColourCase::Bicolour,
        offset_mm: 0.0,
        positions: Some(vec![POSITIONS[0], (0.0, -80.0, 60.0), (0.0, 80.0, -60.0)]),
        grid_px: 10,
        samples: 64,
        ..SetupSpec::default()
    };
    let zoned = hexagonal_setup(&spec);
    let photos = photos_forward(&zoned.trace(), &zoned.truth, &NoiseSpec::RAW, 11);
    let setup = hexagonal_setup(&SetupSpec {
        colour: ColourCase::UniformPale,
        ..spec
    });
    let fit = fit_of(&setup.trace(), &photos, "the bicolour prism as one color");
    assert!(
        fit.suggest_zoning,
        "the fit of one color to the zoned stone sees no structure (structured score {}, residual \
         rms {})",
        fit.structured_score, fit.residual_rms
    );
    let report = suggest_after(&setup, &fit, Some(2));
    assert!(
        !report.suggestions.is_empty(),
        "the zoned stone gets no suggestion\n{}",
        label_maps(&report.segmentation)
    );
    let best_error = report
        .suggestions
        .iter()
        .filter_map(|suggestion| match &suggestion.shape {
            ZoneShape::HalfSpace { normal, offset } => {
                Some(plane_error_mm(*normal, *offset, DVec3::X, 0.0, 8.0))
            }
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        best_error <= 0.3,
        "no suggested half space lies within 0.3 mm of the boundary (best {best_error} mm): {:?}\n{}",
        report.suggestions,
        label_maps(&report.segmentation)
    );
}
