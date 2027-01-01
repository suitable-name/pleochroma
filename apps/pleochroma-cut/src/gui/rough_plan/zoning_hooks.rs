//! Rough color in the Rough Planner's results: the colored previews, the
//! "Stone Orientation" option and "Use Color" (adopt).
//!
//! The planner's host, session and results are private to `gui::rough_plan`, so this thin file
//! reads them and calls `gui::rough_colour`, where the logic and its tests live
//! (`rough_colour::preview`, `rough_colour::adopt_link`, `rough_colour::store`). The view's own
//! reach (scene colors, the zone handles, the brush) is `view::zoning_view`.
//!
//! "Use Color" and "Open in Editor" (`editor_link`) share one path: the stone is picked and
//! placed by `editor_link`, its color staged here ([`stage_job`]), and the main window's
//! editor loads the stone's design first and then applies the color (and, for "Open in Editor",
//! the planned piece of rough) to it (`gui::editor::planned_stone`), so the zones always land on
//! the design they were computed for.
//!
//! **A plan has a color only when it is a saved plan.** The rough color is stored against the
//! saved plan's id (by the color wizard's Accept), so results that were just planned and not saved
//! show the palette colors, and results loaded from a saved plan, or planned and then saved,
//! show the color that plan has.
//!
//! What is known about that color is a field of the shown list (`PlanColor`), so it moves with
//! the layouts. [`refresh`] reads it where it can have changed: another list, a list that was
//! saved, renamed or lost its plan, a color that was stored. The read runs on a thread of its
//! own; what is held stays until the answer is in.
//!
//! A "Stone Orientation" job scores and stores on a thread of its own; its end is
//! `land_poses`, which takes no library lock.

use crate::gui::messages::MessageKind;
use super::{
    axis,
    counts::is_remote,
    editor_link,
    host::{Host, answer, on_host, on_owner},
    plan_color::PlanColor,
    run::ShownPlan,
    session::Session,
    view::{self, ColourJob},
};
use crate::{
    Zoning,
    gui::{
        background::{Asked, run_in_background, settled},
        rough_colour::{
            preview::{
                AdoptTarget, PlanColorRead, PoseCommit, PoseOption, PoseTicket, PreviewInputs,
                StoredColor, cannot_be_used, commit_poses, read_plan_color, resolve_host,
                score_poses, stage_adopt,
            },
            store::{PoseChoices, StagedAdoption, refusal_text},
        },
        vault_desk::{self, Vault},
    },
};
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_cut_core::rough_plan::{RoughLayout, zoned_plan::choose_poses};
use pleochroma_editor::rough_planner::hand_off::{PickedStone, StoneTarget};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};
use tracing::warn;

/// Registers the planner's zoning callbacks: the orientation option and "Use color".
pub(super) fn setup(host: &Rc<Host>) {
    let zoning = host.window.global::<Zoning>();
    zoning.on_pose_option_changed(|index| on_host(|host| pose_option_changed(host, index)));
    zoning.on_adopt_colour(|result, group| on_host(|host| adopt_colour(host, result, group)));
}

/// What a result's scene and thumbnail need to show the color of the list `shown`, or `None`
/// for a list without a usable one.
pub(super) fn colour_job(shown: &ShownPlan) -> Option<ColourJob> {
    let inputs = Arc::clone(shown.color.inputs()?);
    Some(ColourJob {
        inputs,
        designs: std::collections::BTreeMap::new(),
    })
}

/// The zones of the rough color of the saved plan whose results are shown (rough frame, mm), for
/// the Crystal Axis panel's "From Color Zones". `None` for a plan without a rough color, and
/// when the rough being edited is not the one the results were planned for: the zones lie in the
/// frame of the plan's rough.
pub(super) fn colour_zones(session: &Session) -> Option<ZonedAbsorption> {
    if !super::colour_link::results_fit_rough(session) {
        return None;
    }
    session
        .run
        .shown
        .color
        .inputs()
        .map(|inputs| inputs.rough_zoned.clone())
}

/// The saved plan's id and the material it was planned with, for results loaded from a saved
/// plan or planned here and saved since: the saved plan the shown results map to.
pub(super) fn plan_of(session: &Session) -> Option<(i64, String)> {
    super::colour_link::saved_plan(session)
        .map(|(plan_id, _)| (plan_id, session.run.shown.material_name.clone()))
}

/// Reads the color of the saved plan the shown results belong to (none for a plan that was just
/// run) and tells the window whether the color options are offered.
///
/// The color is read on a thread of its own, never on the event loop. What the list holds stays
/// until the answer is in, and the answer is used only if no newer read was asked for.
pub(super) fn refresh(host: &Rc<Host>) {
    let plan_id = plan_of(&host.session.borrow()).map(|(plan_id, _)| plan_id);
    let asked = {
        let mut session = host.session.borrow_mut();
        session.axis.retire_misses();
        // Orientation scores of other results are cancelled.
        let generation = session.run.generation;
        session.view.pose_jobs.retire_unless(generation, plan_id);
        if let Some(plan_id) = plan_id {
            session.run.shown.color.begin_read();
            Some((plan_id, session.view.color_question.ask()))
        } else {
            session.view.color_question.withdraw();
            session.run.shown.color = PlanColor::default();
            None
        }
    };
    push(host);
    let Some((plan_id, asked)) = asked else {
        return;
    };
    // The desk belongs to the window thread: the worker is handed its library.
    let vault = vault_desk::vault();
    let owner = host.owner.clone();
    #[cfg(feature = "ui-harness")]
    let number = crate::harness_support::open_color_read();
    run_in_background(
        "rough-color-inputs",
        &host.window,
        move || {
            let vault = vault.ok_or_else(|| "The library is not open yet.".to_owned())?;
            vault
                .read(|db| read_plan_color(db, plan_id))
                .map_err(|error| cannot_be_used(&error))
        },
        move |_window, answer| {
            let answer = settled(answer, "The plan's rough color could not be read");
            on_owner(&owner, |host| {
                // The harness can hold the answer of a read at the door of the window thread.
                #[cfg(feature = "ui-harness")]
                if let Some(main) = host.main.upgrade() {
                    let host = Rc::clone(host);
                    crate::harness_support::PLANNER_COLOR.deliver(number, &main, move |_main| {
                        let wanted = asked.still_wanted();
                        land_color(&host, &asked, answer);
                        wanted
                    });
                    return;
                }
                land_color(host, &asked, answer);
            });
        },
    );
}

/// The answer of the read `asked`: taken into the shown list when no newer read was asked for.
/// The scenes and thumbnails are drawn again only when it differs from what was held.
fn land_color(host: &Rc<Host>, asked: &Asked, answer: Result<PlanColorRead, String>) {
    if !asked.still_wanted() {
        return;
    }
    let changed = {
        let mut session = host.session.borrow_mut();
        let color = &mut session.run.shown.color;
        match answer {
            Ok(read) => {
                if let StoredColor::Unusable(why) = &read.color {
                    warn!("Rough planner: the plan's rough color is not used: {why}");
                }
                color.take(read)
            }
            Err(sentence) => {
                warn!("Rough planner: {sentence}");
                color.read_failed(sentence)
            }
        }
    };
    push(host);
    if changed {
        view::redraw_results(host);
    }
}

/// Tells the window what the shown list's rough color offers: whether there is one, the stored
/// stone orientation, and why a stored color is not shown. The only writer of these properties.
fn push(host: &Rc<Host>) {
    let (available, option, problem) = {
        let session = host.session.borrow();
        let color = &session.run.shown.color;
        let problem = match color.color() {
            StoredColor::Unusable(why) => why.clone(),
            StoredColor::Absent | StoredColor::Ready(_) => String::new(),
        };
        (
            color.inputs().is_some(),
            color.option().index(),
            problem,
        )
    };
    let zoning = host.window.global::<Zoning>();
    if zoning.get_colour_available() != available {
        zoning.set_colour_available(available);
    }
    if zoning.get_pose_option() != option {
        zoning.set_pose_option(option);
    }
    if zoning.get_colour_problem().as_str() != problem {
        zoning.set_colour_problem(problem.into());
    }
}

/// The color optimizer uses local design placement; its choices remain keyed by stone position.
fn local_layouts(session: &Session) -> Option<Vec<RoughLayout>> {
    let mut layouts = session.run.shown.layouts.clone();
    for layout in &mut layouts {
        for stone in &mut layout.stones {
            stone.entry_id = super::format::effective_id(&session.run.shown.statuses, stone.entry_id)?;
        }
    }
    Some(layouts)
}

/// "Stone Orientation" was picked: the choice is stored for every result of the plan and the
/// previews are drawn again with it.
fn pose_option_changed(host: &Rc<Host>, index: i32) {
    let Some(option) = PoseOption::from_index(index) else {
        return;
    };
    let plan = plan_of(&host.session.borrow());
    let Some((plan_id, _)) = plan else {
        answer(
            host,
            "These layouts belong to no saved plan. Save them, then choose the stone orientation.",
            MessageKind::Info,
        );
        return;
    };
    if host.session.borrow().run.shown.color.inputs().is_none() {
        return;
    }
    let layouts = local_layouts(&host.session.borrow());
    let Some(layouts) = layouts else {
        answer(
            host,
            "A planned design has no local match for the color orientation.",
            MessageKind::Error,
        );
        return;
    };
    // Scoring every pose of every stone is slow: the whole job runs on a thread of its own.
    // It may store only while its ticket is still wanted.
    let ticket = {
        let mut session = host.session.borrow_mut();
        let generation = session.run.generation;
        session.view.pose_jobs.begin(generation, plan_id)
    };
    let Some(ticket) = ticket else {
        answer(
            host,
            "The stone orientation is still being worked out.",
            MessageKind::Info,
        );
        return;
    };
    let (vault, asked, owner) = (
        vault_desk::vault(),
        ticket.asked.clone(),
        Arc::clone(&host.owner),
    );
    run_in_background(
        "rough-color-pose",
        &host.window,
        move || store_orientation(vault.as_ref(), plan_id, &layouts, option, &asked),
        move |_window, outcome| {
            let outcome = settled(outcome, "Could not work out the stone orientation");
            on_owner(&owner, |host| land_poses(host, &ticket, outcome));
        },
    );
}

/// How an orientation job ended: what became of the write, the poses other than the planner's
/// by (layout, stone) and the option it stored.
type Orientation = (PoseCommit, PoseChoices, PoseOption);

/// The whole work of an orientation job, on its thread: reads the plan, scores every stone of
/// `layouts` for `option` and stores the poses while `asked` is still wanted.
///
/// The error is the sentence for the cutter.
fn store_orientation(
    vault: Option<&Vault>,
    plan_id: i64,
    layouts: &[RoughLayout],
    option: PoseOption,
    asked: &Asked,
) -> Result<Orientation, String> {
    let vault = vault.ok_or_else(|| {
        "Could not work out the stone orientation: the library is not open yet.".to_owned()
    })?;
    let scored = vault
        .read(|db| db.pose_revision(plan_id))
        .and_then(|revision| score_poses(revision, plan_id, layouts, option, choose_poses))
        .map_err(|error| format!("Could not work out the stone orientation: {error:#}"))?;
    let commit = vault
        .write(|db| commit_poses(db, plan_id, &scored, &|| asked.still_wanted()))
        .map_err(|error| format!("Could not store the stone orientation: {error:#}"))?;
    let poses = scored
        .choices()
        .iter()
        .filter(|choice| choice.pose != 0)
        .map(|choice| ((choice.layout_index, choice.stone_index), choice.pose))
        .collect();
    Ok((commit, poses, option))
}

/// The end of an orientation job on the window thread. It takes no library lock: what was
/// stored is in `outcome`.
fn land_poses(host: &Rc<Host>, ticket: &PoseTicket, outcome: Result<Orientation, String>) {
    let current = host.session.borrow_mut().view.pose_jobs.finish(ticket);
    match outcome {
        Ok((PoseCommit::Stored, poses, option)) if current => show_stored(host, poses, option),
        Ok((PoseCommit::Stored, ..)) => {
            // Withdrawn after the commit: the poses are in the library all the same.
            let shown = plan_of(&host.session.borrow()).map(|(plan_id, _)| plan_id);
            if shown == Some(ticket.plan_id) {
                refresh(host);
            }
        }
        Ok((PoseCommit::DataChanged, ..)) => {
            // The newer stored choices are read and shown.
            refresh(host);
            answer(
                host,
                "The saved plan changed while the stone orientation was worked out, so nothing \
                 was stored. Choose it again.",
                MessageKind::Info,
            );
        }
        Ok((PoseCommit::Superseded, ..)) => {
            // A newer job reports for itself.
            if !host.session.borrow().view.pose_jobs.is_busy() {
                push(host);
                answer(
                    host,
                    "The layouts changed while the stone orientation was worked out. Choose it \
                     again.",
                    MessageKind::Info,
                );
            }
        }
        // A job that was withdrawn has nothing to report.
        Err(sentence) if current => {
            push(host);
            answer(host, &sentence, MessageKind::Error);
        }
        Err(_) => {}
    }
}

/// Takes the stored `poses` and `option` into the shown list: the switch follows at once, and
/// the rows and pictures are asked for again when the poses differ.
fn show_stored(host: &Rc<Host>, poses: PoseChoices, option: PoseOption) {
    let none_turned = poses.is_empty();
    let reading = {
        let mut session = host.session.borrow_mut();
        let color = &mut session.run.shown.color;
        color.store(poses, option);
        color.is_reading()
    };
    // A read that began before the store would bring the old poses back; a new one drops it.
    if reading {
        refresh(host);
    }
    push(host);
    axis::sync(host);
    if none_turned && option == PoseOption::BestColour {
        answer(
            host,
            "Every stone already shows its best color in the planner's pose.",
            MessageKind::Info,
        );
    }
}

/// What the worker needs to stage the color of the stone `picked` names: the custom material
/// "<plan> - <design> color" (`preview::stage_adopt`: the stone in the pose it is cut in, at the
/// design's real width), for the editor to put on the design.
///
/// It shows no message; `None` means the layouts have no color to take: they are no saved plan,
/// or the plan has no color.
pub(super) fn stage_job(session: &Session, picked: &PickedStone) -> Option<StageJob> {
    let (plan_id, _) = super::colour_link::saved_plan(session)?;
    let rough_name = picked.plan_name.clone()?;
    let held = &session.run.shown.color;
    // While a read is under way the held color may be out of date (after an Accept).
    let color = if held.is_reading() {
        StageColor::Read { plan_id }
    } else {
        match held.color() {
            StoredColor::Ready(inputs) => StageColor::Known(Arc::clone(inputs)),
            StoredColor::Unusable(text) => StageColor::Unusable(text.clone()),
            StoredColor::Absent => return None,
        }
    };
    let material = session.run.shown.material_name.clone();
    Some(StageJob {
        color,
        rough_name,
        material,
    })
}

/// Where the color a hand-off stages comes from.
enum StageColor {
    /// The color the window holds.
    Known(Arc<PreviewInputs>),
    /// The window is reading the color: the worker reads it itself.
    Read { plan_id: i64 },
    /// The stored color cannot be used; the sentence for the cutter.
    Unusable(String),
}

/// What staging the color of a stone needs, taken on the event loop and run on a worker thread
/// (the library is read there, never under the vault lock of the UI thread).
pub(super) struct StageJob {
    color: StageColor,
    rough_name: String,
    material: String,
}

impl StageJob {
    /// A job over `inputs`, for the hand-off tests.
    #[cfg(test)]
    pub(super) const fn for_test(
        inputs: Arc<PreviewInputs>,
        rough_name: String,
        material: String,
    ) -> Self {
        Self {
            color: StageColor::Known(inputs),
            rough_name,
            material,
        }
    }

    /// Stages the adoption of the stone `target` (`preview::stage_adopt`): `None` when the plan
    /// turns out to have no color, and the error is the text to toast.
    pub(super) fn run(
        &self,
        db: &Mutex<Database>,
        target: &StoneTarget,
    ) -> Result<Option<StagedAdoption>, String> {
        let picked = &target.picked;
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        let inputs = match &self.color {
            StageColor::Known(inputs) => Arc::clone(inputs),
            StageColor::Unusable(text) => return Err(text.clone()),
            StageColor::Read { plan_id } => {
                let read =
                    read_plan_color(&db, *plan_id).map_err(|error| cannot_be_used(&error))?;
                match read.color {
                    StoredColor::Absent => return Ok(None),
                    StoredColor::Unusable(text) => return Err(text),
                    StoredColor::Ready(inputs) => inputs,
                }
            }
        };
        let owned_host = match resolve_host(&db, &self.material) {
            Ok(Some(host)) => host,
            Ok(None) => {
                return Err(format!(
                    "The plan's material '{}' is not in the library, so the color of this stone \
                     cannot be made into a material.",
                    self.material
                ));
            }
            Err(error) => return Err(refusal_text(&error)),
        };
        // The picked layout is the effective one (`pick_stone`): the planner's and the wizard's
        // poses are in it, so the stone is taken as it is.
        let staged = stage_adopt(
            &db,
            &owned_host,
            &inputs.rough_zoned,
            &AdoptTarget {
                rough_name: &self.rough_name,
                design_title: &picked.title,
                layout: &picked.layout,
                stone_index: picked.stone_index,
                design: target.info.placement,
                design_width_units: target.info.width_units,
            },
        );
        drop(db);
        staged.map(Some).map_err(|error| refusal_text(&error))
    }
}

/// "Use Color" on design group `group` of result `result`: the first stone of that design, in
/// the pose the cutter chose, becomes the material "<plan> - <design> color" (`preview::stage_adopt`).
/// The editor loads that design (the normal Load Selected path, with its unsaved-changes guard)
/// and the material and the stone's real width are applied to it as one undoable edit, so the
/// zones land on the design they were computed for (`planned_stone`).
fn adopt_colour(host: &Rc<Host>, result: i32, group: i32) {
    let (Ok(result), Ok(group)) = (usize::try_from(result), usize::try_from(group)) else {
        return;
    };
    if is_remote(&host.source) {
        answer(host, editor_link::LOCAL_LIBRARY_FIRST, MessageKind::Info);
        return;
    }
    let picked = editor_link::pick_stone(&host.session.borrow(), result, group);
    let Some(picked) = picked else {
        answer(
            host,
            "This design has no stone to take the color of.",
            MessageKind::Info,
        );
        return;
    };
    // The material is written, and the tutorial event raised, only when the editor has taken the
    // design (`planned_stone::apply_pending`): a cancelled unsaved-changes question changes
    // nothing. The color is staged on a worker; the editor opens when it is in.
    editor_link::start_handoff(host, picked, None, true);
}

#[cfg(test)]
mod tests;
