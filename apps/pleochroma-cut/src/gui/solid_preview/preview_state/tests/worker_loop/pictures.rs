//! Pictures that were still being made when another one took the screen: a job view, a
//! replaced design turned meanwhile, and a Slice plan around Keep.

use super::*;

#[test]
fn a_plan_that_lands_in_a_job_view_is_filed_and_the_design_comes_back_afterwards() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = PictureSubject::Design;
    let held = sink.hold_frames();
    state.request_redraw(picture_redraw(design, &box_planes(0.6)));
    sink.wait_until("the held design picture", DEADLINE, |frames| !frames.is_empty());

    let plan = planned_request(pin_design(), 0, (16, 16), 7);
    let RedrawRequest::Planned(finished) = &plan else {
        panic!("the finished plan");
    };
    let planes = finished.planes.clone();
    let preform = finished.preform_plane_count;
    state.submit(plan, state.take_picture(design));
    let mut job_planes = box_planes(0.6);
    job_planes.push((Vec3::ONE.normalize(), 1.2));
    state.request_redraw(picture_redraw(
        PictureSubject::Job { job_id: 1 },
        &job_planes,
    ));
    drop(held);
    sink.wait_until("the job's stone", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(sink.wait_until_filed("the displaced plan", DEADLINE, 1), [(7, design)]);
    assert_eq!(sink.plane_counts(), [6, 7]);

    let mut redraw = picture_redraw(design, &planes);
    redraw.geometry =
        StoneGeometryBuf::from_halfspaces(&planes).with_preform_planes(preform);
    redraw.generation = 7;
    state.request_redraw(redraw);
    sink.wait_until("the design back on screen", DEADLINE, |frames| frames.len() >= 3);
    assert_eq!(sink.plane_counts()[2], planes.len());
    assert_eq!(sink.stamps()[2].2.subject, design);
}

#[test]
fn an_orbit_with_the_old_planes_after_open_leaves_no_stone_behind() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    state.request_replan(replan_request(&Arc::new(pin_design()), 5));
    let first = sink.wait_until("the old design", DEADLINE, |frames| !frames.is_empty());
    assert!(first[0].0, "the premise: the old design closes");
    state.bump_generation_floor(6);

    let RedrawRequest::Planned(finished) = planned_request(pin_design(), 0, (16, 16), 5) else {
        panic!("the old stone's planes");
    };
    let mut orbit = picture_redraw(PictureSubject::Design, &finished.planes);
    orbit.geometry.preform_plane_count = finished.preform_plane_count;
    orbit.generation = 5;
    orbit.camera.yaw = 1.0;
    state.request_redraw(orbit);
    wait_until_taken(&state);

    let mut open = picture_redraw(PictureSubject::Design, &unbounded_planes());
    open.generation = 6;
    state.request_redraw(open);
    let frames = sink.wait_until("the new open design", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(frames.len(), 2);
    assert!(!frames[1].0, "no stone of the old design");
    assert!(frames[1].1.contains("do not close the stone"), "{}", frames[1].1);
    assert_eq!(sink.generations()[1], 0);
    assert_eq!(sink.stamps()[1].2.document, 6);
    assert_eq!(sink.hover_lens()[1], 0);
}

#[test]
fn the_replan_after_keep_is_drawn() {
    let design = Arc::new(pin_design());
    let provisional = provisional_generation(1);

    // The slice's plan is asked for, the slice ends, the kept design is asked for.
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let held = sink.hold_frames();
    state.request_redraw(picture_redraw(PictureSubject::Design, &box_planes(0.6)));
    sink.wait_until("the held first frame", DEADLINE, |frames| !frames.is_empty());
    state.request_replan(replan_request(&design, provisional));
    state.retire_picture();
    state.request_replan(replan_request(&design, 8));
    drop(held);
    sink.wait_until("the kept design", DEADLINE, |frames| frames.len() >= 2);
    assert_eq!(sink.generations(), [0, 8]);
    assert!(sink.stamps()[1].0, "the kept design's own plan");

    // The other order retires the plan that Keep has just asked for.
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let held = sink.hold_frames();
    state.request_redraw(picture_redraw(PictureSubject::Design, &box_planes(0.6)));
    sink.wait_until("the held first frame", DEADLINE, |frames| !frames.is_empty());
    state.request_replan(replan_request(&design, 8));
    state.retire_picture();
    drop(held);
    assert_eq!(
        sink.wait_until_filed("the filed plan", DEADLINE, 1),
        [(8, PictureSubject::Design)],
    );
    assert_eq!(sink.stamps().len(), 1);
}
