//! The manufacturability findings behind the tier rows: each finding attributed to the flat
//! tier, the concave tier or the design it is about, and grouped per row.

use super::without_tool_checks;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use std::collections::BTreeMap;

/// [`manufacturability_warnings_tagged`]'s findings split by what they are about:
/// flat tier rows, concave tier rows (each grouped and `"; "`-joined like
/// [`warning_text_by_tier`]), and nothing for the design-wide findings (tool
/// overlaps, slivers, the export notice), which belong to the banner, not a row.
/// One manufacturability pass feeds both, since its mesh checks are the costly part.
pub(super) struct TierWarnings {
    pub(super) flat: BTreeMap<usize, String>,
    pub(super) concave: BTreeMap<usize, String>,
}

impl TierWarnings {
    pub(super) fn of(design: &Design, solved: Option<&[SolvedTier]>) -> Self {
        Self::from_findings(tagged_findings(design, solved))
    }

    /// The same split for findings already computed. `Some` is a full pass a worker ran
    /// against `design` and `solved`, with no `(pre-solve)` tag. `None` runs the pass inline
    /// for a design without concave tools, where its mesh checks are cheap; for one with
    /// tools it runs only the mast-free checks, tagged.
    pub(super) fn from_precomputed(
        design: &Design,
        solved: &[SolvedTier],
        precomputed: Option<&[ManufacturabilityWarning]>,
    ) -> Self {
        precomputed.map_or_else(
            || Self::of(design, without_tool_checks(design, solved)),
            |warnings| Self::from_findings(findings_of(warnings)),
        )
    }

    fn from_findings(findings: Vec<Finding>) -> Self {
        let (mut flat, mut concave) = (Vec::new(), Vec::new());
        for finding in findings {
            match finding.target {
                WarningTarget::Flat(index) => flat.push((index, finding.text)),
                WarningTarget::Concave(index) => concave.push((index, finding.text)),
                WarningTarget::Design => {}
            }
        }
        Self {
            flat: warning_text_by_tier(&flat),
            concave: warning_text_by_tier(&concave),
        }
    }
}

/// What a manufacturability finding is about, for attributing it to a row.
enum WarningTarget {
    /// A flat tier, by position in `design.tiers`.
    Flat(usize),
    /// A concave tier, by position in `design.concave_tiers`.
    Concave(usize),
    /// The design as a whole (tool overlaps, slivers, the export notice): no row.
    Design,
}

/// One manufacturability finding, attributed.
struct Finding {
    target: WarningTarget,
    text: String,
    /// How many real facets the Baseline's "Problem Facets" figure counts for it: the facets that
    /// vanish or come out very small (`ManufacturabilityWarning::problem_facets`).
    problem_facets: usize,
}

/// How many manufacturability findings a pass holds, and how many of them are problem facets.
///
/// The status strip reads "N manufacturability warnings (M facets)" from it. `findings` counts
/// every finding, those about flat tiers, concave tiers and the design as a whole alike, and the
/// Log lists the same findings ([`manufacturability_warnings_counted`] returns all of them), so the
/// two agree. `problem_facets` is the number the Baseline strip's "Problem Facets" figure shows:
/// the real facets that vanish or come out very small, so a tier whose whole orbit of 8 facets is
/// cut away adds 8, not one. It is `0` for a pass without a solve, whose mast-free checks raise
/// neither.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WarningCounts {
    /// Every finding of the pass.
    pub findings: usize,
    /// The vanishing and undersized facets behind them, counted as facets.
    pub problem_facets: usize,
}

/// The row index [`manufacturability_warnings_counted`] gives a finding about the design as a
/// whole: no tier row to select.
pub const NO_ROW: usize = usize::MAX;

/// The Log's tier index for `row` from [`manufacturability_warnings_counted`]: `-1` for
/// [`NO_ROW`] (a plain line), else the table row to select.
#[must_use]
pub fn log_row_index(row: usize) -> i32 {
    if row == NO_ROW {
        -1
    } else {
        i32::try_from(row).unwrap_or(i32::MAX)
    }
}

/// EVERY finding of the pass as `(table row, text)` pairs, with the [`WarningCounts`] of the same
/// pass. The row is the flat tier's index, the concave tier's row past the flat tiers
/// (`design.tiers.len() + index`), or [`NO_ROW`] for a finding about the whole design. One pass
/// feeds both, since its mesh checks are the costly part.
fn counted(design: &Design, findings: Vec<Finding>) -> (Vec<(usize, String)>, WarningCounts) {
    let counts = WarningCounts {
        findings: findings.len(),
        problem_facets: findings.iter().map(|finding| finding.problem_facets).sum(),
    };
    let flat_rows = design.tiers.len();
    let listed = findings
        .into_iter()
        .map(|finding| {
            let row = match finding.target {
                WarningTarget::Flat(index) => index,
                WarningTarget::Concave(index) => flat_rows.saturating_add(index),
                WarningTarget::Design => NO_ROW,
            };
            (row, finding.text)
        })
        .collect();
    (listed, counts)
}

/// Every finding of the pass over `design`, with the [`WarningCounts`] of the same pass.
///
/// The design is solved as `solved`; the findings are `(table row, text)` pairs (see
/// `counted`). Unlike
/// [`manufacturability_warnings_tagged`] it keeps the findings about concave tiers and the whole
/// design, so the Log lists as many as the status strip counts.
#[must_use]
pub fn manufacturability_warnings_counted(
    design: &Design,
    solved: Option<&[SolvedTier]>,
) -> (Vec<(usize, String)>, WarningCounts) {
    counted(design, tagged_findings(design, solved))
}

/// [`manufacturability_warnings_counted`] for a caller on a UI thread: the findings come from
/// `warnings`, the full pass a worker ran, as for [`manufacturability_warnings_tagged_with`].
#[must_use]
pub fn manufacturability_warnings_counted_with(
    design: &Design,
    solved: &[SolvedTier],
    warnings: Option<&[ManufacturabilityWarning]>,
) -> (Vec<(usize, String)>, WarningCounts) {
    let Some(warnings) = warnings else {
        return manufacturability_warnings_counted(design, without_tool_checks(design, solved));
    };
    counted(design, findings_of(warnings))
}

/// [`pleochroma_cut_core::manufacturability::check_manufacturability_available`]'s findings
/// for `design`, each attributed to the flat tier, the concave tier or the design it is about,
/// so a caller can badge a row. `solved` is the solve's mast list; `None` runs only the two
/// mast-free checks (gear quantization, cut order), so an unsolved design keeps those findings.
///
/// `ManufacturabilityWarning::tier_index` reads `0` for every concave variant, so
/// attributing by it alone would badge flat tier 0 with a tool's warning; the
/// variants are matched here instead.
fn manufacturability_findings(design: &Design, solved: Option<&[SolvedTier]>) -> Vec<Finding> {
    findings_of(
        &pleochroma_cut_core::manufacturability::check_manufacturability_available(
            design,
            solved,
            pleochroma_cut_core::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
    )
}

/// Each of `warnings` attributed to the flat tier, the concave tier or the design it is about.
fn findings_of(warnings: &[ManufacturabilityWarning]) -> Vec<Finding> {
    warnings
        .iter()
        .map(|warning| Finding {
            target: match (warning, warning.concave_tier()) {
                (_, Some(tier)) => WarningTarget::Concave(tier),
                (
                    ManufacturabilityWarning::VanishingFacet { .. }
                    | ManufacturabilityWarning::UndersizedFacet { .. }
                    | ManufacturabilityWarning::FractionalIndex { .. }
                    | ManufacturabilityWarning::OutOfOrderMeet { .. }
                    | ManufacturabilityWarning::MeetNameNotAscSafe { .. },
                    None,
                ) => WarningTarget::Flat(warning.tier_index()),
                // `ToolsOverlap`, `ConcaveSliver`, the export notice (and any later
                // variant that names no tier): about the whole design.
                (_, None) => WarningTarget::Design,
            },
            text: warning.to_string(),
            problem_facets: warning.problem_facets(),
        })
        .collect()
}

/// The full manufacturability pass over `design` solved as `solved`.
///
/// What a worker computes so a UI thread can show it without running the mesh checks itself
/// ([`super::tier_items_from_solved_with_warnings`], [`manufacturability_warnings_tagged_with`]).
///
/// The same findings [`manufacturability_warnings_tagged`] and the tier rows would work out
/// from `solved` themselves, in the same order.
///
/// # Panics
///
/// `solved` must have one entry per tier of `design`, as for [`super::tier_items_from_solved`].
#[must_use]
pub fn solved_manufacturability_warnings(
    design: &Design,
    solved: &[SolvedTier],
) -> Vec<ManufacturabilityWarning> {
    pleochroma_cut_core::manufacturability::check_manufacturability_available(
        design,
        Some(solved),
        pleochroma_cut_core::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    )
}

/// [`manufacturability_findings`] with each text prefixed `"(pre-solve) "` when
/// `solved` is `None` -- see [`manufacturability_warnings_tagged`] for why.
fn tagged_findings(design: &Design, solved: Option<&[SolvedTier]>) -> Vec<Finding> {
    let findings = manufacturability_findings(design, solved);
    if solved.is_some() {
        return findings;
    }
    findings
        .into_iter()
        .map(|finding| Finding {
            text: format!("(pre-solve) {}", finding.text),
            ..finding
        })
        .collect()
}

/// The findings about FLAT tiers, as `(tier_index, display_text)` pairs, each text
/// prefixed `"(pre-solve) "` when `solved` is `None`.
///
/// Every caller that shows these findings without a completed solve backing them must say
/// so: the two mast-free checks are real and actionable before Solve ever runs, but must
/// never be mistaken for a full manufacturability pass once the mesh checks are back in
/// play too. Findings about concave tiers or the design as a whole are not included
/// (they have no flat row to land on); [`super::tier_items`] and its siblings put the concave
/// ones on the concave rows.
#[must_use]
pub fn manufacturability_warnings_tagged(
    design: &Design,
    solved: Option<&[SolvedTier]>,
) -> Vec<(usize, String)> {
    tagged_findings(design, solved)
        .into_iter()
        .filter_map(|finding| match finding.target {
            WarningTarget::Flat(index) => Some((index, finding.text)),
            WarningTarget::Concave(_) | WarningTarget::Design => None,
        })
        .collect()
}

/// [`manufacturability_warnings_tagged`] for a caller on a UI thread.
///
/// The findings about FLAT tiers come from `warnings`, the full pass a worker ran
/// ([`solved_manufacturability_warnings`]), with no mesh built here. `None` (no pass available)
/// gives the same findings as [`super::tier_items_from_solved_with_warnings`] with `None`.
#[must_use]
pub fn manufacturability_warnings_tagged_with(
    design: &Design,
    solved: &[SolvedTier],
    warnings: Option<&[ManufacturabilityWarning]>,
) -> Vec<(usize, String)> {
    let Some(warnings) = warnings else {
        return manufacturability_warnings_tagged(design, without_tool_checks(design, solved));
    };
    findings_of(warnings)
        .into_iter()
        .filter_map(|finding| match finding.target {
            WarningTarget::Flat(index) => Some((index, finding.text)),
            WarningTarget::Concave(_) | WarningTarget::Design => None,
        })
        .collect()
}

/// Groups the pairs from [`manufacturability_warnings_tagged`] by tier index, joining several
/// findings for one tier with `"; "`. The result fills each row's
/// [`TierRow::warning_text`](crate::view_model::TierRow::warning_text).
fn warning_text_by_tier(pairs: &[(usize, String)]) -> BTreeMap<usize, String> {
    let mut grouped: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (tier_index, text) in pairs {
        grouped.entry(*tier_index).or_default().push(text.clone());
    }
    grouped
        .into_iter()
        .map(|(index, texts)| (index, texts.join("; ")))
        .collect()
}
