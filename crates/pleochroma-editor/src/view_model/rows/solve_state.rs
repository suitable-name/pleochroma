//! Where a tier stands after the last solve, and the sentence that says so.

use crate::view_model::TierRow;

/// Where a tier stands after the last solve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TierSolveState {
    /// No solve has placed this tier.
    #[default]
    NotSolved,
    /// The depth shown is from the solve before the last change.
    Stale,
    /// The design could not be solved, for a reason that is not this tier's own anchor.
    Blocked,
    /// The tier's block has no anchor.
    NeedsAnchor,
    /// The solver could not place this tier.
    Failed,
    /// No meet point was found, so the depth is an estimate.
    Estimated,
    /// The solver placed this tier.
    Solved,
    /// A concave tier: cut with a tool, so there is no depth to solve.
    ToolCut,
}

impl TierSolveState {
    /// Whether the tier cannot be cut as it stands: the browser's red mark.
    #[must_use]
    pub const fn is_problem(self) -> bool {
        matches!(self, Self::NeedsAnchor | Self::Blocked | Self::Failed)
    }

    /// Whether there is nothing to say about the solve of the tier.
    const fn is_settled(self) -> bool {
        matches!(self, Self::Solved | Self::ToolCut)
    }
}

impl TierRow {
    /// The sentence of the tier's state mark: what the solve gave, then the tier's warning on a
    /// line of its own. A settled tier with a warning says the warning alone.
    #[must_use]
    pub fn state_text(&self) -> String {
        if self.solve_state.is_settled() && !self.warning_text.is_empty() {
            return self.warning_text.clone();
        }
        let detail = &self.strategy_detail;
        let mut text = match self.solve_state {
            TierSolveState::NotSolved => "Not solved yet.".to_owned(),
            TierSolveState::Stale => "Not solved yet since the last change. The depth shown is \
                                      from the solve before it."
                .to_owned(),
            TierSolveState::Blocked => format!("Not solved. {detail}"),
            TierSolveState::NeedsAnchor => format!("Needs an anchor. {detail}"),
            TierSolveState::Failed => failed_text(detail),
            TierSolveState::Estimated => "No meet point was found, so the depth is an estimate. \
                                          Check what this tier meets."
                .to_owned(),
            TierSolveState::Solved => "Solved".to_owned(),
            TierSolveState::ToolCut => "Cut with a tool. There is no depth to solve.".to_owned(),
        };
        if !self.warning_text.is_empty() {
            text.push('\n');
            text.push_str(&self.warning_text);
        }
        text
    }

    /// Whether the state mark asks for a look: a warning, or a tier that is neither solved nor
    /// cut with a tool.
    #[must_use]
    pub const fn needs_look(&self) -> bool {
        !self.warning_text.is_empty() || !self.solve_state.is_settled()
    }
}

/// The sentence of a tier the solver failed on, ending in exactly one full stop. A detail that
/// already says what the solver could not do stands alone.
fn failed_text(detail: &str) -> String {
    let detail = detail.trim_end_matches(['.', ' ']);
    if detail.is_empty() {
        "The solver could not place this tier.".to_owned()
    } else if detail.starts_with("The solver could not ") {
        format!("{detail}.")
    } else {
        format!("The solver could not place this tier: {detail}.")
    }
}
