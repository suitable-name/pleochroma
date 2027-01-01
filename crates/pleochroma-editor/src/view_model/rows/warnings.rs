//! The manufacturability findings behind the tier rows: each finding attributed to the flat
//! tier, the concave tier or the design it is about, and grouped per row.
//!
//! A finding text names what backed its pass: no tag for a full pass on a usable solve,
//! `"(tools not checked yet) "` for the mast-free checks of a solved design whose concave
//! tools were not checked yet, and `"(pre-solve) "` when no usable solve backs the findings.

use super::without_tool_checks;
use crate::solve_policy::usable_geometry;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use std::collections::BTreeMap;

/// What a manufacturability pass rests on, which decides the tag its finding texts carry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PassBasis {
    /// The full pass with a usable solve: no tag.
    Solved,
    /// The mast-free checks of a solved design skipped the mesh checks of its concave tools:
    /// the finding texts carry `"(tools not checked yet) "`.
    ToolsPending,
    /// No usable solve backs the findings: the finding texts carry `"(pre-solve) "`.
    Unsolved,
}

impl PassBasis {
    /// The prefix every finding text of a pass on this basis carries; empty for [`Self::Solved`].
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Solved => "",
            Self::ToolsPending => "(tools not checked yet) ",
            Self::Unsolved => "(pre-solve) ",
        }
    }

    /// The basis a pass falls back to when the solve it was handed is not a usable mast list
    /// for the design: a solve that cannot back the findings is no solve.
    const fn when_unusable(self) -> Self {
        match self {
            Self::Solved => Self::Unsolved,
            other => other,
        }
    }
}

/// The basis a caller's optional mast list stands for: a full pass when it is `Some`, the
/// mast-free checks only when it is `None`.
const fn basis_of(solved: Option<&[SolvedTier]>) -> PassBasis {
    match solved {
        Some(_) => PassBasis::Solved,
        None => PassBasis::Unsolved,
    }
}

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
        let basis = basis_of(solved);
        Self::from_findings(tagged_findings(design, solved, basis))
    }

    /// The same split for findings already computed. `Some` is a full pass a worker ran
    /// against `design` and `solved`, with no tag. `None` runs the pass inline: for a design
    /// without concave tools it gets the full pass with the masts and no tag; for one with
    /// tools it runs only the mast-free checks, each text prefixed `"(tools not checked yet) "`.
    /// A solve that is not a usable mast list for `design` runs only the mast-free checks,
    /// prefixed `"(pre-solve) "`.
    pub(super) fn from_precomputed(
        design: &Design,
        solved: &[SolvedTier],
        precomputed: Option<&[ManufacturabilityWarning]>,
    ) -> Self {
        Self::from_findings(worker_findings(design, solved, precomputed))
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
    /// A flat tier, by its current position in `design.tiers`, found from the finding's
    /// stable tier id ([`Design::index_of_tier_id`]).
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
    let basis = basis_of(solved);
    counted(design, tagged_findings(design, solved, basis))
}

/// [`manufacturability_warnings_counted`] for a caller on a UI thread: the findings come from
/// `warnings`, the full pass a worker ran, as for [`manufacturability_warnings_tagged_with`].
///
/// Without one, the tags are the same as there.
#[must_use]
pub fn manufacturability_warnings_counted_with(
    design: &Design,
    solved: &[SolvedTier],
    warnings: Option<&[ManufacturabilityWarning]>,
) -> (Vec<(usize, String)>, WarningCounts) {
    counted(design, worker_findings(design, solved, warnings))
}

/// [`pleochroma_cut_core::manufacturability::check_manufacturability_available`]'s findings
/// for `design`, each attributed to the flat tier, the concave tier or the design it is about,
/// so a caller can badge a row. `solved` is the solve's mast list; `None` runs only the two
/// mast-free checks (gear quantization, cut order), so an unsolved design keeps those findings.
///
/// Flat-tier findings are attributed by their stable tier id through
/// [`Design::index_of_tier_id`], not by the position recorded when the pass ran, so a pass
/// still badges the right rows after a move. A finding whose tier no longer exists is about
/// the design as a whole.
fn manufacturability_findings(design: &Design, solved: Option<&[SolvedTier]>) -> Vec<Finding> {
    findings_of(
        design,
        &pleochroma_cut_core::manufacturability::check_manufacturability_available(
            design,
            solved,
            pleochroma_cut_core::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
    )
}

/// Each of `warnings` attributed to the flat tier, the concave tier or the design it is about.
fn findings_of(design: &Design, warnings: &[ManufacturabilityWarning]) -> Vec<Finding> {
    warnings
        .iter()
        .map(|warning| Finding {
            target: target_of(design, warning),
            text: warning.to_string(),
            problem_facets: warning.problem_facets(),
        })
        .collect()
}

/// The target of one finding of `design`.
///
/// The match is exhaustive over the warning variants, so a new variant must be placed here at
/// compile time. A flat-tier finding is attributed by its stable tier id
/// ([`Design::index_of_tier_id`]): a pass taken before a move, an insert or a removal still
/// badges the tier it names, and a finding whose tier no longer exists is about the design as
/// a whole. A concave-tool finding reads the variant's own `tier` field, since
/// [`ManufacturabilityWarning::tier_index`] and [`ManufacturabilityWarning::tier_id`] report
/// `0` for every concave variant.
fn target_of(design: &Design, warning: &ManufacturabilityWarning) -> WarningTarget {
    match warning {
        ManufacturabilityWarning::VanishingFacet { .. }
        | ManufacturabilityWarning::UndersizedFacet { .. }
        | ManufacturabilityWarning::FractionalIndex { .. }
        | ManufacturabilityWarning::OutOfOrderMeet { .. }
        | ManufacturabilityWarning::MeetNameNotAscSafe { .. } => design
            .index_of_tier_id(warning.tier_id())
            .map_or(WarningTarget::Design, WarningTarget::Flat),
        ManufacturabilityWarning::ToolMissesStone { tier, .. }
        | ManufacturabilityWarning::ToolBreaksThrough { tier, .. }
        | ManufacturabilityWarning::ToolRemovesMeet { tier, .. }
        | ManufacturabilityWarning::ToolRemovesHullVertex { tier, .. }
        | ManufacturabilityWarning::ToolEnclosed { tier, .. } => WarningTarget::Concave(*tier),
        ManufacturabilityWarning::ToolsOverlap { .. }
        | ManufacturabilityWarning::ConcaveSliver { .. }
        | ManufacturabilityWarning::ConcaveTiersOmittedFromExport { .. }
        | ManufacturabilityWarning::GeometryIncomplete { .. } => WarningTarget::Design,
    }
}

/// The full manufacturability pass over `design` solved as `solved`.
///
/// What a worker computes so a UI thread can show it without running the mesh checks itself
/// ([`super::tier_items_from_solved_with_warnings`], [`manufacturability_warnings_tagged_with`]).
///
/// The same findings [`manufacturability_warnings_tagged`] and the tier rows would work out
/// from `solved` themselves, in the same order.
///
/// A failed or mismatched solve only supports mast-free checks.
#[must_use]
pub fn solved_manufacturability_warnings(
    design: &Design,
    solved: &[SolvedTier],
) -> Vec<ManufacturabilityWarning> {
    // A pass that nothing stops always has an answer.
    solved_manufacturability_warnings_until(design, solved, &|| false).unwrap_or_default()
}

/// [`solved_manufacturability_warnings`] for a worker whose answer may stop being wanted:
/// `stopped` is asked before each solid. `None` when it said yes.
#[must_use]
pub fn solved_manufacturability_warnings_until(
    design: &Design,
    solved: &[SolvedTier],
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<ManufacturabilityWarning>> {
    pleochroma_cut_core::manufacturability::check_manufacturability_until(
        design,
        usable_geometry(design, solved).then_some(solved),
        pleochroma_cut_core::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        stopped,
    )
}

/// A precomputed mesh pass is valid only for a usable solve. Without one, run the same
/// mast-free checks as an unsolved row list, tagged as such.
fn worker_findings(
    design: &Design,
    solved: &[SolvedTier],
    warnings: Option<&[ManufacturabilityWarning]>,
) -> Vec<Finding> {
    if let Some(warnings) = warnings {
        if usable_geometry(design, solved) {
            return findings_of(design, warnings);
        }
        return tagged_findings(design, None, PassBasis::Unsolved);
    }
    if !usable_geometry(design, solved) {
        return tagged_findings(design, None, PassBasis::Unsolved);
    }
    let (solved, basis) = without_tool_checks(design, solved);
    tagged_findings(design, solved, basis)
}

/// [`manufacturability_findings`] for `design`, with each text prefixed by the tag of the pass
/// it rests on: none for a full pass with a usable `solved` list, `"(tools not checked yet) "`
/// for the mast-free checks of a design whose concave tools were not checked, and
/// `"(pre-solve) "` when no usable solve backs the findings -- see
/// [`manufacturability_warnings_tagged`] for why.
fn tagged_findings(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    basis: PassBasis,
) -> Vec<Finding> {
    let solved = solved.filter(|rows| usable_geometry(design, rows));
    let basis = if solved.is_some() {
        PassBasis::Solved
    } else {
        basis.when_unusable()
    };
    let findings = manufacturability_findings(design, solved);
    let tag = basis.tag();
    if tag.is_empty() {
        return findings;
    }
    findings
        .into_iter()
        .map(|finding| Finding {
            text: format!("{tag}{}", finding.text),
            ..finding
        })
        .collect()
}

/// The findings about FLAT tiers, as `(tier_index, display_text)` pairs.
///
/// A finding text carries no tag when the full pass rests on a usable `solved` mast list.
/// Without one (`None`, or a list that is not a usable mast list for `design`: another
/// length, a failed tier, or over the plane cap) only the two mast-free checks run, and every
/// text is prefixed `"(pre-solve) "`. The worker-pass sibling
/// [`manufacturability_warnings_tagged_with`] instead tags the mast-free pass of a solved
/// design with concave tools `"(tools not checked yet) "`.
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
    let basis = basis_of(solved);
    tagged_findings(design, solved, basis)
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
/// ([`solved_manufacturability_warnings`]), with no mesh built here, and carry no tag.
/// `None` (no pass available) gives the same findings as
/// [`super::tier_items_from_solved_with_warnings`] with `None`: for a design without concave
/// tools the full inline pass with no tag, for one with tools only the mast-free checks, each
/// text prefixed `"(tools not checked yet) "`. A solve that is not a usable mast list for
/// `design` gives the mast-free checks prefixed `"(pre-solve) "`, whatever `warnings` is.
#[must_use]
pub fn manufacturability_warnings_tagged_with(
    design: &Design,
    solved: &[SolvedTier],
    warnings: Option<&[ManufacturabilityWarning]>,
) -> Vec<(usize, String)> {
    worker_findings(design, solved, warnings)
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
