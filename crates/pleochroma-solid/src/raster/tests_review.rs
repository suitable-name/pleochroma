//! More regression tests of the solid-view review fixes: the diagram's hidden runs,
//! the closed solid with a library design, the thumbnail path and the label spot.

use super::{
    tests_fixes::{pixel_at, plain_style, render_square, single_ring_mesh},
    *,
};
use crate::{
    diagram2d::{DiagramConfig, DiagramStyle, PanelKind, render_diagram_single_panel},
    mesh_cache::MeshCache,
    preview::camera::fit_distance_for_radius,
};
use glam::DVec3;
use pleochroma::{
    geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh},
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};

// --- in the diagram: a hidden tail ------------------------------------------------

/// One crown facet (normal `+Y`) whose first side `c0 -> c1` is a straight cut edge with
/// vertices at the flag changes: hidden `c0 -> p1`, visible `p1 -> p2`, hidden `p2 -> c1`
/// (a groove that ends inside the facet). `visible` sets the flags of the three runs.
fn hidden_tail_mesh(runs: [bool; 3]) -> SolidMesh {
    let y = 0.3;
    let ring = [
        DVec3::new(-1.0, y, -1.0),
        DVec3::new(-1.0 / 3.0, y, -1.0),
        DVec3::new(1.0 / 3.0, y, -1.0),
        DVec3::new(1.0, y, -1.0),
        DVec3::new(1.0, y, 1.0),
        DVec3::new(-1.0, y, 1.0),
    ];
    let mut mesh = SolidMesh::default();
    for &corner in &ring {
        mesh.positions.push(corner);
        mesh.normals.push(DVec3::Y);
        mesh.facet_id.push(0);
    }
    for i in 1..5_u32 {
        mesh.indices.extend_from_slice(&[0, i, i + 1]);
    }
    mesh.rings.push((0, ring.to_vec()));
    mesh.edge_visible = Some(vec![vec![runs[0], runs[1], runs[2], true, true, true]]);
    mesh
}

/// The pixels of the crown panel of `mesh` that are exactly the edge color.
fn crown_edge_pixels(mesh: &SolidMesh) -> std::collections::BTreeSet<(u32, u32)> {
    let config = DiagramConfig {
        width: 300,
        height: 300,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    let style = DiagramStyle::default();
    let frame = render_diagram_single_panel(mesh, &config, &style, PanelKind::Crown);
    let mut pixels = std::collections::BTreeSet::new();
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            let start = (y as usize * frame.width() as usize + x as usize) * 4;
            let pixel = &frame.color()[start..start + 4];
            if pixel[..3] == style.edge_color && pixel[3] == 255 {
                pixels.insert((x, y));
            }
        }
    }
    pixels
}

#[test]
fn the_diagram_strokes_no_pixel_on_the_hidden_runs_of_an_edge() {
    let all_drawn = crown_edge_pixels(&hidden_tail_mesh([true; 3]));
    let tail = crown_edge_pixels(&hidden_tail_mesh([false, true, false]));
    // What the tail render lost against the fully drawn one is exactly the hidden runs.
    let lost: Vec<(u32, u32)> = all_drawn.difference(&tail).copied().collect();
    assert!(
        lost.len() > 20,
        "the hidden runs must not be stroked, only {} pixels vanished",
        lost.len()
    );
    assert!(tail.len() < all_drawn.len());
    // The side is horizontal or vertical on the panel; `along` is its direction.
    let span = |f: fn(&(u32, u32)) -> u32| {
        let values = lost.iter().map(f);
        (values.clone().min().unwrap_or(0), values.max().unwrap_or(0))
    };
    let (x_span, y_span) = (span(|p| p.0), span(|p| p.1));
    let along_x = x_span.1 - x_span.0 >= y_span.1 - y_span.0;
    let along: fn(&(u32, u32)) -> u32 = if along_x { |p| p.0 } else { |p| p.1 };
    let across: fn(&(u32, u32)) -> u32 = if along_x { |p| p.1 } else { |p| p.0 };
    let mut coords: Vec<u32> = lost.iter().map(along).collect();
    coords.sort_unstable();
    coords.dedup();
    let gap = coords
        .windows(2)
        .find(|pair| pair[1] - pair[0] > 3)
        .expect("the two hidden runs leave the visible run between them");
    let across_range = (
        lost.iter().map(across).min().unwrap_or(0),
        lost.iter().map(across).max().unwrap_or(0),
    );
    let visible_run = tail
        .iter()
        .filter(|p| along(p) > gap[0] && along(p) < gap[1])
        .filter(|p| (across_range.0..=across_range.1).contains(&across(p)))
        .count();
    assert!(
        visible_run >= 3,
        "the visible run between the hidden ones is still stroked, got {visible_run} px"
    );
}

// --- the closed solid, with a library design ------------------------------------

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_library_design_cut_to_a_middle_step_is_closed_with_the_tint_off() {
    use crate::live_update::{CutLimit, display_geometry};
    use pleochroma_cut_core::{Design, PreformSpec};

    let Some(text) = pleochroma_vault::test_designs::asc(
        pleochroma_vault::test_designs::TestDesign::CrackOttoStep,
    ) else {
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    let design = Design::from_asc_schedule_with_meets(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    let solved = design.solve().expect("the library design solves");
    let rough_faces = design.preform.planes().len();
    let steps = design.preview_steps().len();
    let mesh_at = |step: usize| -> SolidMesh {
        let geometry = display_geometry(&design, &solved, CutLimit::Steps(step));
        match build_solid_mesh(&geometry.planes) {
            SolidStatus::Closed(mesh) => mesh,
            other => panic!("a design cut to step {step} closes, got {other:?}"),
        }
    };
    // Which cut steps still show a rough face depends on the cutting order of the design (the
    // Cut slider walks `preview_steps`), so the step for the shade comparison is measured, not
    // assumed: the last step at or before the middle whose closed mesh still has a ring of a
    // rough plane. Step 0 is the rough alone, which has no cut, and is never used.
    let rough_step = (1..=steps / 2)
        .rev()
        .find(|&step| {
            mesh_at(step)
                .rings
                .iter()
                .any(|(id, ring)| *id < rough_faces && ring_area(ring) >= MIN_ROUGH_AREA)
        })
        .unwrap_or_else(|| {
            panic!(
                "CrackOtto-Step ({steps} steps) keeps no rough face at any step up to the middle"
            )
        });
    let mut checked_a_rough_face = false;
    let mut report = format!("measured step {rough_step} of {steps}");
    let mut checked = vec![steps / 2];
    if rough_step != steps / 2 {
        checked.push(rough_step);
    }
    for step in checked {
        let mesh = mesh_at(step);
        report = format!("{report}\n step {step}: rough rings");
        for (id, ring) in mesh.rings.iter().filter(|(id, _)| *id < rough_faces) {
            let low = ring.iter().fold(DVec3::splat(f64::MAX), |a, &p| a.min(p));
            let high = ring.iter().fold(DVec3::splat(f64::MIN), |a, &p| a.max(p));
            report = format!(
                "{report}\n  ring {id}: {} points, area {}, extent {:?}",
                ring.len(),
                ring_area(ring),
                (high - low).to_array()
            );
        }
        let shades = check_closed_and_shades(&mesh, rough_faces);
        checked_a_rough_face |= shades.compared;
        report = format!("{report}{}", shades.poses);
    }
    assert!(
        checked_a_rough_face,
        "a rough face is visible from some side; {report}"
    );
}

/// The smallest area of a rough ring that counts as a rough face on show (the stone is about
/// two units across); the crown cuts leave slivers of the rough behind that are no face.
#[cfg(not(target_arch = "wasm32"))]
const MIN_ROUGH_AREA: f64 = 0.05;

/// The area of the planar polygon `ring`: half the length of the sum of the cross products of
/// consecutive points (Newell's method).
#[cfg(not(target_arch = "wasm32"))]
fn ring_area(ring: &[DVec3]) -> f64 {
    let sum = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .fold(DVec3::ZERO, |acc, (&a, &b)| acc + a.cross(b));
    0.5 * sum.length()
}

/// What [`check_closed_and_shades`] found.
#[cfg(not(target_arch = "wasm32"))]
struct ShadeCheck {
    /// Whether a rough pixel was compared.
    compared: bool,
    /// One line per camera pose: the rough pick pixels and how many had the edge color.
    poses: String,
}

/// Renders `mesh` from above and below at four yaws and asserts the closed-solid rules: the
/// same silhouette with the tint on and off, no hole inside the silhouette, no facet-less
/// colored pixel, and the plain shade on every rough pixel with the tint off (and a different
/// one with it on). Returns whether a rough pixel was compared, with the counts per pose.
#[cfg(not(target_arch = "wasm32"))]
fn check_closed_and_shades(mesh: &SolidMesh, rough_faces: usize) -> ShadeCheck {
    let edge = SolidStyle::default().edge_color;
    let render_with = |camera: &Camera, rough: usize, tint_preform: bool| {
        render_square(
            mesh,
            camera,
            200,
            &SolidStyle {
                preform_facets: vec![true; rough],
                tint_preform,
                ..plain_style()
            },
        )
    };
    let mut checked_a_rough_face = false;
    let mut poses = String::new();
    for pitch in [0.3_f32, -0.3] {
        for yaw in [0.6_f32, 2.2, 3.8, 5.4] {
            let camera =
                Camera::new(yaw, pitch, 6.0, 42.0).expect("a fixed pose is a valid camera");
            let tinted = render_with(&camera, rough_faces, true);
            let untinted = render_with(&camera, rough_faces, false);
            let plain = render_with(&camera, 0, true);
            assert_eq!(tinted.pick(), untinted.pick(), "the same silhouette");
            let (mut rough_pixels, mut rough_edge_pixels) = (0_usize, 0_usize);
            for y in 0..200 {
                for x in 0..200 {
                    let i = y as usize * 200 + x as usize;
                    let pixel = pixel_at(&untinted, x, y);
                    if untinted.pick()[i] != 0 {
                        assert_eq!(pixel[3], 255, "no background pixel inside ({x}, {y})");
                    }
                    if pixel[3] == 255 && pixel[..3] != edge {
                        assert_ne!(untinted.pick()[i], 0, "a facet id at ({x}, {y})");
                    }
                    let id = untinted.pick()[i];
                    let rough = id != 0 && usize::try_from(id - 1).is_ok_and(|f| f < rough_faces);
                    rough_pixels += usize::from(rough);
                    rough_edge_pixels += usize::from(rough && pixel[..3] == edge);
                    if rough && pixel[..3] != edge {
                        assert_eq!(pixel, pixel_at(&plain, x, y), "plain shade at ({x}, {y})");
                        if pixel_at(&tinted, x, y)[..3] != edge {
                            assert_ne!(pixel, pixel_at(&tinted, x, y), "tinted shade");
                        }
                        checked_a_rough_face = true;
                    }
                }
            }
            poses = format!(
                "{poses}\n  yaw {yaw} pitch {pitch}: {rough_pixels} rough pick pixels, \
                 {rough_edge_pixels} of them edge-colored"
            );
        }
    }
    ShadeCheck {
        compared: checked_a_rough_face,
        poses,
    }
}

// --- the thumbnail path ----------------------------------------------------------------

/// The crate call the apps' thumbnails make (`gui/editor/templates/thumbnails.rs`: mesh
/// cache, fitted camera at yaw 0.6 and pitch 0.85, 160 px, preform tint off, the preform
/// plane count), for the rough: a design that is not cut at all.
#[test]
fn a_thumbnail_of_a_design_not_cut_all_round_has_no_hole() {
    use pleochroma_cut_core::PreformSpec;
    let planes: Vec<(glam::Vec3, f32)> = PreformSpec::block(2.0, 1.0, 2.0)
        .planes()
        .iter()
        .map(|&(normal, offset)| (normal.as_vec3(), DVec3::new(offset, 0.0, 0.0).as_vec3().x))
        .collect();
    let mut cache = MeshCache::default();
    let mesh = cache.get_or_build(&planes).expect("the rough closes");
    let camera = Camera::new(
        0.6,
        0.85,
        fit_distance_for_radius(mesh.bounding_radius()),
        DEFAULT_FOV_DEG,
    )
    .expect("the fitted distance is a valid camera");
    let render_with = |tint_preform: bool| {
        let mut raster = SolidRasterizer::new(160, 160);
        raster.render_prepared(
            mesh,
            &camera,
            &SolidStyle {
                show_orientation_marker: false,
                tint_preform,
                preform_facets: vec![true; planes.len()],
                ..SolidStyle::default()
            },
        );
        raster
    };
    let thumbnail = render_with(false);
    let covered = thumbnail.pick().iter().filter(|&&id| id != 0).count();
    assert!(
        covered > 2000,
        "the rough fills the thumbnail, got {covered} px"
    );
    assert!(thumbnail.pick_at(80, 80).is_some(), "no hole in the middle");
    assert!(
        thumbnail
            .pick()
            .iter()
            .zip(thumbnail.color().as_chunks::<4>().0)
            .all(|(&id, pixel)| id == 0 || pixel[3] == 255),
        "every covered pixel is opaque"
    );
    assert_eq!(
        thumbnail.pick(),
        render_with(true).pick(),
        "the tint never opens the stone"
    );
}

// --- the label spot ---------------------------------------------------------------------

#[test]
fn the_label_spot_of_a_triangle_lies_strictly_inside_it() {
    // A right triangle: the midpoint of its bounding box lies on the hypotenuse.
    let triangle = [
        (0.0_f32, 0.0_f32, 1.0_f32),
        (100.0, 0.0, 1.0),
        (0.0, 100.0, 1.0),
    ];
    let (area, cx, cy) = screen_centroid(&triangle);
    assert!((area - 5000.0).abs() < 1.0);
    assert!(
        cx > 1.0 && cy > 1.0 && cx + cy < 99.0,
        "({cx}, {cy}) is strictly inside"
    );
    let (min_x, max_x, min_y, max_y) = geometry::screen_bounds(&triangle);
    assert!(
        (min_x.midpoint(max_x) + min_y.midpoint(max_y) - 100.0).abs() < 1e-3,
        "the old bounding-box midpoint sits on the hypotenuse"
    );
}

#[test]
fn a_facet_label_on_a_triangle_is_drawn_wholly_on_the_facet() {
    let ring = [
        DVec3::new(-1.5, -1.5, 0.0),
        DVec3::new(1.5, -1.5, 0.0),
        DVec3::new(-1.5, 1.5, 0.0),
    ];
    let mesh = single_ring_mesh(&ring, None);
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let bare = render_square(&mesh, &camera, 128, &plain_style());
    let labeled = render_square(
        &mesh,
        &camera,
        128,
        &SolidStyle {
            facet_labels: vec!["T".to_string()],
            ..plain_style()
        },
    );
    let mut label_pixels = 0;
    for y in 0..128 {
        for x in 0..128 {
            if pixel_at(&bare, x, y) != pixel_at(&labeled, x, y) {
                label_pixels += 1;
                assert_eq!(
                    labeled.pick_at(x, y),
                    Some(0),
                    "label pixel ({x}, {y}) is off the facet"
                );
            }
        }
    }
    assert!(
        label_pixels > 3,
        "the label is drawn at all, got {label_pixels} px"
    );
}
