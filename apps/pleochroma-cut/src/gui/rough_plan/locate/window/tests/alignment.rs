//! How long an alignment lasts: as long as the scan, its size and the rig are the same.

use super::super::flow::{
    PlannerRough, align_done, delivers_for, planner_rough, prepare_accept, prepare_align,
    prepare_solve, reopen_record, solve_done,
};
use super::*;
use crate::{
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{Host, close_planner_window, host_for_test},
        locate::update_rigs,
        obj_import::{CUBE_OBJ, mesh_base_of},
    },
    locate_io::report::LINES_NOT_ADDED,
    settings::SettingsPersister,
};
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel, import_mesh,
    mesh_io::{InclusionKind, NOT_A_MESH_ROUGH, parse_obj_mesh, primitive_in_rough},
    shape::hull::ScanLineage,
};
use std::sync::Arc;

const NO_RIG: &str = "Pick or create a camera rig first (Edit Rigs...).";
const RIG_GIVEN_UP: &str =
    "The camera rig changed while this ran, so its result was not used. Align and solve again.";
const NO_RIG_YET: &str = "No camera rig yet. Press Edit Rigs... to create one.";

/// A cube rough, the same with an inclusion, the same scaled, and a bigger one.
struct Roughs {
    first: RoughBase,
    second: RoughBase,
    scaled: RoughBase,
    other: RoughBase,
}

fn roughs() -> Roughs {
    let first = mesh_base_of(CUBE_OBJ);
    let sphere = primitive_in_rough(
        InclusionKind::Sphere,
        ["2", "", ""],
        [Some(10.0); 3],
        &first,
    )
    .expect("a sphere");
    let second = hull::add_inclusion_mesh(&first, &sphere, 0.3).expect("it fits");
    let scaled = first.try_scaled(1.1).expect("scales");
    let (points, _) = parse_obj_mesh(CUBE_OBJ).expect("the fixture parses");
    let bigger: Vec<DVec3> = points.iter().map(|&point| point * 1.5).collect();
    let (other, _) = import_mesh(&bigger, &[]).expect("a hull");
    Roughs {
        first,
        second,
        scaled,
        other,
    }
}

fn id_of(base: RoughBase) -> u64 {
    let RoughBase::Hull { id, .. } = base else {
        panic!("not a mesh rough");
    };
    id
}

fn scan_of_base(base: RoughBase) -> ScanLineage {
    hull::scan_of(id_of(base))
}

fn block() -> RoughBase {
    RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    }
}

/// Makes `base` the planner's rough.
fn hold(planner: &Rc<Host>, base: RoughBase) {
    planner.session.borrow_mut().history.model = RoughModel::new(base, Vec::new());
}

/// The bench rig and the same name with another calibration.
fn rigs() -> (RigProfile, RigProfile) {
    let old = bench_rig();
    let mut recalibrated = old.clone();
    recalibrated.surround_n = 1.0;
    (old, recalibrated)
}

const fn aligned_to(scan: ScanLineage) -> Alignment {
    Alignment {
        transform: Rigid::IDENTITY,
        scan,
    }
}

#[test]
fn an_accepted_inclusion_keeps_the_alignment() {
    let roughs = roughs();
    assert_ne!(id_of(roughs.first), id_of(roughs.second));
    let rig = bench_rig();
    let first = scan_of_base(roughs.first);
    let record = LocatedRecord {
        scan: first,
        ..record_for(5)
    };
    let mut state = State::new();
    state.alignment = Some(aligned_to(first));
    for (base, same) in [
        (roughs.second, true),
        (roughs.scaled, false),
        (roughs.other, false),
    ] {
        let scan = scan_of_base(base);
        let refusal = (!same)
            .then_some("The rough was scaled or replaced since the solve. Align and solve again.");
        assert_eq!(state.accept_refusal(scan, "1", "0.5"), refusal);
        let held = Ok(PlannerRough {
            mesh_id: id_of(base),
            scan,
        });
        assert_eq!(delivers_for(&held, first), same);
        assert_eq!(Alignment::of_record(&record, &rig, scan).is_ok(), same);
    }
}

#[test]
fn the_planners_rough_is_named_or_the_reason_is() {
    on_ui_thread(|| {
        let first = roughs().first;
        let scan = scan_of_base(first);
        let named = || planner_rough().map(|rough| (rough.mesh_id, rough.scan));

        close_planner_window();
        assert_eq!(
            named(),
            Err("The Rough Planner window is closed.".to_owned())
        );
        assert!(!delivers_for(&planner_rough(), scan));

        let (_main, planner) = host_for_test(&memory_db());
        hold(&planner, block());
        assert_eq!(named(), Err(NOT_A_MESH_ROUGH.to_owned()));
        assert!(!delivers_for(&planner_rough(), scan));

        hold(&planner, first);
        assert_eq!(named(), Ok((id_of(first), hull::scan_of(id_of(first)))));

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn align_and_solve_say_what_is_missing() {
    on_ui_thread(|| {
        let roughs = roughs();
        let (_main, planner) = host_for_test(&memory_db());
        let host = create().expect("the locate window is built");
        hold(&planner, roughs.first);
        let outline = |view: usize| {
            for at in [[0.0, 0.0], [0.1, 0.0], [0.1, 0.1]] {
                let mut state = host.state.borrow_mut();
                state.marks.click(view, MarkLayer::Outline, at);
            }
        };
        let aligning = || prepare_align(&host).map(|_| ());

        assert_eq!(aligning(), Err(NO_RIG.to_owned()));
        host.state.borrow_mut().adopt_rigs(vec![bench_rig()]);
        outline(0);
        let one = aligning().expect_err("one outline");
        assert!(
            one.starts_with("Outline the stone in at least two photos first"),
            "{one}"
        );
        outline(1);
        host.state.borrow_mut().nudges[0] = "abc".to_owned();
        let nudged = aligning().expect_err("a bad nudge");
        assert!(nudged.ends_with(" is not a number."), "{nudged}");
        host.state.borrow_mut().nudges[0].clear();
        hold(&planner, block());
        assert_eq!(aligning(), Err(NOT_A_MESH_ROUGH.to_owned()));
        hold(&planner, roughs.first);
        assert_eq!(aligning(), Ok(()));

        let solving = || prepare_solve(&host).map(|(_, _, _, rough)| rough.mesh_id);
        assert_eq!(
            solving(),
            Err("Align the mesh to the rig first (step 2).".to_owned())
        );
        host.state.borrow_mut().alignment = Some(aligned_to(scan_of_base(roughs.other)));
        assert_eq!(
            solving(),
            Err(
                "The rough was scaled or replaced since the alignment. Align the mesh to the rig again."
                    .to_owned()
            )
        );
        host.state.borrow_mut().alignment = Some(aligned_to(scan_of_base(roughs.first)));
        hold(&planner, roughs.second);
        assert_eq!(solving(), Ok(id_of(roughs.second)));

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_result_for_a_replaced_rough_is_told_and_not_installed() {
    on_ui_thread(|| {
        let roughs = roughs();
        let (_main, planner) = host_for_test(&memory_db());
        let host = create().expect("the locate window is built");
        let old = bench_rig();
        host.state.borrow_mut().adopt_rigs(vec![old.clone()]);
        let solution = point_solution(&old);
        let job = scan_of_base(roughs.first);
        let told = "The rough was scaled or replaced while this ran, so its result was not used. Align and solve again.";
        let error = || host.window.get_error_text().to_string();

        hold(&planner, roughs.scaled);
        align_done(&host, job, &old, Ok(accepted_alignment()));
        assert_eq!(error(), told);
        assert!(host.state.borrow().alignment.is_none());
        set_error(&host, "");
        solve_done(&host, job, &old, Ok(solution.clone()));
        assert_eq!(error(), told);
        assert!(host.state.borrow().solution.is_none());

        hold(&planner, roughs.second);
        align_done(&host, job, &old, Ok(accepted_alignment()));
        assert!(host.state.borrow().alignment.is_some());
        solve_done(&host, job, &old, Ok(solution));
        assert!(host.state.borrow().solution.is_some());

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_reopened_record_needs_a_new_alignment_after_its_rig_changed() {
    let (old, recalibrated) = rigs();
    let mut record = record_for(5);
    for at in [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5]] {
        record.marks.click(0, MarkLayer::Outline, at);
    }
    let used = "The alignment of the earlier solve is used again.";
    let rig_changed = "The earlier alignment is not used: the camera rig was changed since. Align the mesh to the rig again.";
    let other_rough = "The earlier alignment is not used: this record was made for another rough. Align the mesh to the rig again.";
    for (stored, scan, text) in [
        (&old, 5, used),
        (&recalibrated, 5, rig_changed),
        (&recalibrated, 6, rig_changed),
        (&old, 6, other_rough),
    ] {
        let mut state = State::new();
        state.adopt_rigs(vec![stored.clone()]);
        state.solution = Some(point_solution(&old));
        state.restore(&record, 0, hull::scan_of(scan));
        assert_eq!(state.align_report.text, text);
        assert_eq!(state.alignment.is_some(), text == used, "{text}");
        assert_eq!(state.marks, record.marks);
        assert!(state.solution.is_none());
        assert_eq!(state.rig_index, Some(0));
    }
}

#[test]
fn reopening_says_what_to_do_next() {
    on_ui_thread(|| {
        let first = mesh_base_of(CUBE_OBJ);
        let (_main, planner) = host_for_test(&memory_db());
        hold(&planner, first);
        let host = create().expect("the locate window is built");
        let (old, recalibrated) = rigs();
        {
            let mut state = host.state.borrow_mut();
            state.rigs = vec![old.clone()];
            state.records = vec![LocatedRecord {
                scan: scan_of_base(first),
                ..record_for(5)
            }];
        }
        let status = || host.window.get_status_text().to_string();
        let error = || host.window.get_error_text().to_string();

        reopen_record(&host, 0);
        assert_eq!(status(), "Marks restored. Press Solve to solve them again.");
        assert_eq!(host.window.get_radius_text().as_str(), "0.5");
        assert_eq!(host.window.get_margin_text().as_str(), "0.3");

        host.state.borrow_mut().rigs = vec![recalibrated];
        reopen_record(&host, 0);
        assert_eq!(
            status(),
            "Marks restored. Align the mesh to the rig, then press Solve."
        );

        host.state.borrow_mut().rigs = Vec::new();
        reopen_record(&host, 0);
        assert_eq!(error(), "The rig Bench no longer exists.");

        host.state.borrow_mut().rigs = vec![old];
        let before = (status(), error());
        host.state.borrow_mut().job = Some(1);
        reopen_record(&host, 0);
        assert_eq!((status(), error()), before, "a job runs");
        host.state.borrow_mut().job = None;
        for index in [7, -1] {
            reopen_record(&host, index);
            assert_eq!((status(), error()), before, "no record {index}");
        }

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_solved_point_is_recorded_with_its_rig() {
    on_ui_thread(|| {
        let first = mesh_base_of(CUBE_OBJ);
        let (_main, planner) = host_for_test(&memory_db());
        hold(&planner, first);
        let host = create().expect("the locate window is built");
        let old = bench_rig();
        {
            let mut state = host.state.borrow_mut();
            state.adopt_rigs(vec![old.clone()]);
            assert!(state.install_alignment(&old, scan_of_base(first), &accepted_alignment()));
            assert!(state.install_solution(&old, point_solution(&old)));
        }
        let fields = |radius: &str, margin: &str| {
            host.window.set_radius_text(radius.into());
            host.window.set_margin_text(margin.into());
        };
        let accepting = || prepare_accept(&host).map(|(_, _, record)| record);
        let refusal = || accepting().expect_err("refused");

        fields("0.5", "0.3");
        let record = accepting().expect("accepted");
        assert_eq!(record.rig, old);
        assert_eq!(record.scan, scan_of_base(first));
        host.state.borrow_mut().rig_index = None;
        assert_eq!(refusal(), NO_RIG);
        host.state.borrow_mut().rig_index = Some(0);

        for radius in ["0", "25.1"] {
            fields(radius, "0.3");
            assert_eq!(
                refusal(),
                "The radius must be more than 0 and at most 25 mm."
            );
        }
        fields("abc", "0.3");
        assert_eq!(refusal(), "The radius is not a number.");
        fields("0.5", "abc");
        assert_eq!(refusal(), "The inclusion margin must be a number in mm.");
        host.state.borrow_mut().solution = None;
        assert_eq!(refusal(), "Solve the marks first.");
        host.state.borrow_mut().solution = Some(line_solution(&old));
        assert_eq!(refusal(), LINES_NOT_ADDED);

        drop(planner);
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

/// The solution of a line of two vertices marked in two views of `rig`.
pub(super) fn line_solution(rig: &RigProfile) -> Solution {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
    let mut marks = MarkSet::new(rig.views.len());
    marks.set_kind(MarkKind::Line);
    for view in [0, 4] {
        for vertex in [DVec3::new(0.8, -0.5, 0.3), DVec3::new(-0.6, 0.4, -0.2)] {
            marks.click(view, MarkLayer::Inclusion, seen_at(rig, view, vertex));
        }
    }
    pipeline::solve(&mesh, rig, Rigid::IDENTITY, &marks).expect("solved")
}

#[test]
fn saving_the_picked_rig_says_that_the_running_job_was_given_up() {
    let (old, recalibrated) = rigs();
    let running = |stored: Vec<RigProfile>| {
        let mut state = State::new();
        state.adopt_rigs(vec![old.clone()]);
        state.job = Some(11);
        let retired = state.adopt_rigs(stored);
        (retired, state.job)
    };
    assert_eq!(running(vec![recalibrated.clone()]), (true, None));
    assert_eq!(running(vec![old.clone()]), (false, Some(11)));
    assert_eq!(running(Vec::new()), (true, None));
    let mut idle = State::new();
    idle.adopt_rigs(vec![old.clone()]);
    assert!(!idle.adopt_rigs(vec![recalibrated]));

    assert_eq!(rigs_notice(true, false), Some(Notice::Error(RIG_GIVEN_UP)));
    assert_eq!(rigs_notice(true, true), Some(Notice::Error(RIG_GIVEN_UP)));
    assert_eq!(rigs_notice(false, true), Some(Notice::Status(NO_RIG_YET)));
    assert_eq!(rigs_notice(false, false), None);
}

#[test]
fn the_window_shows_the_notice_after_the_busy_line_is_gone() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (persister, _) =
            SettingsPersister::load(folder.path().join("settings.toml")).expect("loads");
        let persister = Arc::new(persister);
        SettingsPersister::install_for_this_thread(&persister);
        let host = create().expect("the locate window is built");
        let (old, recalibrated) = rigs();
        let store = |stored: Vec<RigProfile>| {
            assert!(update_rigs(|rigs| *rigs = stored));
            reload_rigs(&host);
        };
        let error = || host.window.get_error_text().to_string();

        store(vec![old]);
        host.state.borrow_mut().job = Some(11);
        host.window.set_busy(true);
        store(vec![recalibrated.clone()]);
        assert!(!host.window.get_busy());
        assert_eq!(host.window.get_busy_text().as_str(), "");
        assert_eq!(error(), RIG_GIVEN_UP);

        store(vec![recalibrated]);
        assert_eq!(error(), RIG_GIVEN_UP, "nothing new to say");

        store(Vec::new());
        assert_eq!(host.window.get_status_text().as_str(), NO_RIG_YET);

        crate::gui::window_local::release_all();
    });
}
