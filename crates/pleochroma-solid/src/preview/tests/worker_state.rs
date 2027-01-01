//! What the render side remembers between requests: which plan wins, what a hover or an orbit
//! keeps of the last frame, and how the facet numbering guards a highlight.
//!
//! They drive [`render_request`] on a [`Worker`] directly (the caches and the memory an app's
//! render thread owns). The desktop's gate, controller and plan thread stay in the desktop's
//! own tests.

use super::*;
use crate::preview::{Outlines, numbering_of_map};
use std::sync::Mutex;

/// A plan that lands after a newer view was asked for is drawn at that view: the memory keeps
/// the newest view, not the plan's own.
///
/// Fails when a late plan is drawn in the view mode it was made in (the Solid) instead of the
/// Diagram the window has since switched to.
#[test]
fn a_plan_that_lands_after_a_newer_view_is_drawn_at_that_view() {
    let mut worker = Worker::new();
    // The slow plan is made first (its serial is taken when the job is built).
    let late = planned_request(pin_design(), 0, (16, 16), 2);
    let early = planned_request(pin_design(), 0, (16, 16), 1);
    let first = worker
        .render(early)
        .expect("a Planned request always resolves");
    assert!(first.diagram.is_none(), "the Solid is drawn first");

    worker
        .render(reproject_request(
            &box_planes(0.6),
            FLAT_CAMERA,
            (16, 16),
            ViewMode::Diagram,
        ))
        .expect("a Reproject request always resolves");

    let landed = worker
        .render(late)
        .expect("the plan is newer by generation and lands");
    assert!(
        landed.diagram.is_some(),
        "the plan made at the Solid is drawn as the Diagram the window shows"
    );
}

/// A plan of generation 5 that lands after generation 6 is refused before it touches the
/// memory, so the memory stays on 6 and a hover afterwards never shows the older design.
///
/// Fails when an older plan is rendered after a newer one, or when it rewinds the generation
/// a later hover is drawn with.
#[test]
fn a_superseded_plan_leaves_the_memory_on_the_newer_generation() {
    let mut worker = Worker::new();
    let older = planned_request(pin_design(), 0, (16, 16), 5);
    let newer = worker
        .render(planned_request(pin_design(), 0, (16, 16), 6))
        .expect("generation 6 lands");
    assert_eq!(newer.generation, 6);
    assert!(
        worker.render(older).is_none(),
        "generation 5 is refused after 6"
    );
    let hover = worker
        .render(RedrawRequest::UpdateFacetOverlay(FacetOverlay {
            hovered: Some(0),
            ..FacetOverlay::default()
        }))
        .expect("a hover redraws");
    assert_eq!(hover.generation, 6, "the hover shows generation 6");
}

/// After New/Load the cache is cleared: a design that does not close must not show the
/// stone of the previous design.
///
/// Fails when the memory or the cache keeps handing the previous closed stone to a frame of
/// an open design.
#[test]
fn a_cleared_mesh_cache_shows_no_stone_of_the_previous_design() {
    let mut worker = Worker::new();
    let first = worker
        .render(planned_request(pin_design(), 0, (16, 16), 1))
        .expect("a Planned request always resolves");
    assert!(first.has_solid);

    worker.mesh_cache.clear();
    worker.memory = WorkerMemory::default();
    let open = worker
        .render(reproject_request(
            &unbounded_planes(),
            FLAT_CAMERA,
            (16, 16),
            ViewMode::Solid,
        ))
        .expect("a Reproject request always resolves");
    assert!(
        !open.has_solid,
        "no stone of the previous design is held over"
    );
}

/// After an unsolvable edit the frame is held over with the solver's sentence, and that
/// status stays through a hover and an orbit; the next solvable edit clears it. Nothing
/// replans in between: each request below is one frame.
///
/// Fails when a hover or an orbit drops the held-over flag or the status, or when a solvable
/// plan keeps them.
#[test]
fn the_status_of_an_unsolvable_edit_stays_through_hover_and_orbit() {
    let mut worker = Worker::new();
    let solved = worker
        .render(planned_request(pin_design(), 0, (16, 16), 1))
        .expect("the solvable edit lands");
    assert!(!solved.held_over && solved.status.is_empty());

    let failed = worker
        .render(planned_request(unsolvable_design(), 0, (16, 16), 2))
        .expect("the unsolvable edit lands");
    assert!(failed.held_over, "the unsolvable edit holds the stone over");
    assert!(!failed.status.is_empty(), "and says why");

    let hover = worker
        .render(RedrawRequest::UpdateFacetOverlay(FacetOverlay {
            hovered: Some(0),
            ..FacetOverlay::default()
        }))
        .expect("a hover redraws");
    assert_eq!(
        hover.status, failed.status,
        "the status stays through a hover"
    );
    assert!(hover.held_over);

    // An orbit redraws the stone the worker holds (what an app reprojects), not another one.
    let held = Arc::clone(worker.memory.geometry().expect("the held-over stone"));
    let orbit = worker
        .render(reproject_stone(
            &held,
            CameraPose {
                yaw: 1.0,
                ..FLAT_CAMERA
            },
            (16, 16),
            ViewMode::Solid,
        ))
        .expect("an orbit redraws");
    assert_eq!(orbit.status, failed.status, "and through an orbit");

    let next = worker
        .render(planned_request(pin_design(), 0, (16, 16), 3))
        .expect("the next solvable edit lands");
    assert!(
        !next.held_over && next.status.is_empty(),
        "it clears the status"
    );
}

/// A highlight stamped with a facet numbering is applied only while the stone drawn is
/// numbered the same way. A plan that renumbers the facets drops the old ids, and an overlay
/// still carrying the old stamp is not applied to it.
///
/// Fails when an old-numbering overlay is applied to a renumbered stone, when a same-numbering
/// plan drops the highlight, or when a renumbering plan keeps the old ids.
#[test]
fn a_stamped_overlay_is_applied_only_while_the_numbering_is_unchanged() {
    let mut worker = Worker::new();
    let first = worker
        .render(planned_request(pin_design(), 0, (16, 16), 1))
        .expect("a Planned request always resolves");
    let hover = |numbering: u64| {
        RedrawRequest::UpdateFacetOverlay(FacetOverlay {
            hovered: Some(0),
            numbering: Some(numbering),
            ..FacetOverlay::default()
        })
    };
    worker.render(hover(first.numbering));
    assert_eq!(
        worker.memory.style().hovered,
        Some(0),
        "an overlay of the drawn numbering is applied"
    );

    // The same design again: nothing is renumbered, the highlight stays.
    let again = worker
        .render(planned_request(pin_design(), 0, (16, 16), 2))
        .expect("a Planned request always resolves");
    assert_eq!(again.numbering, first.numbering);
    assert_eq!(worker.memory.style().hovered, Some(0));

    // A plan that renumbers the facets drops the ids read from the old numbering.
    let mut fewer = pin_design();
    fewer.tiers.pop();
    let renumbered = worker
        .render(planned_request(fewer, 0, (16, 16), 3))
        .expect("a Planned request always resolves");
    assert_ne!(renumbered.numbering, first.numbering);
    assert_eq!(worker.memory.style().hovered, None);

    // An overlay still stamped with the old numbering is not applied to the new stone ...
    worker.render(hover(first.numbering));
    assert_eq!(worker.memory.style().hovered, None);
    // ... and one stamped with the new numbering is.
    worker.render(hover(renumbered.numbering));
    assert_eq!(worker.memory.style().hovered, Some(0));
}

/// The outlines an app computes from a facet map of its own are stamped with the numbering of
/// THAT map ([`numbering_of_map`]), and the worker draws them only on a stone numbered the
/// same way. A map of another stone is dropped, not drawn on other facets.
///
/// Fails when outlines of another numbering reach the pixels, or when outlines of the drawn
/// numbering do not.
#[test]
fn outlines_are_drawn_only_when_their_map_numbers_the_facets_like_the_drawn_stone() {
    let design = pinned_design();
    let solved = design.solve().expect("every tier is pinned");
    let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("aligned");
    let map = FacetMap::from_design(&design, &masts);
    let mut fewer = pinned_design();
    fewer.tiers.pop();
    let solved_fewer = fewer.solve().expect("one tier fewer still solves");
    let masts_fewer =
        pleochroma_cut_core::AlignedMasts::new(&fewer, &solved_fewer).expect("aligned");
    let other_map = FacetMap::from_design(&fewer, &masts_fewer);
    let ids: Vec<u32> = (0..u32::try_from(map.facet_count()).expect("few facets")).collect();

    // The picture with no outline at all, and the stone's own numbering.
    let mut plain = Worker::new();
    let frame = plain
        .render(planned_request(design.clone(), 0, (64, 64), 1))
        .expect("a Planned request always resolves");
    let bare = plain.rasterizer.color().to_vec();
    assert_eq!(
        numbering_of_map(&map),
        frame.numbering,
        "the editor's map of the design numbers the facets like the drawn frame"
    );
    assert_ne!(
        numbering_of_map(&other_map),
        frame.numbering,
        "a map of another stone does not"
    );

    let drawn_with = |numbering: u64| {
        let outlines = Arc::new(Mutex::new(Outlines {
            provisional: ids.clone(),
            moved: Vec::new(),
            numbering: Some(numbering),
        }));
        let mut worker = Worker::with_outlines(outlines);
        worker
            .render(planned_request(design.clone(), 0, (64, 64), 1))
            .expect("a Planned request always resolves");
        worker.rasterizer.color().to_vec()
    };
    assert_ne!(
        drawn_with(numbering_of_map(&map)),
        bare,
        "outlines of the drawn numbering are drawn"
    );
    assert_eq!(
        drawn_with(numbering_of_map(&other_map)),
        bare,
        "outlines computed from another map are dropped"
    );
}

/// A `Reproject`/`UpdateFacetOverlay` frame carries no generation of its own; it reuses the
/// last plan's generation.
///
/// Fails when a camera-follow reproject loses the generation of the last planned frame.
#[test]
fn a_reproject_frame_carries_forward_the_last_plans_generation() {
    let mut worker = Worker::new();
    let plan_frame = worker
        .render(planned_request(pin_design(), 0, (16, 16), 42))
        .expect("a Planned request always resolves");
    assert_eq!(plan_frame.generation, 42);

    let reproject_frame = worker
        .render(reproject_stone(
            &plan_frame.stone,
            FLAT_CAMERA,
            (16, 16),
            ViewMode::Solid,
        ))
        .expect("a Reproject request always resolves");
    assert_eq!(
        reproject_frame.generation, 42,
        "a camera-follow reproject must not lose the last plan's generation"
    );
}

/// A facet-overlay update carries no camera, planes or design of its own: it re-renders at
/// whatever the worker used for its last `Reproject`/plan, and applies to BOTH the solid and
/// the diagram styles so whichever view is on screen picks it up.
///
/// Fails when the update forgets a remembered input (planes, camera, size, view mode) or the
/// diagram style does not see the highlight.
#[test]
fn facet_overlay_update_reuses_the_last_context_and_applies_to_both_styles() {
    let mut worker = Worker::new();
    worker
        .render(reproject_request(
            &box_planes(0.6),
            FLAT_CAMERA,
            (16, 16),
            ViewMode::Solid,
        ))
        .expect("a Reproject request always resolves");

    let overlay = FacetOverlay {
        hovered: Some(3),
        selected_facet: Some(5),
        multi_selected: vec![1, 2],
        provisional: vec![4],
        moved: vec![6],
        numbering: None,
    };
    worker
        .render(RedrawRequest::UpdateFacetOverlay(overlay.clone()))
        .expect(
            "memory.size is Some, so this is not the no-op case of a facet-overlay update \
             arriving before the first Planned/Reproject request",
        );

    let memory = &worker.memory;
    assert_eq!(
        memory.geometry().map(|geometry| geometry.halfspaces()),
        Some(box_planes(0.6)),
        "must reuse the last-known planes"
    );
    assert_eq!(
        memory.camera(),
        Some(FLAT_CAMERA),
        "must reuse the last-known camera pose"
    );
    assert_eq!(
        memory.size(),
        Some((16, 16)),
        "must reuse the last-known viewport size"
    );
    assert_eq!(
        memory.view_mode(),
        ViewMode::Solid,
        "must reuse the last-known view mode"
    );
    let style = memory.style();
    assert_eq!(style.hovered, overlay.hovered);
    assert_eq!(style.selected_facet, overlay.selected_facet);
    assert_eq!(style.multi_selected, overlay.multi_selected);
    assert_eq!(style.provisional, overlay.provisional);
    assert_eq!(style.moved, overlay.moved);

    // The Diagram view draws the same highlight: switching to it afterward shows it. A
    // worker that never saw the overlay draws the same diagram without it.
    let highlighted = worker
        .render(diagram_request())
        .expect("a Reproject request always resolves")
        .diagram
        .expect("the Diagram view draws a diagram");
    let plain = Worker::new()
        .render(diagram_request())
        .expect("a Reproject request always resolves")
        .diagram
        .expect("the Diagram view draws a diagram");
    assert_ne!(
        highlighted.color(),
        plain.color(),
        "the diagram's own style must agree, so switching to Diagram mode afterward shows \
         the same highlight"
    );
}

/// A `Reproject` with an unchanged plane arrangement (an ordinary camera drag or zoom) leaves
/// a previously set facet overlay in place; only a genuinely different design clears it.
///
/// Fails when an orbit at the same planes drops the hover.
#[test]
fn an_ordinary_reproject_does_not_clear_a_facet_overlay() {
    let mut worker = Worker::new();
    let reproject = || reproject_request(&box_planes(0.6), FLAT_CAMERA, (16, 16), ViewMode::Solid);
    // `memory.size` is still `None`; this is a no-op before the first frame.
    let _ = worker.render(RedrawRequest::UpdateFacetOverlay(FacetOverlay::default()));
    let _ = worker.render(reproject());
    let _ = worker.render(RedrawRequest::UpdateFacetOverlay(FacetOverlay {
        hovered: Some(7),
        ..FacetOverlay::default()
    }));

    worker
        .render(reproject())
        .expect("a Reproject request always resolves");
    assert_eq!(
        worker.memory.style().hovered,
        Some(7),
        "an orbit/zoom reproject at the SAME planes must not drop the hover"
    );
}

/// An `UpdateFacetOverlay` arriving before the worker has ever resolved a `Planned` or
/// `Reproject` request is a REAL no-op: no frame at all, not a background-colored 1 x 1
/// placeholder pushed as if it were real. See `WorkerMemory::size`'s own doc comment.
///
/// Fails when an overlay with nothing drawn yet produces a frame.
#[test]
fn update_facet_overlay_before_any_frame_resolves_to_nothing() {
    let mut worker = Worker::new();
    assert!(
        worker
            .render(RedrawRequest::UpdateFacetOverlay(FacetOverlay {
                hovered: Some(3),
                ..FacetOverlay::default()
            }))
            .is_none(),
        "no Planned/Reproject frame has ever resolved, so there is nothing to redraw, \
         and no 1x1 placeholder frame is synthesized either"
    );
}
