//! "Open in Editor" on a design row: the first stone of that design opens in the main window's
//! editor with the piece of rough it comes from as the design's preform, at the stone's real
//! size (and with the rough's color when the plan has one).
//!
//! The shared rules -- picking the stone, its pose, the preform label, the stone's TRUE
//! crystal orientation, the rule record and the planned-stone edits -- live in
//! `pleochroma_editor::rough_planner::hand_off`. This module is the window's side: reading
//! the library, running the material lookup and the color staging on a thread of their own,
//! and handing the request to `gui::editor::planned_stone`, which loads the design through
//! the normal Load Selected path (unsaved-changes guard included) and applies the stone as
//! one undoable edit. "Use Color" (`zoning_hooks`) goes through the same functions without
//! the preform.
//!
//! Neither action works while a remote library is active: the designs of a plan are local
//! library entries.

use crate::gui::messages::{self, MessageKind};
use super::{
    axis::{
        self,
        material::{known_material, resolve},
    },
    counts::is_remote,
    host::{Host, answer, on_host, on_owner},
    run::DesignStatus,
    session::Session,
    settle::settle_or_answer,
    view::{DesignSource, design_source},
    zoning_hooks::StageJob,
};
use crate::{
    MainWindow, RoughPlanModel,
    gui::{
        background::{Lost, run_in_background},
        editor::planned_stone::{self, PlannedStoneRequest},
        rough_colour::store::StagedAdoption,
        window_front,
    },
};
use glam::DVec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{CrystalOrientation, PreformSpec};
use pleochroma_editor::rough_planner::hand_off::{
    self, PickView, PickedStone, PlannedStone, StoneTarget, outline_only_of, plan_record,
    planned_preform as preform_of, rough_halfspaces as halfspaces_of, rough_orientation,
    stone_axis,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::{Arc, Mutex},
};
use tracing::debug;

/// What the toast says when the active library is a remote one.
pub(super) const LOCAL_LIBRARY_FIRST: &str =
    "Switch to the local library first: this needs the design in the library.";

/// Registers the planner's "Open in Editor" callback.
pub(super) fn setup_editor_link_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_open_in_editor(|result, group| on_host(|host| open_in_editor(host, result, group)));
}

/// The first stone of design group `group` of result `result` of the shown results, or `None`
/// when the result or the group does not exist. The picking itself is the editor crate's;
/// this reads the session's results and design statuses into the plain view it takes.
pub(super) fn pick_stone(session: &Session, result: usize, group: usize) -> Option<PickedStone> {
    let run = &session.run;
    let mut local_ids = BTreeMap::new();
    let mut rescaled = BTreeSet::new();
    for stone in run.shown.layouts.iter().flat_map(|layout| &layout.stones) {
        let id = stone.entry_id;
        match run.shown.statuses.get(&id) {
            Some(DesignStatus::Deleted) => {}
            Some(DesignStatus::MatchedByTitle { resolved_entry_id }) => {
                local_ids.insert(id, *resolved_entry_id);
                rescaled.insert(id);
            }
            Some(DesignStatus::Changed) => {
                local_ids.insert(id, id);
                rescaled.insert(id);
            }
            _ => {
                local_ids.insert(id, id);
            }
        }
    }
    let plan = super::colour_link::saved_plan(session);
    let overrides = &session.history.overrides;
    hand_off::pick_stone(
        &PickView {
            layouts: &run.shown.layouts,
            titles: &run.shown.titles,
            plan_overrides: &run.shown.plan_overrides,
            overrides,
            wizard: run.shown.color.poses(),
            plan_name: plan.as_ref().map(|(_, name)| name.as_str()),
            local_ids: &local_ids,
            rescaled: &rescaled,
        },
        result,
        group,
    )
}

/// What the planner says when the results changed while a hand-off was prepared.
const SHOWN_ANEW: &str = "The layouts were shown anew while the stone was being prepared, so it \
                          was not opened. Open it again.";

/// What the main window says when the piece of rough cannot go with the design.
const PIECE_NOT_CLOSED: &str =
    "The planned piece of this stone is not a closed solid; the design opens without it.";

/// What the toast says when the stone's design cannot be read or has no solid.
const DESIGN_UNREADABLE: &str =
    "This design could not be read from the library, so its stone cannot be opened.";

/// The planes of the planned rough, taken on the event loop for the preform.
pub(super) struct RoughPiece {
    planes: Vec<(DVec3, f64)>,
    outline_only: bool,
}

/// What a hand-off takes from the event loop to its worker: nothing of it reads the library
/// until the worker runs.
struct HandoffJob {
    designs: DesignSource,
    picked: PickedStone,
    rough: Option<RoughPiece>,
    /// The plan's material when the axis panel already has it.
    known: Option<GemMaterial>,
    material_name: String,
    db: Arc<Mutex<Database>>,
    stage: Option<StageJob>,
    use_color: bool,
}

/// What the worker of a hand-off to the editor brings back to the event loop.
struct HandoffDone {
    /// The stone with its design's placement and width, `None` when the design is unreadable.
    target: Option<StoneTarget>,
    /// The design's library revision those were read at.
    design_revision: Option<i64>,
    preform: Option<PreformSpec>,
    /// Whether a preform was asked for ("Open in Editor"), so a missing one is told.
    wants_preform: bool,
    /// The plan's material, looked up on the worker when the axis panel had not got it yet.
    material: Option<GemMaterial>,
    /// The staged color (`None` when the results carry none).
    staged: Option<Result<StagedAdoption, String>>,
    /// "Use Color": the color is required and applied.
    use_color: bool,
}

/// Why a hand-off may no longer open the editor, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overtaken {
    /// Nothing newer was asked and the results are the same.
    No,
    /// Another hand-off was asked for; it answers.
    ByNewerPress,
    /// The results were shown anew while this one was prepared.
    ByNewLayouts,
}

/// What overtook the hand-off started with `ticket` (results generation, request number),
/// seen from `now`.
const fn overtaken(ticket: (u64, u64), now: (u64, u64)) -> Overtaken {
    if ticket.1 != now.1 {
        Overtaken::ByNewerPress
    } else if ticket.0 != now.0 {
        Overtaken::ByNewLayouts
    } else {
        Overtaken::No
    }
}

/// The whole cold part of a hand-off: the design, its placement and width from one solve, the
/// stone's pose, the preform, the plan's material and the staged color.
///
/// A design the plan was not made with (see [`PickedStone::rescale`]) is scaled the way the
/// result view draws it: so it is as wide as the width the plan recorded for the stone. Reads
/// the library, so it runs on the hand-off's own thread.
fn prepare_handoff(job: HandoffJob) -> HandoffDone {
    let material = job.known.or_else(|| resolve(&job.db, &job.material_name));
    let wants_preform = job.rough.is_some();
    let read = job.designs.info(job.picked.entry_id);
    let design_revision = read.as_ref().and_then(|(_, revision)| *revision);
    let target = read.map(|(info, _)| hand_off::resolve_target(job.picked, info));
    let preform = target
        .as_ref()
        .zip(job.rough.as_ref())
        .and_then(|(target, rough)| preform_of(&rough.planes, target, rough.outline_only));
    let staged = target
        .as_ref()
        .zip(job.stage)
        .and_then(|(target, stage)| stage.run(&job.db, target).transpose());
    HandoffDone {
        target,
        design_revision,
        preform,
        wants_preform,
        material,
        staged,
        use_color: job.use_color,
    }
}

/// Numbers a new hand-off of the shown results: (results generation, request number).
const fn next_ticket(session: &mut Session) -> (u64, u64) {
    session.view.handoff_seq += 1;
    current_ticket(session)
}

/// The (results generation, request number) the newest hand-off has.
const fn current_ticket(session: &Session) -> (u64, u64) {
    (session.run.generation, session.view.handoff_seq)
}

/// Opens the stone `picked` in the editor: its design, its real width and, with `rough`, the
/// piece of rough as preform, with the stored rough color when the plan has one (`use_color`:
/// "Use Color", which needs it).
///
/// Every read of the library (design, mesh solve, material, color) runs on a thread of its
/// own, never on the event loop; the editor opens when it is in and the results are still the
/// ones the stone was picked from. The request carries the stone's TRUE crystal orientation
/// ([`stone_axis`]) when the rough has one, so the editor writes it to the design in the same
/// undo step.
pub(super) fn start_handoff(
    host: &Rc<Host>,
    picked: PickedStone,
    rough: Option<RoughPiece>,
    use_color: bool,
) {
    let stage = super::zoning_hooks::stage_job(&host.session.borrow(), &picked);
    if use_color && stage.is_none() {
        answer(host, "These layouts have no rough color.", MessageKind::Info);
        return;
    }
    let Some(designs) = design_source() else {
        answer(host, DESIGN_UNREADABLE, MessageKind::Error);
        return;
    };
    let material_name = host.session.borrow().run.shown.material_name.clone();
    let known = known_material(host, &material_name);
    let ticket = next_ticket(&mut host.session.borrow_mut());
    let owner = host.owner.clone();
    let job = HandoffJob {
        designs,
        picked,
        rough,
        known,
        material_name,
        db: Arc::clone(&host.db),
        stage,
        use_color,
    };
    run_in_background(
        "rough-editor-handoff",
        &host.window,
        move || prepare_handoff(job),
        move |_window, prepared| on_owner(&owner, |host| finish_handoff(host, ticket, prepared)),
    );
}

/// The hand-off ended: the editor opens when this is still the newest hand-off of the same
/// results, else the planner says why nothing opens.
fn finish_handoff(host: &Rc<Host>, ticket: (u64, u64), prepared: Result<HandoffDone, Lost>) {
    let Some(main) = host.main.upgrade() else {
        return;
    };
    let now = current_ticket(&host.session.borrow());
    match overtaken(ticket, now) {
        Overtaken::No => {}
        Overtaken::ByNewerPress => return,
        Overtaken::ByNewLayouts => {
            answer(host, SHOWN_ANEW, MessageKind::Info);
            return;
        }
    }
    let done = match prepared {
        Ok(done) => done,
        Err(lost) => {
            let text = lost.sentence("Could not open the stone in the editor");
            answer(host, &text, MessageKind::Error);
            return;
        }
    };
    let Some(target) = done.target else {
        answer(host, DESIGN_UNREADABLE, MessageKind::Error);
        return;
    };
    // The worker read the color itself and found none. A failed color is answered below.
    if done.use_color && done.staged.is_none() {
        answer(host, "These layouts have no rough color.", MessageKind::Info);
        return;
    }
    // What happens to a design that opens is told in the main window.
    let mut color_problem = None;
    let staged = match done.staged {
        Some(Err(text)) if done.use_color => {
            answer(host, &text, MessageKind::Error);
            return;
        }
        Some(Err(text)) => {
            color_problem = Some(text);
            None
        }
        Some(Ok(staged)) => Some(staged),
        None => None,
    };
    debug!(
        "Rough planner: opening stone {} of result {} (design #{}) in the editor{}",
        target.picked.stone_index + 1,
        target.picked.layout_index + 1,
        target.picked.entry_id,
        if done.preform.is_some() {
            " with its piece of rough"
        } else {
            ""
        }
    );
    let piece_missing = done.wants_preform && done.preform.is_none();
    let rough = {
        let session = host.session.borrow();
        rough_orientation(session.run.shown.plan_model.as_ref(), done.material.as_ref())
    };
    let mut request = request_from(
        rough.as_ref(),
        done.material.as_ref(),
        &target,
        done.preform,
    );
    request.material = staged;
    request.use_color = done.use_color;
    // The editor refuses the stone when the design it loads is not this revision.
    request.design_revision = done.design_revision;
    request.results_current = Some(results_unchanged(host));
    if let Some(text) = color_problem {
        messages::tell_in(&main, &text, MessageKind::Error);
    }
    if piece_missing {
        messages::tell_in(&main, PIECE_NOT_CLOSED, MessageKind::Warning);
    }
    open_in_main(&main, request);
}

/// Whether the planner still shows the results and choices it shows now. A planner that is
/// gone has nothing newer to show.
fn results_unchanged(host: &Rc<Host>) -> Box<dyn Fn() -> bool> {
    let shown = {
        let session = host.session.borrow();
        (session.run.generation, session.history.revision)
    };
    let planner = Rc::downgrade(host);
    Box::new(move || {
        planner.upgrade().is_none_or(|host| {
            host.session
                .try_borrow()
                .is_ok_and(|session| shown == (session.run.generation, session.history.revision))
        })
    })
}

/// The request for `target`, from the rough's orientation and the plan's material (`None` when
/// it is not known: the design then gets no rule record).
fn request_from(
    rough: Option<&CrystalOrientation>,
    material: Option<&GemMaterial>,
    target: &StoneTarget,
    preform: Option<PreformSpec>,
) -> PlannedStoneRequest {
    let orientation = stone_axis(rough, target);
    // The rule record goes with the axis: a stone that arrives without one has no rule to keep.
    let axis_plan = orientation
        .as_ref()
        .zip(material)
        .and_then(|(_, material)| plan_record(rough, material, target));
    PlannedStoneRequest {
        stone: PlannedStone {
            entry_id: target.picked.entry_id,
            title: target.picked.title.clone(),
            preform,
            girdle_mm: target.girdle_mm(),
            orientation,
            axis_plan,
            result_number: target.picked.layout_index as usize + 1,
            stone_number: target.picked.stone_index + 1,
        },
        material: None,
        use_color: false,
        design_revision: None,
        results_current: None,
    }
}

/// Hands `request` to the main window's editor and brings that window forward: the planner may
/// be covering it (and the unsaved-changes guard, if it asks, is in that window). The window
/// comes first, so that the messages of the opening show in it.
pub(super) fn open_in_main(main: &MainWindow, request: PlannedStoneRequest) {
    window_front::bring_main_forward(main);
    planned_stone::open(main, request);
}

/// The planes of the rough the results were planned for (rough frame, mm), or `None` with a
/// message when there are none or they are not usable.
fn rough_halfspaces(host: &Host) -> Option<Vec<(DVec3, f64)>> {
    let plan_model = host.session.borrow().run.shown.plan_model.clone();
    let Some(plan_model) = plan_model else {
        answer(
            host,
            "These layouts have no rough model to take the piece from.",
            MessageKind::Error,
        );
        return None;
    };
    match halfspaces_of(&plan_model) {
        Ok(halfspaces) => Some(halfspaces),
        Err(message) => {
            answer(host, &message, MessageKind::Error);
            None
        }
    }
}

/// "Open in Editor" on design group `group` of result `result`: the first stone of that design
/// opens in the editor with the piece of rough it comes from as the design's preform, its real
/// width as the girdle width and, when the plan has a stored rough color,
/// the adopted color material. The design is loaded through the normal Load Selected path, so
/// the editor's unsaved-changes guard may ask first.
pub(super) fn open_in_editor(host: &Rc<Host>, result: i32, group: i32) {
    if !settle_or_answer(host) {
        return;
    }
    // The stone is handed over as it is seen, also in the middle of a drag.
    axis::finish_turn(host);
    let (Ok(result), Ok(group)) = (usize::try_from(result), usize::try_from(group)) else {
        return;
    };
    if is_remote(&host.source) {
        answer(host, LOCAL_LIBRARY_FIRST, MessageKind::Info);
        return;
    }
    let picked = pick_stone(&host.session.borrow(), result, group);
    let Some(picked) = picked else {
        answer(host, "This design has no stone to open.", MessageKind::Info);
        return;
    };
    let Some(halfspaces) = rough_halfspaces(host) else {
        return;
    };
    let outline_only = outline_only_of(host.session.borrow().run.shown.plan_model.as_ref());
    let rough = RoughPiece {
        planes: halfspaces,
        outline_only,
    };
    start_handoff(host, picked, Some(rough), false);
}

#[cfg(test)]
mod tests_axis;

#[cfg(test)]
mod tests_handoff;

#[cfg(test)]
mod tests_refusals;

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::gui::rough_plan::{run::ResultsSource, view::DesignInfo};
    use pleochroma_cut_core::rough_plan::{
        PlacedStone, RoughLayout, fit::StonePose, orientation::PlanSettingsOverrides,
    };
    use pleochroma_editor::rough_planner::hand_off::{planned_source_label, preform_label};

    /// What `finish_handoff` gets for a design that has no preform, material or color.
    pub(super) fn done(target: Option<StoneTarget>) -> HandoffDone {
        HandoffDone {
            target,
            design_revision: Some(1),
            preform: None,
            wants_preform: false,
            material: None,
            staged: None,
            use_color: false,
        }
    }

    use pleochroma_cut_core::{
        CrystalAxis,
        crystal_axis::ColorPresetMemo,
        rough_plan::{
            Axis, CutOrder, CutPlan, DesignPlacement, orientation::stone_orientation_row,
            rough_to_stone_map,
        },
    };

    pub(super) fn layout_of(ids: &[i64]) -> RoughLayout {
        let stone = |entry_id| PlacedStone {
            entry_id,
            piece_origin_mm: [0.0; 3],
            piece_size_mm: [1.0; 3],
            stone_size_mm: [1.0; 3],
            table_axis: Axis::Y,
            carat: 0.1,
            volume_mm3: 1.0,
            pose: StonePose {
                center_mm: [0.5; 3],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 1.0,
            },
        };
        RoughLayout {
            cut_order: CutOrder::Xyz,
            stones: ids.iter().map(|&id| stone(id)).collect(),
            cut_plan: CutPlan { slabs: Vec::new() },
            total_carat: 0.1,
            total_volume_mm3: 1.0,
            yield_fraction: 0.1,
            exact_fit: false,
        }
    }

    /// Two results: stones 9, 4, 9 (groups: 9 twice, then 4) and stones 4, 12 (4, then 12).
    pub(super) fn session_of_two_results() -> Session {
        let mut session = Session::default();
        session.run.shown.layouts = vec![layout_of(&[9, 4, 9]), layout_of(&[4, 12])];
        session.run.shown.titles = BTreeMap::from([(4, "Oval".to_string())]);
        session
    }

    pub(super) fn target_with(pose: StonePose, placement: DesignPlacement) -> StoneTarget {
        let mut layout = layout_of(&[7]);
        layout.stones[0].pose = pose;
        StoneTarget {
            picked: PickedStone {
                layout_index: 0,
                stone_index: 0,
                entry_id: 7,
                title: "Oval".to_owned(),
                plan_name: None,
                rescale: false,
                layout,
                stone_reason: String::new(),
                rules: PlanSettingsOverrides::default(),
            },
            info: DesignInfo {
                placement,
                width_units: 1.0,
            },
            pose,
        }
    }

    pub(in crate::gui::rough_plan) fn memory_db() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory vault"),
        ))
    }

    /// A pose turned about the vertical axis (not the identity, so the hand-off must carry it).
    pub(super) fn turned_pose() -> StonePose {
        StonePose {
            center_mm: [10.0, 0.0, 0.0],
            axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            mm_per_unit: 2.0,
        }
    }

    /// A preform made from the convex outline of a mesh rough says so.
    #[test]
    fn a_preform_of_a_mesh_rough_is_labelled_as_its_convex_outline() {
        use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel};
        let label = planned_source_label(None, 3, 1);
        assert_eq!(preform_label(label.clone(), false), label);
        let marked = preform_label(label.clone(), true);
        assert!(marked.starts_with(&label) && marked.ends_with("(convex outline of the rough)"));
        // The plan's own model decides, and a plan without a model has no mesh.
        assert!(!outline_only_of(None));
        let block = RoughModel::new(
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        );
        assert!(!outline_only_of(Some(&block)));
    }

    #[test]
    fn the_request_carries_the_true_orientation_of_the_stone() {
        let placement = DesignPlacement::IDENTITY;
        let target = target_with(turned_pose(), placement);
        let rough = CrystalOrientation::from_angles(90.0, 0.0, None);
        let request = request_from(Some(&rough), None, &target, None);
        let carried = request
            .stone
            .orientation
            .expect("the rough has an orientation");

        // The rough's axis seen through the stone's actual pose.
        let map = rough_to_stone_map(&target.pose, &placement).expect("a proper pose");
        let expected = CrystalAxis::from_direction(map.rotation * rough.axis.direction());
        assert!((carried.axis.tilt_deg() - expected.tilt_deg()).abs() < 1e-9);
        assert!((carried.axis.azimuth_deg() - expected.azimuth_deg()).abs() < 1e-9);
        assert!(
            (carried.axis.azimuth_deg() - rough.axis.azimuth_deg()).abs() > 1.0,
            "the pose turned the axis"
        );
    }

    #[test]
    fn the_hand_off_orientation_equals_the_planners_row() {
        let placement = DesignPlacement::IDENTITY;
        let target = target_with(turned_pose(), placement);
        let rough = CrystalOrientation::from_angles(35.0, 20.0, Some(40.0));
        let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
        let request = request_from(Some(&rough), Some(&sapphire), &target, None);
        let memo = ColorPresetMemo::default();
        let pose = &target.pose;
        let row = stone_orientation_row(&rough, pose, &placement, &sapphire, None, None, &memo)
            .expect("a usable pose");
        assert_eq!(request.stone.orientation, Some(row.orientation));
    }

    #[test]
    fn an_unknown_rough_orientation_hands_off_nothing() {
        let target = target_with(turned_pose(), DesignPlacement::IDENTITY);
        let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
        let request = request_from(None, Some(&sapphire), &target, None);
        assert_eq!(request.stone.orientation, None);
        assert_eq!(request.stone.axis_plan, None, "no axis, no rule record");
    }

    #[test]
    fn the_source_label_names_the_plan_the_result_and_the_stone() {
        assert_eq!(
            planned_source_label(Some("Aqua pebble"), 3, 1),
            "Saved plan \"Aqua pebble\", layout 3, stone 1"
        );
        assert_eq!(
            planned_source_label(None, 3, 1),
            "Rough plan, layout 3, stone 1"
        );
    }

    #[test]
    fn a_design_row_picks_the_first_stone_of_its_design_in_its_result() {
        let session = session_of_two_results();

        let first = pick_stone(&session, 0, 0).expect("group 0 of result 0");
        assert_eq!(first.layout_index, 0);
        assert_eq!(
            first.stone_index, 0,
            "the first of the two stones of design 9"
        );
        assert_eq!(first.entry_id, 9);
        assert_eq!(first.title, "Design #9", "a design without a title");
        assert_eq!(first.layout.stones.len(), 3);

        let oval = pick_stone(&session, 0, 1).expect("group 1 of result 0");
        assert_eq!((oval.stone_index, oval.entry_id), (1, 4));
        assert_eq!(oval.title, "Oval");

        // The second result has its own order: one stone each, lower id first.
        let second = pick_stone(&session, 1, 1).expect("group 1 of result 1");
        assert_eq!(second.layout_index, 1);
        assert_eq!((second.stone_index, second.entry_id), (1, 12));
        let fourth = pick_stone(&session, 1, 0).expect("group 0 of result 1");
        assert_eq!((fourth.stone_index, fourth.entry_id), (0, 4));
    }

    #[test]
    fn a_row_that_does_not_exist_picks_nothing() {
        let session = session_of_two_results();
        assert!(pick_stone(&session, 2, 0).is_none(), "no third result");
        assert!(pick_stone(&session, 0, 2).is_none(), "no third group");
        assert!(
            pick_stone(&Session::default(), 0, 0).is_none(),
            "no results"
        );
    }

    #[test]
    fn only_a_saved_plan_has_a_name() {
        let mut session = session_of_two_results();
        session.run.shown.source = ResultsSource::Planned;
        assert_eq!(pick_stone(&session, 0, 0).expect("picked").plan_name, None);
        session.run.shown.source = ResultsSource::Loaded {
            plan_id: 3,
            name: "Aqua pebble".to_string(),
            created_at: 0,
        };
        assert_eq!(
            pick_stone(&session, 0, 0)
                .expect("picked")
                .plan_name
                .as_deref(),
            Some("Aqua pebble")
        );
        session.run.shown.source = ResultsSource::Detached;
        assert_eq!(pick_stone(&session, 0, 0).expect("picked").plan_name, None);
    }

    #[test]
    fn selecting_a_missing_source_never_requests_the_colliding_local_design() {
        let mut session = session_of_two_results();
        session.run.shown.statuses = BTreeMap::from([
            (9, DesignStatus::Deleted),
            (
                4,
                DesignStatus::MatchedByTitle {
                    resolved_entry_id: 9,
                },
            ),
        ]);
        assert!(pick_stone(&session, 0, 0).is_none());
        let found = pick_stone(&session, 0, 1).expect("a different source has a verified match");
        assert_eq!(found.entry_id, 9);
        // The card shows the plan's own record of design 4, which the fixture
        // titles "Oval" (as `a_design_row_picks_...` asserts); "Design #4" is for an untitled one.
        assert_eq!(found.title, "Oval");
    }

    #[test]
    fn a_design_the_plan_was_not_made_with_is_found_and_rescaled() {
        let mut session = session_of_two_results();
        session.run.shown.statuses = BTreeMap::from([
            (9, DesignStatus::Changed),
            (
                12,
                DesignStatus::MatchedByTitle {
                    resolved_entry_id: 40,
                },
            ),
            (4, DesignStatus::Unchanged),
        ]);
        let changed = pick_stone(&session, 0, 0).expect("picked");
        assert_eq!(changed.entry_id, 9, "the design itself, edited");
        assert!(changed.rescale);

        let matched = pick_stone(&session, 1, 1).expect("picked");
        assert_eq!(matched.entry_id, 40, "the entry its title resolved to");
        assert_eq!(matched.title, "Design #12", "the plan's own record of it");
        assert!(matched.rescale);

        let unchanged = pick_stone(&session, 0, 1).expect("picked");
        assert_eq!(unchanged.entry_id, 4);
        assert!(!unchanged.rescale);
    }
}
