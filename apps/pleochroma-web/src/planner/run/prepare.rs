//! What an accepted plan reads before its job can be sent: the library's entries with their
//! exclusions in one transaction, the cached measurements of the candidates and the files of
//! the designs that have none. The plan owns the run all along; after every read it checks
//! that it still does and that the rough is the one it was accepted with.

use super::{Form, fail, launch};
use crate::{
    app::Ctx,
    library,
    planner::{RunState, with_state},
    platform::console,
    storage::{LocalFuture, library as store},
};
use pleochroma_cut_core::rough_plan::{candidates::no_candidates_message, measure::DesignMeasure};
use pleochroma_web_core::{
    library_record::{LibraryEntry, PlannerMeasureRecord, measure_is_current},
    library_view::search_records,
    planner_library::candidate_ids,
    solve::rough::DesignSource,
};
use std::collections::BTreeSet;

/// Ends run `epoch` with `message`, bringing the earlier results back.
fn abandon(ctx: &Ctx, message: &str) {
    // Idle before `fail`: the earlier rows return only when no plan runs.
    with_state(|state| state.run = RunState::Idle);
    if let Some(ui) = ctx.ui.upgrade() {
        fail(ctx, &ui, message);
    }
}

/// Whether run `epoch` still prepares `form`. A rough that changed under it ends the run.
fn still_mine(ctx: &Ctx, epoch: u64, form: &Form) -> bool {
    let (mine, unchanged) = with_state(|state| {
        (
            state.epoch == epoch && state.run == RunState::Preparing,
            state.history.model == form.model,
        )
    });
    if !mine {
        return false;
    }
    if !unchanged {
        abandon(
            ctx,
            "The rough changed while the plan was being prepared. Plan again.",
        );
    }
    unchanged
}

/// Whether the library's entry of any candidate was edited, excluded or removed since it was
/// read.
fn library_moved(candidates: &[LibraryEntry]) -> bool {
    let now = library::listing().0;
    candidates.iter().any(|candidate| {
        !now.iter().any(|entry| {
            entry.design_id == candidate.design_id
                && entry.updated_ms == candidate.updated_ms
                && entry.planner_excluded == candidate.planner_excluded
        })
    })
}

/// The measurement of `entry` held in memory or in `cached`, when it was made from this
/// revision under the current rule.
fn known_measure(
    entry: &LibraryEntry,
    cached: &[(String, PlannerMeasureRecord)],
) -> Option<DesignMeasure> {
    with_state(|state| state.measures.current(entry).cloned()).or_else(|| {
        cached
            .iter()
            .rev()
            .find(|(design_id, _)| design_id == &entry.design_id)
            .map(|(_, record)| record)
            .filter(|record| measure_is_current(record, entry))
            .map(|record| record.measure.clone())
    })
}

/// Reads the library for run `epoch`, again while a change is committed during the read.
///
/// `None` when the run ended here: the read failed, or the plan is no longer this one.
fn read_listing<'a>(
    ctx: &'a Ctx,
    epoch: u64,
    form: &'a Form,
) -> LocalFuture<'a, Option<(library::generation::Read, store::EntryList)>> {
    Box::pin(async move {
        loop {
            let read = library::generation::begin_read();
            let listed = store::list_entries().await;
            if !still_mine(ctx, epoch, form) {
                break;
            }
            if library::generation::outdated_by_change(read) {
                continue;
            }
            match listed {
                Ok(list) => return Some((read, list)),
                Err(error) => {
                    abandon(
                        ctx,
                        &format!(
                            "The library could not be read, so nothing was planned: {}",
                            error.user_text()
                        ),
                    );
                    break;
                }
            }
        }
        // A load of the library that this read overtook may have left its failure to it.
        library::read_failed(ctx);
        None
    })
}

/// Reads what the plan `form` of run `epoch` needs and sends it. A failed read of the library
/// or of a design's files ends the run and says which; a design that has no files is sent as
/// such, and the Worker reports it unusable.
pub(super) fn prepare_and_launch(ctx: Ctx, epoch: u64, form: Form) -> LocalFuture<'static, ()> {
    Box::pin(async move {
        let Some((read, list)) = read_listing(&ctx, epoch, &form).await else {
            return;
        };
        let entries = list.entries.clone();
        library::adopt(&ctx, read, list);
        let (ids, excluded) = candidate_ids(
            &entries,
            &search_records(&entries),
            form.use_filter.then_some(&form.query),
        );
        if ids.is_empty() {
            let message = no_candidates_message(form.use_filter, excluded).to_string();
            abandon(&ctx, &message);
            return;
        }
        let wanted: BTreeSet<i64> = ids.into_iter().collect();
        let mut chosen: Vec<LibraryEntry> = entries
            .into_iter()
            .filter(|entry| wanted.contains(&entry.item.id))
            .collect();
        chosen.sort_by_key(|entry| entry.item.id);
        let design_ids = chosen.iter().map(|entry| entry.design_id.clone()).collect();
        let cached = match store::planner_measures(design_ids).await {
            Ok(cached) => cached,
            Err(error) => {
                // Only a cache: every design is measured again from its files.
                console::warn(&format!(
                    "the planner's cached measurements could not be read: {}",
                    error.user_text()
                ));
                Vec::new()
            }
        };
        if !still_mine(&ctx, epoch, &form) {
            return;
        }
        let mut designs: Vec<(i64, DesignSource)> = Vec::new();
        for entry in &chosen {
            if let Some(measure) = known_measure(entry, &cached) {
                with_state(|state| {
                    state.measures.insert(
                        entry.item.id,
                        &entry.design_id,
                        entry.updated_ms,
                        measure.clone(),
                    );
                });
                designs.push((entry.item.id, DesignSource::Measured(measure)));
                continue;
            }
            let files = store::get_files(&entry.design_id).await;
            if !still_mine(&ctx, epoch, &form) {
                return;
            }
            match files {
                Ok(files) => {
                    designs.push((
                        entry.item.id,
                        DesignSource::Files(files.unwrap_or_default()),
                    ));
                }
                Err(error) => {
                    abandon(
                        &ctx,
                        &format!(
                            "The design \"{}\" could not be read from the library, so nothing was \
                         planned: {}",
                            entry.item.title,
                            error.user_text()
                        ),
                    );
                    return;
                }
            }
        }
        if library_moved(&chosen) {
            abandon(
                &ctx,
                "The library changed while the plan was being prepared. Plan again.",
            );
            return;
        }
        launch(&ctx, epoch, form, &chosen, excluded, designs);
    })
}
