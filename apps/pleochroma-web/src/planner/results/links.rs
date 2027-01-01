//! The browser Rough Planner's links out to the design library and its Exclude from Planner
//! action: Show in Library (every result or one result), the design-name link, and the
//! excluded-designs toggle of a design row's menu.
//!
//! The words and the list order come from `pleochroma_editor::rough_planner` (`library_link`,
//! `exclusions`); the library store writes the mark and `crate::library::show_ids` narrows the
//! library list under its banner.

use super::super::{exclusion_stored, library_design_id, with_state};
use crate::{
    RoughPlanModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    library,
    storage::library as store,
};
use pleochroma_cut_core::rough_plan::{RoughLayout, saved::staleness::DesignStatus};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_SHOWN_IN_LIBRARY,
    rough_planner::{
        exclusions::{self, Change},
        library_link::{label_for_all, label_for_result, narrowed_label},
        results::{effective_id, local_design_ids},
    },
};
use pleochroma_web_core::library_view::{ALL, LibraryQuery};
use slint::ComponentHandle;
use std::collections::{BTreeMap, BTreeSet};

/// Flips the library's planner exclusion mark of entry `entry_id`, updates the excluded list,
/// the row flags and the design counts, and says what changed.
pub(super) fn toggle_exclude(ctx: &Ctx, entry_id: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ui.global::<RoughPlanModel>().get_running() {
        return;
    }
    let id = i64::from(entry_id);
    let (excluded, before) = with_state(|state| {
        let excluded = !state.excluded.contains_key(&id);
        let before = state
            .excluded
            .get(&id)
            .cloned()
            .or_else(|| {
                // The plan's title is kept under its own id, not the library entry's.
                let plan = state.shown.as_ref()?;
                plan.titles
                    .iter()
                    .find(|&(&source, _)| effective_id(&plan.statuses, source) == Some(id))
                    .map(|(_, title)| title.clone())
            })
            .unwrap_or_else(|| format!("Design #{id}"));
        (excluded, before)
    });
    let Some(design_id) = library_design_id(id) else {
        show_message(
            ctx,
            MessageKind::Error,
            "That design is no longer in the library.",
        );
        return;
    };
    let change = Change::One {
        id,
        before,
        excluded,
    };
    let ctx = ctx.clone();
    store::set_planner_excluded(design_id, excluded, move |result| match result {
        Ok(Some(updated)) => {
            let listed = BTreeMap::from([(updated.item.id, updated.item.title.clone())]);
            exclusion_stored(&ctx, updated);
            if let Some(ui) = ctx.ui.upgrade() {
                super::push_results(&ctx, &ui);
            }
            super::announce(&ctx, &exclusions::change_message(&change, &listed));
        }
        Ok(None) => show_message(
            &ctx,
            MessageKind::Error,
            "That design is no longer in the library.",
        ),
        Err(error) => show_message(&ctx, MessageKind::Error, &error.user_text()),
    });
}

/// Selects the design of entry `entry_id` in the library list and opens the library (the
/// design-name link of a result card and the row menu's Show in Library).
pub(super) fn select_design(ctx: &Ctx, entry_id: i32) {
    crate::library::select_entry(ctx, i64::from(entry_id));
}

/// Show in Library for one result: the library narrows to the designs of result `index`.
pub(super) fn show_result_in_library(ctx: &Ctx, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let Some(ids) = with_state(|state| {
        let plan = state.shown.as_ref()?;
        Some(library_ids([plan.layouts.get(index)?], &plan.statuses))
    }) else {
        return;
    };
    let label = label_for_result(None, index + 1, ids.len());
    show_target(ctx, ids, label);
}

/// Show in Library under the cards: the library narrows to every design the layouts use.
pub(super) fn show_all_in_library(ctx: &Ctx) {
    let Some((ids, count)) = with_state(|state| {
        let plan = state.shown.as_ref()?;
        if plan.layouts.is_empty() {
            return None;
        }
        let ids = library_ids(&plan.layouts, &plan.statuses);
        Some((ids, plan.layouts.len()))
    }) else {
        return;
    };
    let label = label_for_all(None, count, ids.len());
    show_target(ctx, ids, label);
}

/// Narrows the library to `ids` under `label`: when the library's own search or filters still
/// narrow the list, the banner says so. Raises [`ROUGH_SHOWN_IN_LIBRARY`] when designs show.
fn show_target(ctx: &Ctx, ids: Vec<i64>, label: String) {
    if ids.is_empty() {
        show_message(
            ctx,
            MessageKind::Info,
            "None of these designs is in the library.",
        );
        return;
    }
    let label = if other_filters_active(&library::current_query()) {
        narrowed_label(&label)
    } else {
        label
    };
    library::show_ids(ctx, ids, label);
    crate::editor::guide::raise(ctx, ROUGH_SHOWN_IN_LIBRARY);
}

/// The library entry ids of the designs `layouts` use, sorted and without duplicates. Designs
/// the library no longer holds are left out.
fn library_ids<'a>(
    layouts: impl IntoIterator<Item = &'a RoughLayout>,
    statuses: &BTreeMap<i64, DesignStatus>,
) -> Vec<i64> {
    let entries: BTreeSet<i64> = library::listing()
        .0
        .into_iter()
        .map(|entry| entry.item.id)
        .collect();
    let mut ids = local_design_ids(layouts, statuses);
    ids.retain(|id| entries.contains(id));
    ids
}

/// Whether the library's search box or its shape, gear or tag filter, or the Concave Only
/// chip, narrows what the library shows. "Show ignored" only widens, and the sort order and
/// the planner's own design-id restriction do not narrow.
fn other_filters_active(query: &LibraryQuery) -> bool {
    let narrows = |value: &str| {
        let value = value.trim();
        !value.is_empty() && value != ALL
    };
    !query.text.trim().is_empty()
        || narrows(&query.shape)
        || narrows(&query.gear)
        || narrows(&query.tag)
        || query.concave_only
}
