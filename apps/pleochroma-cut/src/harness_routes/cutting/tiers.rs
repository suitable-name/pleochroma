//! The tier list: selecting a row, ticking two tiers in Select mode and deleting them.

use crate::{
    EditorModel, MainWindow,
    harness_routes::{
        control::Control,
        operator::{Operator, Pause},
        scroll::{self, Area},
    },
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The component of the tier table.
const TABLE: &str = "EditorTierTable";
/// The component of the bar above the table.
const BAR: &str = "TierTableToolbar";

/// The row of the tier called `name`.
///
/// # Errors
///
/// No tier has that name.
pub(super) fn row_of(ui: &MainWindow, name: &str) -> Result<i32, String> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .find(|row| row.name.trim().eq_ignore_ascii_case(name.trim()))
        .map(|row| row.index)
        .ok_or_else(|| format!("tier {name:?} is not in the tier table"))
}

/// The rows ticked in the table.
fn ticked_rows(ui: &MainWindow) -> Vec<i32> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.multi_selected)
        .map(|row| row.index)
        .collect()
}

/// Brings up the tier table: the Design place and, when the table is not there, the side
/// panel's Tiers tab; a collapsed table is opened.
fn show_table(op: &mut dyn Operator) -> Result<(), String> {
    op.design_place()?;
    let tab = Control::named("Tiers").role(AccessibleRole::RadioButton);
    if !op.shows(Control::component(TABLE)) && op.shows(tab) {
        op.press(tab)?;
    }
    if op.ui().global::<EditorModel>().get_tier_table_collapsed() {
        op.press(Control::starting("TIERS ("))?;
    }
    Ok(())
}

/// Turns the tier list until row `row` is in view.
fn reveal(op: &mut dyn Operator, row: i32) -> Result<(), String> {
    show_table(op)?;
    let label = format!("Tier {}, ", row + 1);
    let control = Control::starting(&label)
        .role(AccessibleRole::ListItem)
        .inside_component(TABLE);
    scroll::reveal(op, control, Area::FirstIn(TABLE)).map(|_| ())
}

/// Clicks the name of tier row `row` and requires it to be selected.
pub(super) fn select_row(op: &mut dyn Operator, row: i32) -> Result<(), String> {
    reveal(op, row)?;
    let detail = format!("Tier {} detail:", row + 1);
    let name = Control::starting(&detail)
        .role(AccessibleRole::Text)
        .inside_component(TABLE);
    let at = op
        .rect(name)
        .ok_or_else(|| format!("the name of tier row {} is not on screen", row + 1))?
        .center();
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let selected_before = editor.get_selected_tier_index() == row;
    op.click_at(None, at)?;
    let limit = op.timeout();
    if op.wait(limit, &mut || editor.get_selected_tier_index() == row) {
        if !selected_before {
            op.credit("EditorModel.selected_tier_changed");
        }
        Ok(())
    } else {
        Err(format!(
            "clicking tier row {} left row {} selected",
            row + 1,
            editor.get_selected_tier_index() + 1
        ))
    }
}

/// Clicks the row of a tier that is not selected: Pavilion Main where it can be, else a crown
/// tier with indices, else any other.
///
/// # Errors
///
/// The table has no other row, or the click did not select it.
pub fn select_unselected_row(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let selected = editor.get_selected_tier_index();
    let rows: Vec<_> = editor
        .get_tiers()
        .iter()
        .filter(|row| row.index != selected)
        .collect();
    let row = rows
        .iter()
        .find(|row| row.name.as_str() == "Pavilion Main")
        .or_else(|| {
            rows.iter().find(|row| {
                row.block.as_str() == "Crown" && !row.indices_full.as_str().trim().is_empty()
            })
        })
        .or_else(|| rows.first())
        .ok_or("the tier table has no other row to select")?;
    select_row(op, row.index)
}

/// Requires exactly the tiers `first` and `second` to be ticked.
///
/// # Errors
///
/// The ticks are not those two tiers.
pub fn require_ticked_pair(ui: &MainWindow, [first, second]: [&str; 2]) -> Result<(), String> {
    let rows = [row_of(ui, first)?, row_of(ui, second)?];
    let ticked = ticked_rows(ui);
    let count = ui.global::<EditorModel>().get_multi_selected_count();
    if rows[0] != rows[1]
        && count == 2
        && ticked.len() == 2
        && rows.iter().all(|row| ticked.contains(row))
    {
        Ok(())
    } else {
        Err(format!(
            "expected only {first:?} and {second:?} ticked, found rows {ticked:?}"
        ))
    }
}

/// The tick box of tier row `row`.
fn tick_label(row: i32) -> String {
    format!("Add Tier {} to the selection", row + 1)
}

/// Presses the tick box of row `row` and requires the count of ticked tiers to move by `delta`.
fn toggle(op: &mut dyn Operator, row: i32, delta: i32) -> Result<(), String> {
    reveal(op, row)?;
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let before = editor.get_multi_selected_count();
    let label = tick_label(row);
    op.press(
        Control::named(&label)
            .role(AccessibleRole::Checkbox)
            .inside_component(TABLE),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        editor.get_multi_selected_count() == before + delta
    }) {
        op.credit("EditorModel.toggle_multi_select");
        Ok(())
    } else {
        Err(format!("the tick box of row {} did not toggle", row + 1))
    }
}

/// Ticks exactly the two tiers named, through the tick boxes of Select mode. Ticks already
/// there are taken off first, so the ticking happens even when the pair was ticked before.
///
/// # Errors
///
/// A tier is missing, Select mode does not open, or a tick box does not toggle.
pub fn tick_pair(op: &mut dyn Operator, pair: [&str; 2]) -> Result<(), String> {
    let ui = op.ui();
    let rows = [row_of(&ui, pair[0])?, row_of(&ui, pair[1])?];
    if rows[0] == rows[1] {
        return Err("Select needs two different rows".to_owned());
    }
    let previous = ticked_rows(&ui);
    reveal(op, rows[0])?;
    let label = tick_label(rows[0]);
    let first_box = Control::named(&label)
        .role(AccessibleRole::Checkbox)
        .inside_component(TABLE);
    if !op.shows(first_box) {
        op.press(
            Control::named("Tier Table Menu")
                .role(AccessibleRole::Button)
                .inside_component(BAR),
        )?;
        op.pause(Pause::Menu)?;
        op.press(Control::named("Select").inside_component("KitMenu"))?;
    }
    for row in previous {
        toggle(op, row, -1)?;
    }
    for row in rows {
        toggle(op, row, 1)?;
    }
    require_ticked_pair(&ui, pair)
}

/// Ticks the pair unless it is exactly what is ticked already.
fn keep_pair_ticked(op: &mut dyn Operator, pair: [&str; 2]) -> Result<(), String> {
    if require_ticked_pair(&op.ui(), pair).is_ok() {
        Ok(())
    } else {
        tick_pair(op, pair)
    }
}

/// Presses Delete in the bar above the table and requires the ticked pair to be gone.
///
/// # Errors
///
/// The pair cannot be ticked, or Delete leaves one of the two.
pub fn delete_ticked_pair(op: &mut dyn Operator, pair: [&str; 2]) -> Result<(), String> {
    keep_pair_ticked(op, pair)?;
    op.press(
        Control::named("Delete")
            .role(AccessibleRole::Button)
            .inside_component(BAR),
    )?;
    let ui = op.ui();
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        pair.iter().all(|name| row_of(&ui, name).is_err())
    }) {
        op.credit("EditorModel.remove_multi_selected");
        Ok(())
    } else {
        Err(format!("Delete did not remove {pair:?}"))
    }
}
