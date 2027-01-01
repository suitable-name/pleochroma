//! The overall verdict: one green / amber / red answer for the open design, the reasons
//! behind it, and a "fix it" action for each reason where a safe tool exists.
//!
//! Three levels ([`Level`]): **Good** (the stone solves, closes, and nothing needs a second
//! look), **Check** (it can be cut, but something deserves attention) and **Problem** (it does
//! not solve or close, or the optics are clearly poor). [`evaluate`] turns plain
//! [`VerdictInputs`] into a [`Verdict`] with a one-line headline and a list of [`Reason`]s;
//! it is pure, so it is tested on constructed inputs without a window, a solve or a clock.
//!
//! - [`gather()`] reads the inputs off a design and the solve that goes with it (no extra
//!   solve: the caller hands in the mast list it already has).
//! - [`plan_fix`] turns a reason's [`FixAction`] into one [`Edit`] and judges the stone it would
//!   make before it is offered: each fix's check is listed in `verdict::fix`. It solves the
//!   design (and a candidate) itself, so a caller runs it off the UI thread. The caller applies
//!   the edit through the session, which makes it ONE undo step, and re-solves; the verdict is
//!   recomputed from that solve. A plan may carry a question ([`FixPlan::confirm`]) to ask
//!   before it is applied.
//! - [`judge_snap`] is the snap to meet points' safety rule, shared by its fix and the CLI.
//!
//! - [`pattern_note()`] is the note of Design Paths: when a caller hands in a stored sensing
//!   result of the current design ([`VerdictInputs::with_sense`]), the most severe weakness of
//!   a detector that feeds it becomes one note ([`ReasonKind::Pattern`]) with the action
//!   [`FixAction::ExplorePaths`]. It is a note, never a Check, and it never changes the level.
//!
//! The optical figures (windowing, extinction, brilliance with the table up) take a few
//! milliseconds to measure. Call [`measure_optics`] off the UI thread, then re-evaluate
//! with [`VerdictInputs::with_optics`] when the optional figures arrive.
//!
//! # Thresholds
//!
//! The optical thresholds are named constants of [`crate::figure_limits`]: windowing and
//! extinction above a Check or a Problem limit, brilliance below one. The constants record
//! how the limits were calibrated on the paired design-library readings.

mod axis;
mod facts;
mod fix;
mod fix_guard;
mod fix_text;
mod gather;
mod gear;
mod measured;
mod meets;
mod pattern_note;
mod snap;
#[cfg(test)]
mod tests;
mod vanish_notice;

use pleochroma_cut_core::ManufacturabilityWarning;
use std::{cmp::Reverse, collections::BTreeMap};

pub use axis::{AxisFact, AxisMeasured, axis_fact};
pub use facts::{ProportionFact, SolveFacts, TierWindowing, TiltWindowing, VerdictInputs};
pub use fix::{
    FixPlan, QUICK_ADD_TABLE_MAST, QUICK_ADD_TABLE_TOLERANCE_PERCENT, TARGET_TABLE_PERCENT,
    plan_fix, steep_target_deg,
};
pub use gather::{gather, gather_with};
pub use measured::measure_optics;
pub use meets::{FloatingTier, GirdleLevelFact, MeetFacts, PickTrouble};
pub use pattern_note::{
    PATTERN_NOTE_HEADLINE_TAIL, PATTERN_NOTE_KINDS, PatternNote, feeds_pattern_note, pattern_note,
};
pub use snap::{CutAway, SnapOutcome, SnapRefusal, judge_snap, judge_snap_with};
pub use vanish_notice::{
    VanishEntry, VanishNotice, VanishSnapshot, vanish_notice, vanish_snapshot,
};

pub use crate::figure_limits::{
    BRILLIANCE_CHECK_BELOW_PCT, BRILLIANCE_PROBLEM_BELOW_PCT, EXTINCTION_CHECK_PCT,
    EXTINCTION_PROBLEM_PCT, WINDOWING_CHECK_PCT, WINDOWING_CHECK_READS_TILT, WINDOWING_PROBLEM_PCT,
    WINDOWING_TILT_CHECK_PCT, WINDOWING_TILT_PROBLEM_PCT,
};

/// At most this many windowing tiers are listed one by one; the rest are summed up in one line.
pub const MAX_LISTED_WINDOWING_TIERS: usize = 4;

/// How good the open design is, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Nothing needs a second look.
    Good,
    /// It can be cut, but something deserves attention.
    Check,
    /// It does not solve or close, or the optics are clearly poor.
    Problem,
}

impl Level {
    /// The one word the badge shows.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Good => "Good",
            Self::Check => "Check",
            Self::Problem => "Problem",
        }
    }

    /// The level as the small integer the Slint side carries (`0` good, `1` check, `2`
    /// problem).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Good => 0,
            Self::Check => 1,
            Self::Problem => 2,
        }
    }
}

/// What a [`Reason`] is about, for the code that has to tell them apart (the headline, the
/// tests); a cutter reads [`Reason::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasonKind {
    /// The design does not solve.
    DoesNotSolve,
    /// It solves, but the facets do not enclose a stone.
    NotClosed,
    /// Solid reconstruction stopped before the geometry could be classified.
    IncompleteSolid,
    /// A tier has facets that do not reach the stone's surface.
    Vanished,
    /// A tier has facets too small to polish.
    Undersized,
    /// A tier has fractional or invalid index positions.
    OffGear,
    /// A tier meets a tier that is cut later, or lists itself as a facet to meet.
    OutOfOrder,
    /// When a tier is cut, its facets reach no point already on the stone, so the cutter has to
    /// set its depth by measurement ([`pleochroma_cut_core::Design::cut_meets`]).
    NoMeetPoint,
    /// A tier cuts into the girdle, so the girdle is not level
    /// ([`pleochroma_cut_core::Design::girdle_level`]).
    GirdleNotLevel,
    /// A meet name would not survive saving as plain `.asc` text.
    NameNotSafe,
    /// A concave tool does something it should not.
    Concave,
    /// A pavilion facet is below the critical angle.
    Windowing,
    /// The crown has no table.
    MissingTable,
    /// A proportion is outside the usual range.
    Proportion,
    /// Too much of the stone windows (measured).
    OpticalWindowing,
    /// Too much of the face reads dark (measured).
    OpticalExtinction,
    /// Too little light returns to the eye (measured).
    OpticalBrilliance,
    /// How the crystal axis stands against the material's usual orientation: a note only
    /// ([`Level::Good`]), never a Check or a Problem.
    CrystalAxis,
    /// What the sensing of Design Paths found about the pattern of the stone: a note only
    /// ([`Level::Good`]), never a Check or a Problem, with the action to explore paths.
    Pattern,
}

/// A change that can fix a [`Reason`]. Each is planned by [`plan_fix`] and applied as one
/// undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixAction {
    /// Move every index position of the tier to the nearest gear tooth. The plan is judged
    /// on the finished stone: it refuses a stone the snap breaks, and asks first when
    /// positions merge, facets are cut away or a tier loses its meet point.
    SnapToTeeth {
        /// The tier's position in `design.tiers`.
        tier: usize,
    },
    /// Remove the facets of the tier that do not reach the stone's surface (the whole tier when all of
    /// them are).
    RemoveVanished {
        /// The tier's position in `design.tiers`.
        tier: usize,
    },
    /// Move the tier to just after the latest tier it meets. The plan is refused when a tier
    /// that met a point would no longer meet one, or when the moved stone breaks.
    MoveAfter {
        /// The tier's position in `design.tiers`.
        tier: usize,
        /// The position of the tier it must come after.
        after: usize,
    },
    /// Steepen a pavilion tier to the critical angle plus
    /// [`pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG`], turning it about its girdle
    /// corners so the girdle outline stays.
    SteepenPavilion {
        /// The tier's position in `design.tiers`.
        tier: usize,
    },
    /// Add a flat table facet to the crown, at the height whose table comes nearest 56 % of the
    /// stone's width.
    AddTable,
    /// Move the depth of every explicit-depth tier that has no meet point, and is close enough
    /// to one, to the nearest point already on the stone when it is cut
    /// ([`pleochroma_cut_core::Design::snap_depths_to_meets`]).
    SnapToMeets,
    /// Open the Paths mode and start from this design. It plans no edit: the desktop opens
    /// the mode ([`FixAction::opens_paths`]) and [`plan_fix`] refuses it.
    ExplorePaths,
}

/// One thing the verdict found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// What it is about.
    pub kind: ReasonKind,
    /// How serious it is ([`Level::Check`] or [`Level::Problem`]); [`Level::Good`] only for an
    /// informational note ([`ReasonKind::CrystalAxis`], [`ReasonKind::Pattern`]), which never
    /// changes the verdict.
    pub level: Level,
    /// One plain sentence.
    pub text: String,
    /// The tier to select for "Show", a position in `design.tiers`.
    pub tier: Option<usize>,
    /// The fix, where a safe tool exists.
    pub fix: Option<FixAction>,
    /// A question to ask before a Fix runs (a removal), `None` when it needs none and `None`
    /// for a fix whose question comes with its plan ([`FixAction::asks_after_planning`]).
    /// [`FixAction::confirm_heading`] and [`FixAction::confirm_button`] give the dialog's other
    /// words.
    pub confirm: Option<String>,
}

/// The overall answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The worst level among the reasons ([`Level::Good`] without any).
    pub level: Level,
    /// One short sentence: the badge's tooltip.
    pub headline: String,
    /// Every reason, the worst first.
    pub reasons: Vec<Reason>,
}

impl Verdict {
    /// This verdict with the action of the pattern note taken off.
    ///
    /// While the guide locks the Advanced group the note shows without its action. The words,
    /// the level and the headline stay.
    #[must_use]
    pub fn without_pattern_action(mut self) -> Self {
        for reason in &mut self.reasons {
            if reason.kind == ReasonKind::Pattern {
                reason.fix = None;
            }
        }
        self
    }
}

/// The tier's own name, or `tier N` when it has none (or only an old-style label) and no
/// precomputed table name is at hand.
fn label_of(name: &str, tier: usize) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() || pleochroma_cut_core::is_legacy_123_abc(trimmed) {
        crate::tier_label::position_label(tier)
    } else {
        name.to_string()
    }
}

/// `text` as one sentence: trimmed, with a closing full stop.
fn sentence(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.ends_with(['.', '!', '?']) {
        trimmed.to_string()
    } else {
        format!("{trimmed}.")
    }
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

const fn reason(kind: ReasonKind, level: Level, text: String) -> Reason {
    Reason {
        kind,
        level,
        text,
        tier: None,
        fix: None,
        confirm: None,
    }
}

/// `The other one stays.` or `The other {count} stay.` for the facets of a tier that remain
/// after some are removed.
///
/// Lower case mid-sentence when `capital` is false.
pub(super) fn the_others_stay(count: usize, capital: bool) -> String {
    let text = if count == 1 {
        "the other one stays.".to_string()
    } else {
        format!("the other {count} stay.")
    };
    if capital { capitalised(&text) } else { text }
}

/// The reasons the structural findings give: one per vanished tier.
fn vanished_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    inputs
        .warnings
        .iter()
        .filter_map(|warning| {
            let ManufacturabilityWarning::VanishingFacet {
                tier_index,
                tier_name,
                vanished,
                total,
                ..
            } = warning
            else {
                return None;
            };
            let label = inputs.label(tier_name, *tier_index);
            let all_gone = vanished >= total;
            let text = if all_gone && *total == 1 {
                format!("{label}: its facet does not reach the stone's surface.")
            } else if all_gone {
                format!("{label}: all {total} of its facets do not reach the stone's surface.")
            } else {
                format!(
                    "{label}: {vanished} of {total} facets {} not reach the stone's surface.",
                    if *vanished == 1 { "does" } else { "do" }
                )
            };
            let fixable = all_gone || inputs.partial_vanish_fixable.contains(tier_index);
            let mut found = reason(ReasonKind::Vanished, Level::Check, text);
            found.tier = Some(*tier_index);
            if fixable {
                found.fix = Some(FixAction::RemoveVanished { tier: *tier_index });
                found.confirm = Some(if all_gone {
                    format!("Remove {label} from the design? It adds nothing to the stone.")
                } else {
                    format!(
                        "Remove the {vanished} cut-away facet{} of {label}? {}",
                        plural(*vanished),
                        the_others_stay(total - vanished, true)
                    )
                });
            }
            Some(found)
        })
        .collect()
}

/// The reasons for facets that are too small, one per tier.
fn undersized_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    // tier -> (name, how many, smallest width as percent of the stone)
    let mut groups: BTreeMap<usize, (String, usize, f64)> = BTreeMap::new();
    for warning in &inputs.warnings {
        if let ManufacturabilityWarning::UndersizedFacet {
            tier_index,
            tier_name,
            area,
            width_axis,
            ..
        } = warning
        {
            let percent = if *width_axis > 0.0 {
                100.0 * area.sqrt() / width_axis
            } else {
                f64::NAN
            };
            let entry = groups
                .entry(*tier_index)
                .or_insert_with(|| (tier_name.clone(), 0, f64::INFINITY));
            entry.1 += 1;
            if percent.is_finite() {
                entry.2 = entry.2.min(percent);
            }
        }
    }
    groups
        .into_iter()
        .map(|(tier, (name, count, smallest))| {
            let label = inputs.label(&name, tier);
            let text = match (count, smallest.is_finite()) {
                (1, true) => format!(
                    "{label}: a facet is only {smallest:.1} % of the stone's width, too small to polish."
                ),
                (1, false) => format!("{label}: a facet is too small to polish."),
                (_, true) => format!(
                    "{label}: {count} facets are too small to polish (the smallest is {smallest:.1} % of the stone's width)."
                ),
                (_, false) => format!("{label}: {count} facets are too small to polish."),
            };
            let mut found = reason(ReasonKind::Undersized, Level::Check, text);
            found.tier = Some(tier);
            found
        })
        .collect()
}

/// One reason per tier. An invalid index takes precedence over any fractional positions.
fn off_gear_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    let mut groups: BTreeMap<usize, (&str, gear::OffGear)> = BTreeMap::new();
    for warning in &inputs.warnings {
        if let ManufacturabilityWarning::FractionalIndex {
            tier_index,
            tier_name,
            requested,
            achievable,
            ..
        } = warning
        {
            let (_, group) = groups
                .entry(*tier_index)
                .or_insert_with(|| (tier_name.as_str(), gear::OffGear::default()));
            group.record(*requested, *achievable);
        }
    }
    groups
        .into_iter()
        .map(|(tier, (name, group))| group.reason(&inputs.label(name, tier), tier))
        .collect()
}

/// The reasons for a tier that meets a tier cut later or lists itself as a facet to meet,
/// one per tier.
fn out_of_order_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    // tier -> (name, how many later tiers, lists itself, the latest target and its name)
    let mut groups: BTreeMap<usize, (String, usize, bool, usize, String)> = BTreeMap::new();
    for warning in &inputs.warnings {
        if let ManufacturabilityWarning::OutOfOrderMeet {
            tier_index,
            tier_name,
            target_tier_index,
            target_tier_name,
            ..
        } = warning
        {
            let entry = groups
                .entry(*tier_index)
                .or_insert_with(|| (tier_name.clone(), 0, false, *tier_index, String::new()));
            if *target_tier_index == *tier_index {
                entry.2 = true;
            } else {
                entry.1 += 1;
                if *target_tier_index > entry.3 {
                    entry.3 = *target_tier_index;
                    entry.4.clone_from(target_tier_name);
                }
            }
        }
    }
    groups
        .into_iter()
        .map(|(tier, (name, later, names_itself, latest, latest_name))| {
            let label = inputs.label(&name, tier);
            let target = inputs.label(&latest_name, latest);
            let text = if later == 0 {
                format!(
                    "{label} lists itself as a facet to meet. Remove its own name from its Meets \
                     list."
                )
            } else {
                let cut = if later == 1 {
                    format!("{label} meets {target}, which is cut later.")
                } else {
                    format!(
                        "{label} meets {later} tiers that are cut later (the last is {target})."
                    )
                };
                if names_itself {
                    format!(
                        "{cut} It also lists itself as a facet to meet; remove its own name from \
                         its Meets list."
                    )
                } else {
                    cut
                }
            };
            let mut found = reason(ReasonKind::OutOfOrder, Level::Check, text);
            found.tier = Some(tier);
            // A tier that names itself cannot be moved after itself; `latest` is the last of
            // the other tiers it meets.
            if latest > tier {
                found.fix = Some(FixAction::MoveAfter {
                    tier,
                    after: latest,
                });
            }
            found
        })
        .collect()
}

/// The reasons for the findings that have no fix: unsafe meet names and concave tools, in the
/// order the checks report them.
fn other_warning_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    inputs
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            ManufacturabilityWarning::MeetNameNotAscSafe {
                tier_index,
                tier_name,
                unsafe_names,
                ..
            } => {
                let label = inputs.label(tier_name, *tier_index);
                let named: Vec<String> = unsafe_names
                    .iter()
                    .map(|name| {
                        if name.trim().is_empty() {
                            "an empty name".to_string()
                        } else {
                            format!("\"{name}\"")
                        }
                    })
                    .collect();
                let (subject, pronoun) = if named.len() == 1 {
                    ("the meet name", "it")
                } else {
                    ("the meet names", "them")
                };
                let mut found = reason(
                    ReasonKind::NameNotSafe,
                    Level::Check,
                    format!(
                        "{label}: {subject} {} would not survive saving as plain .asc text. \
                         Rename {pronoun} with a letter or digit at the start and the end, and \
                         without spaces, commas or semicolons.",
                        meets::listed(&named)
                    ),
                );
                found.tier = Some(*tier_index);
                Some(found)
            }
            ManufacturabilityWarning::GeometryIncomplete { reason: why } => {
                (!matches!(inputs.solve, SolveFacts::Incomplete(_))).then(|| {
                    reason(
                        ReasonKind::IncompleteSolid,
                        Level::Problem,
                        pleochroma_solid::mesh_cache::incomplete_sentence(*why),
                    )
                })
            }
            // About the export, not the stone.
            ManufacturabilityWarning::ConcaveTiersOmittedFromExport { .. }
            | ManufacturabilityWarning::VanishingFacet { .. }
            | ManufacturabilityWarning::UndersizedFacet { .. }
            | ManufacturabilityWarning::FractionalIndex { .. }
            | ManufacturabilityWarning::OutOfOrderMeet { .. } => None,
            ManufacturabilityWarning::ToolMissesStone { .. }
            | ManufacturabilityWarning::ToolBreaksThrough { .. }
            | ManufacturabilityWarning::ToolRemovesMeet { .. }
            | ManufacturabilityWarning::ToolsOverlap { .. }
            | ManufacturabilityWarning::ConcaveSliver { .. }
            | ManufacturabilityWarning::ToolRemovesHullVertex { .. }
            | ManufacturabilityWarning::ToolEnclosed { .. } => Some(reason(
                ReasonKind::Concave,
                Level::Check,
                sentence(&capitalised(&warning.to_string())),
            )),
        })
        .collect()
}

/// The reasons for facets that let light out, pavilion tiers first and the worst margin
/// first within each kind, capped.
fn windowing_reasons(inputs: &VerdictInputs) -> Vec<Reason> {
    let mut tiers: Vec<&TierWindowing> = inputs.windowing.iter().collect();
    tiers.sort_by(|a, b| {
        a.crown_estimate
            .cmp(&b.crown_estimate)
            .then_with(|| a.margin_deg.total_cmp(&b.margin_deg))
    });
    let mut reasons: Vec<Reason> = tiers
        .iter()
        .take(MAX_LISTED_WINDOWING_TIERS)
        .map(|tier| {
            let label = inputs.label(&tier.name, tier.tier);
            let text = if tier.crown_estimate {
                format!(
                    "{label}: estimated {:+.1}\u{b0} from the critical angle, so some light may leak out through the crown. The estimate follows one ray through this facet and the main pavilion facet on the same side, not the whole stone.",
                    tier.margin_deg
                )
            } else {
                format!(
                    "{label}: at {:.1}\u{b0} it is below the critical angle ({:.1}\u{b0} for this material), so light leaks out of the bottom.",
                    tier.angle_deg, tier.critical_deg
                )
            };
            let mut found = reason(ReasonKind::Windowing, Level::Check, text);
            found.tier = Some(tier.tier);
            if tier.fixable {
                found.fix = Some(FixAction::SteepenPavilion { tier: tier.tier });
            }
            found
        })
        .collect();
    let more = tiers.len().saturating_sub(MAX_LISTED_WINDOWING_TIERS);
    if more > 0 {
        reasons.push(reason(
            ReasonKind::Windowing,
            Level::Check,
            format!(
                "{more} more tier{} let{} light out; the tier table shows which.",
                plural(more),
                if more == 1 { "s" } else { "" }
            ),
        ));
    }
    reasons
}

/// The headline for `level` and the sorted `reasons`.
///
/// A good verdict with the pattern note says so in one more sentence. Any other level keeps its
/// headline, because a note is not a thing to check.
fn headline_for(level: Level, reasons: &[Reason], with_optics: bool) -> String {
    // A note at `Level::Good` (the crystal axis, the pattern) is not a thing to check.
    let things = reasons.iter().filter(|r| r.level != Level::Good).count();
    match level {
        Level::Good => {
            let base = if with_optics {
                "Looks good: closes, no warnings, little windowing."
            } else {
                "Looks good: closes, no warnings."
            };
            if reasons.iter().any(|r| r.kind == ReasonKind::Pattern) {
                format!("{base} {PATTERN_NOTE_HEADLINE_TAIL}")
            } else {
                base.to_string()
            }
        }
        Level::Check => format!("Check {things} thing{}.", plural(things)),
        Level::Problem => {
            if let Some(first) = reasons.first().filter(|r| {
                matches!(
                    r.kind,
                    ReasonKind::DoesNotSolve | ReasonKind::NotClosed | ReasonKind::IncompleteSolid
                )
            }) {
                return first.text.clone();
            }
            let problems = reasons.iter().filter(|r| r.level == Level::Problem).count();
            let checks = things - problems;
            if checks > 0 {
                format!(
                    "{problems} problem{} to fix, {checks} more thing{} to check.",
                    plural(problems),
                    plural(checks)
                )
            } else {
                format!("{problems} problem{} to fix.", plural(problems))
            }
        }
    }
}

/// `text` with its first letter in capitals (the concave findings start in lower case).
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The verdict for `inputs`.
///
/// Reasons are ordered worst first, and in a fixed order within a level: solving, closing,
/// vanished facets, small facets, off-gear indices, cut order, meet points, the girdle's level,
/// then meet names and concave tools in the order the checks report them, windowing, the table,
/// proportions, then the measured optics.
///
/// A measured column with a non-finite figure means the optics were not measured: it adds no
/// optical reason and the headline is the unmeasured one.
#[must_use]
pub fn evaluate(inputs: &VerdictInputs) -> Verdict {
    if inputs.is_empty() {
        return Verdict {
            level: Level::Good,
            headline: "Nothing to check yet: add some tiers.".into(),
            reasons: Vec::new(),
        };
    }
    let mut reasons = Vec::new();
    match &inputs.solve {
        SolveFacts::DoesNotSolve(why) => reasons.push(reason(
            ReasonKind::DoesNotSolve,
            Level::Problem,
            format!("Does not solve: {}", sentence(why)),
        )),
        SolveFacts::NotClosed(why) => reasons.push(reason(
            ReasonKind::NotClosed,
            Level::Problem,
            format!("Does not close: {}", sentence(why)),
        )),
        SolveFacts::Incomplete(why) => reasons.push(reason(
            ReasonKind::IncompleteSolid,
            Level::Problem,
            pleochroma_solid::mesh_cache::incomplete_sentence(*why),
        )),
        SolveFacts::Empty | SolveFacts::Closed => {}
    }
    reasons.extend(vanished_reasons(inputs));
    reasons.extend(undersized_reasons(inputs));
    reasons.extend(off_gear_reasons(inputs));
    reasons.extend(out_of_order_reasons(inputs));
    reasons.extend(meets::meet_point_reason(inputs));
    reasons.extend(meets::girdle_level_reason(inputs));
    reasons.extend(other_warning_reasons(inputs));
    reasons.extend(windowing_reasons(inputs));
    if inputs.missing_table {
        let mut found = reason(
            ReasonKind::MissingTable,
            Level::Check,
            "The crown has no table: nothing is cut flat across the top.".into(),
        );
        found.fix = Some(FixAction::AddTable);
        reasons.push(found);
    }
    for fact in inputs.proportions.iter().filter(|fact| fact.level >= 2) {
        reasons.push(reason(
            ReasonKind::Proportion,
            Level::Check,
            format!(
                "{} is outside the usual range: {}",
                fact.label,
                sentence(&fact.reason)
            ),
        ));
    }
    let measured_optics = inputs
        .optics
        .as_ref()
        .filter(|c| measured::figures_are_finite(c));
    if let Some(optics) = measured_optics {
        reasons.extend(measured::optics_reasons(
            optics,
            inputs.small_tilt_windowing,
        ));
    }
    // Informational notes at `Level::Good`: sorted last (the pattern note before the crystal
    // axis note), never the verdict's level.
    if let Some(note) = &inputs.pattern {
        reasons.push(pattern_note::reason_of(note));
    }
    if let Some(fact) = &inputs.axis {
        reasons.push(axis::reason_of(fact));
    }
    // Stable: the order above survives within a level.
    reasons.sort_by_key(|r| Reverse(r.level));
    let level = reasons.first().map_or(Level::Good, |r| r.level);
    let headline = headline_for(level, &reasons, measured_optics.is_some());
    Verdict {
        level,
        headline,
        reasons,
    }
}
