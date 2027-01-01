//! Flat-tier differences as they appear on the two cutting sheets.

use crate::{
    comparison::{DiffStatus, compare_flat},
    solve_policy::usable_geometry,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    CutSheetRow, CuttingSheet, Design, design::TierRef, format_sheet_indices_on_gear,
};

/// Which kind of change a tier row of the sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetChangeTag {
    /// A tier the path adds.
    New,
    /// A tier whose details, solved mast or printed instructions changed, even if it also moved.
    Changed,
    /// A tier that changed position alone.
    Moved,
    /// A tier of the base the path takes away.
    Removed,
}

impl SheetChangeTag {
    /// The label on the sheet change pill.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Changed => "Changed",
            Self::Moved => "Moved",
            Self::Removed => "Removed",
        }
    }
}

/// One row of "What changes on the sheet" (screen C, sheet 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetChangeRowView {
    /// The kind of change shown on the pill.
    pub tag: SheetChangeTag,
    /// The tier's place in the cutting order of its own sheet, from 1.
    pub order: u32,
    /// The tier's code on the sheet: "P4".
    pub code: String,
    /// The tier's name.
    pub name: String,
    /// The tier before: "40.75° 96-16-32", empty for a new tier.
    pub from: String,
    /// The tier after, empty for a removed tier.
    pub to: String,
    /// The meet text the sheet prints for the tier after: "Meet P1, P2", empty for a removed tier.
    pub meets: String,
}

/// `text` with a zero-width space after each hyphen that stands between two digits.
///
/// An index list then wraps there and never inside a number.
#[must_use]
pub fn breakable_indices(text: &str) -> String {
    let mut marked = String::with_capacity(text.len());
    let mut after_digit = false;
    let mut rest = text.chars().peekable();
    while let Some(ch) = rest.next() {
        marked.push(ch);
        if ch == '-' && after_digit && rest.peek().is_some_and(char::is_ascii_digit) {
            marked.push('\u{200b}');
        }
        after_digit = ch.is_ascii_digit();
    }
    marked
}

/// A sheet row's angle and index set as one text: "40.75° 96-16-32".
///
/// Index 0 prints as the tooth count of the design's gear, as the printed sheet does.
fn describe_row(row: &CutSheetRow, gear_teeth: u32) -> String {
    format!(
        "{:.2}\u{b0} {}",
        row.angle_deg,
        format_sheet_indices_on_gear(&row.indices, gear_teeth)
    )
}

/// Index printed rows by flat tier position, keeping their original sheet sequence numbers.
fn flat_rows<'a>(design: &Design, sheet: &'a CuttingSheet) -> Option<Vec<&'a CutSheetRow>> {
    let order = design.cutting_order();
    if order.len() != sheet.rows.len() {
        return None;
    }
    let mut rows = vec![None; design.tiers.len()];
    for (tier, row) in order.into_iter().zip(&sheet.rows) {
        if let TierRef::Flat(index) = tier {
            *rows.get_mut(index)? = Some(row);
        }
    }
    rows.into_iter().collect()
}

/// Show only changes to flat tiers. Even with the same tier fields and mast, an earlier cut
/// can change the printed meet and a different gear can change the printed indices.
///
/// Path rows come first in the path's cutting order, then removals in the base's cutting
/// order. Nothing is shown unless both designs have usable solves and complete sheets.
#[must_use]
pub fn sheet_change_rows(base: &Design, path: &Design) -> Vec<SheetChangeRowView> {
    let (Ok(before), Ok(after)) = (base.solve(), path.solve()) else {
        return Vec::new();
    };
    changes_for_solves(base, &before, path, &after).unwrap_or_default()
}

fn changes_for_solves(
    base: &Design,
    before: &[SolvedTier],
    path: &Design,
    after: &[SolvedTier],
) -> Option<Vec<SheetChangeRowView>> {
    if !usable_geometry(base, before) || !usable_geometry(path, after) {
        return None;
    }
    let base_sheet = base.try_cutting_sheet(before).ok()?;
    let path_sheet = path.try_cutting_sheet(after).ok()?;
    let base_rows = flat_rows(base, &base_sheet)?;
    let path_rows = flat_rows(path, &path_sheet)?;
    let mut rows = Vec::new();
    for comparison in compare_flat(base, Some(before), path, Some(after)) {
        let old = comparison.before_index.map(|i| base_rows[i]);
        let new = comparison.after_index.map(|i| path_rows[i]);
        let from = old.map_or_else(String::new, |r| describe_row(r, base.meta.gear_teeth_abs()));
        let to = new.map_or_else(String::new, |r| describe_row(r, path.meta.gear_teeth_abs()));
        let same_print = from == to
            && old
                .zip(new)
                .is_some_and(|(a, b)| a.meet_instruction == b.meet_instruction);
        let tag = match comparison.status {
            DiffStatus::Added => SheetChangeTag::New,
            DiffStatus::Removed => SheetChangeTag::Removed,
            DiffStatus::Same if same_print => continue,
            DiffStatus::Moved if same_print => SheetChangeTag::Moved,
            DiffStatus::Changed | DiffStatus::Moved | DiffStatus::Same => SheetChangeTag::Changed,
        };
        let row = new.or(old)?;
        rows.push(SheetChangeRowView {
            tag,
            order: u32::try_from(row.sequence).unwrap_or(u32::MAX),
            code: row.code.clone(),
            name: row.name.clone(),
            from,
            to,
            meets: new.map_or_else(String::new, |r| r.meet_instruction.clone()),
        });
    }
    rows.sort_unstable_by_key(|row| (row.tag == SheetChangeTag::Removed, row.order));
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::{SheetChangeTag, changes_for_solves, flat_rows};
    use crate::test_support::{GIRDLE, brilliant_session};
    use pleochroma::geometry::meet_solver::SolveStrategy;

    #[test]
    fn a_different_sizing_mast_counts_even_when_the_instruction_is_unchanged() {
        let session = brilliant_session();
        let design = &session.design;
        let before = design.solve().expect("pinned depths");
        let mut after = before.clone();
        after[GIRDLE].mast += 0.01;
        let old = design.try_cutting_sheet(&before).expect("complete base");
        let new = design.try_cutting_sheet(&after).expect("complete path");
        let sizing = |sheet: &pleochroma_cut_core::CuttingSheet| {
            sheet
                .rows
                .iter()
                .find(|row| row.code == "G1")
                .expect("sizing girdle")
                .meet_instruction
                .clone()
        };
        assert_eq!(sizing(&old), sizing(&new));

        let rows = changes_for_solves(design, &before, design, &after).expect("both usable");
        let row = rows
            .iter()
            .find(|row| row.code == "G1")
            .expect("mast changed");
        assert_eq!(row.tag, SheetChangeTag::Changed);
        assert_eq!(row.from, row.to);
        assert_eq!(row.meets, sizing(&new));
    }

    #[test]
    fn missing_sheet_rows_and_failed_depths_cannot_leak_partial_changes() {
        let session = brilliant_session();
        let design = &session.design;
        let solved = design.solve().expect("pinned depths");
        let mut sheet = design.try_cutting_sheet(&solved).expect("complete sheet");
        sheet.rows.pop();
        assert!(flat_rows(design, &sheet).is_none());

        let mut failed = solved.clone();
        failed[0].strategy = SolveStrategy::Failed;
        assert!(design.try_cutting_sheet(&failed).is_ok());
        let short = &solved[1..];
        assert!(design.try_cutting_sheet(short).is_err());
        for invalid in [short, failed.as_slice()] {
            assert!(changes_for_solves(design, &solved, design, invalid).is_none());
            assert!(changes_for_solves(design, invalid, design, &solved).is_none());
        }
    }
}
