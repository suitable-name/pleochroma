//! What a finished Optimize search reports: the candidates it offers with the numbers each was
//! ranked by, where the search started, the plain sentences about the run, and why a search
//! can fail.

use crate::retarget::{
    AnchorChange,
    metrics::RetargetMetrics,
    validity::{InvalidReason, RetargetValidity, Subject},
};
use pleochroma_cut_core::{
    Design, ObjectiveComponents, meet_preservation::MeetPreservationBaseline,
    optimize::display_score,
};
use std::{fmt, sync::Arc};

/// The optical numbers a candidate was ranked by, from the search's full tilt scan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandidateNumbers {
    /// The combined score as the search ranks it: the internal loss, lower is better. A person
    /// reads [`Self::display_score`] instead.
    pub score: f32,
    /// Share of the face that is a window, in percent.
    pub windowing_pct: f32,
    /// Percentage of light returned to the eye, averaged over the tilt scan.
    pub brilliance_pct: f32,
    /// Share of the face that reads dark and is no window, in percent.
    pub extinction_pct: f32,
    /// `100 -` the share of the rough the finished stone keeps.
    pub yield_loss_pct: f32,
}

impl CandidateNumbers {
    pub(super) const fn new(after: ObjectiveComponents, score: f32, yield_loss_pct: f32) -> Self {
        Self {
            score,
            windowing_pct: after.windowing_pct,
            brilliance_pct: after.tilt_brilliance_pct,
            extinction_pct: after.extinction_pct,
            yield_loss_pct,
        }
    }

    /// The score a person reads: `100 - score`, 0 worst to 100 best, higher is better.
    ///
    /// Display only; the search, the ranking and the verdicts keep comparing [`Self::score`].
    #[must_use]
    pub const fn display_score(&self) -> f32 {
        display_score(self.score)
    }
}

/// Where a candidate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    /// The Shift result itself (offered when it is valid).
    Shift,
    /// A part of the Shift change: the largest that is valid when the whole change is not, or
    /// the largest that keeps the design's look when the search started there
    /// ([`SearchReport::look_start`]).
    Partial {
        /// How much of the Shift change, in percent.
        percent: u32,
    },
    /// The stone of the whole change of the critical angle: the start of the second run that
    /// replaced the first ([`SearchReport::whole_start()`]).
    Whole,
    /// A result of the search.
    Optimized,
}

/// What an option is best at among the options the search offers, worked out from the
/// optics/shape frontier (`search::selection::roles`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateRole {
    /// The best score of the frontier (the lowest loss, the highest displayed score).
    BestOptics,
    /// The least shape drift from the original (never given to the first point, which is
    /// then still the best optics).
    Closest,
    /// The remaining point nearest the ideal corner: little optics given up for little drift.
    Balanced,
}

/// One valid option the search offers.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchCandidate {
    /// The preservation facts of this candidate against the original meet network.
    pub preservation: Option<pleochroma_cut_core::meet_preservation::PreservationFacts>,
    /// Where it came from.
    pub kind: CandidateKind,
    /// What it is best at among the offered options, `None` for an option that is neither
    /// the best optics, the closest nor the balanced one (and for a candidate that has not
    /// been through the frontier selection yet).
    pub role: Option<CandidateRole>,
    /// `(tier_index, angle)` of every tier whose angle differs from the live design, leaving
    /// out the tiers that follow a relation. This is what Apply sends as the proposal.
    pub angles: Vec<(usize, f64)>,
    /// The masts that differ from the live design (re-anchored, followers included).
    pub anchors: Vec<AnchorChange>,
    /// The verdict of the validity gate (always valid for a candidate in a report).
    pub validity: RetargetValidity,
    /// The three optical columns for the metrics table.
    pub metrics: RetargetMetrics,
    /// The numbers it was ranked by.
    pub numbers: CandidateNumbers,
    /// The candidate design, with relations followed.
    pub design: Design,
}

/// How many results of the search are not offered besides the refusals in
/// [`SearchReport::dropped`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Removed {
    /// Results that beat the start stone but not the design as it is.
    pub not_better: usize,
    /// Results whose score was not a finite number.
    pub not_scored: usize,
}

/// Where the search started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPoint {
    /// From the full, valid Shift result.
    Shift,
    /// From part of the Shift change, because the full one is not valid or, in a search that
    /// keeps the design's look, changes it ([`SearchReport::look_start`]).
    Partial {
        /// How much of the Shift change, in percent.
        percent: u32,
    },
    /// From the design as it is: the Shift changes no angle (it moves the pavilion only as far
    /// as safety asks), or not even a small part of the Shift change is valid (or, in a search
    /// that keeps the design's look, valid and keeping it). The two are told apart by
    /// [`SearchReport::shift_validity`]: a Shift that changes nothing is valid.
    Unchanged,
    /// From the whole change of the critical angle: a second run from there scored a better
    /// option than the run from the first start did ([`SearchReport::whole_start`]).
    Whole,
}

impl StartPoint {
    /// The start stone in a sentence: what a result of the search had to be better than.
    const fn start_name(self) -> &'static str {
        match self {
            Self::Shift => "the Shift result",
            Self::Partial { .. } => "the part of the Shift change it started from",
            Self::Unchanged => "the design as it is",
            Self::Whole => "the whole change of the critical angle",
        }
    }
}

/// What a finished search found.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchReport {
    /// Where the search started.
    pub start: StartPoint,
    /// The verdict on the full Shift result (valid or not).
    pub shift_validity: RetargetValidity,
    /// The valid options. With "Keep the design's look" the options that keep the look come
    /// first, then those that change it; within each group the best comes first (lowest loss,
    /// so the highest displayed score; on a tie in score the option closer to the design's
    /// shape comes first, and of two options equal in both only the first is kept). Whether
    /// an option keeps the look is in its verdict (`RetargetValidity::keeps_look`).
    pub candidates: Vec<SearchCandidate>,
    /// For every result of the reported run that the gate refused: its reasons. A candidate
    /// whose meet network fails the preservation check when the options are picked is listed
    /// here as well.
    pub dropped: Vec<Vec<InvalidReason>>,
    /// How many results of the reported run were left out besides the refusals in
    /// [`Self::dropped`]: see [`Removed`].
    pub removed: Removed,
    /// How many evaluations the search spent: the sum over every run when it had to start
    /// again for the look ([`Self::look_start`]), run without the look gate
    /// ([`Self::look_fallback`]) or start from the whole change ([`Self::whole_start`]).
    /// At most the `most_steps` of [`SearchSettings::search_budget`](super::SearchSettings::search_budget).
    pub evaluations: usize,
    /// How many angles the search could vary.
    pub free_tiers: usize,
    /// Whether the search ran with "Keep the design's look": it only accepted stones that
    /// keep the look, and every option was scored with the penalty for drifting from the
    /// design's table size and crown-to-pavilion ratio.
    pub keep_look: bool,
    /// Whether no valid option kept the look, so the search ran again without the look gate
    /// (its second or third run) and the options come from that run. Only ever `true` with
    /// [`Self::keep_look`].
    pub look_fallback: bool,
    /// Whether the options come from a second attempt to keep the look. The stone the search
    /// starts from (the Shift result, or its largest valid part) changes the design's look and
    /// a search from it found no stone that keeps it, so the search started again from the
    /// largest part of the Shift change that keeps the look ([`Self::start`]) and found one.
    /// The stone it left is still among the options when there is room. Only ever `true` with
    /// [`Self::keep_look`], never together with [`Self::look_fallback`]: a report of the run
    /// without the gate starts where a search without the look starts.
    pub look_start: bool,
    /// The original meet network the options were validated against: the operation-start
    /// baseline, captured once by the search. A front end that applies or previews an
    /// option validates it against THIS network instead of capturing the design again.
    pub baseline: Arc<MeetPreservationBaseline>,
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("{count} {one}")
    } else {
        format!("{count} {many}")
    }
}

impl SearchReport {
    /// The best option, if any: the first of the list, so one that keeps the design's look
    /// when the search ran with "Keep the design's look" and found one.
    #[must_use]
    pub fn best(&self) -> Option<&SearchCandidate> {
        self.candidates.first()
    }

    /// Whether the search started from the design as it is because the Shift changes no angle
    /// (a valid Shift, see [`StartPoint::Unchanged`]), not because no part of it is valid. A
    /// search that found nothing better then leaves the design's angles as they are: applying
    /// the Shift changes the material only.
    #[must_use]
    pub fn shift_changes_nothing(&self) -> bool {
        self.start == StartPoint::Unchanged
            && !self.look_start
            && self.shift_validity.allows_apply()
    }

    /// Whether the options come from the second start at the whole change of the critical
    /// angle ([`StartPoint::Whole`]).
    ///
    /// A Shift that moves the pavilion only as far as safety asks starts a descent in the basin
    /// of that stone; the search therefore also runs from the whole change, when it is valid,
    /// and reports that run when its best option scores better than the best option of the
    /// first run (a tie keeps the first run). Never `true` together with [`Self::look_start`].
    #[must_use]
    pub fn whole_start(&self) -> bool {
        self.start == StartPoint::Whole
    }

    /// How many options are results of the search (not the Shift result).
    #[must_use]
    pub fn optimized_count(&self) -> usize {
        self.candidates
            .iter()
            .filter(|candidate| candidate.kind == CandidateKind::Optimized)
            .count()
    }

    /// What the options do to the design's look, for a search that ran with "Keep the design's
    /// look": whether it had to run again without the look gate, and which options keep the
    /// look. `None` for a search without it and for one whose options have no measured look.
    fn look_note(&self) -> Option<String> {
        if !self.keep_look {
            return None;
        }
        let options_that = |keep: bool| {
            self.candidates
                .iter()
                .filter(|candidate| candidate.validity.keeps_look() == Some(keep))
                .count()
        };
        let options = match (options_that(true), options_that(false)) {
            (0, 0) => "",
            (0, _) => "Every candidate changes the look; its details say how.",
            (_, 0) => {
                "Every candidate keeps the design's look: each facet row keeps its share of the crown, pavilion or girdle within a fifth, and the rows keep their order."
            }
            _ => {
                "Candidates that keep the design's look come first; the details of the others say what changes."
            }
        };
        let fallback = if self.look_fallback {
            "A search limited to stones that keep the design's look found no valid candidate, so it ran again without that limit."
        } else {
            ""
        };
        let parts: Vec<&str> = [fallback, options]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// Where the search started when that is not the Shift result, and why. `why` is the first
    /// reason the Shift result is not valid (empty when it is).
    fn start_note(&self, why: &str) -> Option<String> {
        let invalid = format!("Shift alone is not valid here. {why}");
        if self.start == StartPoint::Whole {
            let lead = if self.shift_validity.allows_apply() {
                String::new()
            } else {
                format!("{invalid} ")
            };
            return Some(format!(
                "{lead}The candidates come from a second start at the whole change of the critical angle, which found a better stone than the first start."
            ));
        }
        if !self.look_start {
            return match self.start {
                StartPoint::Shift | StartPoint::Whole => None,
                StartPoint::Partial { percent } => Some(format!(
                    "{invalid} The search started from {percent} % of the Shift change."
                )),
                StartPoint::Unchanged if self.shift_changes_nothing() => Some(
                    "The Shift changes no angle here, so the search started from the design as it is."
                        .to_string(),
                ),
                StartPoint::Unchanged => Some(format!(
                    "{invalid} The search started from the design as it is."
                )),
            };
        }
        // What the first start was, and what the second one was held to.
        let (lead, wanted) = if self.shift_validity.allows_apply() {
            (
                "The Shift result changes the design's look, and a search from it found no stone that keeps it.".to_string(),
                "keeps the look",
            )
        } else {
            (
                format!(
                    "{invalid} Its largest valid part changes the design's look, and a search from it found no stone that keeps it."
                ),
                "is valid and keeps the look",
            )
        };
        let text = match self.start {
            StartPoint::Shift | StartPoint::Whole => None,
            StartPoint::Partial { percent } => Some(format!(
                "{lead} The search started again from {percent} % of the Shift change, the largest part that {wanted}."
            )),
            StartPoint::Unchanged => Some(format!(
                "{lead} The search started again from the design as it is: no part of the Shift change that was tried {wanted}."
            )),
        };
        text.map(|text| match self.look_cost_note() {
            Some(cost) => format!("{text} {cost}"),
            None => text,
        })
    }

    /// What keeping the look costs, for a search that started again for the look: the score of
    /// the first option, which keeps it, and the score of the best listed option that changes
    /// it, when that one scores higher by an amount the one-decimal figures show. `None` when
    /// no listed option changes the look or none scores higher.
    fn look_cost_note(&self) -> Option<String> {
        let first = self.candidates.first()?;
        if first.validity.keeps_look() != Some(true) {
            return None;
        }
        let changed = self
            .candidates
            .iter()
            .filter(|candidate| candidate.validity.keeps_look() == Some(false))
            .max_by(|a, b| {
                a.numbers
                    .display_score()
                    .total_cmp(&b.numbers.display_score())
            })?;
        let tenths =
            |candidate: &SearchCandidate| (candidate.numbers.display_score() * 10.0).round();
        (tenths(changed) > tenths(first)).then(|| {
            format!(
                "The first candidate keeps the look and scores {:.1}; the candidate that changes it scores {:.1}.",
                first.numbers.display_score(),
                changed.numbers.display_score()
            )
        })
    }

    /// Plain sentences about the run: where it started, what was dropped and why, what the
    /// options do to the design's look, and what to try when nothing better was found.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let why = self
            .shift_validity
            .reasons
            .first()
            .map_or_default(InvalidReason::message);
        notes.extend(self.start_note(&why));
        if self.free_tiers == 0 {
            notes.push(
                "No crown or pavilion facet could be varied, so there was nothing to search."
                    .to_string(),
            );
        }
        if !self.dropped.is_empty() {
            let mut reasons: Vec<String> = Vec::new();
            for reason in self.dropped.iter().flatten() {
                let message = reason.message();
                if !reasons.contains(&message) {
                    reasons.push(message);
                }
            }
            let count = self.dropped.len();
            let counted = plural(count, "result", "results");
            let verb = if count == 1 {
                "was dropped because it is"
            } else {
                "were dropped because they are"
            };
            notes.push(format!(
                "{counted} of the search {verb} not valid: {}",
                reasons.join(" ")
            ));
        }
        if self.keep_look && self.free_tiers > 0 {
            notes.push(
                "Candidates are scored with a penalty for drifting from the design's table size and crown-to-pavilion ratio (keep the look)."
                    .to_string(),
            );
        }
        notes.extend(self.look_note());
        notes.extend(self.nothing_better_note());
        notes.extend(self.not_scored_note());
        notes
    }

    /// The sentence about no result of the search being offered, when there is something to
    /// search and no result is offered; `None` when the search offers a result or had no angle
    /// to vary.
    fn nothing_better_note(&self) -> Option<String> {
        if self.optimized_count() > 0 || self.free_tiers == 0 {
            return None;
        }
        let text = match (self.candidates.is_empty(), self.start) {
            (true, StartPoint::Unchanged) if self.shift_changes_nothing() => "The search found nothing better than the design as it is. Try a wider range, another objective or more steps.".to_string(),
            (true, _) => "The search found no valid candidate. Try a wider range, another objective or more steps.".to_string(),
            (false, start) if self.removed.not_better > 0 => self.not_better_sentence(start),
            (false, StartPoint::Shift) => "The search found nothing better than the Shift result.".to_string(),
            (false, StartPoint::Whole) => "The search found nothing better than the whole change of the critical angle.".to_string(),
            (false, _) => "The search found nothing better than the part of the Shift change it started from.".to_string(),
        };
        Some(text)
    }

    /// The sentence about results that were better than the start stone but not better than
    /// the design as it is, so none of them is listed.
    fn not_better_sentence(&self, start: StartPoint) -> String {
        let count = self.removed.not_better;
        let counted = plural(count, "result", "results");
        let start_name = start.start_name();
        if count == 1 {
            format!(
                "{counted} of the search was better than {start_name} but not better than the design as it is, so it is not listed."
            )
        } else {
            format!(
                "{counted} of the search were better than {start_name} but not better than the design as it is, so none is listed."
            )
        }
    }

    /// The sentence about results of the search that could not be scored, when there are any.
    fn not_scored_note(&self) -> Option<String> {
        let count = self.removed.not_scored;
        if count == 0 {
            return None;
        }
        let counted = plural(count, "result", "results");
        Some(if count == 1 {
            format!("{counted} of the search could not be scored and was left out.")
        } else {
            format!("{counted} of the search could not be scored and were left out.")
        })
    }
}

/// Why a search gave no report.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchError {
    /// The live design cannot be compared with: it does not solve or close, or its meet
    /// network cannot be captured. Also a start stone that cannot be measured or geometry
    /// that the optimizer refuses.
    Unusable(InvalidReason),
    /// The optimizer failed (its message).
    Solve(String),
    /// The cancel flag was raised before the search returned.
    Cancelled,
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unusable(InvalidReason::DoesNotSolve(why)) => write!(
                f,
                "Optimize needs a design that solves first. This one does not ({why})."
            ),
            Self::Unusable(InvalidReason::NotClosed) => write!(
                f,
                "Optimize needs a design whose facets enclose a stone. This one does not."
            ),
            Self::Unusable(other) => {
                write!(
                    f,
                    "Optimize cannot start. {}",
                    other.message_for(Subject::Current)
                )
            }
            Self::Solve(why) => write!(f, "The search could not start ({why})."),
            Self::Cancelled => write!(f, "The search was cancelled."),
        }
    }
}

impl std::error::Error for SearchError {}
