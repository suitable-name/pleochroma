//! Re-Fit This Piece and Free Orientation: the job a thread works out for one stone, and how its
//! answer lands. An answer is wanted as long as its stone is the same stone of the same list, and
//! every press and every end is said at the stone.

use super::finish_turn;
use crate::{
    RoughPlanModel,
    gui::{
        background::{run_in_background, settled},
        messages::MessageKind,
        rough_plan::{
            axis,
            editing,
            format::effective_id,
            host::{self, Host, on_owner},
            run::LibraryStore,
            session::Session,
        },
    },
};
use pleochroma_cut_core::rough_plan::{
    PlacedStone,
    job::{self, FreeKit},
};
pub(super) use pleochroma_editor::rough_planner::axis::landing::{Landed, Refitted};
use pleochroma_editor::rough_planner::axis::{
    landing,
    notes::StoneKey,
    state::FreeEdit,
    stone::{
        FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE, GETTING_READY_NOTE, NO_FIT_NOTE, NO_JOB_NOTE,
        TURN_NOTE,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};

/// Said when the layouts a re-fit was made for are no longer on screen.
const LIST_GONE: &str = "The layouts were replaced meanwhile, so the piece was not fitted again.";

/// Runs `work` on a thread of its own (it may wait for the library) and `done` with its answer on
/// the UI thread. A refused thread and a panic arrive as the error of the job.
fn spawn_job<T, W, D>(host: &Rc<Host>, work: W, done: D)
where
    T: Send + 'static,
    W: FnOnce(&Mutex<Database>) -> Result<T, String> + Send + 'static,
    D: FnOnce(&Rc<Host>, Result<T, String>) + 'static,
{
    let db = Arc::clone(&host.db);
    let owner = host.owner.clone();
    run_in_background(
        "rough-axis-stone",
        &host.window,
        move || work(db.as_ref()),
        move |_window, answer| {
            on_owner(&owner, |host| {
                done(host, settled(answer, "The stone could not be worked on"));
            });
        },
    );
}

/// Everything a re-fit or a turn by hand needs about one stone, copied off the session so a thread
/// can work on it.
pub(super) struct StoneJob {
    pub(super) before: PlacedStone,
    pub(super) entry_id: i64,
    pub(super) model: pleochroma_cut_core::rough_plan::RoughModel,
    pub(super) settings: pleochroma_cut_core::rough_plan::PlanSettings,
    pub(super) rough: Option<pleochroma_cut_core::crystal_axis::CrystalOrientation>,
    pub(super) rules: pleochroma_cut_core::rough_plan::orientation::PlanSettingsOverrides,
    pub(super) material: String,
    pub(super) tail: Vec<PlacedStone>,
    pub(super) tail_local: Vec<(i64, PlacedStone)>,
}

/// The worker's half of a re-fit: it reads the design, fits the piece again and measures the
/// rough, which builds its solid and so never runs on the window thread.
pub(super) fn refit_on_worker(db: &Mutex<Database>, job: &StoneJob) -> Result<Refitted, String> {
    let library = LibraryStore::new(db);
    let kit = job::load_design_kit(&library, job.entry_id, job.rough, &job.rules, &job.material)?;
    let stone = job::refit(&kit, &job.model, &job.settings, &job.before, None)
        .ok_or_else(|| NO_FIT_NOTE.to_string())?;
    let rough_volume_mm3 = job.model.measure().ok().map(|measure| measure.volume_mm3);
    Ok(Refitted {
        stone,
        rough_volume_mm3,
    })
}

/// The job for the stone `key`, or `None` while the results carry no model.
fn stone_job(host: &Host, key: StoneKey) -> Option<StoneJob> {
    let session = host.session.borrow();
    let layout = session.run.shown.layouts.get(key.result as usize)?;
    let before = *layout.stones.get(key.stone as usize)?;
    let entry_id = effective_id(&session.run.shown.statuses, before.entry_id)?;
    let mut rules = session.run.shown.plan_overrides.clone();
    let setting = rules.designs.remove(&before.entry_id);
    rules.designs.clear();
    rules
        .designs
        .extend(setting.map(|setting| (entry_id, setting)));
    let tail: Vec<_> = layout.stones.iter().skip(1).copied().collect();
    let tail_local = tail
        .iter()
        .filter_map(|stone| {
            let local = effective_id(&session.run.shown.statuses, stone.entry_id)?;
            Some((
                stone.entry_id,
                PlacedStone {
                    entry_id: local,
                    ..*stone
                },
            ))
        })
        .collect();
    Some(StoneJob {
        entry_id,
        before,
        model: session.run.shown.plan_model.clone()?,
        settings: session.run.shown.plan_settings?,
        rough: session.run.shown.plan_model.as_ref()?.orientation,
        rules,
        material: session.run.shown.material_name.clone(),
        tail,
        tail_local,
    })
}

/// Says at the stone that no job can be made for it.
fn tell_no_job(host: &Rc<Host>, key: StoneKey) {
    host.session
        .borrow_mut()
        .axis
        .stone_notes
        .tell(key, NO_JOB_NOTE, 3);
    axis::sync(host);
}

/// Re-Fit This Piece: a thread reads the design and fits it again; the answer replaces the stone.
pub(super) fn start_refit(host: &Rc<Host>, key: StoneKey) {
    let Some(job) = stone_job(host, key) else {
        tell_no_job(host, key);
        return;
    };
    let results = {
        let mut session = host.session.borrow_mut();
        session.axis.stone_notes.start(key, FITTING_AGAIN_NOTE);
        session.run.revision.identity()
    };
    axis::sync(host);
    let before = job.before;
    spawn_job(
        host,
        move |db| refit_on_worker(db, &job),
        move |host, answer| finish_refit(host, results, key, &before, answer),
    );
}

/// Puts the answer of the re-fit of `key`, started for the list `results` and the stone `before`,
/// into the session.
pub(super) fn land_refit(
    session: &mut Session,
    results: u64,
    key: StoneKey,
    before: &PlacedStone,
    answer: Result<Refitted, String>,
) -> Landed {
    let same_list = session.run.revision.identity() == results;
    let shown = session
        .run
        .shown
        .layouts
        .get(key.result as usize)
        .filter(|_| same_list);
    let landed = landing::land_refit(
        &mut session.history,
        &mut session.axis.stone_notes,
        shown,
        key,
        before,
        answer,
    );
    if landed == Landed::Applied {
        let others = session.axis.stone_notes.outcomes_beside(key);
        session.after_history();
        session.axis.stone_notes.give_back(others);
        session.axis.stone_notes.tell(key, FITTED_AGAIN_NOTE, 1);
    }
    landed
}

/// The answer of a re-fit arrived: it is applied or said.
pub(super) fn finish_refit(
    host: &Rc<Host>,
    results: u64,
    key: StoneKey,
    before: &PlacedStone,
    answer: Result<Refitted, String>,
) {
    // A drag under way (of another stone, or of this one) is committed first: laying the committed
    // layouts after the re-fit would put the dragged stone back.
    if answer.is_ok() && host.session.borrow().run.revision.identity() == results {
        finish_turn(host);
    }
    let landed = land_refit(&mut host.session.borrow_mut(), results, key, before, answer);
    match landed {
        Landed::Applied => {
            editing::push_history_flags(host);
            axis::sync(host);
        }
        Landed::Noted => axis::sync(host),
        Landed::ListGone => host::answer(host, LIST_GONE, MessageKind::Info),
    }
}

/// Reads the design and prepares the kit for turning the stone of `job` by hand.
fn free_work(job: StoneJob, db: &Mutex<Database>) -> Result<FreeKit, String> {
    let library = LibraryStore::new(db);
    let kit = job::load_design_kit(&library, job.entry_id, job.rough, &job.rules, &job.material)?;
    if job.tail.len() != job.tail_local.len() {
        return Err(
            "A locked design has no local match, so the stone cannot be turned safely.".into(),
        );
    }
    let local: Vec<_> = job.tail_local.iter().map(|(_, stone)| *stone).collect();
    let local_hulls = job::load_locked_hulls(&library, &local, &[]);
    let tail_hulls = job
        .tail_local
        .iter()
        .filter_map(|(source, stone)| {
            let mut hull = local_hulls
                .iter()
                .find(|hull| hull.entry_id == stone.entry_id)?
                .clone();
            hull.entry_id = *source;
            Some(hull)
        })
        .collect::<Vec<_>>();
    job::free_kit(&kit, &job.model, &job.settings, job.tail, &tail_hulls)
}

/// Free Orientation on or off for the stone `key` (a single-stone exact fit).
pub(super) fn toggle_free(host: &Rc<Host>, key: StoneKey) {
    let turning = host.session.borrow().axis.free.as_ref().map(|free| free.key);
    if turning == Some(key) {
        {
            let mut session = host.session.borrow_mut();
            session.axis.free = None;
            session.axis.stone_notes.clear(key);
        }
        axis::sync(host);
        return;
    }
    let exact = host
        .session
        .borrow()
        .run
        .shown
        .layouts
        .get(key.result as usize)
        .is_some_and(|layout| layout.exact_fit && key.stone == 0);
    if !exact {
        return;
    }
    let Some(job) = stone_job(host, key) else {
        tell_no_job(host, key);
        return;
    };
    let results = {
        let mut session = host.session.borrow_mut();
        if let Some(other) = session.axis.free.take() {
            session.axis.stone_notes.clear(other.key);
        }
        session.axis.stone_notes.start(key, GETTING_READY_NOTE);
        session.run.revision.identity()
    };
    axis::sync(host);
    spawn_job(
        host,
        move |db| free_work(job, db),
        move |host, answer| land_free(host, results, key, answer),
    );
}

/// The kit for turning the stone `key` arrived, started for the list `results`.
pub(super) fn land_free(
    host: &Rc<Host>,
    results: u64,
    key: StoneKey,
    answer: Result<FreeKit, String>,
) {
    let selected = host.window.global::<RoughPlanModel>().get_selected_result();
    {
        let mut session = host.session.borrow_mut();
        // The notes of the old list went with it; this key now belongs to the new one.
        if session.run.revision.identity() != results {
            return;
        }
        match answer {
            Err(message) => session.axis.stone_notes.tell(key, message, 3),
            Ok(kit)
                if landing::turn_goes_on(true, selected, key, &session.history.overrides) =>
            {
                if let Some(other) = session.axis.free.replace(FreeEdit { results, key, kit })
                    && other.key != key
                {
                    session.axis.stone_notes.clear(other.key);
                }
                session.axis.stone_notes.tell(key, TURN_NOTE, 0);
            }
            // The cutter went elsewhere or locked the stone: nothing was lost.
            Ok(_) => session.axis.stone_notes.clear(key),
        }
    }
    axis::sync(host);
}
