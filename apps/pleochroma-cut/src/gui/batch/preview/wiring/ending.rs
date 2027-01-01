//! How the dialog of a preview batch ends: the heading and the summary of a batch that ran,
//! was cancelled or could not do its work, and the error of a scan that could not read the
//! library.

use super::PreviewBatchOutcome;
use crate::{
    BatchModel, MainWindow,
    bridge::solve_note::SOLVE_NOTE,
    gui::{
        background::Lost,
        batch::{
            LibraryBatchEnd, angle_table_summary,
            batch_end::LibraryBatch,
            designs_text,
            lanes::{lost_batch_sentence, lost_lanes_sentence, not_reached_clause},
            regenerate_all::{ScanErrorAction, ScopeKind, asked_by, scan_error_action},
            tell_hidden_end, unread_input_summary,
        },
        messages::MessageKind,
    },
};
use slint::ComponentHandle as _;
use std::sync::atomic::{AtomicU64, Ordering};

/// The ", N failed" and ", N with one view only" clauses of the summary line.
fn outcome_clauses(outcome: &PreviewBatchOutcome) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    if outcome.failed > 0 {
        let _ = write!(text, ", {} failed", outcome.failed);
    }
    if outcome.partial > 0 {
        let _ = write!(
            text,
            ", {} with one view only (they are still listed as missing)",
            outcome.partial
        );
    }
    text
}

/// Puts the dialog on its last step: how the batch ended, and `line` as the summary. A dialog
/// that is hidden says the line in a message, a warning when `designs_failed`.
pub(in crate::gui::batch::preview) fn end_dialog(
    ui: &MainWindow,
    end: LibraryBatchEnd,
    line: &str,
    designs_failed: bool,
) {
    let model = ui.global::<BatchModel>();
    model.set_preview_heading(end.heading(LibraryBatch::Previews).into());
    model.set_preview_summary(line.into());
    model.set_preview_done(true);
    tell_hidden_end(ui, !model.get_preview_visible(), line, end, designs_failed);
}

/// Reports a library scan that could not read everything (it lists nothing) to whoever asked for
/// it: in the dialog whose confirm step waits for the count, as a toast when nobody waits (the
/// start-up scan, which leaves every dialog alone), and not at all when a newer dialog
/// (`generation`, see [`asked_by`]) took over.
pub(in crate::gui::batch::preview) fn show_scan_error(
    ui: &MainWindow,
    line: &str,
    generation: Option<u64>,
) {
    let model = ui.global::<BatchModel>();
    let asked = asked_by(ui, ScopeKind::Preview, generation);
    match scan_error_action(model.get_preview_confirming(), asked) {
        ScanErrorAction::ShowInDialog => {
            model.set_preview_confirming(false);
            model.set_preview_visible(true);
            end_dialog(ui, LibraryBatchEnd::Failed, line, false);
        }
        ScanErrorAction::Toast => crate::gui::show_toast(ui, line, MessageKind::Error),
        ScanErrorAction::Ignore => {}
    }
}

/// The batch dialog's result line, with the reason when the picture size was refused.
pub(in crate::gui::batch::preview) fn summary_line(
    outcome: &PreviewBatchOutcome,
    solid: bool,
) -> String {
    let refusal = outcome
        .size_refused
        .map_or_else(String::new, |error| format!(" {error}"));
    let lost = match outcome.lost_light {
        0 => String::new(),
        1 => format!(" 1 picture: {SOLVE_NOTE}."),
        count => format!(" {count} pictures: {SOLVE_NOTE}."),
    };
    let unread = unread_input_summary(outcome.unread_input.as_deref());
    let unsent = outcome
        .remote_over
        .as_deref()
        .filter(|_| outcome.not_reached > 0)
        .map_or_else(String::new, |reason| {
            let reason = reason.trim_end_matches('.');
            format!(" The rest was not sent, because the remote coordinator could not be used: {reason}.")
        });
    format!(
        "Generated {}previews for {}{}{}{}{}.{refusal}{lost}{}{unsent}{unread}{}",
        if solid { "solid " } else { "" },
        designs_text(usize::try_from(outcome.generated).unwrap_or(usize::MAX)),
        outcome_clauses(outcome),
        angle_table_summary(outcome.angle_table),
        not_reached_clause(outcome.not_reached),
        if outcome.cancelled {
            " (cancelled)"
        } else {
            ""
        },
        lost_lanes_sentence(outcome.lanes_lost, outcome.not_reached, outcome.cancelled),
        outcome.skipped,
    )
}

/// The dialog's last line for the answer of the batch thread, a dead or refused one included.
pub(in crate::gui::batch::preview) fn result_line(
    answer: &Result<Result<PreviewBatchOutcome, String>, Lost>,
    solid: bool,
) -> String {
    match answer {
        Ok(Ok(outcome)) => summary_line(outcome, solid),
        Ok(Err(sentence)) => sentence.clone(),
        Err(lost) => lost_batch_sentence(
            lost,
            "No previews were generated",
            "The preview batch ended early",
        ),
    }
}

/// Shows how a batch ended, unless a newer batch has taken the dialog over. `batch` is the id of
/// this batch and the counter of the newest one.
pub(in crate::gui::batch::preview) fn land_batch(
    ui: &MainWindow,
    batch: (u64, &AtomicU64),
    answer: &Result<Result<PreviewBatchOutcome, String>, Lost>,
    solid: bool,
) {
    let (batch_id, newest) = batch;
    if newest.load(Ordering::SeqCst) != batch_id {
        return;
    }
    let line = result_line(answer, solid);
    let end = LibraryBatchEnd::of(answer, |outcome| outcome.cancelled);
    let designs_failed = matches!(answer, Ok(Ok(outcome)) if outcome.failed > 0);
    end_dialog(ui, end, &line, designs_failed);
}
