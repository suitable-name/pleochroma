//! Starting a lesson (with its design), Next on an unfinished step, and the launch that waits
//! for the design.

use super::{PERFORM_PATIENCE_TICKS, check_now, open_guide, raise, web_guide, with};
use crate::{
    ConfirmModel, GalleryModel, GuideModel,
    app::{
        Ctx, persist,
        push::{MessageKind, push_all, show_message},
        solve::auto_solve,
        state::{DesignSource, DesignState},
    },
    editor::unsaved::confirm_discard,
};
use pleochroma_cut_core::FreshDesignSpec;
use pleochroma_editor::{
    EditorSession,
    guide::{LaunchStatus, NEW_DESIGN_CREATED, StartPlan, launch_status, plan_start},
    templates::template_cards,
};
use pleochroma_web_core::guide_runner::{Launch, observe};
use slint::ComponentHandle;

/// Next on an unfinished step: runs the step's recipe, then judges the goal as for any other
/// route to it. The overlay layer's timer asks for ticks while the step is not done.
pub(super) fn perform(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<GuideModel>();
    let found = usize::try_from(index).ok().and_then(|index| {
        with(|rt| {
            let step = rt.active.as_ref()?.steps.get(index)?.clone();
            rt.perform_ticks = 0;
            Some((step, rt.performer?))
        })
    });
    let started = found.is_some_and(|(step, performer)| performer(ctx, &step));
    if !started {
        // Nothing to run: never promise what was not delivered.
        model.set_perform_busy(false);
        model.set_perform_failed(true);
    }
    check_now(ctx);
}

/// One tick while Next is doing a step: re-checks the goal, and gives up waiting after
/// [`PERFORM_PATIENCE_TICKS`].
pub(super) fn perform_tick(ctx: &Ctx) {
    check_now(ctx);
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<GuideModel>();
    if !model.get_perform_busy() {
        return;
    }
    if model.get_step_done() {
        model.set_perform_busy(false);
        return;
    }
    let waited = with(|rt| {
        rt.perform_ticks = rt.perform_ticks.saturating_add(1);
        rt.perform_ticks
    });
    if waited >= PERFORM_PATIENCE_TICKS {
        model.set_perform_busy(false);
        model.set_perform_failed(true);
    }
}

/// Starts lesson `id` as the browser shows it, after arranging the state it starts from. A
/// lesson that cannot start says why in a toast and does not open.
pub fn start_guide(ctx: &Ctx, id: &str) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(guide) = web_guide(id) else {
        show_message(ctx, MessageKind::Error, "That tutorial is not available.");
        return;
    };
    let has_design = ctx.state.borrow().design.is_some();
    match plan_start(&guide.starting_state, has_design) {
        StartPlan::Begin => open_guide(&ui, &guide),
        StartPlan::Blocked(reason) => show_message(ctx, MessageKind::Info, reason),
        StartPlan::CreateNew {
            template_index,
            spec,
        } => {
            with(|rt| {
                rt.launch = Some(Launch {
                    guide_id: guide.id.clone(),
                    design_arrived: false,
                });
            });
            // The lesson opens when the design has arrived: at once, or after the unsaved
            // changes question has been answered.
            let c = ctx.clone();
            confirm_discard(ctx, move || {
                install_lesson_design(&c, *spec, template_index);
            });
            evaluate_launch(ctx);
        }
    }
}

/// Installs the design a lesson starts from (the New Design dialog's own steps: the design
/// replaces the open one, the dialog closes, the design is solved and saved), then reports
/// `NEW_DESIGN_CREATED`, which opens the lesson that was waiting for it. Runs once nothing
/// unsaved is at stake.
pub(super) fn install_lesson_design(ctx: &Ctx, spec: FreshDesignSpec, template_index: i32) {
    let name = usize::try_from(template_index)
        .ok()
        .and_then(|index| template_cards().into_iter().nth(index))
        .map_or_else(|| "Empty".to_owned(), |card| card.name);
    let session = match EditorSession::try_from_template(spec, template_index) {
        Ok(session) => session,
        Err(error) => {
            // The open design stays; the lesson that waited for the new one is dropped.
            with(|rt| rt.launch = None);
            if let Some(ui) = ctx.ui.upgrade() {
                ui.global::<GuideModel>().set_launch_pending(false);
            }
            show_message(
                ctx,
                MessageKind::Error,
                &format!("The tutorial's starting design could not be built: {error}."),
            );
            return;
        }
    };
    {
        let mut app = ctx.state.borrow_mut();
        app.replace_design(
            DesignState::new(session, DesignSource::Template(name.clone())).with_design_uuid(
                None,
                || {
                    pleochroma_web_core::design_meta::uuid_v4_from_bytes(
                        crate::platform::random_bytes(),
                    )
                },
            ),
        );
        // A design the learner just created is unsaved until the first save.
        if let Some(design) = app.design.as_mut() {
            design.session.mark_unsaved();
        }
    }
    // The Rough Planner hides when the lesson's design replaces the open one.
    crate::planner::hide(ctx);
    crate::editor::sweep::design_changed(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        let gallery = ui.global::<GalleryModel>();
        gallery.set_open(false);
        gallery.set_selected_index(0);
        push_all(&ui, &ctx.state.borrow());
    }
    auto_solve(ctx);
    persist::schedule_save(ctx);
    show_message(ctx, MessageKind::Success, &format!("New design: {name}."));
    raise(ctx, NEW_DESIGN_CREATED);
    crate::render::design_lighting::design_opened(ctx);
    crate::editor::raw_text::design_moved(ctx);
}

/// Checks the launch in progress (if any): opens the lesson when its design has arrived, keeps
/// waiting while the unsaved-changes question is on screen or a save it chose is still landing,
/// forgets the launch when nothing will deliver the design. Called right after the editor was
/// asked, when the design arrives and on every `GuideModel.launch-tick`.
pub(super) fn evaluate_launch(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<GuideModel>();
    let Some(launch) = with(|rt| rt.launch.clone()) else {
        model.set_launch_pending(false);
        return;
    };
    let dialog_open = ui.global::<ConfirmModel>().get_open();
    let decision_pending = crate::editor::unsaved::decision_pending();
    match launch_status(&observe(&launch, dialog_open, decision_pending)) {
        LaunchStatus::Ready => {
            with(|rt| rt.launch = None);
            model.set_launch_pending(false);
            if let Some(guide) = web_guide(&launch.guide_id) {
                open_guide(&ui, &guide);
            }
        }
        LaunchStatus::Waiting => {
            model.set_launch_pending(true);
        }
        LaunchStatus::Abandoned => {
            with(|rt| rt.launch = None);
            model.set_launch_pending(false);
        }
    }
}
