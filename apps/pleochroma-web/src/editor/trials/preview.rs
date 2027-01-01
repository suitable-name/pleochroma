//! The picked trial on the stone: a click picks a row and previews its design.
//!
//! A preview is in one of three states. Pending: the trial has no solved depths and the figures
//! Worker is solving it (the stone shows the open design). Shown: the stone shows the trial.
//! Failed: the row stays picked, the stone shows the open design and a message says why. A
//! click always takes the trial shown before off the stone first, and an answer is used only
//! while its own preview attempt, row and design still stand.

use super::{actions::refresh_now, snap_of, with_store};
use crate::{
    AppModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    figures, views,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    trials as texts,
    trials::{PreviewMark, Trial},
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{SolveRequest, SolveResponse},
    views_state::PreviewNotice,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// `AppModel.view-tab` of the Solid view, where a preview is drawn on the stone.
const SOLID_TAB: i32 = 1;

/// What a preview solve was asked for.
#[derive(Clone, Copy)]
struct Asked {
    number: u32,
    attempt: u64,
    mark: PreviewMark,
}

/// A click on a row: selects the trial and previews its design on the stone; a click on the
/// selected one clears the selection and puts the real design back.
pub(super) fn select(ctx: &Ctx, number: u32) {
    if with_store(|store| store.book.selected == Some(number)).unwrap_or(false) {
        // Also after a failed preview: this click clears the row, the next one tries again.
        let _ = with_store(|store| {
            store.book.selected = None;
            store.end_preview();
        });
        views::end_candidate(ctx);
        refresh_now(ctx);
        return;
    }
    let Some(trial) = with_store(|store| store.book.list.get(number).cloned()).flatten() else {
        return;
    };
    let mark = if let Ok(app) = ctx.state.try_borrow() {
        PreviewMark {
            epoch: app.design_epoch,
            generation: app
                .design
                .as_ref()
                .map_or(0, |state| state.session.current_generation()),
        }
    } else {
        show_message(ctx, MessageKind::Info, texts::EDITOR_BUSY_TEXT);
        return;
    };
    // The trial picked before leaves the stone at once: it never stands for this one.
    views::end_candidate(ctx);
    let Trial { design, solved, .. } = trial;
    let attempt = with_store(|store| {
        store.end_preview();
        store.book.selected = Some(number);
        store.preview = Some(mark);
        store.preview_job = solved.is_none().then_some(number);
        store.preview_attempt
    });
    let Some(attempt) = attempt else {
        return;
    };
    if let Some(masts) = solved {
        show_on_stone(ctx, Rc::new(design), masts);
    } else {
        let asked = Asked {
            number,
            attempt,
            mark,
        };
        let preview = Rc::new(design.clone());
        figures::submit(
            ctx,
            JobKey::TrialPreview(number),
            &design,
            SolveRequest::Solve,
            Box::new(move |ctx: &Ctx, response: SolveResponse| {
                finish(ctx, asked, preview, response);
            }),
        );
    }
    refresh_now(ctx);
}

/// The preview solve answered. An answer whose attempt, row or design no longer stand is
/// dropped whole.
fn finish(ctx: &Ctx, asked: Asked, design: Rc<Design>, response: SolveResponse) {
    let standing = with_store(|store| {
        store.preview_attempt == asked.attempt
            && store.book.selected == Some(asked.number)
            && store.preview == Some(asked.mark)
    })
    .unwrap_or(false);
    let snap = snap_of(ctx);
    if !standing || snap.epoch != asked.mark.epoch || snap.generation != Some(asked.mark.generation)
    {
        return;
    }
    match figures::solved_tiers(response) {
        Ok(masts) => {
            let _ = with_store(|store| store.preview_job = None);
            show_on_stone(ctx, design, masts);
        }
        Err(reason) => {
            let _ = with_store(|store| {
                store.preview_job = None;
                store.end_preview();
            });
            show_message(
                ctx,
                MessageKind::Error,
                &texts::preview_failed_text(asked.number, &reason),
            );
        }
    }
    refresh_now(ctx);
}

/// Draws `design` on the stone as a preview: switches to the Solid tab when another tab shows
/// and shows the candidate with `masts`. A trial row preview is quiet: it raises no
/// `PATHS_PREVIEWED` event.
fn show_on_stone(ctx: &Ctx, design: Rc<Design>, masts: Vec<SolvedTier>) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<AppModel>();
        if model.get_view_tab() != SOLID_TAB {
            model.set_view_tab(SOLID_TAB);
            model.invoke_view_tab_changed(SOLID_TAB);
        }
    }
    views::show_candidate(ctx, design, masts, PreviewNotice::Quiet);
}
