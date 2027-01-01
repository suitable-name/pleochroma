//! The result rows of a plan's layouts, and how the rows on screen follow them.
//!
//! Slint builds every card again for a new model, with the fields, buttons and menus in it, so
//! [`refresh_rows`] brings the rows on screen up to date in place. Only another list of layouts
//! is a new model.

use super::ShownPlan;
use crate::{
    RoughMetric, RoughPlanModel, RoughPlanResult, RoughPlanStoneGroup, planner::count_i32,
};
use pleochroma_cut_core::rough_plan::{
    PlacedStone, RoughLayout,
    measure::DesignMeasure,
    saved::{dto::DesignShape, staleness::DesignStatus},
};
use pleochroma_editor::rough_planner::{
    metrics::{DesignFacts, ModelGeometry, SavedShape, group_metrics},
    results::{
        badge_of, cut_plan_text, design_name, effective_id, format_saw_work, format_total_carat,
        format_weighed_yield, group_detail, group_order, palette_color, relative_yields,
        short_names, stones_by_design, to_i32,
    },
};
use pleochroma_ui_kit::rows::{push_rows, sync_rows};
use slint::{Color, Image, Model, ModelRc, VecModel};
use std::collections::BTreeMap;

/// What the design rows of a plan read besides the layout itself.
struct GroupSources<'a> {
    titles: &'a BTreeMap<i64, String>,
    excluded: &'a BTreeMap<i64, String>,
    thumbs: &'a BTreeMap<String, Option<Image>>,
    entries: &'a BTreeMap<i64, String>,
    measures: &'a BTreeMap<i64, DesignMeasure>,
    shapes: &'a BTreeMap<i64, DesignShape>,
    statuses: &'a BTreeMap<i64, DesignStatus>,
    model: Option<&'a ModelGeometry>,
}

/// The result rows of `plan`: one per layout, in rank order, with their design groups, cut
/// plan, yield and saw work.
pub(super) fn rows_of(
    plan: &ShownPlan,
    layouts: &[RoughLayout],
    excluded: &BTreeMap<i64, String>,
    thumbs: &BTreeMap<String, Option<Image>>,
    entries: &BTreeMap<i64, String>,
    measures: &BTreeMap<i64, DesignMeasure>,
) -> Vec<RoughPlanResult> {
    let fractions = relative_yields(layouts);
    let sources = GroupSources {
        titles: &plan.titles,
        excluded,
        thumbs,
        entries,
        measures,
        shapes: &plan.shapes,
        statuses: &plan.statuses,
        model: plan.geometry.as_ref(),
    };
    layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| {
            let label = plan.labels.get(index).cloned().unwrap_or_default();
            let groups = groups_of(layout, &sources);
            RoughPlanResult {
                rank: to_i32(index + 1),
                total_ct: format_total_carat(layout.total_carat).into(),
                yield_pct: yield_pct(layout).into(),
                yield_weight_text: format_weighed_yield(layout.total_carat, plan.weighed_ct).into(),
                stone_count: to_i32(layout.stones.len()),
                groups: ModelRc::new(VecModel::from(groups)),
                cut_plan: cut_plan_text(layout, &plan.titles, plan.kerf_mm).into(),
                saw_text: format_saw_work(
                    layout,
                    plan.extents_mm,
                    plan.kerf_mm,
                    plan.specific_gravity,
                )
                .into(),
                thumbnail: Image::default(),
                has_thumbnail: false,
                label: label.as_str().into(),
                badge: badge_of(&label).into(),
                yield_fraction: fractions.get(index).copied().unwrap_or(0.0),
                keep: plan.keep.get(index).copied().unwrap_or(false),
            }
        })
        .collect()
}

/// The layout's yield as a share of the rough's volume ("41.2 %").
fn yield_pct(layout: &RoughLayout) -> String {
    format!("{:.1} %", layout.yield_fraction * 100.0)
}

/// The design groups of one layout, in the result card's group order. A design the library
/// no longer holds is marked deleted and unlinkable; a design of an opened saved plan carries
/// the chip of what the library check found (deleted, changed since saved, or matched by
/// title); a deleted design's thumbnail (if any) is dropped. Each
/// group's metric list comes from the shared group metrics with the design's cached extents,
/// its recorded plan shape and the planned rough's geometry; the library caches no tilt
/// curves or preview material, so the Optics line reads "not generated yet".
fn groups_of(layout: &RoughLayout, sources: &GroupSources<'_>) -> Vec<RoughPlanStoneGroup> {
    let by_design = stones_by_design(layout);
    let order = group_order(layout);
    let names: Vec<String> = order
        .iter()
        .map(|&(entry_id, _)| design_name(sources.titles, entry_id))
        .collect();
    let title_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let short = short_names(&title_refs);
    order
        .iter()
        .enumerate()
        .map(|(index, &(entry_id, count))| {
            let stones: Vec<&PlacedStone> = by_design.get(&entry_id).cloned().unwrap_or_default();
            let rgb = palette_color(index);
            // The layout names the design by the plan's own id; the library is asked for the
            // entry it was found as. A design found deleted has none, also when a local
            // entry happens to carry the same number.
            let local = effective_id(sources.statuses, entry_id);
            let present = local.and_then(|id| sources.entries.get(&id));
            let image = present
                .and_then(|design_id| sources.thumbs.get(design_id))
                .and_then(Option::as_ref)
                .cloned();
            let (status, status_level) = match status_of(sources.statuses, entry_id) {
                ("", _) if present.is_none() => ("design deleted", 3),
                found => found,
            };
            let extents = local
                .and_then(|id| sources.measures.get(&id))
                .and_then(|measure| measure.stored.extents.as_ref());
            let facts = DesignFacts {
                extents,
                curves: None,
                preview_material: None,
                saved: sources
                    .shapes
                    .get(&entry_id)
                    .and_then(SavedShape::from_plan),
            };
            let metrics: Vec<RoughMetric> = group_metrics(&stones, layout, sources.model, &facts)
                .into_iter()
                .map(|(label, value)| RoughMetric {
                    label: label.into(),
                    value: value.into(),
                })
                .collect();
            RoughPlanStoneGroup {
                // What the row's library actions take: the local entry, `-1` for none.
                entry_id: local.and_then(|id| i32::try_from(id).ok()).unwrap_or(-1),
                name: names[index].as_str().into(),
                count: count_i32(count),
                detail: group_detail(&stones).into(),
                swatch: Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]),
                has_thumbnail: image.is_some(),
                thumbnail: image.unwrap_or_default(),
                metrics: ModelRc::new(VecModel::from(metrics)),
                status: status.into(),
                status_level,
                linkable: present.is_some(),
                excluded: local.is_some_and(|id| sources.excluded.contains_key(&id)),
                short_name: short.get(index).cloned().unwrap_or_default().into(),
            }
        })
        .collect()
}

/// The staleness chip of a design and its level: what the library check found for a saved
/// plan's design since it was saved, worded as the desktop's result rows word it.
fn status_of(statuses: &BTreeMap<i64, DesignStatus>, entry_id: i64) -> (&'static str, i32) {
    match statuses.get(&entry_id) {
        Some(DesignStatus::Deleted) => ("design deleted", 3),
        Some(DesignStatus::Changed) => ("design changed since saved", 2),
        Some(DesignStatus::MatchedByTitle { .. }) => ("matched by title", 1),
        Some(DesignStatus::Unchanged) | None => ("", 0),
    }
}

/// `new` with the design rows and figures of the row `old` on screen, brought up to date, and
/// with its cut plan text, which `push_cut_plan` compares and writes.
fn carried(old: &RoughPlanResult, new: RoughPlanResult) -> RoughPlanResult {
    // The designs on screen no new row has taken yet: equal numbers pair in their order.
    let mut shown: Vec<Option<RoughPlanStoneGroup>> = old.groups.iter().map(Some).collect();
    let groups: Vec<RoughPlanStoneGroup> = new
        .groups
        .iter()
        .map(|mut group| {
            let found = shown
                .iter_mut()
                .find(|slot| {
                    slot.as_ref()
                        .is_some_and(|before| before.entry_id == group.entry_id)
                })
                .and_then(Option::take);
            if let Some(before) = found {
                let figures: Vec<RoughMetric> = group.metrics.iter().collect();
                push_rows(&before.metrics, figures, |_| ());
                group.metrics = before.metrics;
            }
            group
        })
        .collect();
    // Both lists are models of this file, so neither setter is reached.
    sync_rows(&old.groups, groups, |group| group.entry_id, |_| ());
    RoughPlanResult {
        groups: old.groups.clone(),
        cut_plan: old.cut_plan.clone(),
        ..new
    }
}

/// Brings the result rows on screen to `rows`; `set` gets a new model when `another_list` is
/// true.
pub(super) fn refresh_rows(
    model: &RoughPlanModel<'_>,
    rows: Vec<RoughPlanResult>,
    another_list: bool,
) {
    if another_list {
        model.set_results(ModelRc::new(VecModel::from(rows)));
        return;
    }
    let shown = model.get_results();
    let rows: Vec<RoughPlanResult> = rows
        .into_iter()
        .map(
            |row| match shown.iter().find(|before| before.rank == row.rank) {
                Some(before) => carried(&before, row),
                None => row,
            },
        )
        .collect();
    sync_rows(
        &shown,
        rows,
        |row| row.rank,
        |list| model.set_results(list),
    );
}
