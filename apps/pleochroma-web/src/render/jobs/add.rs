//! Add to Queue: the dialog's choices become a stored job.

use std::rc::Rc;

use pleochroma_editor::guide::viewing_events::RENDER_JOB_ADDED;
use pleochroma_web_core::still_queue::{
    commit::Conflict,
    plan::{Command, NewStill},
};
use slint::ComponentHandle;

use super::{CommitError, Jobs, commit, push};
use crate::{
    RenderModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::with_solved,
    },
    editor::guide::{self, LessonStep},
    render::{
        export::{self, Ticket},
        live,
        still_run::{self, CaptureOptions},
    },
    storage::LocalFuture,
};

/// What one press of Add to Queue was asked for, until its job is stored.
struct Asked {
    ticket: Ticket,
    lesson: Option<LessonStep>,
}

/// Freezes the dialog's choices now, and the stone once the design is solved; refused when the
/// design, view or settings are no longer what they were.
pub(super) fn add_to_queue(ctx: &Ctx, jobs: &Jobs) {
    let Some(settings) = export::checked_dialog(ctx, "add to queue") else {
        return;
    };
    let Some(options) = export::dialog_options(ctx, &settings) else {
        return;
    };
    let asked = Asked {
        ticket: Ticket::take(ctx),
        lesson: guide::current_step(ctx),
    };
    export::set_status(ctx, "Preparing...", 0.0);
    let jobs = Rc::clone(jobs);
    with_solved(ctx, move |ctx, solved| {
        if let Some(reason) = asked.ticket.changed(ctx) {
            let text = format!("Cannot add to queue: {reason}. Add it again.");
            asked.ticket.refuse(ctx, &text);
            return;
        }
        match solved.and_then(|_| capture(ctx, &options)) {
            Ok(new) => {
                let step = enqueue(ctx.clone(), Rc::clone(&jobs), new, asked);
                push(&jobs, step);
            }
            Err(reason) => {
                let text = format!("Cannot add to queue: {reason}");
                asked.ticket.refuse(ctx, &text);
            }
        }
    });
}

fn capture(ctx: &Ctx, options: &CaptureOptions) -> Result<NewStill, String> {
    let pool = live::ensure_pool(ctx)?;
    let mut captured = still_run::capture(ctx, &pool, options)?;
    let map = still_run::with_map(ctx, &mut captured.scene);
    Ok(NewStill {
        scene: captured.scene,
        file_name: captured.file_name,
        map,
    })
}

/// Stores the new job; only then says so and closes the dialog it came from.
fn enqueue(ctx: Ctx, jobs: Jobs, new: NewStill, asked: Asked) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        match commit(&ctx, &jobs, Command::Enqueue(Box::new(new))).await {
            Ok(_) => {
                if asked.ticket.owns_dialog(&ctx) {
                    export::set_status(&ctx, "", 0.0);
                    if let Some(ui) = ctx.ui.upgrade() {
                        ui.global::<RenderModel>().set_export_open(false);
                    }
                }
                guide::raise_for(&ctx, asked.lesson, RENDER_JOB_ADDED);
                show_message(
                    &ctx,
                    MessageKind::Success,
                    "Added 1 render job to the queue.",
                );
            }
            Err(error) => {
                let reason = match error {
                    CommitError::Refused(refusal) => refusal.to_string(),
                    CommitError::Conflict => Conflict.to_string(),
                    CommitError::Storage(reason) => reason,
                };
                asked
                    .ticket
                    .refuse(&ctx, &format!("The job was not added: {reason}"));
            }
        }
    })
}
