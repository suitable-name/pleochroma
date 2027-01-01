//! Formatting rough planning results, stone groups, and cut plans for display.
//!
//! The plain texts (names, cut order, saw work, cut plan text and the rest) are
//! [`pleochroma_editor::rough_planner::results`]'s; this module keeps the result rows
//! that carry the desktop's metric lists and re-exports the shared functions for the
//! planner's callers.

use super::{
    metrics::{DesignFacts, ModelGeometry, SavedShape, group_metrics},
    run::DesignStatus,
    saved::dto::DesignShape,
};
use pleochroma_cut_core::rough_plan::{PlanSettings, RoughLayout};
pub use pleochroma_editor::rough_planner::results::{
    badge_of, cut_plan_text, design_name, effective_id, format_saw_work, format_total_carat,
    format_weighed_yield, group_detail, group_order, relative_yields, short_names,
    stones_by_design, to_i32,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{solid_extents::SolidExtents, tilt_curves::TiltPerformanceCurves},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, PoisonError},
};
use tracing::warn;

/// One design in a result: how many stones, what size, and its metric list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRow {
    /// The library entry to link to (the resolved one for a design matched by title).
    pub entry_id: i32,
    /// The design's title ("Design #id" when the library has none).
    pub name: String,
    /// The title cut down for the legend ("Oval"), different for every design of the layout.
    pub short_name: String,
    /// How many stones of this design the layout holds.
    pub count: i32,
    /// The size line ("5.10 x 5.10 x 3.40 mm, 1.20 ct each").
    pub detail: String,
    /// The design's position in the layout's group order; it picks the palette color.
    pub swatch_index: usize,
    /// Label and value pairs.
    pub metrics: Vec<(String, String)>,
    /// The staleness chip text ("" when there is none).
    pub status: String,
    /// 0 none, 1 info, 2 warning, 3 error.
    pub status_level: i32,
    /// Whether the design still exists in the library. Library links also need the window's
    /// live `links_enabled` (off for a remote library), which the row combines with this.
    pub linkable: bool,
}

/// One ranked layout, as plain strings and numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultRow {
    /// The layout's position in the result list, from 1.
    pub rank: i32,
    /// The total carat weight ("3.71 ct").
    pub total_ct: String,
    /// The yield ("41.2 %").
    pub yield_pct: String,
    /// "38.9 % of 9.54 ct weighed", empty without a weighed carat.
    pub yield_weight_text: String,
    /// "5 cuts · kerf loss ≤ 0.21 ct"; empty for an exact fit (nothing is sawn) and when
    /// the rough's extents are unknown.
    pub saw_text: String,
    /// How many stones the layout holds.
    pub stone_count: i32,
    /// The designs of the layout, most stones first.
    pub groups: Vec<GroupRow>,
    /// The multi-line cut plan.
    pub cut_plan: String,
}

/// What is cached about the designs a result list uses.
#[derive(Default)]
pub struct DesignData {
    /// The measured extents.
    pub extents: BTreeMap<i64, SolidExtents>,
    /// The cached tilt curves.
    pub curves: BTreeMap<i64, TiltPerformanceCurves>,
    /// The material each design's preview and curves were made with.
    pub materials: BTreeMap<i64, String>,
}

/// Everything needed to format the rows of one result list.
pub struct RowContext<'a> {
    /// Design titles by entry id (a missing one reads "Design #id").
    pub titles: &'a BTreeMap<i64, String>,
    /// Staleness of the designs of a loaded plan (empty for a fresh plan).
    pub statuses: &'a BTreeMap<i64, DesignStatus>,
    /// The shape each design had when the layouts were planned, by the entry id the
    /// layouts use (empty when unknown).
    pub shapes: &'a BTreeMap<i64, DesignShape>,
    /// The settings the layouts were planned with.
    pub settings: &'a PlanSettings,
    /// The weighed rough, if one was entered.
    pub weighed_ct: Option<f64>,
    /// The modelled rough, if it can still be measured.
    pub model: Option<&'a ModelGeometry>,
    /// The rough's bounding box, for the saw work (none when the model is unknown).
    pub rough_extents: Option<[f64; 3]>,
    /// Extents, curves and preview materials of the designs.
    pub designs: &'a DesignData,
}

/// The library titles of every design used by `layouts`, keyed by entry id. A design
/// whose record cannot be read is simply absent (its name falls back to `Design #id`).
pub fn load_titles(db: &Mutex<Database>, layouts: &[RoughLayout]) -> BTreeMap<i64, String> {
    let ids: BTreeSet<i64> = layouts
        .iter()
        .flat_map(|layout| layout.stones.iter().map(|stone| stone.entry_id))
        .collect();
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    ids.into_iter()
        .filter_map(|id| match guard.get_diagram_full_meta(id) {
            Ok(Some(meta)) if !meta.title.trim().is_empty() => Some((id, meta.title)),
            Ok(_) => None,
            Err(e) => {
                warn!("Rough planner: could not read the title of design #{id}: {e}");
                None
            }
        })
        .collect()
}

/// The staleness chip of a source design and its level.
fn status_of(statuses: &BTreeMap<i64, DesignStatus>, entry_id: i64) -> (&'static str, i32) {
    match statuses.get(&entry_id) {
        Some(DesignStatus::Deleted) => ("design deleted", 3),
        Some(DesignStatus::Changed) => ("design changed since saved", 2),
        Some(DesignStatus::MatchedByTitle { .. }) => ("matched by title", 1),
        Some(DesignStatus::Unchanged) | None => ("", 0),
    }
}

/// The designs of a layout, most stones first, with their metric lists.
pub fn group_rows(layout: &RoughLayout, ctx: &RowContext<'_>) -> Vec<GroupRow> {
    let mut by_design = stones_by_design(layout);
    let mut rows: Vec<GroupRow> = group_order(layout)
        .into_iter()
        .enumerate()
        .map(|(swatch_index, (entry_id, count))| {
            let stones = by_design.remove(&entry_id).unwrap_or_default();
            let cached = effective_id(ctx.statuses, entry_id);
            let facts = DesignFacts {
                extents: cached.and_then(|id| ctx.designs.extents.get(&id)),
                curves: cached.and_then(|id| ctx.designs.curves.get(&id)),
                preview_material: cached
                    .and_then(|id| ctx.designs.materials.get(&id))
                    .map(String::as_str),
                saved: ctx.shapes.get(&entry_id).and_then(SavedShape::from_plan),
            };
            let (status, status_level) = status_of(ctx.statuses, entry_id);
            GroupRow {
                entry_id: cached.and_then(|id| i32::try_from(id).ok()).unwrap_or(-1),
                name: design_name(ctx.titles, entry_id),
                short_name: String::new(),
                count: to_i32(count),
                detail: group_detail(&stones),
                swatch_index,
                metrics: group_metrics(&stones, layout, ctx.model, &facts),
                status: status.to_string(),
                status_level,
                linkable: cached.is_some_and(|id| i32::try_from(id).is_ok()),
            }
        })
        .collect();
    let shorts = short_names(&rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>());
    for (row, short) in rows.iter_mut().zip(shorts) {
        row.short_name = short;
    }
    rows
}

/// One ranked layout as a result row.
pub fn result_row(rank: usize, layout: &RoughLayout, ctx: &RowContext<'_>) -> ResultRow {
    ResultRow {
        rank: to_i32(rank),
        total_ct: format_total_carat(layout.total_carat),
        yield_pct: format!("{:.1} %", layout.yield_fraction * 100.0),
        yield_weight_text: format_weighed_yield(layout.total_carat, ctx.weighed_ct),
        saw_text: ctx.rough_extents.map_or_else(String::new, |extents| {
            format_saw_work(
                layout,
                extents,
                ctx.settings.kerf_mm,
                ctx.settings.specific_gravity,
            )
        }),
        stone_count: to_i32(layout.stone_count()),
        groups: group_rows(layout, ctx),
        cut_plan: cut_plan_text(layout, ctx.titles, ctx.settings.kerf_mm),
    }
}

#[cfg(test)]
mod tests;
