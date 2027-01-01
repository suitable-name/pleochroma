//! The designs of a saved plan that changed since they were last measured are measured
//! again before the plan is opened: only a current measurement tells a design with another
//! shape from an unchanged one, whose new stone would else be drawn into the saved layouts.

use super::{finish_open, show_error};
use crate::{
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    planner::{mailbox, snapshot::Intent},
    storage::library as store,
};
use pleochroma_cut_core::rough_plan::saved::format::LoadedPlan;
use pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION;
use pleochroma_web_core::{
    library_record::{LibraryEntry, PlannerMeasureRecord, measure_is_current},
    solve::{RoughAnswer, RoughJob},
};

/// The note shown while the planner Worker measures.
const MEASURING_NOTE: &str = "Measuring the designs that changed since the plan was saved...";

/// Whether the newest cached measurement of `entry` was made from another revision of it.
fn outdated(entry: &LibraryEntry, measures: &[(String, PlannerMeasureRecord)]) -> bool {
    measures
        .iter()
        .rev()
        .find(|(design_id, _)| design_id == &entry.design_id)
        .is_some_and(|(_, record)| !measure_is_current(record, entry))
}

/// Has the planner Worker measure every outdated design, keeps the measurements in the
/// library's cache and in `measures`, then ends the open `open` as `finish_open` does. A
/// design whose files cannot be read, or a Worker that fails, ends it with that error.
pub(super) fn then_finish_open(
    ctx: &Ctx,
    open: (u32, u64),
    approved: Intent,
    plan: LoadedPlan,
    entries: Vec<LibraryEntry>,
    mut measures: Vec<(String, PlannerMeasureRecord)>,
) {
    let changed: Vec<LibraryEntry> = entries
        .iter()
        .filter(|entry| outdated(entry, &measures))
        .cloned()
        .collect();
    if changed.is_empty() {
        finish_open(ctx, open, &approved, plan, &entries, Ok(measures));
        return;
    }
    show_message(ctx, MessageKind::Info, MEASURING_NOTE);
    let c = ctx.clone();
    crate::platform::spawn_local(async move {
        let mut designs = Vec::new();
        for entry in &changed {
            match store::get_files(&entry.design_id).await {
                Ok(Some(files)) => designs.push((entry.item.id, files)),
                Ok(None) => {}
                Err(error) => {
                    finish_open(&c, open, &approved, plan, &entries, Err(error));
                    return;
                }
            }
        }
        let job = RoughJob::Measure { designs };
        mailbox::send(&c, job, None, move |ctx, answer| {
            let fresh = match answer {
                Ok(RoughAnswer::Measured(fresh)) => fresh,
                other => {
                    let why = other
                        .err()
                        .map_or_else(String::new, |error| format!(": {error}"));
                    if let Some(ui) = ctx.ui.upgrade() {
                        show_error(&ui, &format!("The designs could not be measured{why}."));
                    }
                    return;
                }
            };
            let records: Vec<(String, PlannerMeasureRecord)> = fresh
                .into_iter()
                .filter_map(|(id, measure)| {
                    let entry = changed.iter().find(|entry| entry.item.id == id)?;
                    let record = PlannerMeasureRecord {
                        rule_version: SOLID_EXTENTS_VERSION,
                        entry_updated_ms: entry.updated_ms,
                        measure,
                    };
                    Some((entry.design_id.clone(), record))
                })
                .collect();
            measures.extend(records.iter().cloned());
            store::store_planner_measures(records, |_| {});
            finish_open(ctx, open, &approved, plan, &entries, Ok(measures));
        });
    });
}
