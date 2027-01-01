//! The render worker's loop as the threads run it: an overtaken plan and a design replaced
//! wholesale.

use super::{
    replan::{plan_job, planned_request, replan_request},
    *,
};
use super::super::{
    MeshCache, SolidRasterizer,
    render::render_request,
    request::{RedrawRequest, StampedPlan},
    state::WorkerMemory,
};
use pleochroma_solid::preview::{StoneGeometryBuf, provisional_generation, test_pins::pin_design};

mod converted;
mod pictures;

/// Spins until the render gate is empty: the worker has taken what was queued. No sleep; the
/// deadline only bounds a hung worker.
fn wait_until_taken(state: &SolidPreviewState) {
    let started = std::time::Instant::now();
    while state.gate.peek(|_| ()).is_some() {
        assert!(
            started.elapsed() < DEADLINE,
            "the worker never took the request"
        );
        std::thread::yield_now();
    }
}

fn submit_design_plan(state: &SolidPreviewState, view_mode: u8, size: (u32, u32), generation: u64) {
    state.submit(
        planned_request(pin_design(), view_mode, size, generation),
        state.take_picture(PictureSubject::Design),
    );
}

fn picture_redraw(subject: PictureSubject, planes: &[(Vec3, f32)]) -> StoneRedraw {
    StoneRedraw {
        subject,
        geometry: StoneGeometryBuf::from_halfspaces(planes),
        generation: 0,
        camera: CAMERA,
        size: (16, 16),
        view_mode: 0,
        wheel: None,
        echo: false,
    }
}

/// The Solid picture is there exactly when the Solid raster ran: in every view but the Diagram.
#[test]
fn a_diagram_frame_carries_no_solid_picture() {
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::one_pixel();
    let mut edges_rasterizer = SolidRasterizer::one_pixel();
    let mut memory = WorkerMemory::default();
    let mut draw = |mode: u8, size: (u32, u32), fresh: bool| {
        if fresh {
            mesh_cache = MeshCache::default();
            rasterizer = SolidRasterizer::one_pixel();
            edges_rasterizer = SolidRasterizer::one_pixel();
            memory = WorkerMemory::default();
        }
        render_request(
            &mut mesh_cache,
            &mut rasterizer,
            &mut edges_rasterizer,
            &mut memory,
            planned_request(pin_design(), mode, size, 1),
        )
        .expect("a Planned request always resolves")
    };
    let size_of = |frame: &PreviewFrame| {
        frame
            .image
            .as_ref()
            .map(|image| (image.width(), image.height()))
    };
    for mode in 0..=5_u8 {
        let frame = draw(mode, (24, 20), true);
        if mode == 3 {
            assert_eq!(size_of(&frame), None);
            assert!(frame.diagram.is_some());
        } else {
            assert_eq!(size_of(&frame), Some((24, 20)), "mode {mode}");
        }
    }

    assert_eq!(size_of(&draw(0, (16, 16), true)), Some((16, 16)));
    assert_eq!(size_of(&draw(3, (64, 48), false)), None);
    assert_eq!(size_of(&draw(0, (64, 48), false)), Some((64, 48)));
}

#[test]
fn a_hover_after_new_does_not_bring_the_old_stone_back() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    submit_design_plan(&state, 0, (16, 16), 5);
    sink.wait_until("the old design", DEADLINE, |frames| !frames.is_empty());
    state.bump_generation_floor(6);
    state.request_facet_overlay(FacetOverlay::default());
    wait_until_taken(&state);

    state.request_redraw(picture_redraw(PictureSubject::Design, &unbounded_planes()));
    let frames = sink.wait_until("the new open design", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(frames.len(), 2);
    assert!(!frames[1].0);
    assert!(frames[1].1.contains("do not close the stone"));
    assert_eq!(sink.hover_lens()[1], 0);
}

#[test]
fn a_plan_requested_before_a_library_row_is_filed_and_not_drawn() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = PictureSubject::Design;
    let library = PictureSubject::Library { entry_id: 1 };
    let submit = |generation, token| {
        state.submit(planned_request(pin_design(), 0, (16, 16), generation), token);
    };

    let held = sink.hold_frames();
    state.request_redraw(picture_redraw(design, &box_planes(0.6)));
    sink.wait_until("the drawing held in the sink", DEADLINE, |frames| !frames.is_empty());
    let old = state.token();
    submit(7, old);
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    drop(held);
    sink.wait_until("the library stone", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(sink.stamps().iter().map(|(_, _, token)| token.subject).collect::<Vec<_>>(), [design, library]);
    assert_eq!(sink.plane_counts()[1], 6);
    assert_eq!(sink.generations()[1], 0);
    assert_eq!(sink.wait_until_filed("the displaced plan", DEADLINE, 1), [(7, design)]);

    submit(8, old);
    assert_eq!(sink.wait_until_filed("the late plan", DEADLINE, 2), [(7, design), (8, design)]);
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the next library redraw", DEADLINE, |frames| frames.len() >= 3);
    assert_eq!(sink.generations(), [0, 0, 0]);

    let held = sink.hold_frames();
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the held library redraw", DEADLINE, |frames| frames.len() >= 4);
    submit(9, old);
    submit(10, old);
    drop(held);
    assert_eq!(
        sink.wait_until_filed("the newest of two late plans", DEADLINE, 3),
        [(7, design), (8, design), (10, design)],
    );
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the row after both plans", DEADLINE, |frames| frames.len() >= 5);
    assert_eq!(sink.generations(), [0, 0, 0, 0, 0]);

    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    state.request_redraw(picture_redraw(design, &box_planes(0.6)));
    sink.wait_until("the original design picture", DEADLINE, |frames| !frames.is_empty());
    let original = state.token();
    state.request_replan(ReplanRequest {
        takes_picture: false,
        ..replan_request(&Arc::new(pin_design()), 11)
    });
    assert_eq!(sink.wait_until_filed("the filed plan", DEADLINE, 1), [(11, design)]);
    assert_eq!(state.token(), original);
    let mut redraw = picture_redraw(design, &box_planes(0.6));
    redraw.camera.yaw = 0.4;
    state.request_redraw(redraw);
    sink.wait_until("the same picture at the new pose", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(sink.generations(), [0, 0]);
}

#[test]
fn a_slice_plan_of_the_old_design_never_reaches_the_new_one() {
    let provisional = provisional_generation(1);
    let design = Arc::new(pin_design());
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let old = state.take_picture(PictureSubject::Design);
    state.bump_generation_floor(6);
    state.submit_plan(StampedPlan {
        token: old,
        job: super::super::request::PlanJob { generation: provisional, ..plan_job(pin_design()) },
        look: None,
    });
    let started = std::time::Instant::now();
    while state.plan_gate.peek(|_| ()).is_some() {
        assert!(started.elapsed() < DEADLINE, "the plan worker never took the old request");
        std::thread::yield_now();
    }
    state.request_replan(replan_request(&design, 6));
    sink.wait_until("the replacement design", DEADLINE, |frames| !frames.is_empty());
    assert_eq!(sink.generations(), [6]);

    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let old = state.take_picture(PictureSubject::Design);
    state.retire_picture();
    state.submit(planned_request(pin_design(), 0, (16, 16), provisional), old);
    assert_eq!(
        sink.wait_until_filed("the retired slice plan", DEADLINE, 1),
        [(provisional, PictureSubject::Design)],
    );
    state.request_replan(replan_request(&design, 7));
    sink.wait_until("the committed generation", DEADLINE, |frames| !frames.is_empty());
    assert_eq!(sink.generations(), [7]);
}

#[test]
fn a_design_that_does_not_close_never_shows_the_stone_of_another_picture() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let library = PictureSubject::Library { entry_id: 1 };
    let closed = box_planes(0.6);
    let open = unbounded_planes();
    for (index, (subject, planes, has_solid)) in [
        (library, &closed, true),
        (PictureSubject::Design, &open, false),
        (library, &closed, true),
        (library, &open, true),
        (PictureSubject::Library { entry_id: 2 }, &open, false),
    ].into_iter().enumerate() {
        state.request_redraw(picture_redraw(subject, planes));
        let frames = sink.wait_until("the requested subject", DEADLINE, |frames| frames.len() > index);
        assert_eq!(frames[index].0, has_solid, "{subject:?}, frame {index}");
        if index == 3 {
            assert!(frames[index].1.contains("do not close the stone"));
        }
    }
}

#[test]
fn a_camera_redraw_never_undoes_a_cut_that_is_on_its_way() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(pin_design());
    state.request_replan(ReplanRequest {
        cut_steps: Some(3),
        ..replan_request(&design, 5)
    });
    sink.wait_until("the partial cut", DEADLINE, |frames| !frames.is_empty());

    let RedrawRequest::Planned(finished) = planned_request(pin_design(), 0, (16, 16), 5) else {
        panic!("the full plan");
    };
    let partial = sink.plane_counts()[0];
    assert!(partial < finished.planes.len());
    let mut redraw = picture_redraw(PictureSubject::Design, &finished.planes);
    redraw.geometry.preform_plane_count = finished.preform_plane_count;
    redraw.generation = 5;
    redraw.echo = true;
    redraw.camera.yaw = 0.4;
    let pose = redraw.camera;
    state.request_redraw(redraw);
    sink.wait_until("the partial cut at the new pose", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(sink.plane_counts()[1], partial);
    assert_eq!(sink.cameras()[1], Some(pose));

    let mut redraw = picture_redraw(PictureSubject::Design, &finished.planes);
    redraw.geometry.preform_plane_count = finished.preform_plane_count;
    redraw.generation = 5;
    state.request_redraw(redraw);
    sink.wait_until("the full cut", DEADLINE, |frames| frames.len() >= 3);
    assert_eq!(sink.plane_counts()[2], finished.planes.len());

    state.set_planes_override(Some(unbounded_planes()));
    state.request_redraw(picture_redraw(PictureSubject::Design, &box_planes(0.6)));
    let frames = sink.wait_until("the Slice override", DEADLINE, |frames| frames.len() >= 4);
    assert!(frames[3].1.contains("do not close the stone"));

    let library = PictureSubject::Library { entry_id: 1 };
    state.request_redraw(picture_redraw(library, &box_planes(0.6)));
    let frames = sink.wait_until("the library's closed box", DEADLINE, |frames| frames.len() >= 5);
    assert!(frames[4].0);
    assert_eq!(sink.plane_counts()[4], 6);
    assert!(!frames[4].1.contains("do not close the stone"));

    let token = state.token();
    let mut invalid = picture_redraw(PictureSubject::Design, &box_planes(0.6));
    invalid.view_mode = 9;
    state.request_redraw(invalid);
    assert_eq!(state.token(), token);
    assert!(state.gate.peek(|_| ()).is_none());
}

#[test]
fn old_picture_camera_and_overlay_requests_never_touch_the_new_stone() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    state.request_redraw(picture_redraw(PictureSubject::Design, &box_planes(0.6)));
    sink.wait_until("the old stone", DEADLINE, |frames| !frames.is_empty());
    let old = state.token();

    let library = PictureSubject::Library { entry_id: 1 };
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the library stone", DEADLINE, |frames| frames.len() >= 2);
    state.submit(RedrawRequest::UpdateFacetOverlay(FacetOverlay::default()), old);
    wait_until_taken(&state);
    state.submit(
        RedrawRequest::Reproject {
            geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&box_planes(0.8))),
            stone_generation: 0,
            camera: CAMERA,
            size: (16, 16),
            view_mode: ViewMode::Solid,
            gear: None,
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        },
        old,
    );
    wait_until_taken(&state);

    let mut redraw = picture_redraw(library, &box_planes(0.5));
    redraw.camera.yaw = 0.4;
    let camera = redraw.camera;
    state.request_redraw(redraw);
    let frames = sink.wait_until("the orbit around the library stone", DEADLINE, |frames| frames.len() >= 3);
    assert_eq!(frames.len(), 3);
    assert_eq!(sink.cameras()[2], Some(camera));
}

#[test]
fn a_generation_zero_preview_plan_draws_only_for_its_own_picture() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    state.bump_generation_floor(6);
    let subject = PictureSubject::Preview { ticket: 1 };
    let preview = state.take_picture(subject);
    let plan = || planned_request(pin_design(), 0, (16, 16), 0);
    state.submit(plan(), preview);
    sink.wait_until("the generation-zero preview plan", DEADLINE, |frames| !frames.is_empty());
    assert_eq!(sink.stamps(), [(true, 0, preview)]);

    let library = PictureSubject::Library { entry_id: 1 };
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the library stone", DEADLINE, |frames| frames.len() >= 2);
    state.submit(plan(), preview);
    wait_until_taken(&state);
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("a library redraw after the retired preview", DEADLINE, |frames| frames.len() >= 3);
    assert_eq!(sink.stamps(), [(true, 0, preview), (false, 0, state.token()), (false, 0, state.token())]);
    assert_eq!(
        sink.calls.lock().unwrap_or_else(PoisonError::into_inner).filed,
        [] as [(u64, PictureSubject); 0]
    );
}

#[test]
fn a_replan_for_an_unknown_view_does_not_take_the_picture() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let library = PictureSubject::Library { entry_id: 1 };
    state.request_redraw(picture_redraw(library, &box_planes(0.5)));
    sink.wait_until("the library stone", DEADLINE, |frames| !frames.is_empty());
    let token = state.token();
    state.request_replan(ReplanRequest {
        view_mode: 9,
        ..replan_request(&Arc::new(pin_design()), 5)
    });
    assert_eq!(state.token(), token);
    assert!(state.plan_gate.peek(|_| ()).is_none());
}

/// A plan of generation 5 that lands after generation 6 was asked for is refused before it
/// renders: the sink never gets a frame of 5, and the worker draws the next plan.
///
/// Fails when the worker's `plan_is_refused` check goes (the sink would then receive
/// `[6, 5, 7]`, and the old stone would stand on screen until 7 landed).
#[test]
fn a_plan_of_generation_5_landing_after_6_draws_no_frame_of_5() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(pin_design());

    state.request_replan(replan_request(&design, 6));
    sink.wait_until("generation 6", DEADLINE, |c| !c.is_empty());

    // The late plan alone in the gate, so the worker handles it by itself ...
    submit_design_plan(&state, 0, (16, 16), 5);
    wait_until_taken(&state);
    // ... and the next plan proves the worker went on.
    submit_design_plan(&state, 0, (16, 16), 7);
    sink.wait_until("generation 7", DEADLINE, |c| c.len() >= 2);

    assert_eq!(
        sink.generations(),
        [6, 7],
        "the overtaken plan of 5 is never drawn"
    );
}

/// New, Load and Open raise the generation floor: a design that does not close, drawn after
/// that, shows no stone at all (the old design's mesh is gone), where without the bump the same
/// request holds the last closed stone over.
///
/// Fails when the worker does not clear its mesh cache at a rising floor
/// for a new document: the unbounded request then still shows the previous design.
#[test]
fn after_the_floor_rises_a_design_that_does_not_close_shows_no_stone() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    let first = sink.wait_until("the closed stone", DEADLINE, |c| !c.is_empty());
    assert!(first[0].0, "the premise: a stone closed");

    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    let held = sink.wait_until("the held-over stone", DEADLINE, |c| c.len() >= 2);
    assert!(
        held[1].0,
        "the control: without a bump the stone is held over"
    );

    state.bump_generation_floor(3);
    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    let after = sink.wait_until("the frame after the bump", DEADLINE, |c| c.len() >= 3);
    assert!(
        !after[2].0,
        "a replaced design shows nothing of the previous one"
    );
    assert!(
        after[2].1.contains("do not close the stone"),
        "{}",
        after[2].1
    );
}

/// A design replaced wholesale forgets the old stone's tables with its mesh: the frame after
/// the bump has no hover rows, where the held-over control still carries the closed box's.
///
/// Fails when the worker clears only the mesh cache (`mesh_cache.clear()` instead of
/// `forget_document`): the remembered closed stone then still hands its hover table to a
/// frame that shows no stone.
#[test]
fn after_the_floor_rises_the_old_stones_tables_are_gone_too() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    // A planned design, so the closed stone has hover rows (a bare stone has none). Its
    // generation is above the floor raised below, so only the floor's clear can drop it.
    submit_design_plan(&state, 0, (16, 16), 5);
    let first = sink.wait_until("the closed stone", DEADLINE, |c| !c.is_empty());
    assert!(first[0].0, "the premise: the design closes");
    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    sink.wait_until("the held-over stone", DEADLINE, |c| c.len() >= 2);

    state.bump_generation_floor(3);
    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    sink.wait_until("the frame after the bump", DEADLINE, |c| c.len() >= 3);

    let hover = sink.hover_lens();
    assert!(hover[0] > 0, "the premise: the closed box has hover rows");
    assert_eq!(
        hover[1], hover[0],
        "the control: the held-over frame keeps them"
    );
    assert_eq!(
        hover[2], 0,
        "a replaced design keeps none of the old stone's rows"
    );
}

/// Ordering matrix: every kind of frame released before a New, Load or Open -- a planned
/// one, one of a stone that was never planned (generation 0), a camera redraw of a planned stone
/// and a provisional Slice one -- is behind the floor the replacement raised, as the sink's
/// landing asks it ([`SolidPreviewState::verdict_of`]); the first frame the new
/// document asks for is not.
///
/// Fails while a generation-0 frame is judged by its generation alone (no document token).
#[test]
fn no_frame_released_before_a_replacement_lands_after_it() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    // Never planned: generation 0.
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    sink.wait_until("the unplanned frame", DEADLINE, |c| !c.is_empty());
    // Planned, then a camera redraw of that planned stone.
    submit_design_plan(&state, 0, (16, 16), 5);
    sink.wait_until("the planned frame", DEADLINE, |c| c.len() >= 2);
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    sink.wait_until("the camera frame", DEADLINE, |c| c.len() >= 3);
    // The Slice tool's provisional picture.
    state.set_planes_override(Some(box_planes(0.5)));
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    sink.wait_until("the provisional frame", DEADLINE, |c| c.len() >= 4);
    let released = sink.stamps();
    // The provisional frame is a Reproject: it is not planned (its own `stone_generation` stamp
    // only orders the queue; the frame's generation is the worker's memory's) and it carries the
    // token of its submission, which the replacement below overtakes.
    assert_eq!(released.len(), 4);
    assert!(!released[3].0, "the provisional frame is not planned");
    assert_eq!(released[3].2.document, 0, "the document of its submission");
    assert!(
        released
            .iter()
            .any(|&(planned, generation, _)| planned && generation == 5)
    );
    assert!(
        released
            .iter()
            .any(|&(planned, generation, _)| !planned && generation == 0)
    );
    for &(_, _, token) in &released {
        assert_eq!(state.verdict_of(token), Verdict::Show);
    }

    state.set_planes_override(None);
    state.bump_generation_floor(6);
    for &(_, _, token) in &released {
        assert_eq!(state.verdict_of(token), Verdict::Drop);
    }
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    sink.wait_until("the new document's frame", DEADLINE, |c| c.len() >= 5);
    let (_, _, token) = sink.stamps()[4];
    assert_eq!(token.document, 6);
    assert_eq!(state.verdict_of(token), Verdict::Show);
}

/// The live cut is carried by each window's own preview state, so two windows' cuts stay
/// separate (a `None` cut of one leaves the other's set alone).
#[test]
fn two_windows_keep_their_live_cut_sets_apart() {
    let cut = |flat: [bool; 2]| pleochroma_solid::live_update::CutTiers {
        flat: flat.to_vec(),
        concave: Vec::new(),
    };
    let first = SolidPreviewState::new(FakeSink::new());
    let second = SolidPreviewState::new(FakeSink::new());
    first.set_live_cut_tiers(Some(cut([true, false])));
    second.set_live_cut_tiers(Some(cut([false, true])));
    assert_eq!(first.live_cut_tiers().as_deref(), Some(&cut([true, false])));
    assert_eq!(second.live_cut_tiers().as_deref(), Some(&cut([false, true])));
    second.set_live_cut_tiers(None);
    assert!(second.live_cut_tiers().is_none());
    assert_eq!(first.live_cut_tiers().as_deref(), Some(&cut([true, false])));
}

/// A request queued behind a held frame keeps the document token of its submission. The
/// floor rises while it waits; the worker then refuses it at dequeue instead of rendering it (a
/// closed redraw would re-seed its memory with the old stone, and the next design's redraw that
/// does not close would hold that stone over). The unbounded redraw after it shows no stone and
/// none of the old stone's hover rows, and it is the second frame: the old redraw drew nothing.
///
/// Fails when the worker renders a request whose token is behind the floor.
#[test]
fn a_request_queued_before_the_replacement_is_refused_and_leaves_no_stone() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let held = sink.hold_frames();
    // A planned stone with hover rows, held inside the sink.
    submit_design_plan(&state, 0, (16, 16), 5);
    sink.wait_until("the held frame", DEADLINE, |c| !c.is_empty());
    let old = sink.stamps()[0].2;
    assert_eq!(state.verdict_of(old), Verdict::Show);
    // A closed redraw queued behind it with the old document's token.
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    state.bump_generation_floor(6);
    assert_eq!(state.verdict_of(old), Verdict::Drop);
    drop(held);
    wait_until_taken(&state);
    // The new document's first redraw does not close.
    request_bare_redraw(&state, &unbounded_planes(), CAMERA, (16, 16), 0);
    let calls = sink.wait_until("the new document's frame", DEADLINE, |c| c.len() >= 2);
    assert!(!calls[1].0, "no stone: the old redraw was never drawn");
    assert!(
        calls[1].1.contains("do not close the stone"),
        "{}",
        calls[1].1
    );
    assert_eq!(sink.hover_lens()[1], 0, "none of the old stone's rows");
    let token = sink.stamps()[1].2;
    assert_eq!(token.document, 6);
    assert_eq!(state.verdict_of(token), Verdict::Show);
}

/// The frames of one plan share their label and owner tables -- the plan's frame and a
/// camera redraw of the same stone hold the same two allocations (`Arc::ptr_eq`), and the
/// diagram's tables are those same allocations too. No frame copies a table.
///
/// Fails when the worker builds the tables per frame (the `Arc`s then differ).
#[test]
fn the_frames_of_one_plan_share_their_tables() {
    use super::super::{
        MeshCache, SolidRasterizer,
        render::{SharedTables, render_request_shared},
        request::RedrawRequest,
        state::WorkerMemory,
    };
    use pleochroma_solid::preview::{StoneGeometryBuf, ViewMode, ViewSerial};
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();
    let mut shares = SharedTables::default();
    let mut draw = |request| {
        render_request_shared(
            &mut mesh_cache,
            &mut rasterizer,
            &mut edges_rasterizer,
            &mut memory,
            &mut shares,
            request,
        )
        .expect("the request resolves")
    };
    let plan = draw(planned_request(pin_design(), 3, (64, 48), 5));
    assert!(
        !plan.hover_text.is_empty(),
        "the premise: the plan has labels"
    );
    let stone =
        StoneGeometryBuf::from_halfspaces(&plan.planes).with_preform_planes(plan.preform_planes);
    let orbit = draw(RedrawRequest::Reproject {
        geometry: Arc::new(stone),
        stone_generation: 5,
        camera: CameraPose { yaw: 0.4, ..CAMERA },
        size: (64, 48),
        view_mode: ViewMode::Diagram,
        gear: None,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    });
    assert!(
        Arc::ptr_eq(&plan.hover_text, &orbit.hover_text),
        "one plan, one label table"
    );
    assert!(
        Arc::ptr_eq(&plan.facet_owners, &orbit.facet_owners),
        "one plan, one owner table"
    );
    assert!(plan.diagram.is_some(), "a Diagram plan draws a diagram");
}

/// A diagram frame the sink takes off screen and hands back (`hand_back_diagram`) is drawn
/// into by the worker's next Diagram frame: its pixel, facet-pick and tooth-pick buffers keep
/// their allocations, so a stream of diagram frames allocates none of them anew.
///
/// Fails when the desktop splits the pick buffers out of the frame again, or when the worker
/// never takes the handed-back frame (the second frame then has fresh buffers).
#[test]
fn a_diagram_handed_back_by_the_sink_is_drawn_into_again() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    submit_design_plan(&state, 3, (64, 48), 5);
    sink.wait_until("the first diagram", DEADLINE, |c| !c.is_empty());
    let first = sink
        .take_diagram(0)
        .expect("the pin design draws a diagram");
    let pointers = (
        first.color().as_ptr(),
        first.pick().as_ptr(),
        first.tooth().as_ptr(),
    );
    state.hand_back_diagram(first);

    submit_design_plan(&state, 3, (64, 48), 6);
    sink.wait_until("the second diagram", DEADLINE, |c| c.len() >= 2);
    let second = sink
        .take_diagram(1)
        .expect("the pin design draws a diagram");
    assert_eq!(
        second.color().as_ptr(),
        pointers.0,
        "the pixel buffer is reused"
    );
    assert_eq!(
        second.pick().as_ptr(),
        pointers.1,
        "the facet pick is reused"
    );
    assert_eq!(
        second.tooth().as_ptr(),
        pointers.2,
        "the tooth pick is reused"
    );
}

/// A Solid pick buffer the sink takes off screen and hands back
/// (`hand_back_pick`) is the allocation of the worker's next Solid frame, and its content equals
/// the first frame's (same stone, same camera).
///
/// Fails while the desktop never hands the pick buffer back: the rasterizer then allocates a new
/// one for every Solid frame.
#[test]
fn a_solid_pick_buffer_handed_back_by_the_sink_is_filled_again() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    submit_design_plan(&state, 0, (16, 16), 5);
    sink.wait_until("the first solid frame", DEADLINE, |c| !c.is_empty());
    let first = sink
        .take_pick(0)
        .expect("the first frame has a pick buffer");
    let pointer = first.pick().as_ptr();
    let content = first.pick().to_vec();
    assert!(
        content.iter().any(|&id| id != 0),
        "the premise: a real pick"
    );
    state.hand_back_pick(first);

    submit_design_plan(&state, 0, (16, 16), 6);
    sink.wait_until("the second solid frame", DEADLINE, |c| c.len() >= 2);
    let second = sink
        .take_pick(1)
        .expect("the second frame has a pick buffer");
    assert_eq!(
        second.pick().as_ptr(),
        pointer,
        "the pick allocation is reused"
    );
    assert_eq!(second.pick(), content.as_slice(), "the same pick data");
}

/// The real `Reproject` path of the worker's `render_request`. A plan's frame carries
/// its masts; the orbit after it reports none (the sink keeps the masts it filed), draws the
/// same stone (same planes, same facet tables) and keeps the plan's generation without being a
/// planned frame itself.
///
/// Replaces a test that pinned the doc comment's wording; fails when a `Reproject` frame carries
/// masts again or loses the stone's tables.
#[test]
fn a_reproject_reports_no_masts_and_keeps_the_stone_and_its_tables() {
    use super::super::{
        MeshCache, SolidRasterizer, render::render_request, request::RedrawRequest,
        state::WorkerMemory,
    };
    use pleochroma_solid::preview::{StoneGeometryBuf, ViewMode, ViewSerial};
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();
    let planned = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        planned_request(pin_design(), 0, (16, 16), 7),
    )
    .expect("a plan always resolves");
    assert!(
        planned.solved.is_some(),
        "the premise: the plan solved masts"
    );

    let stone = StoneGeometryBuf::from_halfspaces(&planned.planes)
        .with_preform_planes(planned.preform_planes);
    let orbit = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::Reproject {
            geometry: Arc::new(stone),
            stone_generation: 7,
            camera: CameraPose { yaw: 0.4, ..CAMERA },
            size: (16, 16),
            view_mode: ViewMode::Solid,
            gear: None,
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        },
    )
    .expect("a Reproject resolves after a plan");
    assert!(orbit.solved.is_none(), "a Reproject carries no masts");
    assert!(!orbit.planned);
    assert_eq!(orbit.generation, 7, "the plan's generation stays");
    assert_eq!(orbit.planes.len(), planned.planes.len(), "the same stone");
    assert_eq!(
        orbit.hover_text, planned.hover_text,
        "with the plan's tables"
    );
    assert_eq!(orbit.facet_owners.flat, planned.facet_owners.flat);
}
