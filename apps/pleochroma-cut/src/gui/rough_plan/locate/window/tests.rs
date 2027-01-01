use super::super::photo::Decoded;
use super::state::{Alignment, DEFAULT_VIEWS};
use super::*;
use crate::locate_io::{
    marks::{MarkKind, MarkLayer, MarkSet},
    pipeline::{self, Solution},
    record::LocatedRecord,
};
use glam::DVec3;
use pleochroma_cut_core::rough_plan::{
    locate::{AlignResult, Projection, RigProfile, Rigid, box_mesh},
    shape::hull,
};
use crate::{KeyboardModel, gui::window_front::show_in_front};
use pleochroma_cut_ui_units::{Calls, click_at, keys, on_ui_thread, pump};
use slint::{Model, Rgba8Pixel, SharedPixelBuffer, platform::WindowEvent};

/// A photo of `full_size` pixels called `name`, with a small picture.
fn photo_of(name: &str, full_size: [u32; 2]) -> Photo {
    let decoded = Decoded {
        buffer: SharedPixelBuffer::<Rgba8Pixel>::new(4, 3),
        full_size,
    };
    Photo::new(PathBuf::from(name), decoded)
}

/// A state with one loaded photo in the first view, of the size the bench rig's cameras have.
fn state_with_photo() -> State {
    let mut state = State::new();
    state.photos[0] = Some(photo_of("view.png", [4000, 3000]));
    state
}

/// Where `point` shows in the photo of `view` of `rig`, as fractions of the picture.
fn seen_at(rig: &RigProfile, view: usize, point: DVec3) -> [f64; 2] {
    let pose = &rig.views[view];
    let [x, y] = pose.project(point).expect("in front").to_array();
    [
        x / f64::from(pose.image_size[0]),
        y / f64::from(pose.image_size[1]),
    ]
}

/// A typed nudge is stored and written into the row of its field, as it was typed.
#[test]
fn the_three_row_handlers_echo_what_was_typed() {
    on_ui_thread(|| {
        let host = Rc::new(LocateHost {
            window: LocateWindow::new().expect("the window is built"),
            state: RefCell::new(State::new()),
        });
        push_nudges(&host);
        let shown = || -> Vec<String> {
            let texts = host.window.get_nudge_texts();
            texts.iter().map(|text| text.to_string()).collect()
        };
        nudge_edited(&host, 2, "0,5");
        assert_eq!(host.state.borrow().nudges[2], "0,5");
        assert_eq!(shown()[2], "0,5");

        let before = shown();
        nudge_edited(&host, 99, "x");
        nudge_edited(&host, -1, "x");
        assert_eq!(shown(), before);
        assert!(host.state.borrow().nudges.iter().all(|nudge| nudge != "x"));
    });
}

#[test]
fn escape_and_the_title_bar_hide_each_photo_window() {
    on_ui_thread(|| {
        let window = LocateWindow::new().expect("the locate window is built");
        wire_close(&window);
        window.set_radius_text("0.75".into());
        let state = || {
            (
                window.window().is_visible(),
                window.global::<KeyboardModel>().get_shown(),
            )
        };
        assert!(show_in_front(&window).is_ok());
        keys(&window, "A");
        assert_eq!(state(), (true, true));
        keys(&window, "Escape");
        assert_eq!(state(), (false, false));
        assert!(show_in_front(&window).is_ok());
        window.window().dispatch_event(WindowEvent::CloseRequested);
        assert_eq!(state(), (false, false));
        assert_eq!(window.get_radius_text().as_str(), "0.75");
    });
}

mod alignment;
mod clicks;
mod photos;
mod reading;

/// Picking the shown rig keeps the alignment; another rig, or none, ends it, and nothing
/// changes while a job runs.
#[test]
fn picking_the_open_rig_again_changes_nothing() {
    on_ui_thread(|| {
        let host = Rc::new(LocateHost {
            window: LocateWindow::new().expect("the window is built"),
            state: RefCell::new(State::new()),
        });
        let mut second = bench_rig();
        second.name = "Other".to_owned();
        host.state
            .borrow_mut()
            .adopt_rigs(vec![bench_rig(), second]);
        let align = || {
            host.state.borrow_mut().alignment = Some(Alignment {
                transform: Rigid::IDENTITY,
                scan: hull::scan_of(5),
            });
        };
        let seen = || {
            let state = host.state.borrow();
            (state.rig_index, state.alignment.is_some())
        };
        align();
        select_rig(&host, 0);
        assert_eq!(seen(), (Some(0), true));

        host.state.borrow_mut().job = Some(7);
        for index in [1, 7, -1] {
            select_rig(&host, index);
            assert_eq!(seen(), (Some(0), true), "pick {index} while a job runs");
        }
        host.state.borrow_mut().job = None;

        select_rig(&host, 1);
        assert_eq!(seen(), (Some(1), false));
        assert_eq!(host.window.get_rig_index(), 1);
        for index in [7, -1] {
            align();
            select_rig(&host, index);
            assert_eq!(seen(), (None, false), "pick {index}");
            assert_eq!(host.window.get_rig_index(), -1);
        }
    });
}

/// Accept is refused while a job runs and when the planner's rough does not have the surface
/// the alignment was made for, so a point solved for another rough is never added.
#[test]
fn accept_refuses_a_running_job_and_a_changed_rough() {
    let (five, six) = (hull::scan_of(5), hull::scan_of(6));
    let mut state = State::new();
    assert_eq!(
        state.accept_refusal(five, "1", "0.5"),
        None,
        "no alignment, nothing to compare"
    );
    state.alignment = Some(Alignment {
        transform: Rigid::IDENTITY,
        scan: five,
    });
    assert_eq!(
        state.accept_refusal(five, "1", "0.5"),
        None,
        "the same rough"
    );
    assert!(
        state.accept_refusal(six, "1", "0.5").is_some(),
        "another rough"
    );
    state.solved_fields = Some(("1".to_owned(), "0.5".to_owned()));
    assert_eq!(
        state.accept_refusal(five, "1", "0.5"),
        None,
        "the fields of the solve"
    );
    assert!(
        state.accept_refusal(five, "2", "0.5").is_some(),
        "the radius changed"
    );
    assert!(
        state.accept_refusal(five, "1", "0.6").is_some(),
        "the margin changed"
    );
    state.forget_solution();
    assert!(
        state.solved_fields.is_none(),
        "a forgotten solution forgets its stamp"
    );
    state.job = Some(1);
    assert!(
        state.accept_refusal(five, "1", "0.5").is_some(),
        "a job runs"
    );
}

fn record_for(id: u64) -> LocatedRecord {
    LocatedRecord {
        rig: bench_rig(),
        marks: MarkSet::new(DEFAULT_VIEWS),
        alignment: Rigid::IDENTITY,
        scan: hull::scan_of(id),
        position_mm: [0.0; 3],
        radius_mm: 0.5,
        margin_mm: 0.3,
        rms_mm: 0.0,
    }
}

/// Reopening a located record brings its alignment back only for the scan it was fitted to;
/// another rough needs a new alignment.
#[test]
fn a_reopened_record_keeps_its_alignment_only_for_its_own_mesh() {
    let same = Alignment::of_record(&record_for(5), &bench_rig(), hull::scan_of(5))
        .expect("the same scan");
    assert_eq!(same.scan, hull::scan_of(5));
    assert!(
        Alignment::of_record(&record_for(5), &bench_rig(), hull::scan_of(6)).is_err(),
        "another rough"
    );
}

/// The rig "Bench" of eight views around the stone.
fn bench_rig() -> RigProfile {
    let views = RigProfile::side_layout(
        150.0,
        30.0,
        Projection::Pinhole { focal_px: 4000.0 },
        [4000, 3000],
    );
    let mut rig = RigProfile::new("Bench", views, 1.5);
    rig.surround_n = 1.5;
    rig
}

/// An accepted alignment that leaves the mesh where it is.
fn accepted_alignment() -> AlignResult {
    AlignResult {
        transform: Rigid::IDENTITY,
        misfit: Vec::new(),
        worst_rms_px: 0.0,
        accepted: true,
        note: None,
        iterations: 1,
    }
}

/// The solution of a point marked in two views of `rig`.
fn point_solution(rig: &RigProfile) -> Solution {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
    let mut marks = MarkSet::new(rig.views.len());
    for view in [0, 4] {
        let at = seen_at(rig, view, DVec3::new(0.8, -0.5, 0.3));
        marks.click(view, MarkLayer::Inclusion, at);
    }
    pipeline::solve(&mesh, rig, Rigid::IDENTITY, &marks).expect("solved")
}

#[test]
fn the_chosen_tool_decides_what_is_drawn_solved_and_undone() {
    let mut state = state_with_photo();
    assert!(state.choose_tool(ClickMode::Mark(MarkKind::Line)));
    assert_eq!(state.click_marks([0.25, 0.25]), Ok(true));
    assert_eq!(state.click_marks([0.75, 0.75]), Ok(true));

    assert!(state.choose_tool(ClickMode::Mark(MarkKind::Point)));
    assert_eq!(state.marks.kind(), MarkKind::Point);
    assert_eq!(
        locate_drawing(0, [4, 4], &state.marks, None),
        (Vec::new(), Vec::new())
    );
    assert_eq!(state.marks.summary(0), "");
    assert!(state.edit_marks_of(Edit::Undo));
    assert!(state.edit_marks_of(Edit::Clear));

    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    assert!(state.choose_tool(ClickMode::Mark(MarkKind::Line)));
    assert_eq!(state.marks.kind(), MarkKind::Line);
    assert_eq!(
        state.marks.polylines(&bench_rig().views)[0].pixels,
        [[1000.0, 750.0], [3000.0, 2250.0]]
    );
    assert_eq!(state.marks.summary(0), "vertices 2");
    assert_eq!(state.marks.views[0].point, Some([0.5, 0.5]));
}

#[test]
fn changing_the_kind_ends_the_solution_and_the_outline_tool_does_not() {
    let rig = bench_rig();
    let mut state = State::new();
    state.adopt_rigs(vec![rig.clone()]);
    assert!(state.install_alignment(&rig, hull::scan_of(5), &accepted_alignment()));
    assert!(state.install_solution(&rig, point_solution(&rig)));

    assert!(state.choose_tool(ClickMode::Outline));
    assert!(state.solution.is_some());
    assert_eq!(state.tool(), ClickMode::Outline);

    let point = ClickMode::Mark(MarkKind::Point);
    assert!(state.choose_tool(point));
    assert!(state.solution.is_some());
    assert_eq!(state.tool(), point);

    let line = ClickMode::Mark(MarkKind::Line);
    state.job = Some(7);
    assert!(!state.choose_tool(line));
    assert!(state.solution.is_some());
    assert_eq!(state.tool(), point);

    state.job = None;
    assert!(state.choose_tool(line));
    assert!(state.solution.is_none());
    assert!(state.alignment.is_some());
    assert_eq!(state.tool(), line);
}

#[test]
fn a_tool_pill_reaches_the_state_and_shows_its_answer() {
    on_ui_thread(|| {
        let host = Rc::new(LocateHost {
            window: LocateWindow::new().unwrap(),
            state: RefCell::new(state_with_photo()),
        });
        wire(&host);
        LOCATE.set(Some(Rc::clone(&host)));

        host.window.invoke_mode_changed(1);
        assert_eq!(host.window.get_mode_index(), 1);

        host.state.borrow_mut().job = Some(7);
        host.window.invoke_mode_changed(2);
        assert_eq!(host.window.get_mode_index(), 1, "refused while a job runs");

        host.state.borrow_mut().job = None;
        host.window.invoke_mode_changed(3);
        assert_eq!(host.window.get_mode_index(), 3);

        host.window.invoke_canvas_clicked(0.5, 0.5);
        let state = host.state.borrow();
        assert_eq!(state.marks.views[0].outline.len(), 1);
        assert_eq!(state.marks.views[0].path, [] as [[f64; 2]; 0]);
        drop(state);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_tool_pill_reaches_the_state() {
    on_ui_thread(|| {
        let host = Rc::new(LocateHost {
            window: LocateWindow::new().expect("the window is built"),
            state: RefCell::new(state_with_photo()),
        });
        wire(&host);
        LOCATE.set(Some(Rc::clone(&host)));
        let shown = || {
            (
                host.window.get_mode_index(),
                host.state.borrow().tool().index(),
            )
        };

        for tool in [3, 1, 0] {
            host.window.invoke_mode_changed(tool);
            assert_eq!(shown(), (tool, tool));
        }
        for tool in [1, 2] {
            host.state.borrow_mut().job = Some(1);
            host.window.invoke_mode_changed(tool);
            assert_eq!(shown(), (0, 0), "refused while a job runs");
        }
        crate::gui::window_local::release_all();
    });
}

/// The window binds the photo to its own `busy`: a press during a job marks nothing.
#[test]
fn the_locate_window_freezes_the_photo_with_the_job() {
    on_ui_thread(|| {
        let window = LocateWindow::new().expect("the window is built");
        window
            .window()
            .set_size(slint::LogicalSize::new(1260.0, 820.0));
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        window.on_canvas_clicked(move |_, _| sink(()));
        window.set_has_photo(true);
        window.set_image_w(4);
        window.set_image_h(3);
        pump(0);

        click_at(&window, 800.0, 420.0);
        assert_eq!(clicked.take(), [()]);
        window.set_busy(true);
        pump(600);
        click_at(&window, 800.0, 420.0);
        assert_eq!(clicked.take(), [] as [(); 0]);
    });
}

#[cfg(feature = "ui-harness")]
#[test]
fn accept_says_what_it_waits_for() {
    use crate::locate_io::report::LINES_NOT_ADDED;
    use pleochroma_cut_ui_units::{AccessibleRole, find};

    const WAIT: &str = "Wait until the running step has ended.";
    const SOLVE_FIRST: &str = "Solve the marks first: Accept adds the point they agree on.";
    const ACCEPT: &str = "Add the point to the rough as a shell of this radius, with this margin. One undo step in the Rough Planner.";
    const SOLVE: &str = "Trace every mark through the surface into the stone and find the point they agree on.";
    const RADIUS: &str = "The size of the shell that stands for the inclusion, as a radius in millimeters. The photos give a position, so set the radius to the size of the blob you saw.";

    on_ui_thread(|| {
        let window = LocateWindow::new().expect("the Locate window");
        window
            .window()
            .set_size(slint::LogicalSize::new(1260.0, 820.0));
        let rig = bench_rig();
        let mut state = State::new();
        for (busy, solution, accept, explanation) in [
            (true, Some(point_solution(&rig)), false, WAIT),
            (false, None, false, SOLVE_FIRST),
            (false, Some(point_solution(&rig)), true, ACCEPT),
            (false, Some(alignment::line_solution(&rig)), false, LINES_NOT_ADDED),
        ] {
            state.solution = solution;
            let (can_accept, hint) = state.accept_offer();
            window.set_busy(busy);
            window.set_can_accept(can_accept);
            window.set_accept_hint(hint.into());
            pump(0);

            for (role, label, enabled, said) in [
                (AccessibleRole::Button, "Accept", accept, explanation),
                (AccessibleRole::Button, "Solve", !busy, if busy { WAIT } else { SOLVE }),
                (AccessibleRole::TextInput, "Radius (mm)", !busy, if busy { WAIT } else { RADIUS }),
            ] {
                let control = find(&window, role, label);
                assert_eq!(control.accessible_enabled(), Some(enabled), "{label}");
                assert_eq!(control.accessible_description().as_deref(), Some(said), "{label}");
            }
        }
    });
}

#[test]
fn the_locate_accept_callback_adds_only_a_finished_point() {
    use crate::{
        gui::{
            background::Posted,
            rough_plan::{
                editor_link::tests::memory_db,
                host::{close_planner_window, host_for_test},
                obj_import::{CUBE_OBJ, mesh_base_of},
            },
        },
        locate_io::{pipeline::Found, report::LINES_NOT_ADDED},
    };
    use pleochroma_cut_core::rough_plan::RoughModel;

    on_ui_thread(|| {
        let base = mesh_base_of(CUBE_OBJ);
        let (_main, planner) = host_for_test(&memory_db());
        planner.session.borrow_mut().history.model = RoughModel::new(base, Vec::new());
        let host = create().expect("the Locate window");
        let window = &host.window;
        window.set_radius_text("0.5".into());
        window.set_margin_text("0.3".into());
        let rig = bench_rig();
        let scan = flow::planner_rough().expect("the cube is loaded").scan;
        {
            let mut state = host.state.borrow_mut();
            state.adopt_rigs(vec![rig.clone()]);
            assert!(state.install_alignment(&rig, scan, &accepted_alignment()));
        }
        let mut solved = point_solution(&rig);
        let Found::Point(point) = &mut solved.found else {
            panic!("expected a point solution");
        };
        // Use the center of the imported 20 mm cube for the acceptance fixture.
        point.point = [10.0; 3];
        for (busy, solution, offered, refusal) in [
            (true, Some(solved.clone()), true, "Wait for the running task to finish, then accept."),
            (false, None, false, "Solve the marks first."),
            (false, Some(alignment::line_solution(&rig)), false, LINES_NOT_ADDED),
        ] {
            {
                let mut state = host.state.borrow_mut();
                state.job = busy.then_some(1);
                state.solution = solution;
            }
            window.set_busy(busy);
            push_reports(&host);
            assert_eq!(window.get_can_accept(), offered, "{refusal}");
            window.invoke_accept_inclusion();
            assert_eq!(window.get_error_text().as_str(), refusal);
            assert_eq!(window.get_records().row_count(), 0);
            assert_eq!(planner.session.borrow().history.model.base, base);
        }

        assert!(host.state.borrow_mut().install_solution(&rig, solved));
        push_reports(&host);
        assert!(window.get_can_accept());
        let replies = Posted::default();
        replies.capture(|| window.invoke_accept_inclusion());
        assert_eq!(window.get_status_text().as_str(), "Adding the inclusion to the rough...");
        assert_eq!(window.get_records().row_count(), 0);
        replies.wait_for(1);
        assert_eq!(replies.land(), 1);
        assert_eq!(window.get_error_text().as_str(), "");
        assert_eq!(
            window.get_status_text().as_str(),
            "Inclusion added to the rough. Undo in the Rough Planner takes it out again."
        );
        assert_eq!(window.get_records().row_count(), 1);
        assert_ne!(planner.session.borrow().history.model.base, base);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

/// The sentence under the photo names every color, the purple of the axis only while it is
/// drawn.
#[test]
fn the_legend_of_the_photo_names_every_color() {
    const LEGEND: &str = "White: the outline of the stone. Cyan: your marks. Hollow green: \
                          where the solution appears in this photo, with its distance from your \
                          mark; a solved line or polygon is a green line. Hollow amber: where a \
                          reflected copy of the point would appear.";
    on_ui_thread(|| {
        let window = LocateWindow::new().expect("the window is built");
        assert_eq!(window.get_legend_text().as_str(), LEGEND);
        window.set_axis_shown(true);
        assert_eq!(
            window.get_legend_text().as_str(),
            format!("{LEGEND} Purple: the crystal axis of the rough.")
        );
    });
}

/// Accept in the locate window ends with a status or an error, never with the status of the
/// running job.
#[test]
fn accept_in_the_locate_window_always_ends() {
    use super::flow::{accepted, show_launch};
    use crate::gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
    };
    on_ui_thread(|| {
        let (_main, planner) = host_for_test(&memory_db());
        let host = create().expect("the locate window is built");
        let status = || host.window.get_status_text().to_string();
        let error = || host.window.get_error_text().to_string();

        show_launch(&host, None);
        assert_eq!(error(), "The Rough Planner window is closed.");

        show_launch(&host, Some(Err("Busy.".into())));
        assert_eq!(error(), "Busy.");
        assert!(!status().contains("Adding"), "{}", status());

        show_launch(&host, Some(Ok(())));
        assert_eq!(status(), "Adding the inclusion to the rough...");
        assert_eq!(error(), "");

        accepted(&host, record_for(5), Err("No room.".into()));
        assert_eq!(status(), "");
        assert_eq!(error(), "Not added: No room.");
        assert_eq!(host.state.borrow().records, [] as [crate::locate_io::record::LocatedRecord; 0]);

        accepted(&host, record_for(5), Ok(()));
        assert_eq!(
            status(),
            "Inclusion added to the rough. Undo in the Rough Planner takes it out again."
        );
        assert_eq!(host.window.get_records().row_count(), 1);
        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_reopened_record_shows_the_tool_of_its_marks() {
    let mut record = record_for(5);
    record.marks = MarkSet::new(4);
    record.marks.set_kind(MarkKind::Polygon);
    for at in [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5]] {
        record.marks.click(1, MarkLayer::Inclusion, at);
    }
    let restored = |planner_scan: u64| {
        let mut state = State::new();
        state.adopt_rigs(vec![bench_rig()]);
        assert!(state.choose_tool(ClickMode::Outline));
        state.solved_fields = Some(("1".to_owned(), "0.5".to_owned()));
        state.restore(&record, 0, hull::scan_of(planner_scan));
        state
    };

    let state = restored(5);
    assert_eq!(state.tool(), ClickMode::Mark(MarkKind::Polygon));
    assert_eq!(state.rig_index, Some(0));
    assert_eq!(state.marks.views.len(), 8);
    assert_eq!(state.marks.polylines(&bench_rig().views).len(), 1);
    assert!(state.solution.is_none());
    assert!(state.solved_fields.is_none());
    assert_eq!(
        state.align_report.rows,
        [] as [crate::locate_io::report::Row; 0]
    );
    assert!(state.alignment.is_some());
    assert_eq!(
        state.align_report.text,
        "The alignment of the earlier solve is used again."
    );

    let state = restored(6);
    assert!(state.alignment.is_none());
    assert_eq!(
        state.align_report.text,
        "The earlier alignment is not used: this record was made for another rough. Align the mesh to the rig again."
    );
}

/// A job's result is installed only while the planner's rough has the surface the job ran on:
/// the result for scan 5 is dropped when the planner holds 6 (or no mesh rough, or is gone) and
/// installed when it holds 5.
#[test]
fn a_job_result_is_dropped_when_the_planner_holds_another_mesh() {
    use super::flow::{PlannerRough, delivers_for};
    let rough = |id: u64| {
        Ok(PlannerRough {
            mesh_id: id,
            scan: hull::scan_of(id),
        })
    };
    let job = hull::scan_of(5);
    assert!(delivers_for(&rough(5), job));
    assert!(
        !delivers_for(&rough(6), job),
        "the rough was replaced or scaled"
    );
    assert!(!delivers_for(&Err("not a mesh rough".to_owned()), job));
}

/// Editing the stone's outline or replacing a photo ends the alignment fitted to that
/// outline as well as the solution, while a mark of the inclusion ends the solution only.
#[test]
fn an_outline_edit_ends_the_alignment_and_a_mark_edit_does_not() {
    let aligned = |state: &mut State| {
        state.alignment = Some(Alignment {
            transform: Rigid::IDENTITY,
            scan: hull::scan_of(5),
        });
    };
    let mut state = state_with_photo();
    aligned(&mut state);
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    assert!(state.alignment.is_some(), "a mark keeps the alignment");
    assert!(state.choose_tool(ClickMode::Outline));
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    assert!(state.alignment.is_none(), "an outline vertex ends it");

    aligned(&mut state);
    assert!(state.edit_marks_of(Edit::Clear));
    assert!(
        state.alignment.is_none(),
        "clearing the outline ends it too"
    );
}

/// An Align held across a save of another calibration
/// under the same rig name delivers nothing: neither its job ticket nor its transform (nor a
/// solve's point) is taken, and Accept stays off. It fails when a rig is told apart by its name
/// only. With the current coefficients the same results are taken.
#[test]
fn a_same_name_calibration_edit_drops_the_held_align_and_solve() {
    let old = bench_rig();
    let mut recalibrated = old.clone();
    recalibrated.surround_n = 1.0;
    let solution = point_solution(&old);
    let fitted = accepted_alignment();
    let aligning = |rig: &RigProfile| {
        let mut state = State::new();
        state.adopt_rigs(vec![rig.clone()]);
        state.job = Some(11);
        state
    };

    // The save arrives while Align runs: the job is retired with the old calibration.
    let mut state = aligning(&old);
    state.adopt_rigs(vec![recalibrated]);
    assert!(!state.take_job(11), "the old job delivers nothing");
    // And a transform that reaches the window all the same is refused.
    assert!(!state.install_alignment(&old, hull::scan_of(5), &fitted));
    assert!(state.alignment.is_none());
    assert!(!state.install_solution(&old, solution.clone()));
    assert!(state.solution.is_none());
    assert!(!state.accept_offer().0);

    // Control: saving the same coefficients again keeps the job, and its results are taken.
    let mut state = aligning(&old);
    state.adopt_rigs(vec![old.clone()]);
    assert!(state.take_job(11));
    assert!(state.install_alignment(&old, hull::scan_of(5), &fitted));
    assert_eq!(
        state.alignment.map(|alignment| alignment.scan),
        Some(hull::scan_of(5))
    );
    assert!(state.install_solution(&old, solution));
    assert!(state.accept_offer().0);
}

/// The wizard is told of an alignment when it appears, goes or comes from another rig.
#[test]
fn the_locate_window_tells_each_change_of_the_alignment_once() {
    let rig = RigProfile::new(
        "Bench",
        RigProfile::side_layout(
            150.0,
            30.0,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        ),
        1.5,
    );
    let fitted = accepted_alignment();
    let mut state = state_with_photo();
    state.adopt_rigs(vec![rig.clone()]);
    assert!(!state.take_news(), "nothing to tell");
    assert!(state.install_alignment(&rig, hull::scan_of(5), &fitted));
    assert!(state.take_news());
    assert!(!state.take_news());
    assert!(state.choose_tool(ClickMode::from_index(0)));
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    assert!(!state.take_news(), "a mark of the inclusion");
    assert!(state.choose_tool(ClickMode::from_index(3)));
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    assert!(state.take_news(), "the outline ends the alignment");
    assert!(state.install_alignment(&rig, hull::scan_of(5), &fitted));
    assert!(state.take_news());
    state.adopt_rigs(vec![rig.clone()]);
    assert!(!state.take_news());
    let mut changed = rig;
    changed.surround_n = 1.33;
    state.adopt_rigs(vec![changed]);
    assert!(state.take_news());
}

/// While an alignment or a solve runs, a click, Undo Click and Clear leave the marks as
/// they were, so the result of the job is never paired with different marks; once the job ends
/// the same calls edit them again.
#[test]
fn marks_are_frozen_while_a_job_runs_and_editable_after() {
    let mut state = state_with_photo();
    assert!(state.choose_tool(ClickMode::Mark(MarkKind::Point)));
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));
    let marked = state.marks.summary(0);

    state.job = Some(7);
    assert_eq!(
        state.click_marks([0.25, 0.25]),
        Ok(false),
        "no click while busy"
    );
    assert!(!state.edit_marks_of(Edit::Undo), "no undo while busy");
    assert!(!state.edit_marks_of(Edit::Clear), "no clear while busy");
    assert_eq!(state.marks.summary(0), marked, "the marks are untouched");

    state.job = None;
    assert!(state.edit_marks_of(Edit::Clear));
    assert_ne!(
        state.marks.summary(0),
        marked,
        "editable again after the job"
    );
}
