//! The handle machinery against a REAL solid-preview frame.
//!
//! The anchor a target places on
//! the pick frame must land on the facet the pick buffer says is there, and the web's
//! pointer <-> pick-frame mapping (a letterboxed `image-fit: contain` view) must agree
//! with the pick lookup a hover or click uses.

use super::{
    HandleKind, ScreenPoint,
    target::{DrawnFrame, HandleTarget, handle_map, target_for},
    test_support::pinned,
};
use pleochroma_cut_core::{Design, PreformSpec, ScheduleMeta};
use pleochroma_solid::{
    facet_map::FacetMap,
    preview::{
        CameraPose, PreviewPipeline, ViewMode,
        view::{ReplanBasis, ReplanInputs, contain_fit, contain_pixel, plan_job},
    },
};
use std::sync::Arc;

/// A whole on-screen pixel coordinate; negative values saturate to 0.
fn pixel(coordinate: f32) -> u32 {
    pleochroma::cast::f32_to_u32(coordinate)
}

/// A standard round brilliant, every tier pinned (so no solver runs).
fn brilliant() -> Design {
    const GIRDLE: [f64; 16] = [
        0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0,
        90.0,
    ];
    const BREAK: [f64; 16] = [
        95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0,
        85.0,
    ];
    const MAIN: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    const STAR: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 8,
            mirror: true,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![
            pinned("Table", 0.0, &[], 0.32),
            pinned("Star", 15.0, &STAR, 0.45),
            pinned("Crown Main", 34.5, &MAIN, 0.59),
            pinned("Upper Girdle", 41.0, &BREAK, 0.67),
            pinned("Girdle", 90.0, &GIRDLE, 1.0),
            pinned("Pavilion Main", -41.0, &MAIN, 0.67),
            pinned("Lower Girdle", -42.5, &BREAK, 0.68),
            pinned("Culet", -0.0, &[], 0.88),
        ],
    )
}

const CROWN_MAIN: usize = 2;

/// The frame the web's pipeline draws for `design` at 640 x 480, and what `target_for`
/// needs from it.
struct Shown {
    frame: pleochroma_solid::preview::RenderedFrame,
    map: FacetMap,
    drawn: DrawnFrame,
}

fn shown(design: &Design) -> Shown {
    shown_selecting(design, CROWN_MAIN)
}

fn shown_selecting(design: &Design, tier: usize) -> Shown {
    let mut pipeline = PreviewPipeline::new();
    let job = plan_job(ReplanInputs {
        design: Arc::new(design.clone()),
        generation: 3,
        basis: ReplanBasis::FullSolve,
        camera: CameraPose {
            roll: 0.0,
            pan: [0.0, 0.0],
            yaw: 0.6,
            pitch: 0.45,
            distance: 2.4,
        },
        size: (640, 480),
        selected_tier: Some(tier),
        custom_materials: &[],
        view_mode: ViewMode::Solid,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    });
    let frame = pipeline.replan(job).expect("a closed solid draws a frame");
    let masts = frame.solved.clone().expect("pinned tiers are solved");
    let map = handle_map(design, &masts).expect("one mast per tier");
    let drawn = DrawnFrame::of(&frame.tables, frame.held_over);
    Shown { frame, map, drawn }
}

fn target_on(shown: &Shown, design: &Design, facet: u32) -> Option<HandleTarget> {
    let geometry = shown.frame.geometry.as_ref()?;
    target_for(
        geometry,
        shown.drawn,
        &shown.map,
        design,
        CROWN_MAIN,
        Some(facet),
        false,
    )
}

/// Every crown main's target anchors on a facet the camera sees: a remembered facet that
/// faces away from the camera (or lies off screen) gives way to a visible one of the tier,
/// and the anchor pixel picks the facet the target names.
#[test]
fn every_anchor_lands_on_a_facet_the_camera_sees() {
    let design = brilliant();
    let shown = shown(&design);
    let facets = shown.map.facets_of_tier(CROWN_MAIN).to_vec();
    assert_eq!(facets.len(), 8, "eight crown mains");
    let mut moved = 0;
    for &facet in &facets {
        let target = target_on(&shown, &design, facet).expect("a crown main is visible");
        assert_eq!(target.tier, CROWN_MAIN);
        assert_eq!(target.label, "Crown Main");
        assert!(!target.provisional);
        let anchored = target.facet.expect("a facet carries the handles");
        if anchored != facet {
            moved += 1;
        }
        let anchor = target.layout.anchor;
        let picked = shown.frame.pick.facet_at(pixel(anchor.x), pixel(anchor.y));
        assert_eq!(
            picked,
            Some(anchored),
            "remembered facet {facet}: the anchor picks {picked:?}, not {anchored}"
        );
    }
    assert!(moved >= 1, "premise: some crown mains face away");
}

#[test]
fn a_click_on_a_letterboxed_view_finds_the_facet_under_a_drawn_handle_anchor() {
    let design = brilliant();
    let shown = shown(&design);
    let geometry = shown.frame.geometry.as_ref().expect("geometry");
    assert_eq!(geometry.size, (640, 480));
    // A wide 1100 x 500 logical view: the 4:3 raster gets bars left and right.
    let (view_w, view_h) = (1100.0_f32, 500.0_f32);
    let fit = contain_fit(view_w, view_h, geometry.size.0, geometry.size.1).expect("a view");
    assert!(fit.offset_x > 100.0);
    for &facet in shown.map.facets_of_tier(CROWN_MAIN) {
        let target = target_on(&shown, &design, facet).expect("centroid");
        let anchor = target.layout.anchor;
        // A point within a hair of a pixel edge could round either way.
        let on_an_edge = |v: f32| (v - v.round()).abs() < 0.05;
        if on_an_edge(anchor.x) || on_an_edge(anchor.y) {
            continue;
        }
        let Some(expected) = shown
            .frame
            .pick
            .facet_at(pixel(anchor.x.floor()), pixel(anchor.y.floor()))
        else {
            continue;
        };
        // Where the overlay draws the anchor; a click exactly there resolves through
        // the same placement the Image is drawn with, to the same pick pixel.
        let (lx, ly) = fit.to_view(anchor.x, anchor.y);
        let (px, py) = fit.to_image(lx, ly);
        let pointer = ScreenPoint::new(px, py);
        assert!(
            pointer.distance(anchor) < 1e-2,
            "anchor {anchor:?} came back as {pointer:?}"
        );
        let pixel = contain_pixel(lx, ly, view_w, view_h, geometry.size.0, geometry.size.1)
            .expect("the anchor is inside the drawn image");
        assert_eq!(shown.frame.pick.facet_at(pixel.0, pixel.1), Some(expected));
    }
}

#[test]
fn every_handle_of_a_real_facet_can_be_grabbed_at_its_drawn_tip() {
    let design = brilliant();
    let shown = shown(&design);
    let fit = contain_fit(1100.0, 500.0, 640, 480).expect("a view");
    let radius = fit.length_to_image(super::HANDLE_HIT_RADIUS_PX);
    let mut checked = 0;
    for &facet in shown.map.facets_of_tier(CROWN_MAIN) {
        let target = target_on(&shown, &design, facet).expect("centroid");
        let kinds = [HandleKind::Angle, HandleKind::Depth, HandleKind::Index];
        for kind in kinds {
            let tip = target.layout.tip(kind);
            let (lx, ly) = fit.to_view(tip.x, tip.y);
            let (px, py) = fit.to_image(lx, ly);
            let hit = target.hit(ScreenPoint::new(px, py), radius);
            // A handle whose tip lies on another's (edge-on to the view) is won by the
            // nearer tip; an edge-on handle that `usable` rejects is not grabbed; every
            // usable handle with a tip of its own is grabbed by it.
            let alone = kinds
                .into_iter()
                .filter(|&other| other != kind)
                .all(|other| target.layout.tip(other).distance(tip) > 1.0);
            if alone {
                if target.layout.usable(kind) {
                    assert_eq!(hit, Some(kind), "facet {facet} {kind:?} at ({lx}, {ly})");
                    checked += 1;
                } else {
                    assert_ne!(
                        hit,
                        Some(kind),
                        "facet {facet} {kind:?} is foreshortened and must not be grabbed"
                    );
                }
            }
        }
    }
    assert!(
        checked >= 12,
        "only {checked} handles had a tip of their own"
    );
}

/// The handle frames of `tier` against the planes the solid is drawn from: each target's
/// anchor facet has the frame's normal equal to the drawn facet's normal (the mesh's own),
/// so the handles sit on the facet. Returns how many targets had a facet on screen.
fn handle_frames_lie_on_the_drawn_facets(design: &Design, tier: usize) -> usize {
    use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh_owned};
    let shown = shown(design);
    let solved = shown.frame.solved.clone().expect("pinned tiers are solved");
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = build_solid_mesh_owned(&planes, design.preform.plane_count())
    else {
        panic!("the stone closes");
    };
    let mut checked = 0;
    for &facet in shown.map.facets_of_tier(tier) {
        let Some(geometry) = shown.frame.geometry.as_ref() else {
            break;
        };
        let Some(target) = target_for(
            geometry,
            shown.drawn,
            &shown.map,
            design,
            tier,
            Some(facet),
            false,
        ) else {
            continue;
        };
        let anchored = target.facet.expect("a facet carries the handles");
        let at = mesh
            .facet_id
            .iter()
            .position(|&id| id == anchored as usize)
            .expect("the facet is drawn");
        let drawn = mesh.normals[at].as_vec3();
        let miss = (target.frame.normal - drawn).length();
        assert!(
            miss < 1e-4,
            "facet {anchored}: the frame is off the drawn facet by {miss}"
        );
        // The three axes of the frame share one azimuth: both tangents are orthogonal to
        // the normal.
        let frame = target.frame;
        assert!(
            frame.tangent_theta().dot(frame.normal).abs() < 1e-5,
            "facet {anchored}: the angle tangent is not orthogonal to the normal"
        );
        assert!(
            frame.tangent_phi().dot(frame.normal).abs() < 1e-5,
            "facet {anchored}: the index tangent is not orthogonal to the normal"
        );
        checked += 1;
    }
    checked
}

/// A fractional index puts the handles on the facet drawn at that exact index, not on a
/// whole tooth next to it.
#[test]
fn the_handle_frame_of_a_fractional_index_lies_on_the_facet() {
    let mut design = brilliant();
    design.tiers[CROWN_MAIN].indices = vec![0.0, 12.5, 24.0, 36.5, 48.0, 60.5, 72.0, 84.5];
    let checked = handle_frames_lie_on_the_drawn_facets(&design, CROWN_MAIN);
    assert!(checked >= 3, "only {checked} crown mains had a target");
}

/// A cheater offset rotates the drawn plane; the handle frame's normal is that plane's.
#[test]
fn the_handle_frame_of_a_cheatered_tier_is_the_mesh_facet_normal() {
    let mut design = brilliant();
    design.cheater_offsets_deg.insert(CROWN_MAIN, 1.0);
    let checked = handle_frames_lie_on_the_drawn_facets(&design, CROWN_MAIN);
    assert!(checked >= 3, "only {checked} crown mains had a target");
}

/// The docs of `frame.rs` name what the code does: the facet map takes its planes from
/// `Design::planes_with_provenance` (`build.rs` reads them from the planes), reports `None`
/// for a facet without a position, and gives a facet its exact index, not a whole tooth.
#[test]
fn the_frame_docs_match_the_code() {
    let source = include_str!("frame.rs")
        .split("#[cfg(test)]")
        .next()
        .expect("the file has code");
    for stale in [
        "as `facet_map/build.rs` does",
        "bit-identical to `facet_map/build.rs`",
        "the facet map reports `0` for it",
        "a whole tooth for a facet of the mesh",
        "same f32 arithmetic the solid rasterizer's facet map uses",
        "op for op as `pleochroma_solid::facet_map` builds them",
        "with_drawn_normal",
    ] {
        assert!(!source.contains(stale), "frame.rs still says `{stale}`");
    }
    assert!(source.contains("the facet map reports `None` for it"));
}

/// A facet without a wheel position (the table) gets a frame without an index handle: no
/// index tip can be grabbed and no tooth zero is made up for it.
#[test]
fn a_table_facet_gets_no_index_handle() {
    let design = brilliant();
    let shown = shown_selecting(&design, 0);
    let geometry = shown.frame.geometry.as_ref().expect("geometry");
    let table = shown.map.facets_of_tier(0)[0];
    assert_eq!(shown.map.index_on_gear(table as usize), None);
    let target = target_for(
        geometry,
        shown.drawn,
        &shown.map,
        &design,
        0,
        Some(table),
        false,
    )
    .expect("the table is on screen");
    assert!(target.frame.is_indexless());
    let radius = 4.0;
    let on_index_tip = target.layout.index_tip;
    // The index tip is where a handle would be; the target offers none there, but a handle
    // whose tip lies elsewhere is still grabbed.
    assert_ne!(
        target.hit(on_index_tip, radius),
        Some(HandleKind::Index),
        "a facet without an index has no index handle"
    );
    assert_eq!(
        target.hit(target.layout.depth_tip, radius),
        Some(HandleKind::Depth)
    );
}

mod concave;
