//! Why the last action gave no new recipe, and the sentence that says so.

use pleochroma::optics::chromophore::{PhysicsSolveError, solver::UnresolvedReason};

use crate::gui::optics::physics_solver::SolveFailure;

/// Why the last action gave no new recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Failure {
    /// The search for a picked color ended without a recipe.
    Search(SolveFailure),
    /// The cutter stopped the search before it had found one.
    Stopped,
    /// A changed recipe did not resolve.
    Refused(RefusedAction),
}

/// The action whose changed recipe did not resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RefusedAction {
    /// Any edit without a sentence of its own.
    Edit,
    /// The total slider.
    Total,
    /// Update to Current Data.
    Update,
    /// A recipe of the found list.
    Choose,
}

impl Failure {
    /// The sentence the cutter reads.
    #[must_use]
    pub(super) fn sentence(&self) -> String {
        match self {
            Self::Refused(action) => action.sentence().to_owned(),
            Self::Stopped => "The search was stopped before it found a recipe.".to_owned(),
            Self::Search(SolveFailure::Lost(lost)) => {
                lost.sentence("The color could not be calculated")
            }
            Self::Search(SolveFailure::Solver(error)) => solver_sentence(*error).to_owned(),
        }
    }
}

impl RefusedAction {
    const fn sentence(self) -> &'static str {
        match self {
            Self::Edit => "The change was not applied: the recipe does not fit the color data.",
            Self::Total => "The total was not changed: the recipe does not fit the color data.",
            Self::Update => {
                "The recipe was not updated: it does not fit the current color data."
            }
            Self::Choose => "This recipe cannot be used: it does not fit the current color data.",
        }
    }
}

/// What an error of the solver means to the cutter, in the words of the dialog's controls.
const fn solver_sentence(error: PhysicsSolveError) -> &'static str {
    match error {
        PhysicsSolveError::Cancelled => "The color calculation was cancelled.",
        PhysicsSolveError::UnknownHost => {
            "No recipe was found: the color data do not know this host crystal."
        }
        PhysicsSolveError::InvalidReferencePath => {
            "No recipe was found: the equivalent path must be longer than 0 mm."
        }
        PhysicsSolveError::NonFiniteInput | PhysicsSolveError::InvalidWeight => {
            "No recipe was found: the picked color or a locked amount is not a usable number."
        }
        PhysicsSolveError::InfeasibleLocks => {
            "No recipe was found: the locked amounts are more than this host can hold. Unlock \
             or lower one."
        }
        PhysicsSolveError::NoVerifiedRecipe { capped: true, .. }
        | PhysicsSolveError::NoVerifiedRecipe {
            capped: false,
            reason: UnresolvedReason::BudgetExhausted,
        } => "No recipe was found within the Search Budget. Raise it and solve again.",
        PhysicsSolveError::NoVerifiedRecipe {
            capped: false,
            reason: UnresolvedReason::NoEligibleCandidate,
        } => "No recipe was found: no combination of elements is possible with these settings.",
        PhysicsSolveError::NoVerifiedRecipe {
            capped: false,
            reason: UnresolvedReason::ResolutionFailed | UnresolvedReason::NonFiniteColor,
        }
        | PhysicsSolveError::RecipeDidNotResolve
        | PhysicsSolveError::NonFiniteResult => {
            "No recipe was found: the color of the candidates could not be calculated."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::background::Lost;

    fn solver(error: PhysicsSolveError) -> Failure {
        Failure::Search(SolveFailure::Solver(error))
    }

    fn unresolved(capped: bool, reason: UnresolvedReason) -> Failure {
        solver(PhysicsSolveError::NoVerifiedRecipe { capped, reason })
    }

    /// The refused actions, the stopped search and the lost calculations.
    fn action_rows() -> [(Failure, &'static str); 7] {
        [
            (
                Failure::Refused(RefusedAction::Edit),
                "The change was not applied: the recipe does not fit the color data.",
            ),
            (
                Failure::Refused(RefusedAction::Total),
                "The total was not changed: the recipe does not fit the color data.",
            ),
            (
                Failure::Refused(RefusedAction::Update),
                "The recipe was not updated: it does not fit the current color data.",
            ),
            (
                Failure::Refused(RefusedAction::Choose),
                "This recipe cannot be used: it does not fit the current color data.",
            ),
            (
                Failure::Stopped,
                "The search was stopped before it found a recipe.",
            ),
            (
                Failure::Search(SolveFailure::Lost(Lost::NotStarted("no threads left".into()))),
                "The color could not be calculated: the worker thread could not be created (no \
                 threads left).",
            ),
            (
                Failure::Search(SolveFailure::Lost(Lost::Panicked)),
                "The color could not be calculated: the work stopped because of an internal \
                 error.",
            ),
        ]
    }

    /// Every error of the solver.
    fn solver_rows() -> [(Failure, &'static str); 14] {
        const BUDGET: &str =
            "No recipe was found within the Search Budget. Raise it and solve again.";
        const UNUSABLE: &str =
            "No recipe was found: the picked color or a locked amount is not a usable number.";
        const NOT_CALCULATED: &str =
            "No recipe was found: the color of the candidates could not be calculated.";
        [
            (
                solver(PhysicsSolveError::UnknownHost),
                "No recipe was found: the color data do not know this host crystal.",
            ),
            (
                solver(PhysicsSolveError::InvalidReferencePath),
                "No recipe was found: the equivalent path must be longer than 0 mm.",
            ),
            (solver(PhysicsSolveError::NonFiniteInput), UNUSABLE),
            (solver(PhysicsSolveError::InvalidWeight), UNUSABLE),
            (
                solver(PhysicsSolveError::InfeasibleLocks),
                "No recipe was found: the locked amounts are more than this host can hold. \
                 Unlock or lower one.",
            ),
            (unresolved(false, UnresolvedReason::BudgetExhausted), BUDGET),
            (unresolved(true, UnresolvedReason::NoEligibleCandidate), BUDGET),
            (unresolved(true, UnresolvedReason::ResolutionFailed), BUDGET),
            (
                unresolved(false, UnresolvedReason::NoEligibleCandidate),
                "No recipe was found: no combination of elements is possible with these \
                 settings.",
            ),
            (
                unresolved(false, UnresolvedReason::ResolutionFailed),
                NOT_CALCULATED,
            ),
            (
                unresolved(false, UnresolvedReason::NonFiniteColor),
                NOT_CALCULATED,
            ),
            (
                solver(PhysicsSolveError::RecipeDidNotResolve),
                NOT_CALCULATED,
            ),
            (solver(PhysicsSolveError::NonFiniteResult), NOT_CALCULATED),
            (
                solver(PhysicsSolveError::Cancelled),
                "The color calculation was cancelled.",
            ),
        ]
    }

    #[test]
    fn every_failure_has_its_own_sentence() {
        for (failure, sentence) in action_rows().into_iter().chain(solver_rows()) {
            let said = failure.sentence();
            assert_eq!(said, sentence, "{failure:?}");
            for debug in ["{", "Exhausted", "capped:", "failed ("] {
                assert!(!said.contains(debug), "{said}");
            }
            assert!(said.ends_with('.') && !said.ends_with(".."), "{said}");
        }
    }
}
