//! The result rows as Slint values: building them from the formatted rows and writing them
//! into the window's list in place.

use super::design_data::Previews;
use crate::{
    RoughMetric, RoughPlanResult, RoughPlanStoneGroup,
    gui::{
        model_sync::{RowSync, push_rows, sync_rows},
        rough_plan::{
            format::{ResultRow, badge_of},
            metrics::palette_swatch,
        },
    },
};
use slint::{Image, Model, ModelRc, VecModel};
use std::{collections::HashMap, rc::Rc};

/// The Slint result rows. The Exclude flags start clear (they are set once the rows are shown);
/// the thumbnails are the view's. `yields` is each row's yield bar as a share of the heaviest
/// layout and `keep` the star of every row, both row for row.
pub(super) fn to_slint_results(
    rows: Vec<ResultRow>,
    labels: &[String],
    yields: &[f32],
    previews: &Previews,
    keep: &[bool],
) -> Vec<RoughPlanResult> {
    let results: Vec<RoughPlanResult> = rows
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            let groups: Vec<RoughPlanStoneGroup> = row
                .groups
                .into_iter()
                .map(|group| {
                    let pixels = group
                        .linkable
                        .then(|| previews.get(&i64::from(group.entry_id)))
                        .flatten();
                    let metrics: Vec<RoughMetric> = group
                        .metrics
                        .into_iter()
                        .map(|(label, value)| RoughMetric {
                            label: label.into(),
                            value: value.into(),
                        })
                        .collect();
                    RoughPlanStoneGroup {
                        entry_id: group.entry_id,
                        name: group.name.into(),
                        short_name: group.short_name.into(),
                        count: group.count,
                        detail: group.detail.into(),
                        swatch: palette_swatch(group.swatch_index),
                        thumbnail: pixels.map_or_else(Image::default, |p| {
                            crate::bridge::pixel_buffer::rgba_image(p.clone())
                        }),
                        has_thumbnail: pixels.is_some(),
                        metrics: ModelRc::new(VecModel::from(metrics)),
                        status: group.status.into(),
                        status_level: group.status_level,
                        linkable: group.linkable,
                        excluded: false,
                    }
                })
                .collect();
            RoughPlanResult {
                rank: row.rank,
                total_ct: row.total_ct.into(),
                yield_pct: row.yield_pct.into(),
                stone_count: row.stone_count,
                groups: ModelRc::new(VecModel::from(groups)),
                cut_plan: row.cut_plan.into(),
                yield_weight_text: row.yield_weight_text.into(),
                saw_text: row.saw_text.into(),
                badge: badge_of(labels.get(index).map_or("", String::as_str)).into(),
                label: labels.get(index).cloned().unwrap_or_default().into(),
                yield_fraction: yields.get(index).copied().unwrap_or_default(),
                keep: keep.get(index).copied().unwrap_or_default(),
                ..Default::default()
            }
        })
        .collect();
    results
}

/// The groups of `new`, written into the list object of `old`. A group whose design stands in
/// `old` keeps its picture, its Exclude mark and its metrics list; designs with equal ids pair
/// in their order.
fn carried_groups(
    old: &ModelRc<RoughPlanStoneGroup>,
    new: &ModelRc<RoughPlanStoneGroup>,
) -> ModelRc<RoughPlanStoneGroup> {
    let mut left: Vec<Option<RoughPlanStoneGroup>> = old.iter().map(Some).collect();
    let groups: Vec<RoughPlanStoneGroup> = new
        .iter()
        .map(|mut group| {
            let same = left
                .iter_mut()
                .find(|slot| {
                    slot.as_ref()
                        .is_some_and(|held| held.entry_id == group.entry_id)
                })
                .and_then(Option::take);
            if let Some(held) = same {
                group.thumbnail = held.thumbnail;
                group.has_thumbnail = held.has_thumbnail;
                group.excluded = held.excluded;
                push_rows(&held.metrics, group.metrics.iter().collect(), |_| ());
                group.metrics = held.metrics;
            }
            group
        })
        .collect();
    sync_rows(old, groups, |group| group.entry_id, |_| ());
    old.clone()
}

/// `new` with everything the formatter does not own taken from the row `old` on screen.
fn carried(old: &RoughPlanResult, new: RoughPlanResult) -> RoughPlanResult {
    let groups = carried_groups(&old.groups, &new.groups);
    RoughPlanResult {
        thumbnail: old.thumbnail.clone(),
        has_thumbnail: old.has_thumbnail,
        keep: old.keep,
        cut_plan: old.cut_plan.clone(),
        groups,
        ..new
    }
}

/// Brings the rows on screen to `rows` in place. A row takes what the formatter does not own
/// from the row of its rank on screen, and a row whose texts did not change is not written, so
/// its card keeps its component and the focus and draft of a Reason field inside it.
pub(super) fn refresh_rows(
    shown: &Rc<VecModel<RoughPlanResult>>,
    rows: Vec<RoughPlanResult>,
) -> RowSync {
    let on_screen: HashMap<i32, RoughPlanResult> =
        shown.iter().map(|row| (row.rank, row)).collect();
    let rows = rows
        .into_iter()
        .map(|row| match on_screen.get(&row.rank) {
            Some(old) => carried(old, row),
            None => row,
        })
        .collect();
    sync_rows(
        &ModelRc::from(Rc::clone(shown)),
        rows,
        |row| row.rank,
        |_| (),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::model_sync::watch::watch;
    use slint::SharedPixelBuffer;

    /// A group of the design `entry_id` with one metric.
    fn group(entry_id: i32, detail: &str) -> RoughPlanStoneGroup {
        RoughPlanStoneGroup {
            entry_id,
            name: format!("Design {entry_id}").into(),
            detail: detail.into(),
            metrics: ModelRc::new(VecModel::from(vec![RoughMetric {
                label: "Weight".into(),
                value: detail.into(),
            }])),
            ..RoughPlanStoneGroup::default()
        }
    }

    fn row(rank: i32, total: &str, groups: Vec<RoughPlanStoneGroup>) -> RoughPlanResult {
        RoughPlanResult {
            rank,
            total_ct: total.into(),
            cut_plan: "Slab 1".into(),
            groups: ModelRc::new(VecModel::from(groups)),
            ..RoughPlanResult::default()
        }
    }

    fn picture() -> Image {
        Image::from_rgba8(SharedPixelBuffer::new(1, 1))
    }

    /// `row` as the window has it: with a picture, and what `mark` adds.
    fn on_screen(
        mut row: RoughPlanResult,
        mark: impl FnOnce(&mut RoughPlanResult),
    ) -> RoughPlanResult {
        row.thumbnail = picture();
        row.has_thumbnail = true;
        mark(&mut row);
        row
    }

    /// A group with a picture.
    fn pictured(mut group: RoughPlanStoneGroup) -> RoughPlanStoneGroup {
        group.thumbnail = picture();
        group.has_thumbnail = true;
        group
    }

    /// A group with a picture and the Exclude mark.
    fn marked(group: RoughPlanStoneGroup) -> RoughPlanStoneGroup {
        RoughPlanStoneGroup {
            excluded: true,
            ..pictured(group)
        }
    }

    fn list(groups: Vec<RoughPlanStoneGroup>) -> RoughPlanResult {
        row(1, "0.40 ct", groups)
    }

    #[test]
    fn a_refresh_writes_only_the_row_that_changed() {
        let first = on_screen(
            row(1, "0.40 ct", vec![group(1, "a"), marked(group(2, "b"))]),
            |row| row.cut_plan = "Slab 1\nAxis 12".into(),
        );
        let second = on_screen(row(2, "0.38 ct", vec![group(1, "c")]), |row| {
            row.keep = true;
        });
        let shown = Rc::new(VecModel::from(vec![first.clone(), second.clone()]));
        let notes = watch(&ModelRc::from(Rc::clone(&shown)));

        let done = refresh_rows(
            &shown,
            vec![
                row(1, "0.41 ct", vec![group(1, "a2"), group(2, "b")]),
                row(2, "0.38 ct", vec![group(1, "c")]),
            ],
        );

        assert_eq!(
            done,
            RowSync {
                written: 1,
                inserted: 0,
                removed: 0,
                refilled: false,
            }
        );
        assert_eq!(*notes.changed.borrow(), [0]);
        let one = shown.row_data(0).expect("row 1");
        assert_eq!(one.total_ct, "0.41 ct");
        assert!(one.has_thumbnail);
        assert_eq!(one.cut_plan, "Slab 1\nAxis 12");
        assert!(one.groups == first.groups, "the same list object");
        let changed = one.groups.row_data(0).expect("group 1");
        assert_eq!(changed.detail, "a2");
        assert_eq!(
            changed.metrics.row_data(0).map(|metric| metric.value),
            Some("a2".into())
        );
        let kept = one.groups.row_data(1).expect("group 2");
        assert!(kept.excluded && kept.has_thumbnail);
        let two = shown.row_data(1).expect("row 2");
        assert!(two.groups == second.groups, "the same list object");
        assert_eq!(two, second);
    }

    #[test]
    fn a_design_that_left_a_layout_takes_its_card_with_it() {
        // Another design comes, one stays.
        let mut new_two = group(2, "b2");
        new_two.metrics = ModelRc::new(VecModel::from(vec![
            RoughMetric {
                label: "Weight".into(),
                value: "b2".into(),
            },
            RoughMetric {
                label: "Optics".into(),
                value: "o".into(),
            },
        ]));
        let old = list(vec![group(1, "a"), marked(group(2, "b"))]);
        let metrics = old.groups.row_data(1).expect("group 2").metrics;
        let back = carried(&old, list(vec![new_two, group(3, "c")]));
        assert_eq!(back.groups, old.groups);
        let groups: Vec<_> = back.groups.iter().collect();
        assert_eq!(
            groups.iter().map(|g| g.entry_id).collect::<Vec<_>>(),
            [2, 3]
        );
        assert!(groups[0].has_thumbnail && groups[0].excluded);
        assert!(!groups[1].has_thumbnail && !groups[1].excluded);
        assert_eq!(groups[0].metrics, metrics);
        assert_eq!(metrics.row_count(), 2);

        // Two designs that are not in the library keep their order.
        let old = list(vec![pictured(group(-1, "a")), pictured(group(-1, "b"))]);
        let back = carried(&old, list(vec![group(-1, "a"), group(-1, "c")]));
        assert_eq!(back.groups, old.groups);
        let groups: Vec<_> = back.groups.iter().collect();
        assert_eq!(
            groups.iter().map(|g| g.detail.as_str()).collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert!(groups.iter().all(|g| g.has_thumbnail));

        // No design left.
        let old = list(vec![group(1, "a")]);
        let back = carried(&old, list(Vec::new()));
        assert_eq!(back.groups, old.groups);
        assert_eq!(back.groups.row_count(), 0);
    }

    #[test]
    fn rows_that_come_or_go_are_added_and_removed() {
        let plain = |rank| row(rank, "0.40 ct", Vec::new());
        let shown = Rc::new(VecModel::from(vec![
            on_screen(plain(1), |_| ()),
            on_screen(plain(2), |_| ()),
        ]));

        let done = refresh_rows(&shown, vec![plain(1), plain(2), plain(3)]);
        assert_eq!(done.inserted, 1);
        assert!(!shown.row_data(2).expect("row 3").has_thumbnail);

        let done = refresh_rows(&shown, vec![plain(1)]);
        assert_eq!(done.removed, 2);
        assert_eq!(shown.row_count(), 1);

        let done = refresh_rows(&shown, Vec::new());
        assert!(done.refilled);
        assert_eq!(shown.row_count(), 0);
    }
}
