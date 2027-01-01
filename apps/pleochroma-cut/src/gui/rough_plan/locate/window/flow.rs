//! The jobs of the locate window: Align, Solve, Accept and reopening a located record. A pure
//! child of the window module, which owns the state these steps read and write.

use super::{
    LocateHost, on_locate, push_all, push_records, set_error, set_status,
    state::{Alignment, RIG_CHANGED_DURING_JOB},
};
use crate::{
    gui::rough_plan::{host::with_host, inclusions::add_inclusion_notify, locate::jobs},
    locate_io::{
        axes::{Nudge, start_transform},
        marks::MarkSet,
        pipeline::{self, Found, Solution},
        record::LocatedRecord,
        report::LINES_NOT_ADDED,
        rig_form::{format_number, parse_number},
        rig_store,
    },
};
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    locate::{AlignResult, OutlineView, RigProfile},
    mesh_io::{NOT_A_MESH_ROUGH, parse_margin_mm},
    shape::{
        RoughMesh,
        hull::{self, ScanLineage},
    },
};
use std::{
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

/// The largest radius of the shell that stands for an inclusion, in mm.
const MAX_RADIUS_MM: f64 = 25.0;

/// Shown when the rough has no mesh to trace photos through.
const NO_MESH_MESSAGE: &str =
    "The rough has no mesh to trace the photos through. Import a closed mesh of the rough.";

/// Shown when an action needs a camera rig and none is picked.
const NO_RIG_MESSAGE: &str = "Pick or create a camera rig first (Edit Rigs...).";

/// The next job ticket. Process-wide, so a result that outlives its window cannot match a
/// ticket of a new one.
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

/// Starts `work` on a worker thread and runs `done` with its result on the UI thread, unless
/// another job started or the window was reset meanwhile. The window shows `busy_text` until
/// then and disables its buttons. A panic in `work` reaches `done` as an error.
fn spawn_job<T: Send + 'static>(
    host: &Rc<LocateHost>,
    busy_text: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(&Rc<LocateHost>, Result<T, String>) + Send + 'static,
) {
    let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
    host.state.borrow_mut().job = Some(ticket);
    host.window.set_busy(true);
    host.window.set_busy_text(busy_text.into());
    jobs::spawn(&host.window, work, move |value| {
        on_locate(|host| deliver(host, ticket, value, done));
    });
}

fn end_job(host: &LocateHost) {
    host.state.borrow_mut().job = None;
    host.window.set_busy(false);
    host.window.set_busy_text("".into());
}

fn deliver<T>(
    host: &Rc<LocateHost>,
    ticket: u64,
    value: Result<T, String>,
    done: impl FnOnce(&Rc<LocateHost>, Result<T, String>),
) {
    if !host.state.borrow_mut().take_job(ticket) {
        return;
    }
    end_job(host);
    done(host, value);
}

/// What the window says when the rough changed under a running Align or Solve.
const ROUGH_CHANGED_DURING_JOB: &str =
    "The rough was scaled or replaced while this ran, so its result was not used. Align and solve again.";

/// The rough the planner holds: the id the jobs load its mesh with, and the scan that
/// everything that compares goes by.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlannerRough {
    pub(super) mesh_id: u64,
    pub(super) scan: ScanLineage,
}

/// Whether the result of a job that ran on the scan `job` may still be installed: the planner's
/// rough has that surface now. A rough replaced or scaled while the job ran, or a planner that
/// is gone or holds no mesh rough, drops the result.
pub(super) fn delivers_for(planner: &Result<PlannerRough, String>, job: ScanLineage) -> bool {
    planner
        .as_ref()
        .is_ok_and(|rough| rough.scan.same_surface(job))
}

/// The rough the planner holds, if it is a mesh rough.
pub(super) fn planner_rough() -> Result<PlannerRough, String> {
    with_host(
        |planner| match planner.session.borrow().history.model.base {
            RoughBase::Hull { id, .. } => Ok(PlannerRough {
                mesh_id: id,
                scan: hull::scan_of(id),
            }),
            _ => Err(NOT_A_MESH_ROUGH.to_owned()),
        },
    )
    .unwrap_or_else(|| Err("The Rough Planner window is closed.".to_owned()))
}

/// The rig and its views, or a message when none is picked.
fn picked_rig(host: &LocateHost) -> Result<RigProfile, String> {
    host.state
        .borrow()
        .rig()
        .cloned()
        .ok_or_else(|| NO_RIG_MESSAGE.to_owned())
}

// --- Align -----------------------------------------------------------------------------------

pub(super) fn start_align(host: &Rc<LocateHost>) {
    set_status(host, "");
    let started = prepare_align(host);
    let (rig, outlines, rough, axes, nudge) = match started {
        Ok(started) => started,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let used = rig.clone();
    let PlannerRough { mesh_id, scan } = rough;
    spawn_job(
        host,
        "Aligning the mesh to the rig...",
        move || {
            let mesh = hull::mesh(mesh_id).ok_or_else(|| NO_MESH_MESSAGE.to_owned())?;
            let (low, high) = mesh.bounds();
            let start = start_transform(axes.0, axes.1, (low + high) * 0.5, &nudge)?;
            pipeline::align(&mesh, &rig, &outlines, start)
        },
        move |host, result| align_done(host, scan, &used, result),
    );
}

/// The rig, the outlines, the planner's rough, the two axis picks and the nudge.
type AlignInputs = (
    RigProfile,
    Vec<OutlineView>,
    PlannerRough,
    (usize, usize),
    Nudge,
);

/// Everything the alignment job needs, read on the UI thread.
pub(super) fn prepare_align(host: &LocateHost) -> Result<AlignInputs, String> {
    let rig = picked_rig(host)?;
    let (outlines, nudges) = {
        let state = host.state.borrow();
        if let Some(problem) = state.marked_misfit() {
            return Err(problem);
        }
        (state.marks.outlines(&rig.views), state.nudges.clone())
    };
    if outlines.len() < 2 {
        return Err(
            "Outline the stone in at least two photos first: choose Outline above the photo and click around the stone."
                .to_owned(),
        );
    }
    let nudge = Nudge::from_texts(&nudges)?;
    let rough = planner_rough()?;
    let axis = |index: i32| usize::try_from(index).unwrap_or(usize::MAX);
    let picks = (
        axis(host.window.get_axis_z_index()),
        axis(host.window.get_axis_x_index()),
    );
    Ok((rig, outlines, rough, picks, nudge))
}

pub(super) fn align_done(
    host: &Rc<LocateHost>,
    scan: ScanLineage,
    used: &RigProfile,
    result: Result<AlignResult, String>,
) {
    if !delivers_for(&planner_rough(), scan) {
        // The rough was replaced or scaled while the alignment ran: its result is for the old
        // one and is not installed.
        set_error(host, ROUGH_CHANGED_DURING_JOB);
        push_all(host);
        return;
    }
    match result {
        Ok(result) => {
            let installed = host
                .state
                .borrow_mut()
                .install_alignment(used, scan, &result);
            if !installed {
                set_error(host, RIG_CHANGED_DURING_JOB);
            } else if result.accepted {
                set_status(
                    host,
                    "The mesh is aligned to the rig. Now mark the inclusion.",
                );
            } else {
                set_error(
                    host,
                    "The alignment was not accepted: see the misfit per view in step 2.",
                );
            }
            push_all(host);
        }
        Err(message) => set_error(host, &format!("Alignment failed: {message}")),
    }
}

// --- Solve -----------------------------------------------------------------------------------

pub(super) fn start_solve(host: &Rc<LocateHost>) {
    set_status(host, "");
    let started = prepare_solve(host);
    let (rig, alignment, marks, rough) = match started {
        Ok(started) => started,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let used = rig.clone();
    let PlannerRough { mesh_id, scan } = rough;
    spawn_job(
        host,
        "Tracing the marks into the stone...",
        move || {
            let mesh = hull::mesh(mesh_id).ok_or_else(|| NO_MESH_MESSAGE.to_owned())?;
            pipeline::solve(&mesh, &rig, alignment.transform, &marks)
        },
        move |host, result| solve_done(host, scan, &used, result),
    );
}

/// The rig, the alignment, the marks and the planner's rough.
type SolveInputs = (RigProfile, Alignment, MarkSet, PlannerRough);

/// Everything the solve job needs, read on the UI thread. Refuses when the mesh is not aligned
/// to this rough.
pub(super) fn prepare_solve(host: &LocateHost) -> Result<SolveInputs, String> {
    let rig = picked_rig(host)?;
    let (alignment, marks) = {
        let state = host.state.borrow();
        if let Some(problem) = state.marked_misfit() {
            return Err(problem);
        }
        (state.alignment, state.marks.clone())
    };
    let alignment =
        alignment.ok_or_else(|| "Align the mesh to the rig first (step 2).".to_owned())?;
    let rough = planner_rough()?;
    if !rough.scan.same_surface(alignment.scan) {
        return Err(
            "The rough was scaled or replaced since the alignment. Align the mesh to the rig again."
                .to_owned(),
        );
    }
    Ok((rig, alignment, marks, rough))
}

pub(super) fn solve_done(
    host: &Rc<LocateHost>,
    scan: ScanLineage,
    used: &RigProfile,
    result: Result<Solution, String>,
) {
    if !delivers_for(&planner_rough(), scan) {
        // The rough was replaced or scaled while the solve ran: its result is for the old one.
        host.state.borrow_mut().forget_solution();
        set_error(host, ROUGH_CHANGED_DURING_JOB);
        push_all(host);
        return;
    }
    match result {
        Ok(solution) => {
            let margin = solution.found.margin_mm();
            if !host.state.borrow_mut().install_solution(used, solution) {
                set_error(host, RIG_CHANGED_DURING_JOB);
                push_all(host);
                return;
            }
            host.window.set_margin_text(format!("{margin:.2}").into());
            host.state.borrow_mut().solved_fields = Some((
                host.window.get_radius_text().to_string(),
                host.window.get_margin_text().to_string(),
            ));
            set_status(
                host,
                "Solved. Check the residuals, and the green markers against your marks in each photo.",
            );
            push_all(host);
        }
        Err(message) => {
            host.state.borrow_mut().forget_solution();
            set_error(host, &message);
            push_all(host);
        }
    }
}

// --- Accept ----------------------------------------------------------------------------------

pub(super) fn accept(host: &Rc<LocateHost>) {
    set_status(host, "");
    let prepared = prepare_accept(host);
    let (mesh, margin, record) = match prepared {
        Ok(prepared) => prepared,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let launched = with_host(|planner| {
        add_inclusion_notify(planner, mesh, margin, move |_planner, result| {
            on_locate(move |host| accepted(host, record, result));
        })
    });
    show_launch(host, launched);
}

/// Says whether the planner took the inclusion on: `None` when its window is closed, else its
/// refusal or that the job runs.
pub(super) fn show_launch(host: &LocateHost, launched: Option<Result<(), String>>) {
    match launched {
        None => set_error(host, "The Rough Planner window is closed."),
        Some(Err(refusal)) => set_error(host, &refusal),
        Some(Ok(())) => set_status(host, "Adding the inclusion to the rough..."),
    }
}

/// The shell of the inclusion, its margin and the record of it.
type AcceptInputs = (RoughMesh, f64, LocatedRecord);

/// The shell, the margin and the record of the solved point, from the window's fields.
pub(super) fn prepare_accept(host: &LocateHost) -> Result<AcceptInputs, String> {
    let scan = planner_rough()?.scan;
    let (radius_text, margin_text) = (
        host.window.get_radius_text().to_string(),
        host.window.get_margin_text().to_string(),
    );
    let (located, marks, alignment, rig) = {
        let state = host.state.borrow();
        if let Some(reason) = state.accept_refusal(scan, &radius_text, &margin_text) {
            return Err(reason.to_owned());
        }
        let Some(solution) = &state.solution else {
            return Err("Solve the marks first.".to_owned());
        };
        let Found::Point(located) = &solution.found else {
            return Err(LINES_NOT_ADDED.to_owned());
        };
        let Some(alignment) = state.alignment else {
            return Err("Align the mesh to the rig first.".to_owned());
        };
        let rig = state
            .rig()
            .cloned()
            .ok_or_else(|| NO_RIG_MESSAGE.to_owned())?;
        (located.clone(), state.marks.clone(), alignment, rig)
    };
    let radius = parse_number(host.window.get_radius_text().as_str(), "The radius")?;
    if !(radius > 0.0 && radius <= MAX_RADIUS_MM) {
        return Err(format!(
            "The radius must be more than 0 and at most {MAX_RADIUS_MM} mm."
        ));
    }
    let margin = parse_margin_mm(host.window.get_margin_text().as_str())?;
    let mesh = located
        .to_shell(radius)
        .mesh()
        .map_err(|error| error.to_string())?;
    let record = LocatedRecord {
        rig,
        marks,
        alignment: alignment.transform,
        scan: alignment.scan,
        position_mm: located.point,
        radius_mm: radius,
        margin_mm: margin,
        rms_mm: located.rms_mm,
    };
    Ok((mesh, margin, record))
}

/// The planner finished adding (or refusing) the inclusion.
pub(super) fn accepted(host: &Rc<LocateHost>, record: LocatedRecord, result: Result<(), String>) {
    match result {
        Ok(()) => {
            host.state.borrow_mut().records.push(record);
            set_status(
                host,
                "Inclusion added to the rough. Undo in the Rough Planner takes it out again.",
            );
            push_records(host);
        }
        Err(message) => {
            // The status of the running job must not come back once the error line is cleared.
            set_status(host, "");
            set_error(host, &format!("Not added: {message}"));
        }
    }
}

/// Brings a located inclusion's marks and rig back, to solve them again.
pub(super) fn reopen_record(host: &Rc<LocateHost>, index: i32) {
    let record = usize::try_from(index)
        .ok()
        .and_then(|index| host.state.borrow().records.get(index).cloned());
    let Some(record) = record else {
        return;
    };
    if host.state.borrow().inputs_frozen() {
        return;
    }
    let rough = match planner_rough() {
        Ok(rough) => rough,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    {
        let mut state = host.state.borrow_mut();
        let Some(position) = rig_store::position(&state.rigs, &record.rig.name) else {
            drop(state);
            set_error(
                host,
                &format!("The rig {} no longer exists.", record.rig.name),
            );
            return;
        };
        state.restore(&record, position, rough.scan);
    }
    host.window
        .set_radius_text(format_number(record.radius_mm).into());
    host.window
        .set_margin_text(format_number(record.margin_mm).into());
    let next = if host.state.borrow().alignment.is_some() {
        "Marks restored. Press Solve to solve them again."
    } else {
        "Marks restored. Align the mesh to the rig, then press Solve."
    };
    set_status(host, next);
    push_all(host);
}
