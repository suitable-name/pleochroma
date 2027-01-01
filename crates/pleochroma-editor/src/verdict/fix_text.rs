//! The words a [`FixAction`] shows: the button's label, its tooltip, and the heading and button
//! of the question asked before a fix is applied ([`super::Reason::confirm`],
//! [`super::FixPlan::confirm`]).

use super::FixAction;
use pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG;

impl FixAction {
    /// The button's label.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::SnapToTeeth { .. } => "Snap to Teeth",
            Self::RemoveVanished { .. } => "Remove",
            Self::MoveAfter { .. } => "Move Later",
            Self::SteepenPavilion { .. } => "Steepen",
            Self::AddTable => "Add a Table",
            Self::SnapToMeets => "Snap to Meets",
            Self::ExplorePaths => "Explore Paths",
        }
    }

    /// What the button does, for its tooltip.
    #[must_use]
    pub fn hint(&self) -> String {
        match self {
            Self::SnapToTeeth { .. } => {
                "Moves each index position of this tier to the nearest gear tooth.".to_string()
            }
            Self::RemoveVanished { .. } => {
                "Removes the facets that are cut away. One undo brings them back.".to_string()
            }
            Self::MoveAfter { .. } => {
                "Moves this tier to just after the tier it meets, so that tier is cut first."
                    .to_string()
            }
            Self::SteepenPavilion { .. } => format!(
                "Raises this tier to the critical angle plus {SAFE_MARGIN_DEG:.0} degrees. It \
                 turns about its girdle corners, so the girdle outline stays where it is."
            ),
            Self::AddTable => {
                "Adds a flat table facet at a height that keeps all the crown facets.".to_string()
            }
            Self::SnapToMeets => {
                "Moves the depth of each tier with no meet point, when one is close, so it cuts \
                 to the nearest point already on the stone. One undo puts the depths back."
                    .to_string()
            }
            Self::ExplorePaths => {
                "Opens Paths, which looks for different ways to continue this design. Nothing \
                 changes until you apply a path."
                    .to_string()
            }
        }
    }

    /// Whether the fix opens the Paths mode instead of planning an edit. A caller that runs a
    /// fix checks this first and never hands such a fix to [`super::plan_fix`].
    #[must_use]
    pub const fn opens_paths(&self) -> bool {
        matches!(self, Self::ExplorePaths)
    }

    /// Whether the question for this fix comes with its plan ([`super::FixPlan::confirm`]) and
    /// is asked once planning is done, before the edit is applied: the snap to meet points
    /// names what only planning finds (the facets a snap cuts away). A reason whose fix asks
    /// after planning carries no question of its own ([`super::Reason::confirm`] is `None` for
    /// it), so a caller skips the reason's question for such a fix and asks the plan's. A caller
    /// asks [`super::FixPlan::confirm`] whenever it is `Some`, whatever this says.
    #[must_use]
    pub const fn asks_after_planning(&self) -> bool {
        matches!(self, Self::SnapToMeets)
    }

    /// The heading of the question asked before a Fix is applied, for a reason (or a plan)
    /// that carries one.
    #[must_use]
    pub const fn confirm_heading(&self) -> &'static str {
        match self {
            Self::SnapToTeeth { .. } => "Snap to Gear Teeth?",
            Self::RemoveVanished { .. } => "Remove What Is Cut Away?",
            Self::SnapToMeets => "Move Depths to Meet Points?",
            Self::MoveAfter { .. }
            | Self::SteepenPavilion { .. }
            | Self::AddTable
            | Self::ExplorePaths => "Apply This Fix?",
        }
    }

    /// The button that runs the fix in that question.
    #[must_use]
    pub const fn confirm_button(&self) -> &'static str {
        match self {
            Self::SnapToTeeth { .. } => "Snap",
            Self::RemoveVanished { .. } => "Remove",
            Self::SnapToMeets => "Move",
            Self::MoveAfter { .. }
            | Self::SteepenPavilion { .. }
            | Self::AddTable
            | Self::ExplorePaths => "Apply",
        }
    }
}
