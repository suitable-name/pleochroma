//! Held-over frames: a stone that does not close is drawn as the last closed one, in every
//! view, with that stone's own pick names, a held-over flag that leaves with the
//! stone, and tables built from the masts of the drawn stone.

use super::*;

/// The planned frame of the pin design in the view `code`, and the same stone replaced by the
/// open (unbounded) planes of two opposite faces, one generation later.
fn closed_and_open(code: u8) -> (crate::preview::PlannedFrame, crate::preview::PlannedFrame) {
    let closed = build_planned_frame(web_job(code, SMALL, -1));
    let mut open = build_planned_frame(web_job(code, SMALL, -1));
    open.planes = vec![(glam::Vec3::X, 1.0), (glam::Vec3::NEG_X, 1.0)];
    open.preform_plane_count = 0;
    open.tools.clear();
    open.placements.clear();
    open.visible_tiers = None;
    open.held_over = false;
    open.unsolvable_status = None;
    open.generation = closed.generation + 1;
    let mut tables = crate::preview::FacetTables::default();
    tables.facet_tier = vec![Some(1); 2];
    open.tables = Arc::new(tables);
    (closed, open)
}

/// An `AddTier` whose planes do not close is drawn as the last closed stone with that
/// stone's names: every picked id reads the closed stone's hover text, the Diagram view still
/// shows its diagram and the Both view its edge layer.
///
/// Fails when the held-over frame is drawn with the tables of the open arrangement (the ids
/// then name other facets), or when the held-over mesh is not drawn in the Diagram and Both
/// views.
#[test]
fn an_open_arrangement_is_drawn_as_the_closed_stone_in_every_view() {
    for code in [0_u8, 2, 3] {
        let (closed, open) = closed_and_open(code);
        let mut pipeline = PreviewPipeline::new();
        let first = pipeline.render_planned(closed).expect("rendered");
        let frame = pipeline.render_planned(open).expect("rendered");
        assert!(
            frame.held_over && frame.has_solid,
            "view {code}: held over and drawn"
        );
        match code {
            3 => assert!(frame.diagram.is_some(), "the held-over diagram is drawn"),
            2 => assert!(frame.has_edges, "the held-over edge layer is drawn"),
            _ => {}
        }
        let mut picked = 0_usize;
        for &id in frame.pick.pick().iter().filter(|&&id| id != 0) {
            let id = id as usize;
            picked += 1;
            assert_eq!(
                frame.tables.hover_text.get(id),
                first.tables.hover_text.get(id),
                "view {code}: id {id} names another facet"
            );
        }
        assert_eq!(picked > 0, code != 3, "view {code}: the pick buffer");
    }
}

/// Pick ids belong to the visible closed mesh while the open arrangement cannot be drawn.
#[test]
fn a_hover_on_the_held_mesh_stays_with_its_own_numbering() {
    let (closed, open) = closed_and_open(0);
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(closed).expect("closed frame");
    assert!(matches!(
        pipeline.memory().display_style(false),
        std::borrow::Cow::Borrowed(_)
    ));
    let hidden = open.tables.numbering();
    let shown = pipeline.render_planned(open).expect("held frame");
    assert_ne!(shown.numbering, hidden);
    let hover = |numbering| FacetOverlay {
        hovered: Some(0),
        numbering: Some(numbering),
        ..FacetOverlay::default()
    };
    let frame = pipeline
        .update_overlay(hover(shown.numbering))
        .expect("visible pick");
    assert!(frame.held_over);
    assert_eq!(frame.status, shown.status);
    assert_eq!(pipeline.memory().display_style(true).hovered, Some(0));
    assert_eq!(pipeline.memory().style().hovered, None);
    assert!(pipeline.update_overlay(hover(hidden)).is_none());
    assert_eq!(pipeline.memory().display_style(true).hovered, Some(0));
}

/// After the mesh cache is cleared through the pipeline (a design replaced wholesale)
/// an open arrangement draws nothing: the closed stone is forgotten with the cache.
///
/// Fails when the cache is cleared and the closed stone of the memory stays (the held-over
/// frame would then name facets of a stone that is gone), or when the clear does nothing.
#[test]
fn a_cleared_cache_leaves_no_closed_stone_to_hold_over() {
    let (closed, open) = closed_and_open(0);
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(closed).expect("rendered");
    pipeline.forget_document();
    let frame = pipeline.render_planned(open).expect("rendered");
    assert!(!frame.has_solid, "nothing closed is left to draw");
}

#[test]
fn an_overlay_after_a_replaced_document_draws_nothing() {
    let (closed, mut open) = closed_and_open(0);
    let forgotten_generation = closed.generation;
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(closed).expect("rendered");
    let remembered_view = (pipeline.memory().camera(), pipeline.memory().size());
    pipeline.forget_document();
    pipeline.forget_document();
    assert_eq!((pipeline.memory().camera(), pipeline.memory().size()), remembered_view);
    assert!(pipeline.update_overlay(FacetOverlay::default()).is_none());

    open.generation = 1;
    assert!(open.generation < forgotten_generation);
    let size = open.size;
    let camera = open.camera;
    let frame = pipeline.render_planned(open).expect("rendered");
    assert!(!frame.has_solid);
    assert_eq!(frame.tables.hover_text, [] as [String; 0]);
    assert_eq!(frame.generation, 1);
    assert_eq!(pipeline.memory().camera(), Some(camera));
    assert_eq!(pipeline.size(), size);
}

/// The held-over picture itself is dimmed, not only flagged. The style
/// it is drawn with has the dim base color, ambient and diffuse and keeps the closed stone's
/// own flags, selection and highlights; its pixels differ from the undimmed closed stone's at the
/// same camera and size while the pick buffers are equal; a closed replan is bright again.
///
/// Fails when `dim_style` is not applied to the held-over frame (the style keeps the bright
/// values and the pixels equal the undimmed twin's).
#[test]
fn a_held_over_frame_is_drawn_dimmed_and_a_closed_replan_is_bright_again() {
    let (closed, open) = closed_and_open(0);
    let again_generation = open.generation + 1;
    let mut pipeline = PreviewPipeline::new();
    // The undimmed twin: the same closed stone, never followed by the open arrangement.
    let (twin, bright) = small_planned_pipeline();
    pipeline.render_planned(closed).expect("closed frame");
    let held = pipeline.render_planned(open).expect("held-over frame");
    assert!(held.held_over && held.has_solid, "the premise");
    let drawn = pipeline.memory().display_style(true);
    assert_eq!(drawn.base_color, [120, 122, 128], "the dim base color");
    assert!(
        (drawn.ambient - 0.4).abs() < f32::EPSILON,
        "the dim ambient"
    );
    assert!(
        (drawn.diffuse - 0.35).abs() < f32::EPSILON,
        "the dim diffuse"
    );
    let closed_stone = pipeline.memory().closed.as_ref().expect("a closed stone");
    assert_eq!(drawn.flagged, closed_stone.flagged);
    assert_eq!(drawn.selected, closed_stone.selected);
    assert_eq!(drawn.hovered, closed_stone.overlay.hovered);
    assert_eq!(drawn.selected_facet, closed_stone.overlay.selected_facet);
    assert_eq!(drawn.multi_selected, closed_stone.overlay.multi_selected);
    assert_ne!(
        drawn.base_color,
        pipeline.memory().style().base_color,
        "the undimmed style of the memory keeps its own colors"
    );
    drop(drawn);
    assert_ne!(
        fnv(pipeline.solid_rgba()),
        fnv(twin.solid_rgba()),
        "the held-over picture is dimmed"
    );
    assert_eq!(
        held.pick.pick(),
        bright.pick.pick(),
        "the same mesh is picked"
    );
    let mut again = build_planned_frame(web_job(0, SMALL, -1));
    again.generation = again_generation;
    let frame = pipeline.render_planned(again).expect("closed replan");
    assert!(!frame.held_over && !pipeline.memory().is_dimmed());
    assert_eq!(
        pipeline.memory().display_style(false).base_color,
        pipeline.memory().style().base_color,
        "a closed replan is bright"
    );
    assert_eq!(fnv(pipeline.solid_rgba()), fnv(twin.solid_rgba()));
}

/// A held-over frame is not carried over to the next stone: a `Reproject` of another
/// closed stone is drawn bright with an empty status line.
///
/// Fails when the held-over flag or the banner of the earlier plan outlives the stone it was
/// raised for.
#[test]
fn a_stone_that_replaces_a_held_over_one_is_not_held_over() {
    let (closed, open) = closed_and_open(0);
    let stone = planned_stone(&closed);
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(closed).expect("rendered");
    let held = pipeline.render_planned(open).expect("rendered");
    assert!(held.held_over && !held.status.is_empty(), "the premise");
    let mut planes = stone.halfspaces();
    planes[0].1 += 0.05;
    let frame = pipeline
        .render(reproject_stone(
            &with_halfspaces(&stone, &planes),
            PIN_CAMERA,
            SMALL,
            ViewMode::Solid,
        ))
        .expect("reprojected");
    assert!(!frame.held_over, "the new stone is current");
    assert!(frame.status.is_empty(), "{}", frame.status);
}

/// The banner of an unnamed tier is a sentence and starts with a capital: `Tier 2`
/// and not `tier 2`.
///
/// Fails when the sentence is shown as the label builds it (`tier 2 does not close the stone.`).
#[test]
fn the_banner_of_an_unnamed_tier_starts_with_a_capital() {
    let (closed, mut open) = closed_and_open(0);
    Arc::make_mut(&mut open.design).tiers[1].name = String::new();
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(closed).expect("rendered");
    let frame = pipeline.render_planned(open).expect("rendered");
    assert!(
        frame.status.starts_with("Tier 2"),
        "the banner is {:?}",
        frame.status
    );
}

/// The tables of a design that cannot be solved are built from the masts it is drawn
/// with. Two tiers that differ only in their mast are two facets there; built from no masts
/// they merge into one and the facet count falls short of the planes.
///
/// Fails when the planner builds the tables of a held-over stone from `&[]` masts.
#[test]
fn two_tiers_that_differ_only_in_mast_keep_their_own_rows_when_held_over() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 1,
            mirror: false,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![
            rbc_tier("Near", 41.0, &[0.0], 0.6),
            rbc_tier("Far", 41.0, &[0.0], 0.9),
        ],
    );
    let n_d = design.effective_refractive_index();
    let mut pipeline = PreviewPipeline::new();
    let masts = pipeline
        .replan(plan_job_for(
            Arc::new(design.clone()),
            BTreeSet::new(),
            None,
            n_d,
        ))
        .expect("planned")
        .solved
        .expect("the pinned design solves");
    let mut broken = design;
    for tier in &mut broken.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let dirty = (0..broken.tiers.len()).collect();
    let planned = build_planned_frame(plan_job_for(Arc::new(broken), dirty, Some(masts), n_d));
    assert!(
        planned.held_over,
        "the premise: the design cannot be solved"
    );
    assert_eq!(
        planned.tables.facet_count(),
        planned.planes.len() + planned.tools.len(),
        "every drawn plane has its own row"
    );
    let last = planned.tables.hover_text.last().expect("a row per facet");
    assert!(
        last.contains("Far"),
        "the last row names the last tier: {last}"
    );
}
