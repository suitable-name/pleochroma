//! The `EditorModel.tiers`/`multi_selected_count` push helpers and the thin
//! adapters from `pleochroma_editor::view_model`'s plain rows/chips to the Slint
//! `EditorTierItem`/`IndexChipItem`. The per-tier formatting itself lives in
//! `pleochroma_editor::view_model::row_format` (shared with the web app).

use crate::{EditorTierItem, IndexChipItem, MainWindow, TierTableEntry, TierTableRowKind};
use pleochroma_editor::view_model::{IndexChip, TierRow, TierRowKind};
use slint::ComponentHandle;

/// A girdle or table row's value text split into its number and its unit.
///
/// For kind 4 or 5 a text that ends in `%` is a share: the result holds the number without
/// the `%` (trimmed) and `true`. Every other kind or text comes back unchanged with `false`.
#[must_use]
pub(in crate::gui::editor) fn split_share(constraint_kind: i32, text: &str) -> (&str, bool) {
    if matches!(constraint_kind, 4 | 5)
        && let Some(number) = text.trim_end().strip_suffix('%')
    {
        return (number.trim(), true);
    }
    (text, false)
}

/// One plain [`TierRow`] as the Slint `EditorTierItem` the tier table renders --
/// a field-for-field copy, except that a share's `%` moves from the value text into
/// `constraint_share`.
pub(in crate::gui::editor) fn tier_item_from_row(row: TierRow) -> EditorTierItem {
    let (number, constraint_share) = split_share(row.constraint_kind, &row.constraint_text);
    let constraint_text = number.to_owned();
    let search_key = tier_search_key(&row, &constraint_text, constraint_share);
    let state_text = row.state_text();
    let needs_look = row.needs_look();
    // A free tier's Angle field seed is `angle_full`, so only a driven tier carries one.
    let relation_seed = if row.relation_text.is_empty() {
        String::new()
    } else {
        row.angle_seed
    };
    EditorTierItem {
        index: row.index,
        angle_deg: row.angle_deg.into(),
        angle_full: row.angle_full.into(),
        name: row.name.into(),
        indices: row.indices.into(),
        indices_full: row.indices_full.into(),
        constraint_kind: row.constraint_kind,
        constraint_text: constraint_text.into(),
        constraint_share,
        mast: row.mast.into(),
        mast_mm: row.mast_mm.into(),
        mast_full: row.mast_full.into(),
        strategy: row.strategy.into(),
        strategy_is_uncertain: row.strategy_is_uncertain,
        strategy_detail: row.strategy_detail.into(),
        needs_anchor: row.needs_anchor,
        imported_meet_text: row.imported_meet_text.into(),
        orbit_status: row.orbit_status.into(),
        orbit_incomplete: row.orbit.incomplete,
        is_detached: row.orbit.detached,
        block: row.block.into(),
        code: row.code.into(),
        margin_text: row.margin_text.into(),
        risk_level: row.risk_level,
        meet_partners_text: row.meet_partners_text.into(),
        warning_text: row.warning_text.into(),
        state_text: state_text.into(),
        needs_look,
        multi_selected: row.multi_selected,
        proposed_angle: row.proposed_angle.into(),
        kind: i32::from(row.kind == TierRowKind::Concave),
        tool_line: row.tool_line.into(),
        relation_text: row.relation_text.into(),
        relation_seed: relation_seed.into(),
        relation_note: row.relation_note.into(),
        frosting_text: row.frosting_text.into(),
        search_key: search_key.into(),
        table_row: 0,
    }
}

/// The heading a block starts the tier table with.
fn block_heading(block: &str) -> &'static str {
    match block {
        "Pavilion" => "PAVILION",
        "Crown" => "CROWN",
        _ => "GIRDLE",
    }
}

/// The rows of the tier table for `rows`: a heading row where the block changes, then the tier.
/// Every row of the table has one height, so the table is a virtualized list; each tier learns its
/// place (`table_row`) here, which the keyboard cursor scrolls to.
#[must_use]
pub(in crate::gui::editor) fn table_entries(rows: &mut [EditorTierItem]) -> Vec<TierTableEntry> {
    let mut entries = Vec::with_capacity(rows.len() + 3);
    let mut previous_block: Option<String> = None;
    // The heading row of the block being filled, its first tier and how many tiers it holds.
    let mut open: Option<(usize, usize)> = None;
    for (position, row) in rows.iter_mut().enumerate() {
        if previous_block.as_deref() != Some(row.block.as_str()) {
            announce_block(
                &mut entries,
                open.take(),
                position,
                previous_block.as_deref(),
            );
            open = Some((entries.len(), position));
            entries.push(TierTableEntry {
                kind: TierTableRowKind::Heading,
                tier: -1,
                heading: block_heading(row.block.as_str()).into(),
                announcement: slint::SharedString::default(),
            });
            previous_block = Some(row.block.to_string());
        }
        row.table_row = i32::try_from(entries.len()).unwrap_or(i32::MAX);
        entries.push(TierTableEntry {
            kind: TierTableRowKind::Tier,
            tier: i32::try_from(position).unwrap_or(i32::MAX),
            heading: slint::SharedString::default(),
            announcement: slint::SharedString::default(),
        });
    }
    announce_block(&mut entries, open, rows.len(), previous_block.as_deref());
    entries
}

/// Writes what a screen reader says for the heading row of a finished block: the block and the
/// steps of the tiers under it ("Pavilion block, tiers 1 to 8"), since Slint has no heading role
/// and the heading must be announced as the heading of the tiers that follow.
fn announce_block(
    entries: &mut [TierTableEntry],
    open: Option<(usize, usize)>,
    end: usize,
    block: Option<&str>,
) {
    let (Some((at, first)), Some(block)) = (open, block) else {
        return;
    };
    entries[at].announcement = block_announcement(block, first, end).into();
}

/// "Pavilion block, tiers 1 to 8", or "Crown block, tier 9" for a block of one tier; `first` and
/// `end` are positions in the table, the steps are one more.
#[must_use]
pub(in crate::gui::editor) fn block_announcement(block: &str, first: usize, end: usize) -> String {
    if end <= first + 1 {
        format!("{block} block, tier {}", first + 1)
    } else {
        format!("{block} block, tiers {} to {end}", first + 1)
    }
}

/// The text the filter box of the tier table matches a row against, built once per row: name,
/// indices, block, strategy, the constraint (with `%` for a share) and the tool line.
#[must_use]
pub(in crate::gui::editor) fn tier_search_key(
    row: &TierRow,
    constraint_text: &str,
    constraint_share: bool,
) -> String {
    format!(
        "{} {} {} {} {constraint_text}{} {}",
        row.name,
        row.indices,
        row.block,
        row.strategy,
        if constraint_share { "%" } else { "" },
        row.tool_line,
    )
}

/// Maps a whole plain row list with [`tier_item_from_row`].
///
/// A concave row's `index` is its position in `design.concave_tiers`, which would
/// collide with a flat tier of the same number in every `item.index ==
/// selected_tier_index` comparison and in the keyboard cursor. The table is flat rows
/// first, then concave ones, so the Slint item carries the row's POSITION instead
/// (flat count plus the concave index) and Rust maps it back with
/// [`concave_tier_index`]. Flat rows are untouched.
pub(in crate::gui::editor) fn tier_items_from_rows(rows: Vec<TierRow>) -> Vec<EditorTierItem> {
    let flat_count = rows
        .iter()
        .filter(|row| row.kind == TierRowKind::Flat)
        .count();
    rows.into_iter()
        .map(|row| {
            let concave_index = row.index;
            let mut item = tier_item_from_row(row);
            if item.kind == 1 {
                item.index = i32::try_from(flat_count)
                    .unwrap_or(i32::MAX)
                    .saturating_add(concave_index);
            }
            item
        })
        .collect()
}

/// The concave tier a table position names: `position` past the flat tiers, within the
/// concave ones. `None` for a flat position, a negative one, or one beyond the table.
/// The inverse of the position [`tier_items_from_rows`] gives a concave row.
#[must_use]
pub(in crate::gui::editor) fn concave_tier_index(
    flat_count: usize,
    concave_count: usize,
    position: i32,
) -> Option<usize> {
    usize::try_from(position)
        .ok()?
        .checked_sub(flat_count)
        .filter(|&index| index < concave_count)
}

/// [`pleochroma_editor::view_model::row_format::index_chip_items`], mapped to the
/// inspector's Slint chips -- see that function for the detached-flag rule.
#[must_use]
pub(in crate::gui::editor) fn index_chip_items(
    indices: &[f64],
    detached: &[f64],
) -> Vec<IndexChipItem> {
    pleochroma_editor::view_model::row_format::index_chip_items(indices, detached)
        .into_iter()
        .map(|chip: IndexChip| IndexChipItem {
            position: chip.position,
            label: chip.label.into(),
            detached: chip.detached,
            // Set by `view::selected_tier_chips`, which knows the design's frosting.
            frosted: false,
        })
        .collect()
}

/// Patches [`EditorTierItem::multi_selected`] onto every row in `rows` from
/// `multi_selected`. The tier-list builders ([`super::rows::tier_items`] and the
/// `tier_items_from_*` family) always set the flag to `false`, so a caller that replaces
/// the whole `editor_tiers` model applies this right after the rebuild. The selection
/// toggle patches the already-pushed model in place instead, so a selection change never
/// triggers a full rebuild.
pub(in crate::gui::editor) fn apply_multi_selection(
    rows: &mut [EditorTierItem],
    multi_selected: &std::collections::BTreeSet<usize>,
) {
    for row in rows {
        row.multi_selected =
            usize::try_from(row.index).is_ok_and(|index| multi_selected.contains(&index));
    }
}

/// Pushes `EditorModel.multi_selected_count`, the tier table's "N selected" header
/// indicator (`editor_tier_table.slint`). Unlike [`apply_multi_selection`] it touches a
/// Slint global, so it must run on the UI thread.
pub(in crate::gui::editor) fn push_multi_selected_count(ui: &MainWindow, count: usize) {
    ui.global::<crate::EditorModel>()
        .set_multi_selected_count(i32::try_from(count).unwrap_or(i32::MAX));
}

/// The row push shared with the other lists (`crate::gui::model_sync::push_rows`): only rows
/// that changed are written, and a changed count adds or removes rows at the end of the same model.
/// The cutting rows, manufacturability warnings and selected tier chips in the view use it too.
pub(in crate::gui::editor) use crate::gui::model_sync::push_rows;

/// How many of `rows` are flat tiers; the concave rows follow them.
fn flat_rows(rows: &[EditorTierItem]) -> i32 {
    let count = rows.iter().filter(|row| row.kind == 0).count();
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// Pushes `rows` into `EditorModel.tiers`. With an unchanged row count the existing model
/// is updated row by row ([`slint::Model::set_row_data`]). Slint rebuilds a `for` loop's
/// row components only when the model itself is replaced, so this keeps keyboard focus
/// in an open inline angle edit. A changed count keeps the model too.
///
/// Invokes `EditorModel.recompute_dirty` itself: nothing in `editor.slint` watches the list.
pub(in crate::gui::editor) fn push_tiers(ui: &MainWindow, mut rows: Vec<EditorTierItem>) {
    let entries = table_entries(&mut rows);
    ui.global::<crate::EditorModel>()
        .set_flat_tier_count(flat_rows(&rows));
    ui.global::<crate::EditorModel>()
        .set_any_tier_detached(rows.iter().any(|row| row.is_detached));
    push_rows(
        &ui.global::<crate::EditorModel>().get_table_rows(),
        entries,
        |model| {
            ui.global::<crate::EditorModel>().set_table_rows(model);
        },
    );
    push_rows(
        &ui.global::<crate::EditorModel>().get_tiers(),
        rows,
        |model| {
            ui.global::<crate::EditorModel>().set_tiers(model);
        },
    );
    ui.global::<crate::EditorModel>().invoke_recompute_dirty();
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::view_model::TierSolveState;

    fn row(kind: TierRowKind, index: i32, name: &str) -> TierRow {
        TierRow {
            index,
            name: name.to_owned(),
            kind,
            tool_line: if kind == TierRowKind::Concave {
                "CYL  +10.00\u{b0}".to_owned()
            } else {
                String::new()
            },
            ..TierRow::default()
        }
    }

    #[test]
    fn a_concave_row_carries_its_table_position_so_it_never_collides_with_a_flat_tier() {
        let rows = vec![
            row(TierRowKind::Flat, 0, "P1"),
            row(TierRowKind::Flat, 1, "C1"),
            row(TierRowKind::Concave, 0, "Groove"),
            row(TierRowKind::Concave, 1, "Dimple"),
        ];
        let items = tier_items_from_rows(rows);
        let positions: Vec<i32> = items.iter().map(|item| item.index).collect();
        assert_eq!(positions, [0, 1, 2, 3], "one position per table row");
        let kinds: Vec<i32> = items.iter().map(|item| item.kind).collect();
        assert_eq!(kinds, [0, 0, 1, 1]);
        assert_eq!(items[2].tool_line.as_str(), "CYL  +10.00\u{b0}");
        assert_eq!(items[0].tool_line.as_str(), "");
    }

    /// The state mark gets the sentence and the look of the row's state.
    #[test]
    fn a_row_carries_its_sentence_to_the_table() {
        let mut failed = row(TierRowKind::Flat, 0, "P1");
        failed.solve_state = TierSolveState::Failed;
        failed.strategy_detail = "no corner".to_owned();
        let mut solved = row(TierRowKind::Flat, 1, "C1");
        solved.solve_state = TierSolveState::Solved;
        let items = tier_items_from_rows(vec![failed, solved]);
        assert_eq!(
            items[0].state_text.as_str(),
            "The solver could not place this tier: no corner."
        );
        assert!(items[0].needs_look);
        assert_eq!(items[1].state_text.as_str(), "Solved");
        assert!(!items[1].needs_look);
    }

    /// The table's code column reads `EditorTierItem::code`, for flat and concave rows alike.
    #[test]
    fn a_rows_code_reaches_the_table_item() {
        let mut flat = row(TierRowKind::Flat, 0, "Pavilion Main");
        flat.code = "P1".to_owned();
        let mut concave = row(TierRowKind::Concave, 0, "Groove");
        concave.code = "P3".to_owned();
        let items = tier_items_from_rows(vec![flat, concave]);
        assert_eq!(items[0].code.as_str(), "P1");
        assert_eq!(items[1].code.as_str(), "P3");
    }

    /// A share's `%` leaves the text and sets the flag, for girdle and table rows only.
    #[test]
    fn a_girdle_or_table_share_splits_into_number_and_flag() {
        assert_eq!(split_share(4, "2%"), ("2", true));
        assert_eq!(split_share(5, "55 %"), ("55", true));
        assert_eq!(split_share(4, "0.14"), ("0.14", false));
        assert_eq!(split_share(3, "2%"), ("2%", false));
        assert_eq!(split_share(6, ""), ("", false));
        let mut share_row = row(TierRowKind::Flat, 0, "G1");
        share_row.constraint_kind = 4;
        share_row.constraint_text = "2.5%".to_owned();
        let item = tier_item_from_row(share_row);
        assert_eq!(item.constraint_text.as_str(), "2.5");
        assert!(item.constraint_share);
    }

    /// The tier table is a list of equal rows: a heading row where the block changes, and each
    /// tier knows the row it sits in (the keyboard cursor scrolls to it).
    #[test]
    fn the_table_has_a_heading_row_per_block_and_every_tier_knows_its_row() {
        let mut rows = Vec::new();
        for (index, block) in ["Pavilion", "Pavilion", "Girdle", "Crown", "Crown"]
            .into_iter()
            .enumerate()
        {
            let mut tier = row(TierRowKind::Flat, i32::try_from(index).unwrap_or(0), "T");
            tier.block = block.to_owned();
            rows.push(tier);
        }
        let mut items = tier_items_from_rows(rows);
        let entries = table_entries(&mut items);
        let kinds: Vec<(bool, i32)> = entries
            .iter()
            .map(|entry| (entry.kind == TierTableRowKind::Heading, entry.tier))
            .collect();
        assert_eq!(
            kinds,
            [
                (true, -1),
                (false, 0),
                (false, 1),
                (true, -1),
                (false, 2),
                (true, -1),
                (false, 3),
                (false, 4)
            ]
        );
        let places: Vec<i32> = items.iter().map(|item| item.table_row).collect();
        assert_eq!(places, [1, 2, 4, 6, 7]);
        assert_eq!(entries[0].heading.as_str(), "PAVILION");
        assert_eq!(entries[5].heading.as_str(), "CROWN");
    }

    /// A block's heading row is announced as the heading of the tiers that follow it (the block
    /// and their steps), and a tier row announces nothing of its own.
    #[test]
    fn a_heading_row_announces_the_tiers_that_follow_it() {
        let mut rows = Vec::new();
        for (index, block) in ["Pavilion", "Pavilion", "Girdle", "Crown", "Crown"]
            .into_iter()
            .enumerate()
        {
            let mut tier = row(TierRowKind::Flat, i32::try_from(index).unwrap_or(0), "T");
            tier.block = block.to_owned();
            rows.push(tier);
        }
        let mut items = tier_items_from_rows(rows);
        let entries = table_entries(&mut items);
        assert_eq!(
            entries[0].announcement.as_str(),
            "Pavilion block, tiers 1 to 2"
        );
        assert_eq!(entries[3].announcement.as_str(), "Girdle block, tier 3");
        assert_eq!(
            entries[5].announcement.as_str(),
            "Crown block, tiers 4 to 5"
        );
        assert_eq!(entries[1].announcement.as_str(), "");
    }

    /// The row carries its filter text, so a filter matches rows by name, block, constraint
    /// (with its `%`) and tool line.
    #[test]
    fn a_row_carries_its_filter_search_key() {
        let mut share_row = row(TierRowKind::Flat, 0, "G1");
        share_row.name = "Girdle".to_owned();
        share_row.constraint_kind = 4;
        share_row.constraint_text = "2.5%".to_owned();
        share_row.tool_line = "tool 3".to_owned();
        let key = tier_item_from_row(share_row.clone()).search_key.to_string();
        assert_eq!(
            key,
            format!(
                "{} {} {} {} 2.5% tool 3",
                share_row.name, share_row.indices, share_row.block, share_row.strategy
            )
        );
    }

    #[test]
    fn a_planar_row_list_maps_exactly_as_before() {
        let rows = vec![
            row(TierRowKind::Flat, 0, "P1"),
            row(TierRowKind::Flat, 1, "C1"),
        ];
        let items = tier_items_from_rows(rows);
        assert_eq!(
            items.iter().map(|item| item.index).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(items.iter().all(|item| item.kind == 0));
    }

    #[test]
    fn the_flat_count_follows_the_table() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<crate::EditorModel>();
            let two = || {
                vec![
                    row(TierRowKind::Flat, 0, "P1"),
                    row(TierRowKind::Flat, 1, "C1"),
                ]
            };
            let mut three = two();
            three.push(row(TierRowKind::Concave, 0, "Groove"));

            assert_eq!(flat_rows(&[]), 0);
            assert_eq!(flat_rows(&tier_items_from_rows(two())), 2);
            let items = tier_items_from_rows(three);
            assert_eq!(flat_rows(&items), 2);

            push_tiers(&ui, items);
            assert_eq!(editor.get_flat_tier_count(), 2);
            for (selected, flat) in [(1, true), (2, false), (-1, false)] {
                editor.set_selected_tier_index(selected);
                let state = crate::gui::commands::capture(&ui);
                assert_eq!(
                    state.has(pleochroma_editor::commands::state::Fact::FlatTierSelected),
                    flat,
                    "row {selected}"
                );
            }
        });
    }

    /// The fact the Simple interface's note reads, also when the rows change in place.
    #[test]
    fn the_push_says_whether_a_tier_is_detached() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<crate::EditorModel>();
            let items = |count: i32, detached: Option<i32>| -> Vec<EditorTierItem> {
                (0..count)
                    .map(|index| {
                        let mut item = tier_item_from_row(row(TierRowKind::Flat, index, "P1"));
                        item.is_detached = detached == Some(index);
                        item
                    })
                    .collect()
            };

            push_tiers(&ui, items(3, None));
            assert!(!editor.get_any_tier_detached());
            let held = editor.get_tiers();
            push_tiers(&ui, items(3, Some(1)));
            assert!(editor.get_any_tier_detached());
            assert_eq!(editor.get_tiers(), held);
            push_tiers(&ui, items(3, None));
            assert!(!editor.get_any_tier_detached());
            assert_eq!(editor.get_tiers(), held);
            push_tiers(&ui, items(0, None));
            assert!(!editor.get_any_tier_detached());
            push_tiers(&ui, items(4, Some(3)));
            assert!(editor.get_any_tier_detached());
        });
    }

    #[test]
    fn a_position_past_the_flat_tiers_names_the_concave_tier_and_nothing_else_does() {
        // Two flat tiers, two concave ones: positions 2 and 3 are the concave tiers.
        assert_eq!(concave_tier_index(2, 2, 2), Some(0));
        assert_eq!(concave_tier_index(2, 2, 3), Some(1));
        assert_eq!(concave_tier_index(2, 2, 1), None, "a flat position");
        assert_eq!(concave_tier_index(2, 2, 4), None, "beyond the table");
        assert_eq!(concave_tier_index(2, 2, -1), None, "no selection");
        assert_eq!(
            concave_tier_index(2, 0, 2),
            None,
            "a planar design has none"
        );
    }
}

#[cfg(test)]
mod push_tests {
    use std::{cell::Cell, rc::Rc};

    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use slint::{ComponentHandle, Model};

    use super::push_tiers;
    use crate::{EditorModel, EditorTierItem, MainWindow};

    fn tiers(count: i32) -> Vec<EditorTierItem> {
        (0..count).map(|index| EditorTierItem {
            index,
            name: format!("T{index}").into(),
            ..EditorTierItem::default()
        }).collect()
    }

    #[test]
    fn the_unsaved_mark_is_worked_out_with_every_push_of_the_tiers() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<EditorModel>();
            pump(0);

            let calls = Rc::new(Cell::new(0_usize));
            let recorded = Rc::clone(&calls);
            editor.on_recompute_dirty(move || recorded.set(recorded.get() + 1));

            push_tiers(&ui, tiers(2));
            pump(0);
            let held_tiers = editor.get_tiers();
            let held_table = editor.get_table_rows();
            assert_eq!(held_tiers.row_count(), 2);
            assert_eq!(calls.get(), 1);

            for (pushed, expected) in [(2, 2), (3, 3), (0, 0)] {
                push_tiers(&ui, tiers(pushed));
                pump(0);
                assert_eq!(editor.get_tiers(), held_tiers);
                assert_eq!(editor.get_table_rows(), held_table);
                assert_eq!(editor.get_tiers().row_count(), expected);
            }
            assert_eq!(calls.get(), 4);
        });
    }
}
