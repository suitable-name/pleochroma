//! The table of angle ranges of one design: what it is made from and how it is made.

use crate::app_state::AppState;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, OptimizeOptions};
use pleochroma_editor::optimize_view::{RangeRow, measure_anchor_hinges, range_rows};

/// What a table of angle ranges was made for.
///
/// An answer for another key is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangesKey {
    /// The design generation the table was asked for.
    pub generation: u64,
    /// Whether anchored tiers may vary.
    pub vary_anchored: bool,
}

/// The table of angle ranges of one design, made on a worker.
pub struct RangesJob {
    key: RangesKey,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
}

impl RangesJob {
    /// Takes the design and, if the last solve is of this design, its tiers.
    #[must_use]
    pub fn capture(state: &AppState, vary_anchored: bool) -> Self {
        let generation = state.session.current_generation();
        Self {
            key: RangesKey {
                generation,
                vary_anchored,
            },
            design: state.session.design.clone(),
            solved: state.solve.current_tiers(generation).map(<[_]>::to_vec),
        }
    }

    /// What this job was made for.
    #[must_use]
    pub const fn key(&self) -> RangesKey {
        self.key
    }

    /// The rows of the table.
    ///
    /// With anchored variation the hinges are measured on the solved design, which is
    /// solved here when the captured state had no current solve.
    ///
    /// # Errors
    ///
    /// A message when the design cannot be solved, its masts give no hinges, or a row
    /// cannot be made.
    pub fn rows(self) -> Result<Vec<RangeRow>, String> {
        let mut options = OptimizeOptions {
            vary_anchored: self.key.vary_anchored,
            ..OptimizeOptions::default()
        };
        if self.key.vary_anchored {
            let solved = match self.solved {
                Some(solved) => solved,
                None => self.design.solve().map_err(|error| {
                    format!("The angle ranges need a solved design: {error}")
                })?,
            };
            measure_anchor_hinges(&mut options, &self.design, &solved, None)?;
        }
        range_rows(&self.design, &options)
    }
}

#[cfg(test)]
mod tests;
