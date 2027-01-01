//! Frame state: status, tables, generations, views, numbering.
//!
//! Tests of what the pipeline remembers between frames. Each says what it pins.

use super::{concave_frames::concave_design, *};
use crate::{
    cut_position::{CutPosition, MODEL_ROUGH},
    preview::{Outlines, SharedOutlines, state::plan_supersedes},
    raster::SolidStyle,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use std::sync::Mutex;

/// A pipeline that drew the concave fixture, then was asked for a design that does not solve:
/// the held-over frame, and the frame that showed it.
fn held_over_pipeline() -> (PreviewPipeline, crate::preview::RenderedFrame) {
    let fixture = Design::concave_fixture();
    let n_d = fixture.effective_refractive_index();
    let mut pipeline = PreviewPipeline::new();
    let first = pipeline
        .replan(plan_job_for(
            Arc::new(fixture.clone()),
            BTreeSet::new(),
            None,
            n_d,
        ))
        .expect("planned");
    assert!(!first.held_over, "the premise: the first frame is current");
    let masts = first.solved.expect("the fixture solves");
    let mut broken = fixture;
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let dirty = (0..broken.tiers.len()).collect();
    let frame = pipeline
        .replan(plan_job_for(Arc::new(broken), dirty, Some(masts), n_d))
        .expect("planned");
    (pipeline, frame)
}

/// A camera drag or a hover redraw after a held-over plan keeps the dimming and the
/// status line of that plan. A render step that read both from the request would bring a
/// `Reproject` or an overlay frame back bright with no banner.
#[test]
fn camera_and_hover_frames_keep_the_status_and_dimming_of_the_planned_frame() {
    let (mut pipeline, planned) = held_over_pipeline();
    assert!(planned.held_over);
    assert!(
        planned.status.contains("cannot be solved"),
        "{}",
        planned.status
    );
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let moved = pipeline
        .reproject(turned, (16, 16), ViewMode::Solid, None)
        .expect("reprojected");
    assert!(moved.held_over, "a camera frame stays dimmed");
    assert_eq!(moved.status, planned.status);
    let hovered = pipeline
        .update_overlay(FacetOverlay {
            hovered: Some(1),
            ..FacetOverlay::default()
        })
        .expect("overlay");
    assert!(hovered.held_over, "a hover frame stays dimmed");
    assert_eq!(hovered.status, planned.status);
}

/// The rough of an unsolvable design is not held over (it shows no solved tier), but
/// the status line still says the design cannot be solved.
#[test]
fn the_rough_of_an_unsolvable_design_is_undimmed_with_the_status_line() {
    let fixture = Design::concave_fixture();
    let n_d = fixture.effective_refractive_index();
    let mut pipeline = PreviewPipeline::new();
    let masts = pipeline
        .replan(plan_job_for(
            Arc::new(fixture.clone()),
            BTreeSet::new(),
            None,
            n_d,
        ))
        .expect("planned")
        .solved
        .expect("solves");
    let mut broken = fixture;
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let dirty = (0..broken.tiers.len()).collect();
    let mut job = plan_job_for(Arc::new(broken), dirty, Some(masts), n_d);
    job.cut_steps = Some(0);
    let rough = pipeline.replan(job).expect("planned");
    assert!(!rough.held_over, "the rough is drawn right");
    assert!(
        rough.status.contains("cannot be solved"),
        "{}",
        rough.status
    );
}

/// The rough of an unsolvable design with no masts at all still numbers
/// the preform's planes: the frame is not held over, says the design cannot be solved, its
/// first hover row is `Preform`, every facet is flagged as a preform one, and the plane count
/// is the design's own. The same design at one cutting step, with the previous masts or
/// without, is held over (it shows a tier).
///
/// Fails when the rough's facet map is empty (no hover rows, preform count 0, no flags), the
/// state of a map built only from aligned masts.
#[test]
fn the_rough_of_an_unsolvable_design_without_masts_numbers_the_preform_planes() {
    let fixture = Design::concave_fixture();
    let n_d = fixture.effective_refractive_index();
    let masts = PreviewPipeline::new()
        .replan(plan_job_for(
            Arc::new(fixture.clone()),
            BTreeSet::new(),
            None,
            n_d,
        ))
        .expect("planned")
        .solved
        .expect("solves");
    let mut broken = fixture;
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let broken = Arc::new(broken);
    let job_at = |steps: Option<usize>, last: Option<Vec<SolvedTier>>| {
        let dirty = (0..broken.tiers.len()).collect();
        let mut job = plan_job_for(Arc::clone(&broken), dirty, last, n_d);
        job.cut_steps = steps;
        job
    };

    let planned = crate::preview::build_planned_frame(job_at(Some(0), None));
    let planes = broken.preform.plane_count();
    assert!(planes > 0, "the premise: the preform has planes");
    assert_eq!(planned.preform_plane_count, planes);
    assert_eq!(
        planned.tables.hover_text.first().map(String::as_str),
        Some("Preform")
    );
    assert_eq!(planned.style.preform_facets, vec![true; planes]);
    let rough = PreviewPipeline::new()
        .replan(job_at(Some(0), None))
        .expect("planned");
    assert!(!rough.held_over, "the rough is drawn right");
    assert!(
        rough.status.contains("cannot be solved"),
        "{}",
        rough.status
    );

    for last in [Some(masts), None] {
        let mut pipeline = PreviewPipeline::new();
        let shown = pipeline.replan(job_at(Some(1), last)).expect("planned");
        assert!(shown.held_over, "a stone with a tier is held over");
    }
}

/// A stone that does not close is drawn as the last closed one, and the frame hands
/// out the tables of THAT stone, with `held_over` set. The tables of the stone that failed
/// to close number other facets.
#[test]
fn the_tables_of_a_frame_belong_to_the_mesh_that_was_drawn() {
    let (mut pipeline, closed) = small_planned_pipeline();
    assert!(!closed.held_over);
    let open = [(glam::Vec3::X, 1.0), (glam::Vec3::NEG_X, 1.0)];
    let frame = pipeline
        .render(reproject_request(
            &open,
            PIN_CAMERA,
            (64, 48),
            ViewMode::Solid,
        ))
        .expect("reprojected");
    assert!(frame.has_solid, "the last closed stone is drawn");
    assert!(frame.held_over);
    assert_eq!(frame.numbering, closed.numbering);
    assert_eq!(frame.tables.hover_text, closed.tables.hover_text);
    assert_eq!(
        frame.status,
        crate::mesh_cache::unbounded_sentence(&[]),
        "the reason is on the status line, in the cache's sentence (SO-05, SO-47)"
    );
}

/// The planned frame carries the finished tables and the render side shares them by
/// `Arc`, never building a facet map of its own.
#[test]
fn a_planned_frame_carries_finished_tables_shared_by_arc() {
    let planned = build_planned_frame(web_job(0, (64, 48), -1));
    assert_eq!(
        planned.tables.facet_count(),
        planned.planes.len() + planned.tools.len()
    );
    assert!(
        planned
            .tables
            .hover_text
            .iter()
            .any(|text| !text.is_empty())
    );
    let tables = Arc::clone(&planned.tables);
    let mut pipeline = PreviewPipeline::new();
    let frame = pipeline.render_planned(planned).expect("rendered");
    assert!(Arc::ptr_eq(&frame.tables, &tables), "shared, not copied");
    assert!(Arc::ptr_eq(pipeline.memory().tables(), &tables));
}

/// A `Reproject` of another stone resets the memory FIRST and applies the gear to
/// the fresh memory, keeping the palette, the preform tint and the enlarged panel, and
/// clearing the generation, tables, plan state and visible tiers. Applying the
/// gear first and then replacing the diagram memory with its default would lose the gear, and
/// the style would fall back to the default palette.
#[test]
fn a_reproject_of_another_stone_resets_first_then_applies_the_gear() {
    let mut job = web_job(3, (64, 48), 1);
    job.tint_preform = false;
    let planned = crate::preview::build_planned_frame_themed(job, true);
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(planned).expect("rendered");
    assert_eq!(pipeline.memory().generation(), 3);
    let mut planes = remembered_planes(&pipeline);
    planes[0].1 += 0.05;
    pipeline
        .render(RedrawRequest::Reproject {
            geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&planes)),
            stone_generation: 0,
            camera: PIN_CAMERA,
            size: (64, 48),
            view_mode: ViewMode::Diagram,
            gear: Some(crate::preview::GearWheel::teeth_only(80, 2.0)),
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        })
        .expect("reprojected");
    let memory = pipeline.memory();
    assert_eq!(memory.diagram.gear_teeth, 80, "the gear survives the reset");
    assert_eq!(
        memory.diagram.gear_index_offset.to_bits(),
        2.0_f64.to_bits()
    );
    assert_eq!(
        memory.diagram.enlarged_panel,
        Some(crate::diagram2d::PanelKind::Pavilion),
        "the enlarged panel stays"
    );
    assert_eq!(
        memory.style().edge_color,
        SolidStyle::high_contrast().edge_color,
        "the palette stays"
    );
    assert!(!memory.style().tint_preform, "the preform tint stays");
    assert_eq!(memory.generation(), 0);
    assert_eq!(memory.tables().facet_count(), 0);
    assert_eq!(memory.style().selected, Vec::<bool>::new());
    assert!(!memory.is_dimmed() && memory.status().is_none());
    assert!(memory.visible_tiers.is_none());
}

/// A late camera redraw of an older stone must not replace the newer planned stone or clear
/// its facet tables: the plan was already taken for rendering, so the redraw arrived after it
/// and would otherwise hide the handles until another plan lands.
#[test]
fn a_stale_reproject_keeps_the_newer_planned_stone_and_tables() {
    let planned = build_planned_frame(web_job(3, (64, 48), 1));
    let numbering = planned.tables.numbering();
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(planned).expect("rendered");
    let mut planes = remembered_planes(&pipeline);
    planes[0].1 += 0.05;
    let frame = pipeline
        .render(RedrawRequest::Reproject {
            geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&planes)),
            stone_generation: 2,
            camera: PIN_CAMERA,
            size: (64, 48),
            view_mode: ViewMode::Solid,
            gear: None,
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        })
        .expect("reprojected");
    assert_eq!(frame.numbering, numbering);
    assert_eq!(pipeline.memory().generation(), 3);
    assert_eq!(pipeline.memory().tables().numbering(), numbering);
}

/// The three independent slots of a request each keep their newest value: a queued
/// plan, a newer view and a highlight all survive one fold, also the slot that a pairing of
/// two does not name.
#[test]
fn coalesce_folds_stone_view_and_overlay_independently() {
    let planned = build_planned_frame(web_job(0, (64, 48), -1));
    let stone = planned_stone(&planned);
    let numbering = planned.tables.numbering();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let overlay = FacetOverlay {
        hovered: Some(3),
        numbering: Some(numbering),
        ..FacetOverlay::default()
    };
    let merged = RedrawRequest::coalesce(
        RedrawRequest::Planned(Box::new(planned)),
        RedrawRequest::UpdateFacetOverlay(overlay),
    );
    let merged = RedrawRequest::coalesce(
        merged,
        reproject_stone(&stone, turned, (80, 60), ViewMode::Both),
    );
    let RedrawRequest::Planned(frame) = merged else {
        panic!("the plan is still the stone of the request");
    };
    assert_eq!((frame.camera, frame.size), (turned, (80, 60)));
    assert_eq!(frame.view_mode, ViewMode::Both);
    assert_eq!(frame.overlay.as_ref().and_then(|o| o.hovered), Some(3));
}

/// A camera step queued BEFORE an older-viewed plan keeps its newer view; the plan
/// supplies the stone only.
#[test]
fn a_newer_queued_view_survives_an_older_plan() {
    let planned = build_planned_frame(web_job(0, (64, 48), -1));
    let stone = planned_stone(&planned);
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let reproject = reproject_stone(&stone, turned, (80, 60), ViewMode::Solid);
    let merged = RedrawRequest::coalesce(reproject, RedrawRequest::Planned(Box::new(planned)));
    let RedrawRequest::Planned(frame) = merged else {
        panic!("a plan replaces a queued reproject of its own stone");
    };
    assert_eq!((frame.camera, frame.size), (turned, (80, 60)));
}

/// The one generation ordering, with the provisional generation spelled out.
#[test]
fn generations_order_with_the_provisional_one_spelled_out() {
    use crate::preview::provisional_generation;
    let provisional = provisional_generation(2);
    assert!(plan_supersedes(5, 5), "a redraw of the same design");
    assert!(plan_supersedes(6, 5));
    assert!(
        !plan_supersedes(4, 5),
        "an older design never replaces a newer one"
    );
    assert!(plan_supersedes(provisional, 5));
    assert!(
        plan_supersedes(5, provisional),
        "a real frame ends a provisional one"
    );
    assert!(plan_supersedes(provisional, provisional));
    assert!(
        !plan_supersedes(5, u64::MAX),
        "only the provisional value is special"
    );
}

/// A provisional tag carries the revision of the provisional design,
/// every revision is a provisional frame for the ordering, and a real generation has none.
#[test]
fn a_provisional_tag_carries_its_design_revision() {
    use crate::preview::{
        frame_answers_revision, is_provisional_generation, provisional_generation,
        provisional_revision,
    };
    for revision in [0, 1, 7, u32::MAX] {
        let tag = provisional_generation(revision);
        assert!(is_provisional_generation(tag), "{revision}");
        assert_eq!(provisional_revision(tag), Some(revision));
        assert!(plan_supersedes(tag, 5), "{revision}");
        assert!(plan_supersedes(5, tag), "{revision}");
    }
    assert_eq!(provisional_generation(u32::MAX), u64::MAX - 1);
    assert_ne!(provisional_generation(1), provisional_generation(2));
    assert!(frame_answers_revision(3, provisional_generation(3)));
    assert!(!frame_answers_revision(3, provisional_generation(2)));
    assert!(
        !frame_answers_revision(3, 3),
        "a real generation answers none"
    );
    for real in [0, 5, u64::MAX / 2, u64::MAX] {
        assert!(!is_provisional_generation(real), "{real}");
        assert_eq!(provisional_revision(real), None, "{real}");
    }
}

/// A plan of a superseded generation is refused before it touches the memory, and
/// a plan planned before a newer camera step does not move the camera back.
#[test]
fn a_stale_plan_leaves_the_memory_and_the_newer_view_alone() {
    let mut pipeline = PreviewPipeline::new();
    let mut current = web_job(0, (64, 48), -1);
    current.generation = 5;
    pipeline.replan(current).expect("planned");

    let mut older = web_job(0, (64, 48), -1);
    older.generation = 4;
    assert!(pipeline.replan(older).is_none(), "a superseded generation");
    assert_eq!(pipeline.memory().generation(), 5);

    let mut late = web_job(0, (64, 48), -1);
    late.generation = 6;
    let late = build_planned_frame(late);
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    pipeline
        .reproject(turned, (64, 48), ViewMode::Solid, None)
        .expect("reprojected");
    pipeline.render_planned(late).expect("rendered");
    assert_eq!(pipeline.memory().generation(), 6);
    assert_eq!(
        pipeline.memory().camera(),
        Some(turned),
        "the plan was asked for before the camera step"
    );
}

/// The hover, the clicked facet and the multi-selection survive a replan
/// while the facet numbering is unchanged, and are dropped when it changes.
#[test]
fn a_replan_keeps_the_highlight_only_while_the_numbering_is_unchanged() {
    let (mut pipeline, _) = small_planned_pipeline();
    pipeline
        .update_overlay(FacetOverlay {
            hovered: Some(5),
            selected_facet: Some(6),
            multi_selected: vec![7, 8],
            ..FacetOverlay::default()
        })
        .expect("overlay");
    replan(&mut pipeline, web_job(0, SMALL, -1));
    let style = pipeline.memory().style();
    assert_eq!(style.hovered, Some(5));
    assert_eq!(style.selected_facet, Some(6));
    assert_eq!(style.multi_selected, vec![7, 8]);

    let mut other = web_job(0, (64, 48), -1);
    let mut design = pin_design();
    design.tiers.pop();
    other.design = Arc::new(design);
    replan(&mut pipeline, other);
    let style = pipeline.memory().style();
    assert_eq!(style.hovered, None, "other facets now carry those ids");
    assert_eq!(style.multi_selected, Vec::<u32>::new());
}

/// An overlay numbered for another stone is not applied, and outlines stamped for
/// another numbering are not drawn; unstamped ones always are.
#[test]
fn highlights_and_outlines_of_another_numbering_are_not_applied() {
    let (mut pipeline, frame) = small_planned_pipeline();
    let stale = FacetOverlay {
        hovered: Some(2),
        numbering: Some(frame.numbering ^ 1),
        ..FacetOverlay::default()
    };
    assert!(pipeline.update_overlay(stale).is_none());
    assert_eq!(pipeline.memory().style().hovered, None);
    let fresh = FacetOverlay {
        hovered: Some(2),
        numbering: Some(frame.numbering),
        ..FacetOverlay::default()
    };
    assert!(pipeline.update_overlay(fresh).is_some());
    assert_eq!(pipeline.memory().style().hovered, Some(2));

    let shared: SharedOutlines = Arc::new(Mutex::new(Outlines {
        provisional: vec![1],
        moved: vec![2],
        numbering: Some(5),
    }));
    let memory = WorkerMemory::with_shared(Some(Arc::clone(&shared)), None);
    let other = memory.display_style(false);
    assert!(other.provisional.is_empty() && other.moved.is_empty());
    shared.lock().expect("lock").numbering = Some(memory.tables().numbering());
    assert_eq!(memory.display_style(false).provisional, vec![1]);
    shared.lock().expect("lock").numbering = None;
    assert_eq!(memory.display_style(false).moved, vec![2]);
}

/// An escaping plane is named through the drawn planes' tables, a concave tier
/// follows the flat tiers, and an unclaimed plane names the preform.
#[test]
fn an_escaping_plane_is_named_through_the_tables_of_the_drawn_planes() {
    use crate::preview::FacetTables;
    let design = concave_design();
    let mut tables = FacetTables::default();
    tables.facet_tier = vec![None, Some(1), None];
    tables.facet_concave_tier = vec![None, None, Some(0)];
    let codes = design.tier_codes();
    let label =
        |index| crate::preview::resolve::escaping_tier_label(&design, &codes, &tables, index);
    assert_eq!(label(1), "tier 2 (Star)");
    assert_eq!(
        label(2),
        format!("tier {} (Groove)", design.tiers.len() + 1)
    );
    assert_eq!(label(0), "The preform", "a preform plane has no tier");
    assert_eq!(label(9), "The preform", "past the arrangement");
}

#[test]
fn escaping_planes_show_codes_for_blank_and_legacy_tiers() {
    let mut design = concave_design();
    "A".clone_into(&mut design.tiers[1].name);
    design.tiers[5].name.clear();
    design.concave_tiers[0].name.clear();
    let mut tables = crate::preview::FacetTables::default();
    tables.facet_tier = vec![Some(1), Some(5), None];
    tables.facet_concave_tier = vec![None, None, Some(0)];
    let codes = design.tier_codes();
    let label =
        |index| crate::preview::resolve::escaping_tier_label(&design, &codes, &tables, index);
    assert_eq!(label(0), "tier 2 (C1)");
    assert_eq!(label(1), "tier 6 (P1)");
    assert_eq!(label(2), "tier 9 (C4)");
}

/// The planned frame of the pin design with `planes` put in place of its planes: no tools, no
/// preform walls, and tables that give every plane to tier 2, so an escaping plane is named.
fn planned_with_planes(planes: Vec<(glam::Vec3, f32)>) -> crate::preview::PlannedFrame {
    let mut planned = build_planned_frame(web_job(0, SMALL, -1));
    planned.planes = planes;
    planned.preform_plane_count = 0;
    planned.tools.clear();
    planned.placements.clear();
    planned.visible_tiers = None;
    planned.held_over = false;
    planned.unsolvable_status = None;
    let mut tables = crate::preview::FacetTables::default();
    tables.facet_tier = vec![Some(1); 8];
    planned.tables = Arc::new(tables);
    planned
}

/// Draws `planned` and then a camera frame and a hover frame of the same stone; every one
/// must be dimmed and carry `expected` as its status line.
fn assert_banner_on_planned_reproject_and_overlay(
    planned: crate::preview::PlannedFrame,
    expected: &str,
) {
    let mut pipeline = PreviewPipeline::new();
    let drawn = pipeline.render_planned(planned).expect("planned");
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let moved = pipeline
        .reproject(turned, SMALL, ViewMode::Solid, None)
        .expect("reprojected");
    let hovered = pipeline
        .update_overlay(FacetOverlay {
            hovered: Some(1),
            ..FacetOverlay::default()
        })
        .expect("overlay");
    for (what, frame) in [
        ("planned", &drawn),
        ("reproject", &moved),
        ("overlay", &hovered),
    ] {
        assert!(
            frame.held_over,
            "the {what} frame of a stone that does not close is dimmed"
        );
        assert_eq!(frame.status, expected, "the {what} frame keeps the banner");
    }
    assert!(
        pipeline.memory().is_dimmed(),
        "the memory remembers the dimming"
    );
}

/// An `Unbounded` stone is dimmed and carries the tier-named sentence on the
/// planned frame, on a camera frame and on a hover frame, with no raw plane index. Camera
/// and hover frames that read the status from the request would come back with no
/// banner while still dimmed.
#[test]
fn an_unbounded_stone_keeps_its_tier_named_banner_on_every_frame() {
    let open = vec![(glam::Vec3::X, 1.0), (glam::Vec3::NEG_X, 1.0)];
    let planned = planned_with_planes(open);

    let mut probe = MeshCache::default();
    assert!(
        probe
            .get_or_build_geometry(&planned_stone(&planned))
            .is_none()
    );
    let Some(pleochroma::geometry::stone_metrics::SolidStatus::Unbounded { escaping }) =
        probe.status()
    else {
        panic!("the premise: two opposite planes are unbounded");
    };
    assert!(!escaping.is_empty(), "the premise: some plane escapes");
    assert_banner_on_planned_reproject_and_overlay(
        planned,
        "Tier 2 (Star) does not close the stone.",
    );
}

/// A degenerate arrangement (a flat box, four corners and no volume) is dimmed and
/// carries the cache's sentence on the planned, camera and hover frames. A
/// status that covers only `Unbounded` would draw this stone bright with no
/// status.
#[test]
fn a_degenerate_stone_is_dimmed_with_the_cache_sentence_on_every_frame() {
    let flat = vec![
        (glam::Vec3::X, 1.0),
        (glam::Vec3::NEG_X, 1.0),
        (glam::Vec3::Y, 0.0),
        (glam::Vec3::NEG_Y, 0.0),
        (glam::Vec3::Z, 1.0),
        (glam::Vec3::NEG_Z, 1.0),
    ];
    let expected = crate::mesh_cache::degenerate_sentence(4);
    assert_eq!(
        expected,
        "The planes meet in only 4 corners, so there is no solid to draw."
    );
    assert_banner_on_planned_reproject_and_overlay(planned_with_planes(flat), &expected);
}

/// An unknown view mode is no mode; the conversion refuses it instead of drawing
/// the Solid view, and the panel index does the same.
#[test]
fn unknown_ui_codes_are_refused_not_mapped_to_a_default() {
    assert_eq!(ViewMode::from_index(9), None);
    assert_eq!(panel_kind_from_index(-1), None);
    assert_eq!(panel_kind_from_index(3), None);
    assert_eq!(
        panel_kind_from_index(2),
        Some(crate::diagram2d::PanelKind::Profile)
    );
}

/// A `Reproject` of the stone just drawn, with planes an ULP off, builds no mesh
/// and hands back no masts: nothing is hashed or rebuilt from the noisy planes.
#[test]
fn a_camera_redraw_of_the_same_stone_builds_no_mesh() {
    let mut cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::new(1, 1);
    let mut edges = SolidRasterizer::new(1, 1);
    let mut memory = WorkerMemory::default();
    let planned = build_planned_frame(web_job(0, (64, 48), -1));
    let stone = planned_stone(&planned);
    let planned_frame = render_request(
        &mut cache,
        &mut rasterizer,
        &mut edges,
        &mut memory,
        RedrawRequest::Planned(Box::new(planned)),
    )
    .expect("rendered");
    assert_eq!(cache.build_count(), 1);
    assert!(planned_frame.solved.is_some(), "a plan brings its masts");
    let noisy: Vec<(glam::Vec3, f32)> = stone
        .halfspaces()
        .iter()
        .map(|&(normal, m)| (normal, f32::from_bits(m.to_bits().wrapping_add(1))))
        .collect();
    let frame = render_request(
        &mut cache,
        &mut rasterizer,
        &mut edges,
        &mut memory,
        reproject_stone(
            &with_halfspaces(&stone, &noisy),
            camera::orbit_step(PIN_CAMERA, 40.0, 0.0),
            (64, 48),
            ViewMode::Solid,
        ),
    )
    .expect("reprojected");
    assert_eq!(cache.build_count(), 1, "the remembered stone is drawn");
    assert!(frame.solved.is_none(), "a camera frame brings no masts");
    assert!(Arc::ptr_eq(&frame.tables, memory.tables()));
}

/// The Diagram view draws no solid: the solid image is blank and its pick buffer is
/// empty, while the diagram itself is drawn.
#[test]
fn the_diagram_view_does_not_rasterize_the_solid() {
    let mut pipeline = PreviewPipeline::new();
    let frame = pipeline
        .replan(web_job(3, (160, 120), -1))
        .expect("planned");
    assert!(frame.diagram.is_some());
    assert!(frame.pick.pick().iter().all(|&id| id == 0));
    assert!(pipeline.solid_rgba().iter().all(|&byte| byte == 0));
    let solid = pipeline
        .replan(web_job(0, (160, 120), -1))
        .expect("planned");
    assert!(solid.pick.pick().iter().any(|&id| id != 0));
}

/// The rough position of the Cut slider maps to the rough through `cut_steps`: the
/// preform planes alone.
#[test]
fn the_rough_position_maps_to_the_rough_through_cut_steps() {
    let design = pin_design();
    let position = CutPosition::from_model(MODEL_ROUGH, design.preview_step_count());
    assert_eq!(position, CutPosition::Rough);
    let mut job = desktop_job(0, (64, 48), -1);
    job.cut_steps = position.steps();
    assert_eq!(job.cut_steps, Some(0));
    let frame = build_planned_frame(job);
    assert_eq!(frame.planes.len(), frame.design.preform.planes().len());
    assert_eq!(CutPosition::Finished.steps(), None);
}

/// A planned frame wires the whole wheel of its design into the diagram memory: the tooth
/// count (a negative gear is its count), the index offset, the symmetry order, the mirror
/// flag and the enlarged panel, and the frame's layout carries the same gear. Values other
/// than the defaults (96, 0, 8, mirrored, three panels) show each field is read. The offset
/// 2.1 is not exact in `f32`, so the memory holds it in `f64`, bit for bit.
///
/// Fails when a field keeps the default, is read from another field, or the offset is
/// narrowed to `f32` on the way.
#[test]
fn a_planned_frame_wires_the_wheel_of_its_design_into_the_diagram_memory() {
    let mut design = pin_design();
    design.meta.gear_teeth = -80;
    design.meta.gear_index_offset = 2.1;
    design.meta.symmetry_order = 4;
    design.meta.mirror = false;
    let mut job = web_job(3, (160, 120), 2);
    job.design = Arc::new(design);
    let mut pipeline = PreviewPipeline::new();
    let frame = replan(&mut pipeline, job);
    let memory = pipeline.memory();
    assert_eq!(
        memory.diagram.gear_teeth, 80,
        "a negative gear is its tooth count"
    );
    assert_eq!(
        memory.diagram.gear_index_offset.to_bits(),
        2.1_f64.to_bits()
    );
    assert_eq!(memory.diagram.symmetry_order, 4);
    assert!(!memory.diagram.mirror);
    assert_eq!(
        memory.diagram.enlarged_panel,
        Some(crate::diagram2d::PanelKind::Profile)
    );
    let layout = frame
        .geometry
        .expect("a closed design carries geometry")
        .diagram
        .expect("a Diagram frame carries its layout");
    assert_eq!(layout.gear_teeth, 80);
    assert_eq!(layout.panels.len(), 1, "one enlarged panel");
}
