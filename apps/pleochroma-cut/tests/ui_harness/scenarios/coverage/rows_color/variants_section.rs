//! Direct-invoke coverage for the material editor's Color Variants section.

use super::super::common::at;
use super::{Invoke, Row, Setup, toast_error};
use crate::support;
use pleochroma_cut::{ColorVariantRow, ColorVariantsModel, MainWindow, harness_support};
use slint::{ComponentHandle, Model, SharedString};
use std::time::Duration;

/// How long a read or a write of the section is waited for.
const SOON: Duration = Duration::from_secs(15);

/// Waits until the section has read the list and no write is under way.
fn settled(colors: &ColorVariantsModel<'_>) -> Result<(), String> {
    support::reach("the variants section is at rest", SOON, || {
        !colors.get_reading() && !colors.get_saving()
    })
}

/// The key of the row at `place`.
fn key_at(colors: &ColorVariantsModel<'_>, place: usize) -> Result<SharedString, String> {
    colors
        .get_rows()
        .row_data(place)
        .map(|row| row.key)
        .ok_or_else(|| format!("no row {place}"))
}

fn duplicated(colors: &ColorVariantsModel<'_>, key: SharedString) -> Result<(), String> {
    colors.invoke_duplicate_requested(key);
    settled(colors)
}

/// Whether the rename was stored.
fn renamed(
    colors: &ColorVariantsModel<'_>,
    key: SharedString,
    token: SharedString,
    name: &str,
) -> Result<bool, String> {
    let before = colors.get_edits_done();
    colors.invoke_rename_requested(key, token, name.into());
    settled(colors)?;
    Ok(colors.get_edits_done() != before)
}

/// Whether the delete was stored.
fn deleted(
    colors: &ColorVariantsModel<'_>,
    key: SharedString,
    token: SharedString,
) -> Result<bool, String> {
    let before = colors.get_edits_done();
    colors.invoke_delete_requested(key, token);
    settled(colors)?;
    Ok(colors.get_edits_done() != before)
}

/// The section opened on `Sapphire`.
fn open_section(ui: &MainWindow) -> Result<ColorVariantsModel<'_>, String> {
    let colors = ui.global::<ColorVariantsModel>();
    colors.invoke_opened("Sapphire".into());
    settled(&colors)?;
    let place = usize::try_from(colors.get_material_index()).unwrap_or(0);
    if colors
        .get_materials()
        .row_data(place)
        .is_none_or(|name| name.as_str() != "Sapphire")
    {
        return Err("the section did not open on Sapphire".to_owned());
    }
    Ok(colors)
}

/// Renames the saved variant `label` of Sapphire in the material editor's section.
///
/// # Errors
///
/// The section did not open, it lists no saved row or two with that label, or the rename was
/// refused (with the message on screen).
pub(in crate::scenarios::coverage) fn rename_saved(
    ui: &MainWindow,
    label: &str,
    to: &str,
) -> Result<(), String> {
    let colors = open_section(ui)?;
    let rows = colors.get_rows();
    let mut found = rows
        .iter()
        .filter(|row| !row.edit_token.is_empty() && row.label.as_str() == label);
    let (Some(row), None) = (found.next(), found.next()) else {
        return Err(format!("the section does not list exactly one saved {label:?}"));
    };
    let mark = harness_support::message_mark();
    if renamed(&colors, row.key, row.edit_token, to)? {
        return Ok(());
    }
    Err(toast_error(mark).unwrap_or_else(|| colors.get_note().to_string()))
}

/// The section lists the material combo, and Sapphire's rows: its own color first (not a saved
/// row), then its variants.
fn variants_opened(ui: &MainWindow) -> Result<(), String> {
    let colors = open_section(ui)?;
    let rows = colors.get_rows();
    if rows.row_count() < 2 {
        return Err(format!(
            "Sapphire lists {} row(s): expected its own color and at least one variant",
            rows.row_count()
        ));
    }
    if rows.row_data(0).is_some_and(|row| !row.edit_token.is_empty()) {
        return Err("the Material Default row is marked as saved".to_owned());
    }
    Ok(())
}

/// Another material in the combo lists its rows; a place past the combo changes nothing.
fn variants_material_selected(ui: &MainWindow) -> Result<(), String> {
    let colors = open_section(ui)?;
    let diamond = colors
        .get_materials()
        .iter()
        .position(|name| name.as_str().eq_ignore_ascii_case("Diamond"))
        .ok_or("the section's material combo has no diamond")?;
    colors.set_material_index(at(diamond));
    colors.invoke_material_selected(at(diamond));
    settled(&colors)?;
    let rows = colors.get_rows();
    if rows.row_count() == 0 || rows.row_data(0).is_some_and(|row| !row.edit_token.is_empty()) {
        return Err("Diamond does not list its own color first".to_owned());
    }
    let count = rows.row_count();
    colors.invoke_material_selected(9999);
    settled(&colors)?;
    if colors.get_rows().row_count() == count {
        Ok(())
    } else {
        Err("a material place past the combo changed the rows".to_owned())
    }
}

/// Duplicating the first row saves an editable copy: one more row, marked as saved. An unknown
/// key changes nothing.
fn variants_duplicate(ui: &MainWindow) -> Result<(), String> {
    let colors = open_section(ui)?;
    let before = colors.get_rows().row_count();
    let mark = harness_support::message_mark();
    duplicated(&colors, key_at(&colors, 0)?)?;
    let rows = colors.get_rows();
    if rows.row_count() != before + 1 {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!(
            "Duplicate left {} row(s) after {before} ({toast})",
            rows.row_count()
        ));
    }
    if rows
        .row_data(before)
        .is_none_or(|row| row.edit_token.is_empty())
    {
        return Err("the copy is not listed as a saved variant".to_owned());
    }
    duplicated(&colors, "user.unknown".into())?;
    if colors.get_rows().row_count() == before + 1 {
        Ok(())
    } else {
        Err("an unknown key was duplicated".to_owned())
    }
}

/// A saved copy takes a new name; a built-in row is refused.
///
/// The saved rows are listed by label (the vault sorts them), so the renamed copy moves to where
/// its new name sorts. The vault may hold saved copies of earlier rows too, so the check counts
/// the rows that carry the new name instead of reading one place.
fn variants_rename(ui: &MainWindow) -> Result<(), String> {
    const NEW_NAME: &str = "Harness Renamed";
    let colors = open_section(ui)?;
    let named = |colors: &ColorVariantsModel<'_>| {
        colors
            .get_rows()
            .iter()
            .filter(|row| !row.edit_token.is_empty() && row.label.as_str() == NEW_NAME)
            .count()
    };
    let before = colors.get_rows().row_count();
    duplicated(&colors, key_at(&colors, 0)?)?;
    let mark = harness_support::message_mark();
    let built_in = colors.get_rows().row_data(0).ok_or("no built-in color")?;
    if renamed(&colors, built_in.key, built_in.edit_token, "Not Allowed")? {
        return Err("a built-in row was renamed".to_owned());
    }
    let rows = colors.get_rows().row_count();
    if rows != before + 1 {
        return Err(format!(
            "Duplicate left {rows} row(s) after {before}, so there is no saved copy to rename"
        ));
    }
    let carrying = named(&colors);
    // The last row is a saved one (the built-in rows come first); which copy it is does not matter.
    let copy = colors.get_rows().row_data(before).ok_or("no saved copy")?;
    if !renamed(&colors, copy.key, copy.edit_token, NEW_NAME)? {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!("the saved copy was not renamed ({toast})"));
    }
    let now = named(&colors);
    if now != carrying + 1 || colors.get_rows().row_count() != rows {
        return Err(format!(
            "after the rename {now} saved row(s) read '{NEW_NAME}' (were {carrying}) of {} row(s)",
            colors.get_rows().row_count()
        ));
    }
    shifted_rename(&colors)
}

/// A saved copy is deleted (one row fewer); a built-in row is not.
fn variants_delete(ui: &MainWindow) -> Result<(), String> {
    let colors = open_section(ui)?;
    let before = colors.get_rows().row_count();
    duplicated(&colors, key_at(&colors, 0)?)?;
    let built_in = colors.get_rows().row_data(0).ok_or("no built-in color")?;
    let removed = deleted(&colors, built_in.key, built_in.edit_token)?;
    if removed || colors.get_rows().row_count() != before + 1 {
        return Err("Delete on a built-in row changed the rows".to_owned());
    }
    let copy = colors.get_rows().row_data(before).ok_or("no saved copy")?;
    let removed = deleted(&colors, copy.key.clone(), copy.edit_token.clone())?;
    if !removed || colors.get_rows().row_count() != before {
        return Err(format!(
            "Delete on the saved copy left {} row(s) of {before}",
            colors.get_rows().row_count()
        ));
    }
    reject_stale_delete(&colors, &copy)?;
    shifted_delete(&colors)
}

/// Create a saved color with a specific label without assuming where the copy sorts.
fn named_copy(
    colors: &ColorVariantsModel<'_>,
    label: &str,
) -> Result<ColorVariantRow, String> {
    let mark = harness_support::message_mark();
    let keys: std::collections::HashSet<_> = colors
        .get_rows()
        .iter()
        .map(|row| row.key.to_string())
        .collect();
    duplicated(colors, key_at(colors, 0)?)?;
    let copy = colors
        .get_rows()
        .iter()
        .find(|row| !row.edit_token.is_empty() && !keys.contains(row.key.as_str()))
        .ok_or("duplicate did not create an identifiable saved color")?;
    if !renamed(colors, copy.key.clone(), copy.edit_token.clone(), label)? {
        return Err(toast_error(mark).unwrap_or_else(|| format!("could not name the copy {label}")));
    }
    row_with_key(colors, &copy).map(|(_, row)| row)
}

fn row_with_key(
    colors: &ColorVariantsModel<'_>,
    wanted: &ColorVariantRow,
) -> Result<(usize, ColorVariantRow), String> {
    colors
        .get_rows()
        .iter()
        .enumerate()
        .find(|(_, row)| row.key == wanted.key)
        .ok_or_else(|| format!("the color '{}' is missing", wanted.label))
}

/// Duplicate A while C is the pending target. B moves to C's old row index.
fn shift_three(
    colors: &ColorVariantsModel<'_>,
    a: &ColorVariantRow,
    b: &ColorVariantRow,
    c: &ColorVariantRow,
) -> Result<(), String> {
    let (old_c_index, _) = row_with_key(colors, c)?;
    duplicated(colors, a.key.clone())?;
    let (b_index, _) = row_with_key(colors, b)?;
    let (new_c_index, updated_c) = row_with_key(colors, c)?;
    if b_index != old_c_index || new_c_index == old_c_index || updated_c.edit_token != c.edit_token
    {
        return Err(
            "Duplicate did not move B into C's old index with C's revision unchanged".into(),
        );
    }
    Ok(())
}

fn shifted_rename(colors: &ColorVariantsModel<'_>) -> Result<(), String> {
    let a = named_copy(colors, "Harness Rename A")?;
    let b = named_copy(colors, "Harness Rename B")?;
    let c = named_copy(colors, "Harness Rename C")?;
    shift_three(colors, &a, &b, &c)?;
    let mark = harness_support::message_mark();
    if !renamed(
        colors,
        c.key.clone(),
        c.edit_token.clone(),
        "Harness Rename 0",
    )? {
        return Err(toast_error(mark).unwrap_or_else(|| "could not rename the original C".to_owned()));
    }
    let (b_index, updated_b) = row_with_key(colors, &b)?;
    let (c_index, updated_c) = row_with_key(colors, &c)?;
    if updated_c.label != "Harness Rename 0" || c_index >= b_index || updated_b.label != b.label {
        return Err("Rename did not sort the original C before the unchanged B".into());
    }
    let mark = harness_support::message_mark();
    if renamed(colors, c.key, c.edit_token, "Stale Rename")? || toast_error(mark).is_none()
    {
        return Err("the previous revision of C was not visibly refused".into());
    }
    Ok(())
}

fn reject_stale_delete(
    colors: &ColorVariantsModel<'_>,
    row: &ColorVariantRow,
) -> Result<(), String> {
    let mark = harness_support::message_mark();
    if deleted(colors, row.key.clone(), row.edit_token.clone())? || toast_error(mark).is_none()
    {
        return Err("a stale deletion was not visibly refused".into());
    }
    Ok(())
}

fn shifted_delete(colors: &ColorVariantsModel<'_>) -> Result<(), String> {
    let a = named_copy(colors, "Harness Delete A")?;
    let b = named_copy(colors, "Harness Delete B")?;
    let c = named_copy(colors, "Harness Delete C")?;
    shift_three(colors, &a, &b, &c)?;
    let mark = harness_support::message_mark();
    if !deleted(colors, c.key.clone(), c.edit_token.clone())? {
        return Err(toast_error(mark).unwrap_or_else(|| "could not delete the original C".to_owned()));
    }
    if row_with_key(colors, &c).is_ok() || row_with_key(colors, &b)?.1.label != b.label {
        return Err("Delete did not remove the original C while leaving B alone".into());
    }

    let materials = colors.get_materials();
    let diamond = materials
        .iter()
        .position(|name| name.as_str() == "Diamond")
        .ok_or("no diamond")?;
    let sapphire = materials
        .iter()
        .position(|name| name.as_str() == "Sapphire")
        .ok_or("no sapphire")?;
    colors.invoke_material_selected(at(diamond));
    settled(colors)?;
    reject_stale_delete(colors, &b)?;
    colors.invoke_material_selected(at(sapphire));
    settled(colors)?;
    reject_stale_delete(colors, &b)?;
    if row_with_key(colors, &b)?.1.label != b.label {
        return Err("the material change lost the original B".into());
    }
    Ok(())
}

/// The rows that leave the design alone: the section's callbacks.
pub(super) const COLOR_VARIANTS_SECTION: &[Row] = checked_rows!(Editor, false;
    ColorVariantsModel.opened => variants_opened;
    ColorVariantsModel.material_selected => variants_material_selected;
    ColorVariantsModel.duplicate_requested => variants_duplicate;
    ColorVariantsModel.rename_requested => variants_rename;
    ColorVariantsModel.delete_requested => variants_delete;
);
