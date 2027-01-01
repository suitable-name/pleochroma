//! Frame-pipeline tests: the pipeline's own behaviour across requests.
//!
//! Each submodule files the tests of one thing: `desktop_and_web` (the two construction
//! paths and the per-target pins), `candidate_masts` (planning a Design Paths candidate from
//! the masts it was solved with), `coalesce` (the queue fold), `concave_frames`,
//! `frame_geometry`, `frame_state`, `plan_frames` (what a job plans), `preform_wall`,
//! `unplanned_frames` (a stone drawn before any plan), `viewport_helpers` and `worker_state` (what the render side remembers between requests).
//! The fixtures all of them share are in `support`.

use super::{
    CameraPose, FacetOverlay, PlanJob, PreviewPipeline, RedrawRequest, StoneGeometryBuf, ViewMode,
    ViewSerial, WorkerMemory, build_planned_frame, panel_kind_from_index, render_request,
    view::{self, RasterLimits, ReplanBasis, ReplanInputs},
};

/// The camera module as the tests use it: the crate's own plus the one-shot drag step a
/// test wants for a drag that is a single event.
mod camera {
    use crate::preview::CameraPose;
    pub use crate::preview::camera::*;

    /// One drag step from `pose`, the sign taken at the press.
    pub fn orbit_step(pose: CameraPose, dx: f32, dy: f32) -> CameraPose {
        OrbitDrag::begin(pose).step(pose, dx, dy)
    }
}
use crate::{
    diagram2d::PanelKind,
    facet_map::{FacetKind, FacetMap},
    mesh_cache::MeshCache,
    raster::SolidRasterizer,
};
use pleochroma::geometry::{ToolPrimitive, meet_solver::MeetConstraint};
use pleochroma_cut_core::{
    Design, PreformSpec, ScheduleMeta,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};
use std::{collections::BTreeSet, sync::Arc};

mod candidate_masts;
mod coalesce;
mod concave_frames;
mod desktop_and_web;
mod diagram_frames;
mod doc_facts;
mod frame_geometry;
mod frame_state;
mod held_over_frames;
mod oversize_frames;
mod pick_recycling;
mod plan_frames;
mod preform_wall;
mod support;
mod text_frames;
mod unplanned_frames;
mod viewport_helpers;
mod worker_state;

pub(in crate::preview) use support::plan_job_for;
use support::*;

/// The Cut slider: `cut_steps` plans the stone after that many steps, `0` being the
/// preform alone.
///
/// Fails when a step count draws another set of tiers than the first `k` of the cutting
/// order, or when the rough drops the masts of the later tiers.
#[test]
fn a_cut_steps_job_plans_the_stone_after_that_many_steps() {
    let plan = |steps: Option<usize>| {
        let mut job = desktop_job(0, (160, 120), -1);
        job.cut_steps = steps;
        build_planned_frame(job)
    };
    let finished = plan(None);
    let preform = finished.design.preform.planes().len();
    let rough = plan(Some(0));
    assert_eq!(
        rough.planes.len(),
        preform,
        "the rough is the preform alone"
    );
    assert_eq!(
        rough.solved.as_ref().map(Vec::len),
        Some(finished.design.tiers.len()),
        "the masts of the whole design are chained forward, not a truncated list"
    );
    // The steps follow `Design::cutting_order()`: the pavilion section first, so the first
    // step of this top-down fixture is the girdle tier (stored index 4), sixteen planes.
    let girdle_only = plan(Some(1));
    assert_eq!(
        girdle_only.planes.len(),
        preform + 16,
        "step one is the girdle, sixteen planes"
    );
    let five = plan(Some(5));
    assert!(five.planes.len() > girdle_only.planes.len());
    assert!(five.planes.len() < finished.planes.len());
    let all = plan(Some(finished.design.tiers.len()));
    assert_eq!(all.planes, finished.planes);
}

/// The rough must still mesh: a preform alone is a closed solid, so the Cut slider's
/// first position shows a stone, never the finished gem or an empty view.
#[test]
fn the_rough_meshes_to_a_closed_solid() {
    let mut job = desktop_job(0, (160, 120), -1);
    job.cut_steps = Some(0);
    let planned = build_planned_frame(job);
    let mut cache = MeshCache::default();
    assert!(
        cache.get_or_build(&planned.planes).is_some(),
        "the preform's own planes close"
    );
}

/// A `Reproject` keeps the planned generation and the planned selection tint, and the
/// pose changes the pixels.
///
/// Fails when a camera frame forgets the plan's selection or restamps its generation.
#[test]
fn a_reproject_keeps_the_planned_style_and_follows_the_camera() {
    let mut pipeline = PreviewPipeline::new();
    assert!(
        pipeline
            .reproject(PIN_CAMERA, SMALL, ViewMode::Solid, None)
            .is_none(),
        "nothing planned yet"
    );
    replan(&mut pipeline, web_job(0, SMALL, -1));
    let before = fnv(pipeline.solid_rgba());
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let frame = pipeline
        .reproject(turned, SMALL, ViewMode::Solid, None)
        .expect("reprojected");
    assert!(frame.has_solid);
    assert_eq!(
        frame.generation, 3,
        "a reproject keeps the planned generation"
    );
    assert_ne!(
        fnv(pipeline.solid_rgba()),
        before,
        "the pose changed the pixels"
    );
    assert!(
        pipeline.memory().style().selected.iter().any(|&s| s),
        "the planned selection tint survives a camera move"
    );
}

/// The desktop's reproject planes are the planned ones round-tripped through a
/// non-idempotent `normalize()`, so they can differ by one ULP. That must not read as a
/// new design and wipe the tier highlight; a real plane move still must.
#[test]
fn a_reproject_with_ulp_noisy_planes_keeps_the_selection() {
    let (mut pipeline, _) = small_planned_pipeline();
    let planned = remembered_stone(&pipeline);
    let noisy: Vec<(glam::Vec3, f32)> = planned
        .halfspaces()
        .iter()
        .map(|&(normal, m)| {
            let bump = |v: f32| f32::from_bits(v.to_bits().wrapping_add(1));
            (
                glam::Vec3::new(bump(normal.x), normal.y, bump(normal.z)),
                bump(m),
            )
        })
        .collect();
    // The stone is reprojected whole (tools and preform count included), as an app does.
    let mut reproject = |stone: &StoneGeometryBuf| {
        pipeline
            .render(reproject_stone(
                stone,
                camera::orbit_step(PIN_CAMERA, 40.0, 0.0),
                SMALL,
                ViewMode::Solid,
            ))
            .expect("reprojected");
        pipeline.memory().style().selected.iter().any(|&s| s)
    };
    assert!(
        reproject(&with_halfspaces(&planned, &noisy)),
        "an ULP of plane noise keeps the highlight"
    );
    assert!(reproject(&planned), "and so does the exact round trip back");
    let mut moved = planned.as_ref().clone();
    moved.planes[0].d -= 0.05;
    assert!(!reproject(&moved), "a genuinely different stone resets it");
}

/// A camera-only `Reproject` of the stone the last planned frame labelled (same planes, only
/// the pose differs) hands the Solid hover its facet-name table unchanged, in every view mode.
#[test]
fn a_camera_only_reproject_keeps_the_hover_labels() {
    let (mut pipeline, _) = small_planned_pipeline();
    let labels = pipeline.memory().tables().hover_text.clone();
    assert!(
        labels.iter().any(|text| !text.is_empty()),
        "the planned frame names its facets"
    );
    let stone = remembered_stone(&pipeline);
    for (view_mode, turn) in [(0u8, 40.0), (3, 80.0)] {
        let frame = pipeline
            .render(reproject_stone(
                &stone,
                camera::orbit_step(PIN_CAMERA, turn, 0.0),
                SMALL,
                mode(view_mode),
            ))
            .expect("reprojected");
        assert_eq!(
            frame.tables.hover_text, labels,
            "view mode {view_mode}: the hover table the frame hands the UI is the planned one"
        );
        assert_eq!(pipeline.memory().tables().hover_text, labels);
    }
}

/// The other side of the same rule, pinned so the cause of an empty hover is on record: a
/// `Reproject` of a DIFFERENT stone (what New, Load and Solve send -- they never plan a frame)
/// forgets the old stone's labels and has no `Design` to build new ones from, so the frame's
/// hover table is empty and stays empty until a `Planned` frame follows. The desktop must send
/// that frame after such a redraw (see `push_viewport_after_background_solve`).
#[test]
fn a_reproject_of_another_stone_has_no_labels_until_a_planned_frame() {
    let (mut pipeline, _) = small_planned_pipeline();
    let mut planes = remembered_planes(&pipeline);
    planes[0].1 += 0.05;
    let frame = pipeline
        .render(reproject_request(
            &planes,
            PIN_CAMERA,
            SMALL,
            ViewMode::Solid,
        ))
        .expect("reprojected");
    assert!(
        frame.tables.hover_text.is_empty(),
        "no design, so no names for the new stone's facets"
    );
    // The pick buffer is of the new stone: it names facet ids the empty table cannot resolve.
    assert!(frame.pick.pick().iter().any(|&id| id != 0));
    replan(&mut pipeline, web_job(0, SMALL, -1));
    assert!(
        pipeline
            .memory()
            .tables()
            .hover_text
            .iter()
            .any(|text| !text.is_empty()),
        "a planned frame brings the names back"
    );
}
