//! The "latest wins" fold of a request queue ([`RedrawRequest::coalesce`]).
//!
//! A request has three independent slots (the stone, the view and the highlight) and each
//! keeps its newest value. These tests go through every pairing of two requests. The folds
//! that also need a render (a plan that keeps its labels, a highlight of a stone that was
//! replaced) are in `frame_state`.

use super::*;
use crate::preview::{GearWheel, PlannedFrame, provisional_generation};

/// The generation of the plan [`queued_planned_request`] holds (see `web_job`).
const PLAN_GENERATION: u64 = 3;

/// A queued plan of the small Solid view, and the whole stone it draws (planes, tools and
/// preform count: what an app holds and reprojects).
fn queued_planned_request() -> (RedrawRequest, StoneGeometryBuf) {
    let frame = build_planned_frame(web_job(0, SMALL, -1));
    let stone = planned_stone(&frame);
    (RedrawRequest::Planned(Box::new(frame)), stone)
}

/// The plan a request still is, or a failed test.
fn planned_of(request: RedrawRequest) -> Box<PlannedFrame> {
    match request {
        RedrawRequest::Planned(frame) => frame,
        _ => panic!("the request is no longer the plan"),
    }
}

/// A `Reproject` of `stone` (stamped with the order `stone_generation`) with its own gear and
/// highlight, asked for now.
fn reproject_of_generation(
    stone: &StoneGeometryBuf,
    stone_generation: u64,
    camera: CameraPose,
    size: (u32, u32),
    gear: Option<GearWheel>,
    overlay: Option<FacetOverlay>,
) -> RedrawRequest {
    RedrawRequest::Reproject {
        geometry: Arc::new(stone.clone()),
        stone_generation,
        camera,
        size,
        view_mode: ViewMode::Solid,
        gear,
        view_serial: ViewSerial::next(),
        overlay,
        echo: false,
    }
}

/// [`reproject_of_generation`] of a stone with the stamp of the plan.
fn reproject_with(
    stone: &StoneGeometryBuf,
    camera: CameraPose,
    size: (u32, u32),
    gear: Option<GearWheel>,
    overlay: Option<FacetOverlay>,
) -> RedrawRequest {
    reproject_of_generation(stone, PLAN_GENERATION, camera, size, gear, overlay)
}

/// A highlight of one hovered facet.
fn hover(facet: u32) -> FacetOverlay {
    FacetOverlay {
        hovered: Some(facet),
        ..FacetOverlay::default()
    }
}

/// A queued `Planned` request survives a newer camera `Reproject` of the planned stone itself:
/// the merged request is still the plan, at the newer pose, and the frame it renders carries
/// the labels.
///
/// Fails when a camera step replaces the plan (the labels are lost) or the pose is not the
/// newer one.
#[test]
fn a_queued_planned_request_survives_a_later_reproject_of_its_own_stone() {
    let (planned, stone) = queued_planned_request();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let merged = RedrawRequest::coalesce(
        planned,
        reproject_stone(&stone, turned, (80, 60), ViewMode::Solid),
    );
    let frame = planned_of(merged);
    assert_eq!((frame.camera, frame.size), (turned, (80, 60)));
    let mut pipeline = PreviewPipeline::new();
    let rendered = pipeline
        .render(RedrawRequest::Planned(frame))
        .expect("rendered");
    assert!(
        rendered
            .tables
            .hover_text
            .iter()
            .any(|text| !text.is_empty()),
        "the Design-carrying frame still fills the label table"
    );
}

/// A `Reproject` of a NEWER stone than the queued plan's replaces the plan, which describes a
/// stone that is no longer shown, and brings its own gear.
///
/// Fails when the plan outlives it (the next frame would draw the old stone) or the gear of
/// the new stone is dropped.
#[test]
fn a_reproject_of_a_newer_stone_replaces_a_queued_plan() {
    let (planned, mut stone) = queued_planned_request();
    stone.planes.pop();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let wheel = GearWheel::teeth_only(80, 2.0);
    let merged = RedrawRequest::coalesce(
        planned,
        reproject_of_generation(
            &stone,
            PLAN_GENERATION + 1,
            turned,
            (80, 60),
            Some(wheel),
            None,
        ),
    );
    let RedrawRequest::Reproject {
        geometry,
        camera,
        size,
        gear,
        ..
    } = merged
    else {
        panic!("another stone replaces the plan");
    };
    assert_eq!(geometry.planes.len(), stone.planes.len());
    assert_eq!((camera, size, gear), (turned, (80, 60), Some(wheel)));
}

/// Which request a coalesced pair is, with the stone it holds.
#[derive(Debug, PartialEq)]
enum Kept {
    /// The queued plan (of the stone with this plane count).
    Plan { planes: usize },
    /// A reproject (of the stone with this plane count and stamp).
    Reproject { planes: usize, stamp: u64 },
}

fn kept(request: RedrawRequest) -> Kept {
    match request {
        RedrawRequest::Planned(frame) => Kept::Plan {
            planes: frame.planes.len(),
        },
        RedrawRequest::Reproject {
            geometry,
            stone_generation,
            ..
        } => Kept::Reproject {
            planes: geometry.planes.len(),
            stamp: stone_generation,
        },
        RedrawRequest::UpdateFacetOverlay(_) => panic!("the pair lost its stone"),
    }
}

/// The stone a pair of requests keeps is the NEWER one, whichever request carries it: the
/// plan of generation 3 of stone B against a camera redraw of an older stone A stamped 2 (the
/// orbit while the solve ran) stays the plan, a redraw of a newer stone C stamped 4 or of a
/// provisional stone replaces it, and a redraw of the plan's own stone adds only its view.
///
/// Fails when the plan is replaced by an older stone's redraw (the edit never reaches the
/// screen while the user orbits) or a newer stone is dropped for the plan.
#[test]
fn the_newer_stone_wins_every_pairing_of_a_plan_and_a_reproject() {
    let (_, own) = queued_planned_request();
    let mut other = own.clone();
    other.planes.pop();
    let own_planes = own.planes.len();
    let other_planes = other.planes.len();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let redraw = |stone: &StoneGeometryBuf, stamp: u64| {
        reproject_of_generation(stone, stamp, turned, (80, 60), None, None)
    };
    let plan = || queued_planned_request().0;
    // A queued plan, then a redraw of the stone of another generation.
    for (stamp, expected) in [
        (PLAN_GENERATION - 1, Kept::Plan { planes: own_planes }),
        (PLAN_GENERATION, Kept::Plan { planes: own_planes }),
        (
            PLAN_GENERATION + 1,
            Kept::Reproject {
                planes: other_planes,
                stamp: PLAN_GENERATION + 1,
            },
        ),
        (
            provisional_generation(4),
            Kept::Reproject {
                planes: other_planes,
                stamp: provisional_generation(4),
            },
        ),
    ] {
        let merged = RedrawRequest::coalesce(plan(), redraw(&other, stamp));
        assert_eq!(kept(merged), expected, "plan, then redraw stamped {stamp}");
    }
    // The redraw of the plan's own stone adds the view and no stone.
    let own_redraw = RedrawRequest::coalesce(plan(), redraw(&own, PLAN_GENERATION + 5));
    assert_eq!(kept(own_redraw), Kept::Plan { planes: own_planes });
    // A queued redraw, then a plan: the plan carries the newest stone.
    let merged = RedrawRequest::coalesce(redraw(&other, provisional_generation(4)), plan());
    assert_eq!(kept(merged), Kept::Plan { planes: own_planes });
    // Two redraws keep the higher stamp, in either arrival order.
    for (first, second) in [(2, 5), (5, 2)] {
        let merged = RedrawRequest::coalesce(redraw(&own, first), redraw(&other, second));
        assert_eq!(
            kept(merged),
            Kept::Reproject {
                planes: if second > first {
                    other_planes
                } else {
                    own_planes
                },
                stamp: first.max(second),
            },
            "redraws stamped {first} then {second}"
        );
    }
}

/// A highlight that arrives behind a queued `Reproject` rides on it, with the stone, stamp,
/// camera, size and wheel of that reproject unchanged (the pairing the other tests leave
/// out).
///
/// Fails when the overlay replaces the request, drops the stamp or the wheel, or is lost.
#[test]
fn a_queued_reproject_absorbs_a_later_facet_overlay() {
    let (_, stone) = queued_planned_request();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let wheel = GearWheel::whole(80, 2.0, 6, true);
    let queued = reproject_of_generation(&stone, 4, turned, (80, 60), Some(wheel), None);
    let RedrawRequest::Reproject {
        geometry,
        stone_generation,
        camera,
        size,
        gear,
        overlay,
        ..
    } = RedrawRequest::coalesce(queued, RedrawRequest::UpdateFacetOverlay(hover(8)))
    else {
        panic!("a highlight does not replace a reproject");
    };
    assert_eq!(*geometry, stone);
    assert_eq!(stone_generation, 4);
    assert_eq!((camera, size, gear), (turned, (80, 60), Some(wheel)));
    assert_eq!(overlay, Some(hover(8)), "the newer highlight rides on it");
}

/// A facet overlay arriving behind a queued `Planned` request is folded into it, and a newer
/// `Planned` request replaces it without losing that overlay.
#[test]
fn a_queued_planned_request_absorbs_a_later_facet_overlay() {
    let (planned, _) = queued_planned_request();
    let merged = RedrawRequest::coalesce(planned, RedrawRequest::UpdateFacetOverlay(hover(3)));
    let (newer, _) = queued_planned_request();
    let merged = RedrawRequest::coalesce(merged, newer);
    let mut pipeline = PreviewPipeline::new();
    let rendered = pipeline.render(merged).expect("rendered");
    assert!(
        rendered
            .tables
            .hover_text
            .iter()
            .any(|text| !text.is_empty())
    );
    assert_eq!(pipeline.memory().style().hovered, Some(3));
}

/// Without a queued plan the newer request simply wins, and the queued highlight rides on it.
#[test]
fn a_reproject_behind_nothing_planned_still_replaces_the_queued_request() {
    let overlay = RedrawRequest::UpdateFacetOverlay(hover(5));
    let bare = StoneGeometryBuf::from_halfspaces(&[]);
    let reproject = reproject_with(&bare, PIN_CAMERA, (8, 8), None, None);
    let RedrawRequest::Reproject { overlay, .. } = RedrawRequest::coalesce(overlay, reproject)
    else {
        panic!("a reproject replaces a queued highlight");
    };
    assert_eq!(overlay, Some(hover(5)), "the highlight is kept");
}

/// Two highlights fold to the newest.
///
/// Fails when the older highlight wins or the two are merged field by field.
#[test]
fn two_overlays_fold_to_the_newest() {
    let merged = RedrawRequest::coalesce(
        RedrawRequest::UpdateFacetOverlay(FacetOverlay {
            hovered: Some(1),
            selected_facet: Some(9),
            ..FacetOverlay::default()
        }),
        RedrawRequest::UpdateFacetOverlay(hover(2)),
    );
    let RedrawRequest::UpdateFacetOverlay(overlay) = merged else {
        panic!("two highlights stay one highlight");
    };
    assert_eq!(overlay, hover(2), "no field of the older one survives");
}

/// A highlight queued before a plan rides on it, unless the plan has its own.
///
/// Fails when the queued highlight is dropped, or when it overwrites the plan's own.
#[test]
fn an_overlay_queued_before_a_plan_rides_on_it_unless_the_plan_has_its_own() {
    let (planned, _) = queued_planned_request();
    let merged = RedrawRequest::coalesce(RedrawRequest::UpdateFacetOverlay(hover(7)), planned);
    assert_eq!(planned_of(merged).overlay, Some(hover(7)));

    let (planned, _) = queued_planned_request();
    let mut own = planned_of(planned);
    own.overlay = Some(hover(9));
    let merged = RedrawRequest::coalesce(
        RedrawRequest::UpdateFacetOverlay(hover(7)),
        RedrawRequest::Planned(own),
    );
    assert_eq!(planned_of(merged).overlay, Some(hover(9)));
}

/// Two reprojects keep the view of the higher serial, the newer stone, and a gear that still
/// applies: the queued gear stays only while both requests draw the same stone.
///
/// Fails when the arrival order decides the view instead of the serial, or when a gear
/// is carried onto another stone.
#[test]
fn two_reprojects_keep_the_newest_view_and_a_gear_only_for_the_same_stone() {
    let (_, stone) = queued_planned_request();
    let mut other = stone.clone();
    other.planes[0].d -= 0.05;
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let gear = Some(GearWheel::teeth_only(80, 2.0));
    let merged_gear = |newer_stone: &StoneGeometryBuf| {
        let queued = reproject_with(&stone, PIN_CAMERA, SMALL, gear, None);
        let newer = reproject_with(newer_stone, turned, (80, 60), None, None);
        let RedrawRequest::Reproject {
            camera, size, gear, ..
        } = RedrawRequest::coalesce(queued, newer)
        else {
            panic!("two reprojects stay a reproject");
        };
        assert_eq!((camera, size), (turned, (80, 60)), "the newer view");
        gear
    };
    assert_eq!(merged_gear(&stone), gear, "the same stone keeps its gear");
    assert_eq!(merged_gear(&other), None, "another stone has no gear yet");

    // The request that was asked for later wins the view although it was queued first.
    let earlier = reproject_with(&stone, PIN_CAMERA, SMALL, None, None);
    let later = reproject_with(&stone, turned, (80, 60), None, None);
    let RedrawRequest::Reproject { camera, size, .. } = RedrawRequest::coalesce(later, earlier)
    else {
        panic!("two reprojects stay a reproject");
    };
    assert_eq!((camera, size), (turned, (80, 60)), "the higher serial wins");
}

/// [`reproject_of_generation`] as a move of the view sends it: an echo of the stone the app
/// published last.
fn echo_of_generation(stone: &StoneGeometryBuf, stone_generation: u64) -> RedrawRequest {
    let mut request =
        reproject_of_generation(stone, stone_generation, PIN_CAMERA, SMALL, None, None);
    if let RedrawRequest::Reproject { echo, .. } = &mut request {
        *echo = true;
    }
    request
}

/// The finished stone echoed by a resize after the Cut slider moved (the frame of the cut
/// had not landed yet) leaves the planned cut on screen; the next generation's echo and a
/// redraw that brings its own stone still replace it.
///
/// Fails when the echo replaces the planned cut: the picture then shows the finished stone
/// against the slider and names no cut tiers.
#[test]
fn an_echo_of_the_planned_generation_keeps_the_planned_cut() {
    let finished = planned_stone(&build_planned_frame(web_job(0, SMALL, -1)));
    let mut job = web_job(0, SMALL, -1);
    job.cut_steps = Some(1);
    let cut = build_planned_frame(job);
    let cut_planes = cut.planes.len();
    assert!(
        cut_planes < finished.planes.len(),
        "the premise: a real cut"
    );
    let mut pipeline = PreviewPipeline::new();
    pipeline.render_planned(cut).expect("rendered");

    let echoed = pipeline
        .render(echo_of_generation(&finished, PLAN_GENERATION))
        .expect("reprojected");
    assert_eq!(echoed.stone.planes.len(), cut_planes);
    let geometry = echoed.geometry.expect("the cut closes");
    assert!(geometry.visible_tiers.is_some(), "the cut is still named");

    let own = pipeline
        .render(reproject_of_generation(
            &finished,
            PLAN_GENERATION,
            PIN_CAMERA,
            SMALL,
            None,
            None,
        ))
        .expect("reprojected");
    assert_eq!(own.stone.planes.len(), finished.planes.len());
}

/// A queued redraw that brings its own stone is not replaced by a later echo of the same
/// generation; an echo of a newer one is.
#[test]
fn a_queued_stone_survives_a_later_echo_of_its_generation() {
    let (_, stone) = queued_planned_request();
    let mut other = stone.clone();
    other.planes.pop();
    let queued = || reproject_with(&other, PIN_CAMERA, SMALL, None, None);
    for (stamp, planes) in [
        (PLAN_GENERATION, other.planes.len()),
        (PLAN_GENERATION + 1, stone.planes.len()),
    ] {
        let merged = RedrawRequest::coalesce(queued(), echo_of_generation(&stone, stamp));
        assert_eq!(kept(merged), Kept::Reproject { planes, stamp });
    }
}

/// Two plans of one generation differ in their cut only (a moved Cut slider, then a parked
/// one): the queue keeps the later one, so the last cut asked for is the last drawn.
#[test]
fn the_later_of_two_cuts_of_one_generation_is_kept() {
    let plan_of = |steps: usize| {
        let mut job = web_job(0, SMALL, -1);
        job.cut_steps = Some(steps);
        build_planned_frame(job)
    };
    let later = plan_of(2);
    let tiers = later.visible_tiers.clone();
    let merged = RedrawRequest::coalesce(
        RedrawRequest::Planned(Box::new(plan_of(1))),
        RedrawRequest::Planned(Box::new(later)),
    );
    assert_eq!(planned_of(merged).visible_tiers, tiers);
}

/// Two plans keep the view of the higher serial, and a queued highlight rides on only while
/// it is numbered for the plan that carries it.
///
/// Fails when a plan queued with a newer view loses it to an older plan, or when a highlight
/// read from another numbering outlines other facets.
#[test]
fn two_plans_keep_the_newest_view_and_a_highlight_of_their_own_numbering() {
    let numbering = build_planned_frame(web_job(0, SMALL, -1))
        .tables
        .numbering();
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let queued_with = |overlay_numbering: Option<u64>| {
        let mut queued = build_planned_frame(web_job(0, SMALL, -1));
        queued.camera = turned;
        queued.size = (80, 60);
        queued.overlay = Some(FacetOverlay {
            numbering: overlay_numbering,
            ..hover(4)
        });
        RedrawRequest::Planned(Box::new(queued))
    };
    // The arriving plan was planned before the queued one, so its view is older.
    let arriving = || {
        let mut job = web_job(0, SMALL, -1);
        job.view_serial = ViewSerial::NONE;
        build_planned_frame(job)
    };

    let kept = planned_of(RedrawRequest::coalesce(
        queued_with(Some(numbering)),
        RedrawRequest::Planned(Box::new(arriving())),
    ));
    assert_eq!((kept.camera, kept.size), (turned, (80, 60)));
    assert_eq!(kept.overlay.as_ref().and_then(|o| o.hovered), Some(4));

    let dropped = planned_of(RedrawRequest::coalesce(
        queued_with(Some(numbering ^ 1)),
        RedrawRequest::Planned(Box::new(arriving())),
    ));
    assert_eq!(dropped.overlay, None, "another numbering is not carried");
}
