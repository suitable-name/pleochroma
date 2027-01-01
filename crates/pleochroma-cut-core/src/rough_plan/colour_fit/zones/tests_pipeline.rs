//! Tests of the zone suggestion and of the joint refinement against the real forward tracer and
//! solver.
//!
//! The photos are made from the tracer's own records, so the physics agrees with the fit by
//! construction; the fixture is the one of the solver's tests (a 10 mm cube, orthographic
//! cameras, polished surface).

use std::{
    io::Write,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use glam::DVec3;
use pleochroma::{
    cast::f64_to_f32,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
};

use super::{
    NO_LABEL, RefineOptions, SuggestError, SuggestKind, SuggestOptions, SuggestView, ZoneLocks,
    ZoneParameter, parameter_value, refine_zone_geometry, segment::segment_views, suggest_zones,
    test_support::Rng,
};
use crate::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse},
    colour_fit::{
        ColourRig,
        forward::{
            ForwardInput, ForwardOptions, ForwardRecords, PanelGeom, RigLighting, SpectralModel,
            StoneIndex, SurfaceMap, ViewTraceInput, evaluate, trace_rig,
        },
        solve::{FitConfig, FitInputs, ObservedView, SmoothBasisModel},
    },
    locate::{Projection, RigProfile, Rigid, Scene, ViewPose, box_mesh},
    photometry::WorkingGrid,
    shape::RoughMesh,
};

// ---------------------------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------------------------

fn ortho_pose(position: DVec3) -> ViewPose {
    ViewPose::look_at(
        "test",
        position,
        DVec3::ZERO,
        DVec3::Z,
        Projection::Orthographic { px_per_mm: 10.0 },
        [200, 200],
    )
}

/// A square working grid over the central 8 mm of the image with at most `max_px` pixels a side.
fn window_grid(max_px: usize) -> WorkingGrid {
    WorkingGrid::fit([60, 60, 140, 140], max_px).expect("a valid region")
}

struct Fixture {
    mesh: RoughMesh,
    rig: ColourRig,
    surfaces: SurfaceMap,
    index: StoneIndex,
    zones: Option<ZonedAbsorption>,
    camera: CameraResponse,
    backlight: BacklightSpectrum,
    options: ForwardOptions,
    views: Vec<ViewTraceInput<'static>>,
}

impl Fixture {
    fn new(positions: &[(f64, f64, f64)], max_px: usize, zones: Option<ZonedAbsorption>) -> Self {
        let poses: Vec<ViewPose> = positions
            .iter()
            .map(|&(x, y, z)| ortho_pose(DVec3::new(x, y, z)))
            .collect();
        let panels: Vec<PanelGeom> = poses
            .iter()
            .map(|pose| PanelGeom::facing_camera(pose, 200.0, [400.0, 400.0]))
            .collect();
        let lighting = RigLighting::backlight(panels, positions.iter().map(|_| None).collect());
        let mut profile = RigProfile::new("test rig", poses, 1.6);
        profile.surround_n = 1.0;
        Self {
            mesh: box_mesh(DVec3::splat(5.0)).expect("a cube"),
            rig: ColourRig::new(profile, lighting),
            surfaces: SurfaceMap::polished(),
            index: StoneIndex::Rig,
            zones,
            camera: CameraResponse::from_srgb(),
            backlight: BacklightSpectrum::from_led(
                pleochroma::color::led::LedKind::closest_to_cct(5000.0),
            ),
            options: ForwardOptions {
                samples: 64,
                max_sample_factor: 1,
                threads: 2,
                ..ForwardOptions::default()
            },
            views: (0..positions.len())
                .map(|v| ViewTraceInput::new(v, window_grid(max_px)))
                .collect(),
        }
    }

    fn input(&self) -> ForwardInput<'_> {
        ForwardInput {
            mesh: &self.mesh,
            alignment: Rigid::IDENTITY,
            rig: &self.rig,
            surfaces: &self.surfaces,
            index: &self.index,
            zones: self.zones.as_ref(),
            inclusions: &[],
            camera: &self.camera,
            backlight: &self.backlight,
            views: &self.views,
            options: &self.options,
            cache_dir: None,
        }
    }

    fn trace(&self) -> ForwardRecords {
        trace_rig(&self.input(), &AtomicBool::new(false), &mut |_| {}).expect("the trace runs")
    }

    fn scene(&self) -> Scene<'_> {
        Scene::try_new(&self.mesh, &self.rig.rig, Rigid::IDENTITY).expect("a sound rig")
    }
}

fn band(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 40.0, peak,
    )]))
}

/// The base zone plus the half space `x >= offset`.
fn bicolour(offset: f64) -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(band(0.1));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset,
        },
        absorption: band(0.3),
    });
    zoned
}

/// Photos of `records` for the absorption `alpha(zone, lambda)`, the per-view `gains` and the
/// noise standard deviation `sigma` (also the stated variance).
fn synthesize(
    records: &ForwardRecords,
    alpha: &dyn Fn(usize, f64) -> f64,
    gains: &[f64],
    sigma: f64,
    seed: u64,
) -> Vec<ObservedView> {
    evaluate(records, alpha)
        .iter()
        .enumerate()
        .map(|(slot, prediction)| {
            let mut noise = Rng(seed.wrapping_mul(0x1000_0001).wrapping_add(slot as u64 + 1));
            let n = prediction.rgb.len();
            let mut values = vec![[0.0_f32; 3]; n];
            for p in 0..n {
                if !prediction.valid[p] {
                    continue;
                }
                for c in 0..3 {
                    let clean = gains[slot] * f64::from(prediction.rgb[p][c]);
                    values[p][c] = f64_to_f32(sigma.mul_add(noise.gauss(), clean));
                }
            }
            ObservedView {
                view: prediction.view,
                width: prediction.grid.width,
                height: prediction.grid.height,
                values,
                variance: vec![[f64_to_f32(sigma * sigma); 3]; n],
            }
        })
        .collect()
}

fn log_linear(a0: f64, slope: f64) -> Vec<f64> {
    // One value per band of the fit basis; the slope is per 40 nm about 540 nm.
    crate::rough_plan::colour_fit::solve::FIT_BASIS_NM
        .iter()
        .map(|&(centre, _)| a0.ln() + slope * (f64::from(centre) - 540.0) / 40.0)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Segmentation and suggestion
// ---------------------------------------------------------------------------------------------

pub(super) fn two_colour_view() -> SuggestView {
    let grid = WorkingGrid {
        width: 10,
        height: 10,
        origin: [0.0, 0.0],
        scale: 1.0,
    };
    let mut values = Vec::new();
    for y in 0..10 {
        for x in 0..10 {
            let jitter = 0.002 * ((x * 7 + y * 3) % 5) as f32;
            values.push(if x < 5 {
                [0.8 + jitter, 0.8, 0.8 - jitter]
            } else {
                [0.2 + jitter, 0.3, 0.1]
            });
        }
    }
    SuggestView {
        view: 0,
        grid,
        values,
        valid: vec![true; 100],
        kind: SuggestKind::Transmittance,
    }
}

/// Each cluster count is run only when the rule needs it (`inertia` lists only the counts
/// that ran: 1 and 2, not 3 and 4).
#[test]
fn two_colours_are_segmented_with_the_darker_cluster_first() {
    let segmentation =
        segment_views(&[two_colour_view()], &SuggestOptions::default()).expect("a segmentation");
    assert_eq!(segmentation.k, 2);
    let labels = &segmentation.views[0].labels;
    for y in 0..10 {
        for x in 0..10 {
            let expected = u8::from(x < 5);
            assert_eq!(labels[y * 10 + x], expected, "pixel ({x}, {y})");
        }
    }
    assert!(segmentation.centres[0][0] < segmentation.centres[1][0]);
    // The rule runs a count only when it needs it: k = 1 and 2 were run, and 2 explains all but
    // 5 % of the variance, so 3 and 4 were not.
    let tried: Vec<usize> = segmentation.inertia.iter().map(|&(k, _)| k).collect();
    assert_eq!(tried, [1, 2]);
}

/// A residual image of `side` x `side` pixels of seeded Gaussian noise with unit variance: a
/// stone without zones, as the residual map of a good fit shows it.
fn noise_only_view(side: usize) -> SuggestView {
    let mut noise = Rng(11);
    let values: Vec<[f32; 3]> = (0..side * side)
        .map(|_| {
            [
                f64_to_f32(noise.gauss()),
                f64_to_f32(noise.gauss()),
                f64_to_f32(noise.gauss()),
            ]
        })
        .collect();
    SuggestView {
        view: 0,
        grid: WorkingGrid {
            width: side,
            height: side,
            origin: [0.0, 0.0],
            scale: 1.0,
        },
        valid: vec![true; values.len()],
        values,
        kind: SuggestKind::Residual,
    }
}

/// Images without structure (noise) give one cluster and no suggestion.
#[test]
fn images_without_structure_give_one_cluster_and_no_suggestion() {
    let view = noise_only_view(40);
    let segmentation = segment_views(std::slice::from_ref(&view), &SuggestOptions::default())
        .expect("a segmentation");
    assert_eq!(
        segmentation.k, 1,
        "two clusters of noise do not explain 30 % more of the variance than one"
    );
    let fixture = Fixture::new(&[(0.0, -100.0, 0.0)], 10, None);
    let report =
        suggest_zones(&fixture.scene(), &[view], &SuggestOptions::default()).expect("a report");
    assert!(
        report.suggestions.is_empty(),
        "structureless images give no suggestion"
    );
}

#[test]
fn a_fit_without_structure_silences_the_suggestions() {
    let fixture = Fixture::new(&[(0.0, -100.0, 0.0)], 10, None);
    let views = [two_colour_view()];
    let silent = SuggestOptions {
        structure_evidence: Some(false),
        ..SuggestOptions::default()
    };
    let report = suggest_zones(&fixture.scene(), &views, &silent).expect("a report");
    assert_eq!(report.segmentation.k, 2, "the segmentation is still made");
    assert!(
        report.suggestions.is_empty(),
        "a fit without structure gives no suggestion"
    );
}

/// A boundary that only follows the mesh skin is not offered as a zone.
#[test]
fn a_disc_on_one_face_is_not_suggested_as_the_plane_of_that_face() {
    // One camera in front of the cube sees a darker disc in the photo, as the thickness contours
    // of an unzoned stone look. Every boundary point enters the mesh on the front face (y = -5),
    // so the plane through them is that face: it divides nothing inside the stone, and the mesh
    // normal at every point is the plane's normal, which the skin test drops. Without the test
    // the plane fits the points without a residual and scores 1.
    let fixture = Fixture::new(&[(0.0, -100.0, 0.0)], 10, None);
    let grid = fixture.views[0].grid;
    let (w, h) = (grid.width, grid.height);
    let mut values = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (
                x as f64 + 0.5 - w as f64 / 2.0,
                y as f64 + 0.5 - h as f64 / 2.0,
            );
            values.push(if dx.hypot(dy) < 3.0 {
                [0.2, 0.3, 0.1]
            } else {
                [0.8, 0.8, 0.8]
            });
        }
    }
    let view = SuggestView {
        view: 0,
        grid,
        values,
        valid: vec![true; w * h],
        kind: SuggestKind::Transmittance,
    };
    let options = SuggestOptions {
        k: Some(2),
        ..SuggestOptions::default()
    };
    let report = suggest_zones(&fixture.scene(), &[view], &options).expect("a report");
    assert_eq!(report.segmentation.k, 2, "the disc is one cluster");
    assert!(
        report
            .suggestions
            .iter()
            .all(|s| !matches!(s.shape, ZoneShape::HalfSpace { .. })),
        "the face of the stone is not a zone: {:?}",
        report.suggestions
    );
}

#[test]
fn a_boundary_that_follows_the_skin_is_not_a_zone() {
    use super::candidates::{BoundaryPoint, lies_in_skin};
    // Points on the cylinder of radius 3 about Z, on a mesh whose normals there are radial: the
    // boundary is the skin. The same points against normals along Z (the cap): the boundary
    // crosses the surface.
    let ring: Vec<(DVec3, DVec3)> = (0..12)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 12.0;
            let radial = DVec3::new(angle.cos(), angle.sin(), 0.0);
            (radial * 3.0, radial)
        })
        .collect();
    let shape = ZoneShape::CoaxialCylinder {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        r_in: 0.0,
        r_out: 3.0,
    };
    let make = |normal_of: &dyn Fn(DVec3) -> DVec3| -> Vec<BoundaryPoint> {
        ring.iter()
            .map(|&(point, radial)| BoundaryPoint {
                point,
                view: 0,
                normal: normal_of(radial),
            })
            .collect()
    };
    let kept = vec![true; ring.len()];
    assert!(lies_in_skin(&shape, &make(&|radial| radial), &kept));
    assert!(!lies_in_skin(&shape, &make(&|_| DVec3::Z), &kept));
    // A plane through the ring's middle crosses a radial skin: its normal is X, the skin's
    // normals are radial, so the plane is tangent only to the two points on the X axis.
    let plane = ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 0.0,
    };
    assert!(!lies_in_skin(&plane, &make(&|radial| radial), &kept));
}

/// Boundary points of which thirty lie in the plane x = 0 and twenty-four near the rim on one
/// side, as a stone with flat faces gives them (it shows its other half in the faces near the
/// rim). The half space through all of them follows neither; the plane most of them agree on is
/// the boundary, and only its own points are kept.
#[test]
fn stray_points_do_not_hide_the_plane_most_points_agree_on() {
    use super::candidates::{BoundaryPoint, half_space_candidate};
    let on_mesh = |point: DVec3| BoundaryPoint {
        point,
        view: 0,
        normal: DVec3::Y,
    };
    let mut points: Vec<BoundaryPoint> = (0..30)
        .map(|i| {
            on_mesh(DVec3::new(
                0.0,
                f64::from(i % 6) - 2.5,
                f64::from(i / 6) - 2.0,
            ))
        })
        .collect();
    points.extend((0..24).map(|i| {
        on_mesh(DVec3::new(
            0.07f64.mul_add(-f64::from(i), -3.0),
            1.3f64.mul_add(f64::from(i % 5), -2.6),
            0.9f64.mul_add(f64::from(i % 7), -2.7),
        ))
    }));
    let zone_side = Some(DVec3::new(-3.0, 0.0, 0.0));
    // No surface points of the clusters: the plane with the most points wins.
    let no_surface: (&[DVec3], &[DVec3]) = (&[], &[]);
    let (shape, rms, kept) =
        half_space_candidate(&points, zone_side, no_surface, 0.5, 12).expect("a half space");
    let ZoneShape::HalfSpace { normal, offset } = shape.clone() else {
        panic!("not a half space: {shape:?}");
    };
    assert!(
        normal.x < -0.999,
        "the normal points to the zone: {normal:?}"
    );
    assert!(offset.abs() < 1e-9, "offset {offset}");
    assert!(rms < 1e-9, "rms {rms}");
    assert!(
        kept[..30].iter().all(|k| *k),
        "the points of the plane are kept"
    );
    assert!(
        kept[30..].iter().all(|k| !*k),
        "the stray points are left out"
    );
}

/// A half space that fits all its points within the tolerance is taken as it is: the plane most
/// points agree on is looked for only when the plain fit is poor.
#[test]
fn a_plane_that_fits_its_points_keeps_all_of_them() {
    use super::candidates::{BoundaryPoint, half_space_candidate};
    // The points scatter by 0.2 mm about the plane x = 0, in a fixed pattern.
    let points: Vec<BoundaryPoint> = (0..30)
        .map(|i| BoundaryPoint {
            point: DVec3::new(
                0.2 * (f64::from(i % 3) - 1.0),
                f64::from(i % 6) - 2.5,
                f64::from(i / 6) - 2.0,
            ),
            view: 0,
            normal: DVec3::Y,
        })
        .collect();
    let no_surface: (&[DVec3], &[DVec3]) = (&[], &[]);
    let (shape, rms, kept) =
        half_space_candidate(&points, None, no_surface, 0.5, 12).expect("a half space");
    assert!(matches!(shape, ZoneShape::HalfSpace { .. }), "{shape:?}");
    assert!(rms > 0.05 && rms < 0.5, "rms {rms}");
    assert!(kept.iter().all(|k| *k), "every point is kept");
}

/// A line of stray points can gather more boundary points in one plane than the boundary has.
/// That plane does not divide the stone the way the two clusters do, so it loses to the plane
/// that does: fourteen points in the plane x = 0, between the pixels of one cluster at negative
/// x and of the other at positive x, and sixteen stray points in the plane x = -2.4, which
/// cuts through the first cluster.
#[test]
fn a_plane_with_more_points_loses_to_the_plane_that_divides_the_clusters() {
    use super::candidates::{BoundaryPoint, half_space_candidate};
    let on_mesh = |point: DVec3| BoundaryPoint {
        point,
        view: 0,
        normal: DVec3::Y,
    };
    let mut points: Vec<BoundaryPoint> = (0..14)
        .map(|i| {
            on_mesh(DVec3::new(
                0.0,
                f64::from(i % 7) - 3.0,
                3.0 * f64::from(i / 7),
            ))
        })
        .collect();
    points.extend((0..16).map(|i| {
        on_mesh(DVec3::new(
            -2.4,
            f64::from(i % 8) - 3.5,
            1.5 * f64::from(i / 8),
        ))
    }));
    // Four columns of pixels on each side, 0.8 mm apart, the first 0.4 mm from the boundary.
    let cluster_on = |side: f64| -> Vec<DVec3> {
        (0..84)
            .map(|i| {
                let (column, rest) = (i % 4, i / 4);
                DVec3::new(
                    side * 0.8f64.mul_add(f64::from(column), 0.4),
                    f64::from(rest % 7) - 3.0,
                    1.5 * f64::from(rest / 7),
                )
            })
            .collect()
    };
    let (zone, rest) = (cluster_on(-1.0), cluster_on(1.0));
    let zone_side = Some(DVec3::new(-1.6, 0.0, 1.5));

    // With the clusters the boundary's plane wins, although the stray plane holds more points.
    let surface = (zone.as_slice(), rest.as_slice());
    let (shape, rms, kept) =
        half_space_candidate(&points, zone_side, surface, 0.5, 12).expect("a half space");
    let ZoneShape::HalfSpace { normal, offset } = shape.clone() else {
        panic!("not a half space: {shape:?}");
    };
    assert!(normal.x.abs() > 0.999, "the plane x = 0: {normal:?}");
    assert!(offset.abs() < 1e-9, "offset {offset}");
    assert!(rms < 1e-9, "rms {rms}");
    assert!(
        kept[..14].iter().all(|k| *k),
        "the points of the boundary are kept"
    );
    assert!(
        kept[14..].iter().all(|k| !*k),
        "the stray points are left out"
    );

    // Without them the count alone decides, and the stray plane is the answer.
    let no_surface: (&[DVec3], &[DVec3]) = (&[], &[]);
    let (shape, _, kept) =
        half_space_candidate(&points, zone_side, no_surface, 0.5, 12).expect("a half space");
    let ZoneShape::HalfSpace { normal, offset } = shape.clone() else {
        panic!("not a half space: {shape:?}");
    };
    assert!(
        normal.x.abs() > 0.999 && offset.mul_add(normal.x, 2.4).abs() < 1e-9,
        "the plane x = -2.4: {normal:?}, offset {offset}"
    );
    assert!(
        kept[..14].iter().all(|k| !*k) && kept[14..].iter().all(|k| *k),
        "the stray points are the ones kept"
    );
}

/// A zero or NaN `c_axis` and a side count outside 3..=12 are refused by `validate`
/// instead of making every radial candidate vanish silently.
#[test]
fn unusable_axes_and_side_counts_are_refused() {
    let view = two_colour_view();
    for options in [
        SuggestOptions {
            c_axis: Some(DVec3::ZERO),
            ..SuggestOptions::default()
        },
        SuggestOptions {
            c_axis: Some(DVec3::new(f64::NAN, 0.0, 1.0)),
            ..SuggestOptions::default()
        },
        SuggestOptions {
            prism_sides: vec![2],
            ..SuggestOptions::default()
        },
        SuggestOptions {
            prism_sides: vec![13],
            ..SuggestOptions::default()
        },
    ] {
        assert!(matches!(
            segment_views(std::slice::from_ref(&view), &options),
            Err(SuggestError::BadOptions(_))
        ));
    }
}

#[test]
fn unused_pixels_keep_no_label_and_bad_input_is_refused() {
    let mut view = two_colour_view();
    view.valid[0] = false;
    let segmentation = segment_views(&[view], &SuggestOptions::default()).expect("a segmentation");
    assert_eq!(segmentation.views[0].labels[0], NO_LABEL);

    let bad_k = SuggestOptions {
        k: Some(0),
        ..SuggestOptions::default()
    };
    assert!(matches!(
        segment_views(&[two_colour_view()], &bad_k),
        Err(SuggestError::BadOptions(_))
    ));
    assert!(matches!(
        segment_views(&[], &SuggestOptions::default()),
        Err(SuggestError::NoPixels)
    ));
    let mut short = two_colour_view();
    short.valid.pop();
    assert!(matches!(
        segment_views(&[short], &SuggestOptions::default()),
        Err(SuggestError::BadView(0))
    ));
    let mut residual = two_colour_view();
    residual.kind = SuggestKind::Residual;
    assert!(matches!(
        segment_views(&[two_colour_view(), residual], &SuggestOptions::default()),
        Err(SuggestError::MixedKinds)
    ));
}

#[test]
fn a_bicolour_boundary_is_found_in_synthetic_forward_data() {
    // Three cameras whose viewing directions lie in the boundary plane x = 0: the color step in
    // their photos is exactly at the surface trace of the plane (see the module docs of
    // `suggest` for why oblique views are biased).
    let positions = [(0.0, -100.0, 0.0), (0.0, -80.0, 60.0), (0.0, 80.0, -60.0)];
    let fixture = Fixture::new(&positions, 10, Some(bicolour(0.0)));
    let records = fixture.trace();
    let alpha = |zone: usize, lambda: f64| {
        if zone == 0 {
            0.002
        } else {
            0.25f64.mul_add((-((lambda - 570.0) / 70.0).powi(2)).exp(), 0.02)
        }
    };
    let views: Vec<SuggestView> = evaluate(&records, &alpha)
        .iter()
        .map(SuggestView::from_prediction)
        .collect();
    let options = SuggestOptions {
        k: Some(2),
        ..SuggestOptions::default()
    };
    let report = suggest_zones(&fixture.scene(), &views, &options).expect("a report");

    // Each photo is split in two uniform halves at the boundary columns.
    assert_eq!(report.segmentation.k, 2);
    for view in &report.segmentation.views {
        let side = |columns: std::ops::Range<usize>| -> Vec<u8> {
            let mut set: Vec<u8> = columns
                .flat_map(|x| (0..view.height).map(move |y| (x, y)))
                .map(|(x, y)| view.labels[y * view.width + x])
                .filter(|l| *l != NO_LABEL)
                .collect();
            set.sort_unstable();
            set.dedup();
            set
        };
        let (left, right) = (side(0..5), side(5..10));
        assert_eq!(left.len(), 1, "view {}: left half {left:?}", view.view);
        assert_eq!(right.len(), 1, "view {}: right half {right:?}", view.view);
        assert_ne!(left, right);
    }

    // Where the suggested boundary lies is checked on the same scene by
    // `suggested_boundary_is_within_0_2_mm` of the validation suite; here the labels and the
    // support of the best suggestion.
    let best = report.suggestions.first().expect("a suggestion");
    assert!(
        matches!(best.shape, ZoneShape::HalfSpace { .. }),
        "not a half space: {:?}",
        best.shape
    );
    assert!(best.score > 0.5, "score {}", best.score);
    assert!(
        best.views_supporting >= 2,
        "views {}",
        best.views_supporting
    );
    assert_eq!(best.target_label, 0);
    for pair in report.suggestions.windows(2) {
        assert!(pair[0].score >= pair[1].score, "sorted by score");
    }
}

// ---------------------------------------------------------------------------------------------
// Refinement against the photos
// ---------------------------------------------------------------------------------------------

/// Writes one progress line to stderr at most every 20 seconds, straight to the handle so the
/// test harness does not hold it back until the test ends.
struct Heartbeat {
    label: &'static str,
    start: Instant,
    last: Instant,
}

impl Heartbeat {
    /// A heartbeat for the test `label`, counting from now.
    fn new(label: &'static str) -> Self {
        let now = Instant::now();
        Self {
            label,
            start: now,
            last: now,
        }
    }

    /// Prints the label, the seconds since the start and `progress` when 20 seconds have passed
    /// since the last line.
    fn beat(&mut self, progress: &impl std::fmt::Debug) {
        if self.last.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.last = Instant::now();
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}: {} s, {progress:?}",
            self.label,
            self.start.elapsed().as_secs()
        );
    }
}

#[test]
#[ignore = "slow color-fit test (over 60 s); run with --ignored"]
fn the_refinement_moves_a_boundary_offset_of_0_3_mm_to_within_0_1_mm() {
    let positions = [
        (0.0, -100.0, 0.0),
        (-70.0, -70.0, 30.0),
        (70.0, -70.0, -30.0),
        (0.0, -80.0, 60.0),
    ];
    // The photos show the boundary at x = 0.3; the refinement starts at x = 0.
    let fixture = Fixture::new(&positions, 40, Some(bicolour(0.3)));
    let records = fixture.trace();
    let model = SmoothBasisModel::new(2);
    let mut truth = log_linear(0.03, 0.2);
    truth.extend(log_linear(0.12, -0.2));
    let alpha = |zone: usize, lambda: f64| model.alpha(zone, lambda, &truth);
    let photos = synthesize(&records, &alpha, &[1.0; 4], 0.002, 3);
    let config = FitConfig {
        seeds: 4,
        stage1_iterations: 10,
        finalists: 1,
        smoothness_sigma: 0.25,
        threads: 2,
        ..FitConfig::default()
    };
    let inputs = FitInputs {
        forward: fixture.input(),
        observed: &photos,
        config: &config,
        surfaces_for_roughness: None,
    };
    let mut heartbeat =
        Heartbeat::new("the_refinement_moves_a_boundary_offset_of_0_3_mm_to_within_0_1_mm");
    let result = refine_zone_geometry(
        &inputs,
        &bicolour(0.0),
        &ZoneLocks::new(),
        &RefineOptions {
            step_mm: 0.1,
            ..RefineOptions::default()
        },
        &AtomicBool::new(false),
        &mut |progress| heartbeat.beat(&progress),
    )
    .expect("the refinement runs");
    let offset =
        parameter_value(&result.zoned.zones[0].shape, ZoneParameter::Offset).expect("an offset");
    assert!((offset - 0.3).abs() < 0.1, "refined offset {offset}");
    assert!(result.chi2_after <= result.chi2_before);
    assert!(result.fit.is_some());
}
