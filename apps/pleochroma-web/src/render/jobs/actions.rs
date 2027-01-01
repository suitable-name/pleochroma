//! A job row's commands and menu: the menu names one job by its id from the moment it opens,
//! and every change is planned on what the queue holds when its turn comes. "Edit..." is in
//! `edit`, "Load View" in `load_view`.

use std::rc::Rc;

use pleochroma_render_jobs::{
    edit::EditRefusal,
    job_view::{EndReason, subtitle_text},
    state::{JobCommand, JobState},
};
use pleochroma_web_core::{
    settings::material_options,
    still_queue::{
        plan::{Command, EditChange, MaterialCopy, Refusal, StillValues},
        record::{StillMeta, StillOptical, StillScene},
    },
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::{CommitError, Jobs, commit, edit, load_view, push, report, run_command, view};
use crate::{
    AppWindow, JobViewModel, StillEditModel, StillJobsModel, StillMaterialChoice,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::with_solved,
    },
    render::{job_view, live, still_run},
    storage::{LocalFuture, still_jobs},
};

/// The job a menu was opened on, and the scene it had then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) id: i64,
    pub(super) scene_revision: u32,
}

/// A change waiting for "Render this job again?".
pub(super) enum Pending {
    Values {
        target: Target,
        values: Box<StillValues>,
    },
    FromView {
        target: Target,
        scene: Box<StillScene>,
        map: Option<Vec<u8>>,
    },
}

/// The row menu's state.
#[derive(Default)]
pub(super) struct Menu {
    pub(super) target: Option<Target>,
    pub(super) pending: Option<Pending>,
    /// What the Edit... dialog was opened with.
    pub(super) edit: Option<edit::Seed>,
}

/// The row command of the window's number.
const fn command_of(number: i32) -> Option<JobCommand> {
    Some(match number {
        0 => JobCommand::Pause,
        1 => JobCommand::Resume,
        2 => JobCommand::Restart,
        3 => JobCommand::Cancel,
        4 => JobCommand::Delete,
        5 => JobCommand::RunNext,
        6 => JobCommand::MoveUp,
        7 => JobCommand::MoveDown,
        _ => return None,
    })
}

pub(super) fn set_mode(ctx: &Ctx, mode: i32) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<StillJobsModel>().set_menu_mode(mode);
    }
}

/// Closes the menu and hands out the job it was opened on.
pub(super) fn take_target(ctx: &Ctx, jobs: &Jobs) -> Option<Target> {
    set_mode(ctx, 0);
    jobs.borrow_mut().menu.target.take()
}

/// Shows the row of job `id` as the menu's, when the list holds it.
fn set_menu_row(ctx: &Ctx, id: i64) -> bool {
    let Some(ui) = ctx.ui.upgrade() else {
        return false;
    };
    let model = ui.global::<StillJobsModel>();
    let rows = model.get_rows();
    let Some(row) = rows.iter().find(|row| i64::from(row.id) == id) else {
        return false;
    };
    model.set_menu_row(row);
    true
}

fn open_menu(ctx: &Ctx, jobs: &Jobs, id: i32) {
    let id = i64::from(id);
    if !set_menu_row(ctx, id) {
        return;
    }
    {
        let mut state = jobs.borrow_mut();
        let scene_revision = state.queue.row(id).map_or(0, |row| row.scene_revision);
        state.menu = Menu {
            target: Some(Target { id, scene_revision }),
            ..Menu::default()
        };
    }
    set_mode(ctx, 1);
}

/// Asks "Render this job again?" for `pending`, over the list, which opens when it is closed.
pub(super) fn ask_render_again(ctx: &Ctx, jobs: &Jobs, id: i64, pending: Pending) {
    if !set_menu_row(ctx, id) {
        return;
    }
    jobs.borrow_mut().menu.pending = Some(pending);
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<StillJobsModel>().set_open(true);
    }
    set_mode(ctx, 4);
}

/// Says so when job `id` is not in the list any more: a menu may outlive its job.
pub(super) fn gone(ctx: &Ctx, jobs: &Jobs, id: i64) -> bool {
    let gone = jobs.borrow().queue.row(id).is_none();
    if gone {
        report(ctx, &CommitError::Refused(Refusal::NoSuchJob));
    }
    gone
}

/// The stored scene of job `id`.
pub(super) fn read_scene(id: i64) -> LocalFuture<'static, Result<StillScene, String>> {
    Box::pin(async move {
        let text = still_jobs::read_scene(id)
            .await?
            .ok_or_else(|| "The job's scene is missing.".to_owned())?;
        StillScene::decode(&text).map_err(|unread| unread.to_string())
    })
}

/// Says why a change of a job did not happen.
pub(super) fn refuse(ctx: &Ctx, verb: &str, reason: &str) {
    show_message(ctx, MessageKind::Error, &format!("Cannot {verb}: {reason}"));
}

/// The state of job `id`, or `None` when it left the list.
fn state_of(jobs: &Jobs, id: i64) -> Option<JobState> {
    let state = jobs.borrow();
    state.queue.row(id).map(StillMeta::job_state)
}

/// Says what an accepted Update from View did, and brings the banner up to the job's new
/// scene.
fn updated(ctx: &Ctx, jobs: &Jobs, id: i64, (was, wrote): (JobState, bool), subtitle: String) {
    let Some(now) = state_of(jobs, id) else {
        return;
    };
    if wrote {
        let mut text = format!("Job {id} now shows this view.");
        if now == JobState::Queued && was != JobState::Queued {
            text.push_str(" It is back in the queue.");
        }
        show_message(ctx, MessageKind::Info, &text);
    } else {
        show_message(
            ctx,
            MessageKind::Info,
            "This view already matches the job; nothing was changed.",
        );
    }
    if let Some(view) = ctx.state.borrow_mut().job_view.as_mut()
        && view.id == id
    {
        view.subtitle = subtitle;
        view.notes.clear();
    }
    view::publish(ctx, jobs);
}

fn from_view(
    ctx: Ctx,
    jobs: Jobs,
    target: Target,
    scene: Box<StillScene>,
    map: Option<Vec<u8>>,
    confirmed: bool,
) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        if gone(&ctx, &jobs, target.id) {
            return;
        }
        let current = match read_scene(target.id).await {
            Ok(current) => Box::new(current),
            Err(reason) => return refuse(&ctx, "update the job", &reason),
        };
        let Some(was) = state_of(&jobs, target.id) else {
            return;
        };
        let subtitle = subtitle_text(&scene.design_title, &scene.spec.material.name, false);
        let ask = (!confirmed).then(|| Pending::FromView {
            target,
            scene: scene.clone(),
            map: map.clone(),
        });
        let command = Command::Edit {
            id: target.id,
            scene_revision: target.scene_revision,
            change: Box::new(EditChange::FromView {
                current,
                scene,
                map,
                confirmed,
            }),
        };
        match commit(&ctx, &jobs, command).await {
            Ok(done) => {
                let outcome = (was, !done.writes_nothing());
                updated(&ctx, &jobs, target.id, outcome, subtitle);
            }
            Err(CommitError::Refused(Refusal::ConfirmationNeeded)) if ask.is_some() => {
                if let Some(pending) = ask {
                    ask_render_again(&ctx, &jobs, target.id, pending);
                }
            }
            Err(error) => report(&ctx, &error),
        }
    })
}

/// Freezes the view with the job's own size, samples, engine and picture choices.
fn capture_view(ctx: Ctx, jobs: Jobs, target: Target, epoch: u64) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        if gone(&ctx, &jobs, target.id) {
            return;
        }
        let old = match read_scene(target.id).await {
            Ok(old) => old,
            Err(reason) => return refuse(&ctx, "update the job", &reason),
        };
        if ctx.state.borrow().design_epoch != epoch {
            return refuse(&ctx, "update the job", "the design changed; try again");
        }
        let options = still_run::CaptureOptions {
            width: old.spec.width,
            height: old.spec.height,
            samples: old.samples,
            engine: old.engine,
            color_space: old.color_space,
            denoise: old.denoise,
            optical: old.optical.as_ref().map(StillOptical::presentation),
        };
        let captured =
            live::ensure_pool(&ctx).and_then(|pool| still_run::capture(&ctx, &pool, &options));
        let mut scene = match captured {
            Ok(captured) => captured.scene,
            Err(reason) => return refuse(&ctx, "update the job", &reason),
        };
        let map = still_run::with_map(&ctx, &mut scene);
        from_view(ctx, jobs, target, Box::new(scene), map, false).await;
    })
}

/// Update from View of `target`, once the design is solved.
fn update_job(ctx: &Ctx, jobs: &Jobs, target: Target) {
    let epoch = ctx.state.borrow().design_epoch;
    let jobs = Rc::clone(jobs);
    with_solved(ctx, move |ctx, solved| match solved {
        Ok(_) => {
            let step = capture_view(ctx.clone(), Rc::clone(&jobs), target, epoch);
            push(&jobs, step);
        }
        Err(reason) => refuse(ctx, "update the job", &reason),
    });
}

fn update_from_view(ctx: &Ctx, jobs: &Jobs) {
    if let Some(target) = take_target(ctx, jobs) {
        update_job(ctx, jobs, target);
    }
}

/// The banner's "Update Job from This View": the job whose view shows, unless it renders.
fn update_shown(ctx: &Ctx, jobs: &Jobs) {
    let Some(id) = ctx.state.borrow().job_view.as_ref().map(|view| view.id) else {
        return;
    };
    let row = jobs
        .borrow()
        .queue
        .row(id)
        .map(|row| (row.job_state(), row.scene_revision));
    let Some((state, scene_revision)) = row else {
        return;
    };
    if state == JobState::Running {
        refuse(ctx, "update the job", EditRefusal::RUNNING_SENTENCE);
        return;
    }
    update_job(ctx, jobs, Target { id, scene_revision });
}

fn open_copy(ctx: &Ctx, jobs: &Jobs) {
    let Some(target) = jobs.borrow().menu.target else {
        return;
    };
    if gone(ctx, jobs, target.id) {
        return set_mode(ctx, 0);
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let choices: Vec<StillMaterialChoice> = material_options(&ctx.state.borrow().custom_materials)
        .into_iter()
        .map(|name| StillMaterialChoice {
            name: name.as_str().into(),
            chosen: false,
        })
        .collect();
    let model = ui.global::<StillJobsModel>();
    model.set_materials(ModelRc::from(Rc::new(VecModel::from(choices))));
    model.set_chosen_materials(0);
    model.set_menu_mode(3);
}

fn toggle_material(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<StillJobsModel>();
    let materials = model.get_materials();
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    if let Some(mut choice) = materials.row_data(index) {
        choice.chosen = !choice.chosen;
        materials.set_row_data(index, choice);
    }
    let chosen = materials.iter().filter(|choice| choice.chosen).count();
    model.set_chosen_materials(i32::try_from(chosen).unwrap_or(i32::MAX));
}

fn copy_to(ctx: Ctx, jobs: Jobs, target: Target, names: Vec<String>) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        if gone(&ctx, &jobs, target.id) {
            return;
        }
        let scene = match read_scene(target.id).await {
            Ok(scene) => scene,
            Err(reason) => return refuse(&ctx, "copy the job", &reason),
        };
        let mut copies = Vec::with_capacity(names.len());
        for name in names {
            match still_run::in_material(&ctx, &scene, &name) {
                Ok(captured) => copies.push(MaterialCopy {
                    material: name,
                    file_name: captured.file_name,
                    scene: captured.scene,
                }),
                Err(reason) => return refuse(&ctx, "copy the job", &format!("{name}: {reason}")),
            }
        }
        let known = material_options(&ctx.state.borrow().custom_materials);
        let command = Command::Edit {
            id: target.id,
            scene_revision: target.scene_revision,
            change: Box::new(EditChange::Copies { copies, known }),
        };
        if let Err(error) = commit(&ctx, &jobs, command).await {
            report(&ctx, &error);
        }
    })
}

fn apply_copies(ctx: &Ctx, jobs: &Jobs) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let names: Vec<String> = ui
        .global::<StillJobsModel>()
        .get_materials()
        .iter()
        .filter(|choice| choice.chosen)
        .map(|choice| choice.name.to_string())
        .collect();
    if names.is_empty() {
        return;
    }
    if let Some(target) = take_target(ctx, jobs) {
        let step = copy_to(ctx.clone(), Rc::clone(jobs), target, names);
        push(jobs, step);
    }
}

fn confirm(ctx: &Ctx, jobs: &Jobs) {
    set_mode(ctx, 0);
    let pending = jobs.borrow_mut().menu.pending.take();
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    match pending {
        Some(Pending::Values { target, values }) => {
            push(jobs, edit::save(c, j, target, (values, None), true));
        }
        Some(Pending::FromView { target, scene, map }) => {
            push(jobs, from_view(c, j, target, scene, map, true));
        }
        None => {}
    }
}

/// Wires the banner over the Render picture.
fn wire_banner(ui: &AppWindow, ctx: &Ctx, jobs: &Jobs) {
    let model = ui.global::<JobViewModel>();
    let c = ctx.clone();
    model.on_back(move || {
        job_view::end(&c, EndReason::BackToMyView);
    });
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_update(move || update_shown(&c, &j));
}

/// Wires the row buttons, the menu, the Edit... dialog and the job view's banner.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx, jobs: &Jobs) {
    let model = ui.global::<StillJobsModel>();
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_command(move |id, number| {
        // The menu closes for its own job's command; it names that job however the list moves.
        let own = j
            .borrow()
            .menu
            .target
            .is_some_and(|target| target.id == i64::from(id));
        if own {
            set_mode(&c, 0);
        }
        if let Some(command) = command_of(number) {
            let command = Command::Row(i64::from(id), command);
            push(&j, run_command(c.clone(), Rc::clone(&j), command));
        }
    });
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_open_menu(move |id| open_menu(&c, &j, id));
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_close_menu(move || {
        set_mode(&c, 0);
        j.borrow_mut().menu = Menu::default();
    });
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_duplicate(move || {
        if let Some(target) = take_target(&c, &j) {
            let command = Command::Duplicate(target.id);
            push(&j, run_command(c.clone(), Rc::clone(&j), command));
        }
    });
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_open_edit(move || edit::open(&c, &j));
    edit::wire(ctx, jobs, &ui.global::<StillEditModel>());
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_open_copy(move || open_copy(&c, &j));
    let c = ctx.clone();
    model.on_toggle_material(move |index| toggle_material(&c, index));
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_apply_copies(move || apply_copies(&c, &j));
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_update_from_view(move || update_from_view(&c, &j));
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_load_view(move || load_view::open(&c, &j));
    let (c, j) = (ctx.clone(), Rc::clone(jobs));
    model.on_confirm_render_again(move || confirm(&c, &j));
    wire_banner(ui, ctx, jobs);
}
