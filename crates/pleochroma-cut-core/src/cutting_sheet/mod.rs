//! [`crate::design::Design::try_cutting_sheet`]: a design's printable cutting sequence.
//!
//! Raw `.asc` text and catalogue TSV are not meant for a cutter to read at the machine.
//! [`crate::design::Design::try_cutting_sheet`] takes a design and its
//! already-solved masts and returns a [`CuttingSheet`] (or a [`crate::design::SolveMismatch`] when
//! the masts are not one per tier): every tier, in cutting order
//! ([`crate::design::Design::cutting_order`], planar designs included), with its code
//! (`P1`, `G1`, `C1`, `T`), angle, index list, solved mast (cutting depth), and a printable
//! meet instruction. The editor shows [`CuttingSheet::rows`] in a table and hands
//! [`CuttingSheet::to_text`]'s string to Save and Print; that method's doc comment gives the
//! layout.
//!
//! [`crate::design::Design::facet_meets`] is the companion read: which other tiers a given
//! tier's own `MeetConstraint::MeetNamed` resolves to, using the exact same
//! `MeetNameResolver` the solver itself uses (girdle/culet/table synonyms,
//! side-prefix and plural stripping, compound vertex specs all included) --
//! not a naive name match.
//!
//! The Orientation block ([`SheetOrientation`], `orientation.rs`) says how the rough must sit for
//! a stone whose Crystal Axis is set; its lines are part of the header, so the text sheet prints
//! them, and the HTML sheet draws them with a small top and side diagram.
//!
//! [`diff_tiers`] is a positional before/after tier comparison (e.g. a saved snapshot against a
//! design's current state) for a "compare two designs" view.

mod build;
mod diff;
mod orientation;
mod sheet;

#[cfg(test)]
mod tests;

pub use diff::{ConcaveTierDelta, TierDelta, diff_concave_tiers, diff_tiers};
pub use orientation::{
    OPTIC_AXIS_WAVELENGTH_NM, SheetOrientation, SheetRuleCheck, biaxial_axes_text,
    optic_axis_angle_deg, optic_axis_angle_from_indices,
};
pub(crate) use sheet::format_index;
pub use sheet::{
    ConcaveRowInfo, CutSheetRow, CuttingSheet, SHEET_NAME_WIDTH, format_sheet_index,
    format_sheet_index_on_gear, format_sheet_indices, format_sheet_indices_on_gear,
};
