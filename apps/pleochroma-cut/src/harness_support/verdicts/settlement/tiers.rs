//! Exact solver expectations of the tier lessons that deliberately leave an anchor missing.

use super::{SettleMark, SettleNeed, SolveBadge, SolveFacts, new_generation};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use pleochroma_cut_core::{ConstraintTier, Design, MissingAnchor, templates::TEMPLATES};
use pleochroma_editor::guide::{Guide, Perform, TierEntry};

const MAIN_TEXT: &str = "0, 12, 24, 36, 48, 60, 72, 84";
const MAIN: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
const STAR: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];

/// What an authored tier lesson step requires the solver to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TierLessonNeed {
    /// Add P1 against the first girdle in an otherwise empty design.
    AddPavilion,
    /// Add C1 against that girdle, preserving the unanchored pavilion.
    AddCrown {
        /// Uses the star indices of the shorthand lesson.
        star: bool,
    },
    /// Read the result of the three tiers without changing their design or solve.
    ReadThreeTiers {
        /// Reads the star indices of the shorthand lesson.
        star: bool,
    },
    /// Change the teaching design's only pavilion tier from pinned to Named Facet(s).
    EditPavilionMeet,
    /// Undo that edit and solve a closed stone with the original mast.
    RestorePavilion,
}

impl TierLessonNeed {
    pub(super) const fn edits(self) -> bool {
        !matches!(self, Self::ReadThreeTiers { .. })
    }

    fn expected_missing(self) -> Vec<Block> {
        match self {
            Self::AddPavilion | Self::EditPavilionMeet => vec![Block::Pavilion],
            Self::AddCrown { .. } | Self::ReadThreeTiers { .. } => vec![Block::Crown, Block::Pavilion],
            Self::RestorePavilion => Vec::new(),
        }
    }

    fn expected_tiers(self, design: &Design) -> bool {
        match self {
            Self::AddPavilion => design.tiers.len() == 2 && has_girdle_and_pavilion(design),
            Self::AddCrown { star } | Self::ReadThreeTiers { star } => {
                let ring = if star { &STAR } else { &MAIN };
                design.tiers.len() == 3 && has_girdle_and_pavilion(design)
                    && has_tier(design, "C1", 34.5, ring, |tier| meets(tier, "G1"))
            }
            Self::EditPavilionMeet | Self::RestorePavilion => {
                teaching_pavilion(design, self == Self::RestorePavilion)
            }
        }
    }
}

/// The live design and its solver strip as read for a single authored tier step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TierLessonReadback {
    /// This step did not request the tier lesson's readback.
    #[default]
    Unobserved,
    /// The authored tiers, constraints, or indices differ.
    WrongTiers,
    /// The solver strip does not show the exact expected outcome.
    WrongStatus,
    /// The authored tier data and solver strip both match.
    Matched,
}

impl TierLessonReadback {
    /// Checks real tier data and the solver strip of the current window.
    #[must_use]
    pub fn from_window(
        need: TierLessonNeed,
        design: Option<&Design>,
        problem: bool,
        status: &str,
        facets: i32,
    ) -> Self {
        if !design.is_some_and(|design| design.meta.gear_teeth_abs() == 96 && need.expected_tiers(design)) {
            return Self::WrongTiers;
        }
        let matches_status = if need == TierLessonNeed::RestorePavilion {
            super::GirdleSolveReadback::from_window(None, problem, status, facets).closed
        } else {
            let missing = MissingAnchor { blocks: need.expected_missing() };
            problem && facets == 0 && status == missing.to_string()
        };
        if matches_status { Self::Matched } else { Self::WrongStatus }
    }
}

fn has_girdle_and_pavilion(design: &Design) -> bool {
    has_tier(design, "G1", 90.0, &MAIN, |tier| {
        tier.constraint == MeetConstraint::ScaleReference(1.0)
    }) && has_tier(design, "P1", -41.0, &MAIN, |tier| meets(tier, "G1"))
}

fn meets(tier: &ConstraintTier, target: &str) -> bool {
    matches!(&tier.constraint, MeetConstraint::MeetNamed(names) if names.as_slice() == [target])
}

fn has_tier(
    design: &Design,
    name: &str,
    angle: f64,
    ring: &[f64],
    constraint: impl FnOnce(&ConstraintTier) -> bool,
) -> bool {
    let mut same_name = design.tiers.iter().filter(|tier| tier.name == name);
    let Some(tier) = same_name.next() else {
        return false;
    };
    same_name.next().is_none()
        && tier.detached.is_empty()
        && tier.angle_deg.to_bits() == angle.to_bits()
        && tier.indices.len() == ring.len()
        && ring.iter().all(|index| {
            tier.indices.iter().any(|at| at.rem_euclid(96.0).to_bits() == index.to_bits())
        })
        && constraint(tier)
}

fn teaching_pavilion(design: &Design, restored: bool) -> bool {
    let Some(spec) = TEMPLATES.iter().find(|spec| spec.name == "Rich Teaching Design") else {
        return false;
    };
    let original = spec.tiers();
    let Some(pavilion) = original.iter().find(|tier| tier.name == "Pavilion Main") else {
        return false;
    };
    design.tiers.len() == original.len()
        && original.iter().filter(|tier| tier.name != "Pavilion Main").all(|tier| {
            has_tier(design, &tier.name, tier.angle_deg, &tier.indices, |live| live.constraint == tier.constraint)
        })
        && has_tier(design, "P1", -41.0, &pavilion.indices, |tier| {
            if restored { tier.constraint == pavilion.constraint } else { meets(tier, "Girdle") }
        })
}

/// Returns the solver expectation for an exact authored tier lesson action or reading step.
///
/// # Errors
/// A covered step no longer has the title and input recipe the expectation was written against.
pub fn authored_tier_need(guide: &Guide, index: usize) -> Result<SettleNeed, &'static str> {
    use TierLessonNeed::{
        AddCrown, AddPavilion, EditPavilionMeet, ReadThreeTiers, RestorePavilion,
    };
    let (title, recipe, need) = match (guide.id.as_str(), index) {
        ("tiers-add-a-tier", 2) => (
            "Add a pavilion tier", Some(Perform::add_tier("41", 1, "G1", "P1", MAIN_TEXT)),
            AddPavilion,
        ),
        ("tiers-index-shorthands", 2) => (
            "Repeat with a fold count", Some(Perform::add_tier("41", 1, "G1", "P1", "12 x8")),
            AddPavilion,
        ),
        ("tiers-add-a-tier", 3) => (
            "Add a crown tier", Some(Perform::add_tier("34.5", 1, "G1", "C1", MAIN_TEXT)),
            AddCrown { star: false },
        ),
        ("tiers-index-shorthands", 3) => (
            "Start a ring anywhere", Some(Perform::add_tier("34.5", 1, "G1", "C1", "6 x8")),
            AddCrown { star: true },
        ),
        ("tiers-add-a-tier", 4) => ("Your first three tiers", None, ReadThreeTiers { star: false }),
        ("tiers-index-shorthands", 4) => ("Mix them freely", None, ReadThreeTiers { star: true }),
        ("tiers-edit-a-tier", 2) => (
            "Change what it meets", Some(Perform::Tier(TierEntry::of("P1").meets(1, "Girdle"))),
            EditPavilionMeet,
        ),
        ("tiers-edit-a-tier", 3) => ("Take it back with Undo", Some(Perform::undo()), RestorePavilion),
        _ => return Ok(SettleNeed::Observe),
    };
    guide.steps.get(index)
        .is_some_and(|step| step.title == title && step.perform == recipe)
        .then_some(SettleNeed::TierLesson(need))
        .ok_or("the authored tier lesson step changed")
}

pub(super) fn tier_outcome(
    before: SettleMark,
    need: TierLessonNeed,
    solved: &SolveFacts,
) -> Result<(), &'static str> {
    let (Some(prior), Some(current)) = (before.design, solved.design) else {
        return Err("the tier lesson has no current editor design");
    };
    let same_document = before.epoch.is_some() && solved.epoch == before.epoch;
    let proper_revision = if need.edits() { current > prior } else { current == prior };
    if !same_document || !proper_revision {
        return Err("the tier lesson settled against the wrong editor revision");
    }
    let fresh = if need.edits() {
        new_generation(before.solve, solved.generation)
    } else {
        before.solve == solved.generation
    };
    if !fresh || solved.canceled {
        return Err("the tier lesson did not keep its expected solve outcome");
    }
    let badge = if need == TierLessonNeed::RestorePavilion { SolveBadge::Solved } else { SolveBadge::Failed };
    if solved.badge != badge || solved.tier_lesson != TierLessonReadback::Matched {
        return Err(match solved.tier_lesson {
            TierLessonReadback::WrongTiers => "the tier lesson did not keep its authored tiers",
            _ => "the tier lesson did not show its exact solver outcome",
        });
    }
    Ok(())
}
