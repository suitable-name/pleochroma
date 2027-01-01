//! The shared "Compare against" reference picker rules: which design a comparison's before
//! side shows when the cutter picks the live design or the held original, and the picker's
//! entries.

use pleochroma_cut_core::{Design, OptimizeOutcome};

/// The words over a side that shows the live design.
pub const CURRENT_DESIGN_LABEL: &str = "Current Design";

/// Why an Optimize comparison cannot open before a search produced a result.
pub const NO_OPTIMIZE_RESULT: &str = "No Optimize result to compare yet.";

/// Why an Optimize comparison cannot open once the design moved on.
pub const OPTIMIZE_RESULT_STALE: &str =
    "The design changed since Optimize ran. Run Optimize again first.";

/// Whether Keep After may still commit the Optimize result `shown` that was compared at
/// `shown_generation`.
///
/// `pending` is the result still waiting for Apply with the generation its search ran
/// against, and `generation_now` the design's. The result must be the compared one, not only
/// one of the same generation, and the design must not have moved.
#[must_use]
pub fn optimize_keep_matches(
    shown: &OptimizeOutcome,
    shown_generation: u64,
    pending: Option<(&OptimizeOutcome, u64)>,
    generation_now: Option<u64>,
) -> bool {
    pending.is_some_and(|(held, generation)| {
        held == shown && generation == shown_generation && generation_now == Some(generation)
    })
}

/// The words over the Optimize candidate, with how it fared in the look judgement if the run
/// judged it.
#[must_use]
pub fn optimize_candidate_label(look: Option<&str>) -> String {
    look.map_or_else(
        || "Optimize Candidate".to_owned(),
        |look| format!("Optimize Candidate \u{b7} {look}"),
    )
}

/// The words over the held Baseline named `label`.
#[must_use]
pub fn baseline_label(label: &str) -> String {
    format!("Baseline \"{label}\"")
}

/// What the Optimize comparison's before side is measured against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reference {
    /// The live design (the default).
    #[default]
    Current,
    /// The original held before the last Retarget Apply.
    Original,
}

impl Reference {
    /// The picker's entry index.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Current => 0,
            Self::Original => 1,
        }
    }

    /// The reference a picker index names (anything but 1 is the current design).
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        if index == 1 {
            Self::Original
        } else {
            Self::Current
        }
    }
}

/// The "Compare against" picker's state for one request: which entry is chosen, and the
/// original's label when the picker is offered at all (`None` hides it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceOffer {
    /// The chosen entry.
    pub selected: Reference,
    /// The held original's label; `Some` only for Optimize with an original held.
    pub original_label: Option<String>,
}

/// The picker's entries: always "Current design", plus the original when one is held.
#[must_use]
pub fn reference_options(offer: &ReferenceOffer) -> Vec<String> {
    let mut options = vec![CURRENT_DESIGN_LABEL.to_string()];
    if let Some(label) = &offer.original_label {
        options.push(format!("Original ({label})"));
    }
    options
}

/// The before side's design and words, and the picker state.
///
/// The live design for [`Reference::Current`], the held original for
/// [`Reference::Original`] -- which falls back to the live design when no original is
/// held (`original` is `None`). The picker is offered iff an original is held.
#[must_use]
pub fn pick_before(
    current: &Design,
    original: Option<(Design, String)>,
    wanted: Reference,
) -> (Design, String, ReferenceOffer) {
    original.map_or_else(
        || {
            (
                current.clone(),
                CURRENT_DESIGN_LABEL.to_string(),
                ReferenceOffer::default(),
            )
        },
        |(design, label)| {
            let offer = ReferenceOffer {
                selected: wanted,
                original_label: Some(label.clone()),
            };
            match wanted {
                Reference::Original => (design, format!("Original \"{label}\""), offer),
                Reference::Current => (current.clone(), CURRENT_DESIGN_LABEL.to_string(), offer),
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::ObjectiveComponents;

    /// A result with `after_score`, so two results of one generation can differ.
    fn outcome(after_score: f32) -> OptimizeOutcome {
        let components = ObjectiveComponents {
            windowing_pct: 10.0,
            extinction_pct: 10.0,
            tilt_brilliance_pct: 80.0,
        };
        OptimizeOutcome {
            provenance: None,
            before: components,
            before_score: 10.0,
            before_yield_loss_pct: 0.0,
            after: components,
            after_score,
            after_yield_loss_pct: 0.0,
            evaluations: 1,
            changes: Vec::new(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
        }
    }

    /// Another result at the same generation is not the compared
    /// one. Fails when the check compares the generation alone, or ignores it.
    #[test]
    fn keep_after_needs_the_compared_result_at_the_compared_generation() {
        let shown = outcome(9.0);
        let other = outcome(8.0);
        assert!(optimize_keep_matches(&shown, 4, Some((&shown, 4)), Some(4)));
        assert!(!optimize_keep_matches(
            &shown,
            4,
            Some((&other, 4)),
            Some(4)
        ));
        assert!(!optimize_keep_matches(
            &shown,
            4,
            Some((&shown, 4)),
            Some(5)
        ));
        assert!(!optimize_keep_matches(
            &shown,
            4,
            Some((&shown, 5)),
            Some(5)
        ));
        assert!(!optimize_keep_matches(&shown, 4, Some((&shown, 4)), None));
        assert!(!optimize_keep_matches(&shown, 4, None, Some(4)));
    }
}
