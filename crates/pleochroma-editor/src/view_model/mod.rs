//! Plain-Rust view models: the tier table's rows, the inspector's index chips, the
//! cut-order schedule rows, the yield/proportion texts and verdicts, and the
//! validation banner.
//!
//! Each UI maps these structs to its own toolkit's row types
//! (the desktop in a thin adapter over its generated Slint structs).
//!
//! Split by responsibility: [`curve_path`] (tilt curves as SVG path data),
//! [`girdle_reading`] (the girdle thickness at the girdle line, for every girdle figure a
//! person reads), [`live_margin`] (the Angle field's live critical-angle bar),
//! [`ri_hint`] (the geometric refractive-index hint's texts), [`ri_traced`] (the traced
//! range's chip and hover), [`row_format`] (per-tier text/formatting helpers),
//! [`meet_pick_row`] (the tier form's Meet Point row), [`rows`]
//! (the tier-row builders), [`yield_report`] (yield/proportion texts, proportion verdicts,
//! the cut-order rows), [`solved_readout`] (the Preform tab's figures of one solve) and
//! [`solid_status`] (the validation-banner text and the viewport-plane conversion).

pub mod curve_path;
pub mod girdle_reading;
pub mod live_margin;
pub mod meet_pick_row;
pub mod ri_hint;
pub mod ri_traced;
pub mod row_format;
pub mod rows;
pub mod solid_status;
pub mod solved_readout;
pub mod yield_report;

pub use rows::TierSolveState;

#[cfg(test)]
mod tests;

/// Whether a [`TierRow`] stands for a flat tier or a concave one.
///
/// A concave tier lives in `design.concave_tiers`, a separate list from
/// `design.tiers`, so a row's [`TierRow::index`] is only meaningful together with
/// its kind: it addresses the list the kind names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TierRowKind {
    /// A tier of `design.tiers`.
    #[default]
    Flat,
    /// A tier of `design.concave_tiers`.
    Concave,
}

/// The two switches of a tier's orbit reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OrbitState {
    /// The orbit summary should be flagged (`"6/8 orbit"`).
    pub incomplete: bool,
    /// Any occurrence is detached from its orbit.
    pub detached: bool,
}

/// One tier-table row: the values a tier table shows, the Tier form's Angle seed
/// ([`Self::angle_seed`]) and relation banner ([`Self::relation_note`]). The integer fields
/// keep the desktop `EditorTierItem`'s `i32`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TierRow {
    /// The tier's position in `design.tiers`, or in `design.concave_tiers` for a
    /// [`TierRowKind::Concave`] row.
    pub index: i32,
    /// The angle, two decimals (see [`row_format::format_angle_cell`]).
    pub angle_deg: String,
    /// The angle, full precision -- what an inline editor re-seeds from and what
    /// [`Self::angle_seed`] holds for a free tier, so a re-save never rounds a value the
    /// design still holds exactly.
    pub angle_full: String,
    /// What the Tier form's Angle field shows: `=` followed by [`Self::relation_text`]
    /// for a driven tier, else [`Self::angle_full`] (see
    /// [`row_format::tier_form_fields`]); empty for a concave row.
    pub angle_seed: String,
    /// The tier's name.
    pub name: String,
    /// The tier's code in cutting order (`P1`, `G1`, `C1`, `T`, `Culet`, a concave tier's
    /// `P4`; see `pleochroma_cut_core::Design::tier_codes`) -- what the table's code column
    /// and the cutting sheet's label column show. Empty only for a row built by hand.
    pub code: String,
    /// The index list, display-rounded (see [`row_format::format_index_value`]).
    pub indices: String,
    /// The index list, full precision (see [`Self::angle_full`]).
    pub indices_full: String,
    /// `0` meet existing, `1` meet named, `2` scale reference, `3`/`4`/`5` a
    /// depth/girdle-thickness/table-width target (`4` and `5` with a text ending in `%` are a
    /// share of the stone's width), `6` a center point (no text).
    pub constraint_kind: i32,
    /// The constraint's text (names, or a number).
    pub constraint_text: String,
    /// The solved mast, four decimals, or `"-"`/`"?"`.
    pub mast: String,
    /// The mast in millimetres, empty when nothing anchors a real scale.
    pub mast_mm: String,
    /// The mast unrounded.
    pub mast_full: String,
    /// The solve strategy's label (or `"not solved"`/`"blocked"`/...).
    pub strategy: String,
    /// Whether the strategy is an estimate or untrusted.
    pub strategy_is_uncertain: bool,
    /// The solver's per-tier detail sentence.
    pub strategy_detail: String,
    /// Whether this tier is one a missing anchor names.
    pub needs_anchor: bool,
    /// Where the tier stands after the last solve (see [`Self::state_text`]).
    pub solve_state: TierSolveState,
    /// What the source `.asc` said this facet meets, `""` when nothing to adopt.
    pub imported_meet_text: String,
    /// The orbit summary (`"orbit x8"`, `"6/8 orbit"`, ...).
    pub orbit_status: String,
    /// Whether the orbit summary is flagged, and whether an occurrence is detached from the
    /// orbit: the two switches of one orbit reading, kept together so the row stays within the
    /// lint's bound of three plain flags.
    pub orbit: OrbitState,
    /// `"Crown"`/`"Pavilion"`/`"Girdle"`.
    pub block: String,
    /// The critical-angle margin text, `""` when not applicable.
    pub margin_text: String,
    /// `0` safe, `1` marginal, `2` windows, `-1` nothing to show.
    pub risk_level: i32,
    /// The tiers this tier's meet constraint resolved against.
    pub meet_partners_text: String,
    /// Manufacturability findings for this tier, `"; "`-joined.
    pub warning_text: String,
    /// Whether the row is in the multi-selection (patched afterwards, see
    /// [`row_format::apply_multi_selection`]).
    pub multi_selected: bool,
    /// A pending proposal's ghost angle, `""` when none (see
    /// [`rows::apply_proposed_angles`]).
    pub proposed_angle: String,
    /// Flat or concave; decides which design list [`Self::index`] addresses.
    pub kind: TierRowKind,
    /// A concave row's tool line, the four
    /// [`pleochroma_cut_core::design::ConcaveTier::second_line_fields`] columns
    /// joined with two spaces (`"CYL  +10.00°  X = 0.000, ...  D/W = 0.400, plunge"`);
    /// empty for a flat row.
    pub tool_line: String,
    /// The relation that drives this tier's angle, as a cutter reads it (`"C1 - 4"`),
    /// or empty when the angle is free. A non-empty text is what the tier table's link
    /// badge is built from; the inspector's relation banner and the Angle field's seed
    /// are [`Self::relation_note`] and [`Self::angle_seed`].
    pub relation_text: String,
    /// The inspector's relation banner for a driven tier: `Follows a relation. The angle
    /// is now {angle_deg}°.` with [`Self::angle_deg`] (two decimals, the magnitude);
    /// empty when the angle is free or for a concave row.
    pub relation_note: String,
    /// How the design frosts this tier, as the table says it (`"Frosted"`,
    /// `"Frosted: 2 of 8"`), or empty for a polished tier -- what the table's frost mark and
    /// the inspector's Frosted toggle are built from.
    pub frosting_text: String,
}

/// One per-facet chip in the inspector's Tier tab -- see
/// [`row_format::index_chip_items`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IndexChip {
    /// The index-wheel position.
    pub position: f32,
    /// The position's display text.
    pub label: String,
    /// Whether this occurrence is detached from its orbit.
    pub detached: bool,
}

/// One cut-order schedule row -- see [`yield_report::cutting_instructions_rows`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CuttingRow {
    /// The 0-based cutting order.
    pub order_idx: i32,
    /// `1` crown, `-1` pavilion, `0` girdle.
    pub side: i32,
    /// The tier's code in cutting order (`P1`, `G1`, `C1`, `T`), as the printed cutting sheet
    /// writes it.
    pub facet: String,
    /// The angle, two decimals.
    pub angle: String,
    /// The index list as the cutting sheet prints it: dash-joined, zero-padded (`96-08-16`),
    /// `"-"` when empty.
    pub index_val: String,
    /// The indices one by one, each as the cutting sheet prints it (`96`, `08`, `11.50`); empty
    /// for a tier without an index. Joined with `-` they are `index_val`.
    pub index_texts: Vec<String>,
    /// The tier's notes.
    pub notes: String,
    /// The tier's row in the tier table: the flat tiers first, the concave tiers after them (as
    /// `CuttingStep::table_row`).
    pub table_row: usize,
    /// A concave tier's tool line, one string per column (tool, theta, displacement,
    /// details) from
    /// [`pleochroma_cut_core::design::ConcaveTier::second_line_fields`], shown under
    /// the facet line; `None` for a flat tier.
    pub second_line: Option<[String; 4]>,
}
