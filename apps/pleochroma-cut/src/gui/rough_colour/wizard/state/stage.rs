//! How far the fit of the window has come, as the UI harness reads it.

use super::State;

/// How far the wizard's fit has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitStage {
    /// No fit is shown.
    Absent,
    /// A fit is shown and not yet stored with the saved plan.
    Shown,
    /// The fit is stored with the saved plan.
    Accepted,
}

impl FitStage {
    /// The stage of `state`: without a fit it is [`Absent`](Self::Absent), whatever was accepted
    /// before.
    #[must_use]
    pub const fn of(state: &State) -> Self {
        match &state.fit {
            None => Self::Absent,
            Some(fit) if fit.accepted => Self::Accepted,
            Some(_) => Self::Shown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::test_fixtures::fitted_state;

    #[test]
    fn no_fit_reads_as_absent_whatever_was_accepted_before() {
        assert_eq!(FitStage::of(&State::new()), FitStage::Absent);
        let mut state = fitted_state();
        assert_eq!(FitStage::of(&state), FitStage::Shown);
        state.mark_accepted();
        assert_eq!(FitStage::of(&state), FitStage::Accepted);
        state.forget_fit();
        assert_eq!(FitStage::of(&state), FitStage::Absent);
    }
}
