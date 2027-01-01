//! The panel the PLAN worker builds before it hands its frame on, and the manufacturability
//! pass of concave tools it computes afterwards ([`LateFindings`]): which plans are owed
//! them, how the panel is found again for the frame the render worker draws, and that a real
//! replan delivers the pass AFTER its frame.

use super::{
    super::{
        controller::SharedPanels,
        plan_worker::{
            build_panel, findings_job, finish_findings, newer_plan_will_run_a_pass, panel_job,
            panel_of, store_panel, take_panel,
        },
        plan_worker::build_planned_frame,
        request::{PlanJob, RedrawRequest, StampedPlan},
    },
    *,
};
use crate::{
    bridge::render_thread::RedrawGate,
    gui::{
        editor::{PanelLook, SolvedPanel, ToolCheck, frame_updates_mast_cache},
        solid_sink::frame_files_masts,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{
    ConstraintTier, Design, ManufacturabilityWarning, PreformSpec, ScheduleMeta,
};
use pleochroma_editor::view_model::rows::solved_manufacturability_warnings;
use pleochroma_solid::preview::view::ReplanBasis;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// The generation the Slice tool stamps on its provisional plans
/// (`pleochroma_solid::preview::provisional_generation`).
const PROVISIONAL: u64 = pleochroma_solid::preview::PROVISIONAL_BASE + 3;

fn own_look() -> PanelLook {
    PanelLook {
        custom: Arc::new(Vec::new()),
        custom_sg: Arc::new(Vec::new()),
    }
}

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The panel of `design`, as the plan worker builds it.
fn panel_for(design: &Design) -> Box<SolvedPanel> {
    let solved = design.solve().expect("it solves");
    let panel = SolvedPanel::of(design, &solved, &own_look(), ToolCheck::Later, &|| false);
    Box::new(panel.expect("nothing stops it"))
}

/// What the sink saw of one frame.
#[derive(Clone)]
struct Seen {
    planned: bool,
    generation: u64,
    /// `None` for a frame without a panel, else whether the panel holds the findings.
    panel: Option<bool>,
    /// Whether the frame carried a mast list.
    has_masts: bool,
}

/// What the sink saw of one findings update.
#[derive(Clone)]
struct LateSeen {
    generation: u64,
    masts: usize,
    warnings: Arc<Vec<ManufacturabilityWarning>>,
    /// Whether a frame had already been drawn when the findings were delivered.
    frame_was_first: bool,
}

#[derive(Default)]
struct Events {
    frames: Vec<Seen>,
    late: Vec<LateSeen>,
}

struct WarningSink {
    events: Mutex<Events>,
    arrived: Condvar,
}

impl WarningSink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Events::default()),
            arrived: Condvar::new(),
        })
    }

    /// Blocks until `ready` holds for what the sink has seen so far and returns it.
    fn wait_for_events(
        &self,
        what: &str,
        ready: impl Fn(&Events) -> bool,
    ) -> (Vec<Seen>, Vec<LateSeen>) {
        let (guard, result) = self
            .arrived
            .wait_timeout_while(
                self.events.lock().unwrap_or_else(PoisonError::into_inner),
                DEADLINE,
                |events| !ready(events),
            )
            .unwrap_or_else(PoisonError::into_inner);
        assert!(!result.timed_out(), "timed out waiting for {what}");
        (guard.frames.clone(), guard.late.clone())
    }

    /// Blocks until `ready` holds for the frames seen so far and returns them.
    fn wait_for(&self, what: &str, ready: impl Fn(&[Seen]) -> bool) -> Vec<Seen> {
        self.wait_for_events(what, |events| ready(&events.frames)).0
    }
}

impl PreviewSink for WarningSink {
    fn apply(&self, frame: PreviewFrame) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .frames
            .push(Seen {
                planned: frame.planned,
                generation: frame.generation,
                panel: frame.panel.as_ref().map(|panel| panel.findings.is_some()),
                has_masts: frame.solved.is_some(),
            });
        self.arrived.notify_all();
    }

    fn apply_findings(&self, findings: LateFindings) {
        // The plan worker submits the frame BEFORE it delivers the findings, so a frame
        // reaches the sink while this call waits for one. Had the worker run the pass first
        // it would be stuck right here, the frame would never be submitted, and the wait
        // would run out.
        let (mut events, result) = self
            .arrived
            .wait_timeout_while(
                self.events.lock().unwrap_or_else(PoisonError::into_inner),
                DEADLINE,
                |events| events.frames.is_empty(),
            )
            .unwrap_or_else(PoisonError::into_inner);
        let frame_was_first = !result.timed_out();
        events.late.push(LateSeen {
            generation: findings.generation,
            masts: findings.masts.len(),
            warnings: findings.warnings,
            frame_was_first,
        });
        drop(events);
        self.arrived.notify_all();
    }
}

fn a_replan_of(design: &Arc<Design>, generation: u64) -> ReplanRequest {
    ReplanRequest {
        takes_picture: true,
        design: Arc::clone(design),
        basis: ReplanBasis::FullSolve,
        camera: CAMERA,
        size: (16, 16),
        selected_tier: None,
        cut_steps: None,
        n_d: design.effective_refractive_index(),
        view_mode: 0,
        generation,
        tint_preform: true,
        enlarged_panel: -1,
        look: Some(own_look()),
    }
}

/// A plan whose masts describe its design is owed the pass the inline code would run; one whose
/// masts do not (unsolvable, another length, none) is owed none, because findings computed from
/// foreign masts would badge the wrong rows. A plan whose frame is held over is owed none: its
/// stone is not the finished solve, and the next edit brings the pass.
#[test]
fn only_a_plan_whose_masts_describe_its_design_is_owed_findings() {
    let design = Arc::new(Design::concave_fixture());
    let solved = design.solve().expect("the fixture solves");
    let expected = solved_manufacturability_warnings(&design, &solved);
    let look = own_look();
    let owes = |generation, solved: Option<&[SolvedTier]>, stale, unsolvable| {
        findings_job(generation, &design, solved, stale, unsolvable, Some(&look))
    };

    let pass = owes(7, Some(&solved), false, false).expect("owed the pass");
    assert_eq!(pass.run(&|| false), Some(expected));
    assert_eq!(pass.run(&|| true), None, "stopped before a solid");
    assert!(owes(7, Some(&solved), true, false).is_none());
    assert!(owes(7, Some(&solved), false, true).is_none());
    assert!(owes(7, None, false, false).is_none());
    // No look, or no concave tiers: the findings are on screen or travel in the panel.
    assert!(findings_job(7, &design, Some(&solved), false, false, None).is_none());
    let planar = Arc::new(brilliant());
    let masts = planar.solve().expect("it solves");
    assert!(findings_job(7, &planar, Some(&masts), false, false, Some(&look)).is_none());
    // A mast list left over from before a tier was added or removed: asking for findings
    // from it would index out of range.
    let leftover = vec![SolvedTier {
        mast: 0.5,
        strategy: SolveStrategy::ScaleReference,
        detail: "from before the edit".to_string(),
    }];
    assert_ne!(leftover.len(), design.tiers.len());
    assert!(owes(7, Some(&leftover), false, false).is_none());
}

/// A panel is owed to a committed plan with a look and masts of its own design, to no other.
#[test]
fn only_a_committed_plan_with_a_look_and_its_masts_is_owed_a_panel() {
    let design = Arc::new(brilliant());
    let solved = design.solve().expect("it solves");
    let look = own_look();
    let owed = |generation, solved: &[SolvedTier], stale, unsolvable, look| {
        panel_job(generation, &design, Some(solved), stale, unsolvable, look).is_some()
    };
    assert!(owed(7, &solved, false, false, Some(&look)));
    assert!(!owed(7, &solved, false, false, None));
    assert!(!owed(7, &solved, true, false, Some(&look)));
    assert!(!owed(7, &solved, false, true, Some(&look)));
    assert!(!owed(PROVISIONAL, &solved, false, false, Some(&look)));
    assert!(!owed(7, &solved[1..], false, false, Some(&look)));
}

/// A newer committed plan of the design ends the panel; a Slice-tool plan does not. A panic
/// or a stop costs the panel and nothing else.
#[test]
fn the_panel_is_built_for_the_plan_nothing_waits_behind() {
    let design = Arc::new(brilliant());
    let solved = design.solve().expect("it solves");
    let job = panel_job(7, &design, Some(&solved), false, false, Some(&own_look()))
        .expect("owed a panel");
    let gate: RedrawGate<StampedPlan> = RedrawGate::new();
    assert!(panel_of(&job, &gate).is_some(), "nothing queued");
    gate.post(queued_job(&design, 8), || Ok(()));
    assert!(panel_of(&job, &gate).is_none(), "a committed plan waits");
    assert!(gate.take().is_some());
    gate.post(queued_job(&design, PROVISIONAL), || Ok(()));
    assert!(panel_of(&job, &gate).is_some(), "a provisional one does not count");

    assert!(build_panel(&job, |_| panic!("broken")).is_none());
    assert!(build_panel(&job, |_| None).is_none());
}

/// The panel of a planar design travels with its frame and nothing follows; a concave one
/// travels without findings, which follow once; a plan without a look gets neither.
#[test]
fn a_replan_hands_its_panel_on_with_its_frame() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let planar = Arc::new(brilliant());
    let concave = Arc::new(Design::concave_fixture());
    let frame_of = |generation: u64| {
        let frames = sink.wait_for("the frame", |frames| {
            frames.iter().any(|frame| frame.generation == generation)
        });
        frames
            .iter()
            .find(|frame| frame.generation == generation)
            .and_then(|frame| frame.panel)
    };
    let late_of = |count: usize| {
        sink.wait_for_events("the late findings", |events| events.late.len() >= count)
            .1
            .iter()
            .map(|late| late.generation)
            .collect::<Vec<_>>()
    };

    state.request_replan(a_replan_of(&planar, 1));
    assert_eq!(frame_of(1), Some(true));
    state.request_replan(a_replan_of(&concave, 2));
    assert_eq!(frame_of(2), Some(false));
    assert_eq!(late_of(1), [2]);
    state.request_replan(ReplanRequest {
        look: None,
        ..a_replan_of(&concave, 3)
    });
    assert_eq!(frame_of(3), None);
    // The plan worker takes the plans one at a time: anything late of the third would have
    // come before the findings of the fourth.
    state.request_replan(a_replan_of(&concave, 4));
    assert_eq!(late_of(2), [2, 4]);
}

/// A Slice-tool provisional plan runs no manufacturability pass at all: its findings are never
/// shown (the sink files rows for committed frames only), so the pass would only delay the next
/// plan. The same plan under a real generation is owed it.
#[test]
fn a_provisional_plan_is_owed_no_findings() {
    assert!(!frame_updates_mast_cache(PROVISIONAL), "the premise");
    let design = Arc::new(Design::concave_fixture());
    let solved = design.solve().expect("the fixture solves");

    let look = own_look();
    let owed = |generation| {
        findings_job(generation, &design, Some(&solved), false, false, Some(&look))
    };
    assert!(owed(PROVISIONAL).is_none());
    assert!(owed(7).is_some());
}

/// A panel is found by the very design allocation the plan carried -- two designs that merely
/// compare equal are two plans --, is taken once, and only the newest few are kept.
#[test]
fn panels_are_taken_by_design_allocation_and_the_oldest_are_forgotten() {
    let slot = SharedPanels::default();
    let first = Arc::new(brilliant());
    let twin = Arc::new(brilliant());
    store_panel(&slot, &first, panel_for(&first));

    assert!(
        take_panel(&slot, &twin).is_none(),
        "an equal design that is not the planned allocation is not the plan"
    );
    assert!(take_panel(&slot, &first).is_some());
    assert!(take_panel(&slot, &first).is_none(), "taken before");

    store_panel(&slot, &first, panel_for(&first));
    let later: Vec<Arc<Design>> = (0..4).map(|_| Arc::new(brilliant())).collect();
    for design in &later {
        store_panel(&slot, design, panel_for(design));
    }
    assert!(
        take_panel(&slot, &first).is_none(),
        "the oldest entry makes room for the newest"
    );
    assert!(later.iter().all(|d| take_panel(&slot, d).is_some()));
}

/// A panel travels with the plan and with nothing else: a camera frame and a highlight frame
/// drawn after a plan with a panel carry none, and neither does a plan without a stored one.
#[test]
fn only_a_planned_frame_carries_a_panel() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(Design::concave_fixture());
    store_panel(&state.panels, &design, panel_for(&design));
    let arrived = |count: usize| {
        sink.wait_for("the next frame", |frames| frames.len() >= count);
    };

    let frame = build_planned_frame(queued_job(&design, 7).job);
    let stone = pleochroma_solid::preview::StoneGeometryBuf {
        tools: frame.tools.clone(),
        placements: frame.placements.clone(),
        ..pleochroma_solid::preview::StoneGeometryBuf::from_halfspaces(&frame.planes)
            .with_preform_planes(frame.preform_plane_count)
    };
    state.submit(
        RedrawRequest::Planned(Box::new(frame)),
        state.take_picture(PictureSubject::Design),
    );
    arrived(1);
    state.request_redraw(StoneRedraw {
        subject: PictureSubject::Design,
        geometry: stone,
        generation: 7,
        camera: CameraPose { yaw: 0.4, ..CAMERA },
        size: (16, 16),
        view_mode: 0,
        wheel: None,
        echo: true,
    });
    arrived(2);
    state.request_facet_overlay(FacetOverlay::default());
    arrived(3);
    let twin = Arc::new(Design::concave_fixture());
    state.submit(
        RedrawRequest::Planned(Box::new(build_planned_frame(queued_job(&twin, 8).job))),
        state.take_picture(PictureSubject::Design),
    );
    let seen = sink.wait_for("the plan of the twin", |frames| frames.len() >= 4);

    let carried: Vec<bool> = seen.iter().map(|frame| frame.panel.is_some()).collect();
    assert_eq!(carried, [true, false, false, false]);
}

/// The whole path: a replan of a design with concave tools hands its frame to the render
/// worker first and delivers the pass of its own masts as a follow-up update. The test sink
/// refuses to take the findings until a frame has been drawn, so a worker that ran the pass
/// before submitting would deadlock the frame and fail here.
#[test]
fn a_replan_hands_its_frame_on_before_its_findings() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(Design::concave_fixture());
    let solved = design.solve().expect("the fixture solves");
    let expected = solved_manufacturability_warnings(&design, &solved);

    state.request_replan(a_replan_of(&design, 7));
    let (frames, late) = sink.wait_for_events("the frame and its findings", |events| {
        events.frames.iter().any(|frame| frame.planned) && !events.late.is_empty()
    });

    let planned = frames
        .iter()
        .find(|frame| frame.planned)
        .expect("one frame");
    assert_eq!(planned.generation, 7);
    assert_eq!(planned.panel, Some(false), "the concave tools are checked later");
    assert_eq!(late.len(), 1, "one follow-up for one plan");
    assert_eq!(late[0].generation, 7);
    assert_eq!(late[0].masts, design.tiers.len());
    assert_eq!(late[0].warnings.as_ref(), &expected);
    assert!(
        late[0].frame_was_first,
        "the frame must not wait for the findings pass"
    );
}

/// A provisional plan delivers its frame and no findings. The plan worker handles plans one at
/// a time, so when the NEXT plan's findings arrive, any findings of the provisional plan would
/// have arrived before them.
#[test]
fn a_provisional_replan_runs_no_findings_pass() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let provisional = Arc::new(Design::concave_fixture());
    let committed = Arc::new(Design::concave_fixture());

    state.request_replan(a_replan_of(&provisional, PROVISIONAL));
    sink.wait_for("the provisional frame", |frames| {
        frames
            .iter()
            .any(|frame| frame.planned && frame.generation == PROVISIONAL)
    });
    state.request_replan(a_replan_of(&committed, 8));
    let (_, late) =
        sink.wait_for_events("the next plan's findings", |events| !events.late.is_empty());

    assert!(
        late.iter()
            .all(|findings| findings.generation != PROVISIONAL),
        "no findings for the provisional plan"
    );
    assert_eq!(late[0].generation, 8);
}

/// Two tiers that meet nothing: the design does not solve.
pub(super) fn unsolvable_design() -> Design {
    let tier = |name: &str, angle_deg: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![tier("C1", 30.0), tier("C2", 40.0)],
    )
}

/// As the sink sees it: a plan that solves, a plan that does not, and a camera redraw. The
/// camera redraw is another stone, so it starts again at generation 0 and carries none of the
/// earlier plans' masts, and the unsolvable plan carries none either. With the sink's rule only
/// the solved plan's masts are ever filed, under the generation they were solved for.
#[test]
fn only_the_solved_plan_has_masts_to_file_when_the_next_plan_does_not_solve() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());

    let solvable = Arc::new(Design::concave_fixture());
    state.request_replan(a_replan_of(&solvable, 1));
    sink.wait_for("the solved plan", |frames| {
        frames.iter().any(|frame| frame.planned)
    });
    state.request_replan(a_replan_of(&Arc::new(unsolvable_design()), 2));
    sink.wait_for("the unsolvable plan", |frames| {
        frames
            .iter()
            .any(|frame| frame.planned && frame.generation == 2)
    });
    // A bare box (no preform planes): a stone of its own, as before this test's plans.
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    let frames = sink.wait_for("the camera redraw", |frames| {
        frames.iter().any(|frame| !frame.planned)
    });

    let summary: Vec<(bool, u64, bool)> = frames
        .iter()
        .map(|frame| (frame.planned, frame.generation, frame.has_masts))
        .collect();
    assert_eq!(
        summary,
        [(true, 1, true), (true, 2, false), (false, 0, false)],
        "the unsolvable plan carries no masts; the camera redraw of another stone carries none of the earlier plans' masts"
    );
    let filed: Vec<u64> = frames
        .iter()
        .filter(|frame| frame.has_masts && frame_files_masts(frame.planned, false))
        .map(|frame| frame.generation)
        .collect();
    assert_eq!(
        filed,
        [1],
        "masts are filed only under the generation they solved"
    );
}

/// A sink that only records which generations it was handed findings for.
#[derive(Default)]
struct FindingsLog {
    generations: Mutex<Vec<u64>>,
}

impl FindingsLog {
    fn delivered(&self) -> Vec<u64> {
        self.generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PreviewSink for FindingsLog {
    fn apply(&self, _frame: PreviewFrame) {}

    fn apply_findings(&self, findings: LateFindings) {
        self.generations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(findings.generation);
    }
}

/// A plan job for `design` at `generation`, as the plan gate holds it while it waits.
fn queued_job(design: &Arc<Design>, generation: u64) -> StampedPlan {
    let job = PlanJob {
        design: Arc::clone(design),
        basis: ReplanBasis::FullSolve,
        camera: CAMERA,
        size: (16, 16),
        selected_tier: None,
        n_d: design.effective_refractive_index(),
        view_mode: ViewMode::Solid,
        view_serial: ViewSerial::next(),
        generation,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    };
    StampedPlan {
        token: PictureToken { document: 0, picture: 1, subject: PictureSubject::Design },
        job,
        look: Some(own_look()),
    }
}

/// Only a queued committed plan makes a pass not worth running.
#[test]
fn only_a_queued_committed_plan_makes_a_pass_not_worth_running() {
    assert!(!newer_plan_will_run_a_pass(None), "nothing queued");
    assert!(
        newer_plan_will_run_a_pass(Some(8)),
        "a committed plan waits"
    );
    assert!(
        newer_plan_will_run_a_pass(Some(7)),
        "a plan of the same generation (a tier click) has its own pass"
    );
    assert!(
        !newer_plan_will_run_a_pass(Some(PROVISIONAL)),
        "a Slice-tool plan owes no pass, so the committed plan's pass is the only one"
    );
}

/// The pass runs on the plan worker, so a drag on a concave design must not wait for the pass
/// of a plan the next one replaces. With a newer plan queued the pass is skipped (it stores
/// nothing and delivers nothing); the plan nothing waits behind still gets its findings.
#[test]
fn a_plan_with_a_newer_plan_queued_runs_no_pass_and_the_newest_still_gets_its_findings() {
    let design = Arc::new(Design::concave_fixture());
    let solved = design.solve().expect("the fixture solves");
    let look = own_look();
    let owed = |plan: &Arc<Design>, generation: u64| {
        findings_job(generation, plan, Some(&solved), false, false, Some(&look))
            .expect("owed the pass")
    };
    let log = Arc::new(FindingsLog::default());
    let state = SolidPreviewState::new(log.clone());
    let gate: RedrawGate<StampedPlan> = RedrawGate::new();

    // A burst: plan 7 is done, plan 8 is already waiting. Plan 7's pass is skipped.
    let first = Arc::new(Design::concave_fixture());
    gate.post(queued_job(&design, 8), || Ok(()));
    finish_findings(&state, &gate, Some(owed(&first, 7)));
    assert_eq!(
        log.delivered(),
        Vec::<u64>::new(),
        "no pass for the plan overtaken"
    );

    // Plan 8 is taken and finished; nothing waits behind it, so its findings arrive.
    assert!(gate.take().is_some());
    finish_findings(&state, &gate, Some(owed(&design, 8)));
    assert_eq!(log.delivered(), [8]);
}

/// A Slice-tool plan waiting behind a committed plan does not take its pass away: it
/// owes none, and nothing else would badge the committed design's rows.
#[test]
fn a_queued_provisional_plan_does_not_cost_the_committed_plan_its_pass() {
    let design = Arc::new(Design::concave_fixture());
    let solved = design.solve().expect("the fixture solves");
    let log = Arc::new(FindingsLog::default());
    let state = SolidPreviewState::new(log.clone());
    let gate: RedrawGate<StampedPlan> = RedrawGate::new();

    gate.post(queued_job(&design, PROVISIONAL), || Ok(()));
    let owed = findings_job(7, &design, Some(&solved), false, false, Some(&own_look()))
        .expect("owed the pass");
    finish_findings(&state, &gate, Some(owed));
    assert_eq!(log.delivered(), [7]);
}

/// A plan that is owed no pass has nothing to skip or run.
#[test]
fn a_plan_owed_no_pass_delivers_nothing() {
    let log = Arc::new(FindingsLog::default());
    let state = SolidPreviewState::new(log.clone());
    let gate: RedrawGate<StampedPlan> = RedrawGate::new();
    finish_findings(&state, &gate, None);
    assert_eq!(log.delivered(), Vec::<u64>::new());
}

/// A redraw before any plan has no findings to show; the sink then falls back.
#[test]
fn a_redraw_before_any_plan_carries_no_findings() {
    let sink = WarningSink::new();
    let state = SolidPreviewState::new(sink.clone());
    request_bare_redraw(&state, &box_planes(0.6), CAMERA, (16, 16), 0);
    let seen = sink.wait_for("the frame", |frames| !frames.is_empty());
    assert!(seen[0].panel.is_none());
}
