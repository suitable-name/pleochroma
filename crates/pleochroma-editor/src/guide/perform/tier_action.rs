//! Resolve a lesson's tier controls against the live session. A front end can invoke its
//! callbacks with the resolved gesture. A caller without widgets can apply it here.

use super::tier_position;
use crate::{
    EditorSession,
    adoption::adopt_all_targets,
    depth_rule::{DepthSource, depth_source},
    edit_error_text::edit_error_text,
    guide::TIERS_MULTI_SELECTED,
    loading::eval_number,
};
use pleochroma::geometry::meet_solver::SolveStrategy;
use std::collections::BTreeSet;

/// One of the controls under Facets.
#[derive(Clone, Debug, PartialEq)]
pub enum FacetAction {
    /// Text in the position box, including any arithmetic, followed by + Add.
    Add(String),
    /// The x on an attached chip, removing its ring when complete.
    Remove(f64),
    /// The x on a detached chip, which must leave the rest of the ring alone.
    RemoveDetached(f64),
    /// Detach just this chip from its ring.
    Detach(f64),
    /// Move the ring by this signed number of teeth.
    Rotate(f64),
    /// Reflect the current positions about zero.
    Mirror,
}

/// Tier operations outside the Tier form. The toolbar actions name the required group
/// so a change of selection cannot offset or delete unrelated rows.
#[derive(Clone, Debug, PartialEq)]
pub enum TierAction {
    /// A chip or button in the selected tier's Facets panel.
    Facet {
        /// The row to pick in the table.
        tier: String,
        /// The control to use.
        action: FacetAction,
    },
    /// Use the row menu of the first tier that Adopt All would change.
    AdoptOne,
    /// Pin the current solved mast of this tier.
    PinSolved(String),
    /// Tick these two rows, replacing any previous group.
    SelectPair([String; 2]),
    /// Offset the displayed angles of the ticked tiers together.
    OffsetSelected {
        /// The two tiers that must still be ticked.
        tiers: [String; 2],
        /// The amount to add to each displayed angle.
        degrees: f64,
    },
    /// Delete the group only while these two rows alone are ticked.
    DeleteSelected([String; 2]),
}

/// The callback arguments for a single action. Row numbers are zero-based and only valid
/// until the next design or selection change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TierGesture {
    /// Press + Add after evaluating the position field.
    Add {
        /// The tier row.
        tier: usize,
        /// The evaluated position in teeth.
        position: f64,
    },
    /// Press the x on the chip.
    Remove {
        /// The tier row.
        tier: usize,
        /// The chip's position in teeth.
        position: f64,
    },
    /// Press Detach on the chip.
    Detach {
        /// The tier row.
        tier: usize,
        /// The chip's position in teeth.
        position: f64,
    },
    /// Rotate the tier's positions.
    Rotate {
        /// The tier row.
        tier: usize,
        /// The signed number of teeth.
        teeth: f64,
    },
    /// Mirror the positions of this row.
    Mirror(usize),
    /// Adopt this row's imported meet.
    Adopt(usize),
    /// Pin this row at the depth of the current solve.
    Pin(usize),
    /// Replace the ticked group with these rows.
    SelectPair([usize; 2]),
    /// Offset the ticked group by this many degrees.
    OffsetSelected(f64),
    /// Delete the ticked group.
    DeleteSelected,
}

/// What changed after a successful tier action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TierEffect {
    /// An edit to existing tiers invalidated the previous solve.
    Edited,
    /// Only the ticks changed. Report the selection to the current step.
    MultiSelected,
    /// The selected rows were removed.
    Deleted,
}

impl TierEffect {
    /// The event to report to the guide. Edits are checked against the design itself.
    #[must_use]
    pub const fn event(self) -> Option<&'static str> {
        match self {
            Self::MultiSelected => Some(TIERS_MULTI_SELECTED),
            Self::Edited | Self::Deleted => None,
        }
    }
}

fn chip_position(text: &str) -> Result<f64, String> {
    let position = eval_number(text, None).map_err(|error| error.message("Position", text))?;
    if !position.is_finite() {
        return Err("The facet position must be finite.".to_owned());
    }
    Ok(position)
}

impl TierAction {
    pub(super) fn problem(&self) -> Option<String> {
        self.field_problem().or_else(|| match self {
            Self::Facet {
                action: FacetAction::Add(text),
                ..
            } => chip_position(text).err(),
            _ => None,
        })
    }

    fn field_problem(&self) -> Option<String> {
        match self {
            Self::Facet { tier, .. } | Self::PinSolved(tier) if tier.trim().is_empty() => {
                Some("a tier action needs the name of the row".to_owned())
            }
            Self::Facet { action, .. } => match action {
                FacetAction::Remove(p)
                | FacetAction::RemoveDetached(p)
                | FacetAction::Detach(p)
                    if !p.is_finite() =>
                {
                    Some("a chip needs a finite position".to_owned())
                }
                FacetAction::Rotate(n) if !n.is_finite() || *n == 0.0 => {
                    Some("a rotation needs a finite, nonzero number of teeth".to_owned())
                }
                _ => None,
            },
            Self::OffsetSelected { degrees, .. } if !degrees.is_finite() || *degrees == 0.0 => {
                Some("an offset needs a finite, nonzero number of degrees".to_owned())
            }
            Self::SelectPair([a, b])
            | Self::DeleteSelected([a, b])
            | Self::OffsetSelected { tiers: [a, b], .. } => (a.trim().is_empty()
                || b.trim().is_empty()
                || a.trim().eq_ignore_ascii_case(b.trim()))
            .then(|| "a pair needs two distinct tier names".to_owned()),
            _ => None,
        }
    }

    /// Resolve names, imported meets, the position expression and the current selection
    /// immediately before dispatching to the editor controls.
    ///
    /// # Errors
    ///
    /// A field is invalid, a required row or chip is missing, or the operation is unavailable.
    pub fn resolve(&self, session: &EditorSession) -> Result<TierGesture, String> {
        if let Some(problem) = self.field_problem() {
            return Err(problem);
        }
        let design = &session.design;
        let row = |name: &str| {
            tier_position(design, name)
                .ok_or_else(|| format!("There is no tier called '{}'.", name.trim()))
        };
        let pair = |[a, b]: &[String; 2]| {
            let rows = [row(a)?, row(b)?];
            if rows[0] == rows[1] {
                return Err("Tick two different tiers.".to_owned());
            }
            Ok(rows)
        };
        match self {
            Self::Facet { tier, action } => {
                let tier = row(tier)?;
                let current = &design.tiers[tier];
                match action {
                    FacetAction::Add(text) => Ok(TierGesture::Add {
                        tier,
                        position: chip_position(text)?,
                    }),
                    FacetAction::Remove(p)
                    | FacetAction::RemoveDetached(p)
                    | FacetAction::Detach(p)
                        if !current.indices.contains(p) =>
                    {
                        Err(format!("There is no chip at position {p}."))
                    }
                    FacetAction::Remove(p) | FacetAction::Detach(p)
                        if current.detached.contains(p) =>
                    {
                        Err(format!("The facet at position {p} is already detached."))
                    }
                    FacetAction::RemoveDetached(p) if !current.detached.contains(p) => {
                        Err(format!("Detach the facet at position {p} first."))
                    }
                    FacetAction::Remove(position) | FacetAction::RemoveDetached(position) => {
                        Ok(TierGesture::Remove {
                            tier,
                            position: *position,
                        })
                    }
                    FacetAction::Detach(position) => Ok(TierGesture::Detach {
                        tier,
                        position: *position,
                    }),
                    FacetAction::Rotate(teeth) => Ok(TierGesture::Rotate {
                        tier,
                        teeth: *teeth,
                    }),
                    FacetAction::Mirror => Ok(TierGesture::Mirror(tier)),
                }
            }
            Self::AdoptOne => adopt_all_targets(design, None)
                .into_iter()
                .next()
                .map(TierGesture::Adopt)
                .ok_or_else(|| "No tier has an imported meet to adopt.".to_owned()),
            Self::PinSolved(name) => {
                let tier = row(name)?;
                if matches!(depth_source(design, tier), Some(DepthSource::Depth(_))) {
                    return Err(format!("{name} already has a pinned depth."));
                }
                Ok(TierGesture::Pin(tier))
            }
            Self::SelectPair(tiers) => pair(tiers).map(TierGesture::SelectPair),
            Self::OffsetSelected { tiers, .. } | Self::DeleteSelected(tiers)
                if session.multi_selected != BTreeSet::from(pair(tiers)?) =>
            {
                Err(format!("Tick only {} and {} first.", tiers[0], tiers[1]))
            }
            Self::OffsetSelected { degrees, .. } => Ok(TierGesture::OffsetSelected(*degrees)),
            Self::DeleteSelected(_) => Ok(TierGesture::DeleteSelected),
        }
    }

    /// Perform this action through the editor, using the same rows and inputs as the UI.
    ///
    /// # Errors
    ///
    /// The gesture cannot be resolved, the current mast is unavailable, or the edit was refused.
    pub fn apply(&self, session: &mut EditorSession) -> Result<TierEffect, String> {
        let edit = match self.resolve(session)? {
            TierGesture::Add { tier, position } => session.design.add_orbit_member(tier, position),
            TierGesture::Remove { tier, position } => {
                session.design.remove_orbit_member(tier, position)
            }
            TierGesture::Detach { tier, position } => {
                session.design.detach_orbit_member(tier, position)
            }
            TierGesture::Rotate { tier, teeth } => session.design.rotate_indices(tier, teeth),
            TierGesture::Mirror(tier) => session.design.mirror_indices(tier),
            TierGesture::Adopt(tier) => {
                if !session
                    .adopt_imported_meet(tier)
                    .map_err(|error| edit_error_text(&session.design, &error))?
                {
                    return Err("This tier has no imported meet to adopt.".to_owned());
                }
                return Ok(TierEffect::Edited);
            }
            TierGesture::Pin(tier) => {
                let solved = session.design.solve().map_err(|error| error.to_string())?;
                let mast = solved
                    .get(tier)
                    .filter(|row| {
                        row.mast.is_finite()
                            && !matches!(
                                row.strategy,
                                SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
                            )
                    })
                    .ok_or("The tier needs a solved depth before it can be pinned.")?
                    .mast;
                session
                    .pin_tier(tier, mast)
                    .map_err(|error| edit_error_text(&session.design, &error))?
                    .ok_or("The solved depth cannot be pinned.")?;
                return Ok(TierEffect::Edited);
            }
            TierGesture::SelectPair(rows) => {
                session.multi_selected = rows.into();
                return Ok(TierEffect::MultiSelected);
            }
            TierGesture::OffsetSelected(degrees) => {
                let rows: Vec<_> = session.multi_selected.iter().copied().collect();
                let result = session.offset_displayed_angles(&rows, degrees);
                result
                    .map_err(|error| edit_error_text(&session.design, &error))?
                    .and_then(|outcome| outcome.change)
                    .ok_or("The selected angles could not be moved.")?;
                return Ok(TierEffect::Edited);
            }
            TierGesture::DeleteSelected => {
                session
                    .remove_multi_selected()
                    .map_err(|error| error.to_string())?
                    .ok_or("No tiers are selected.")?;
                return Ok(TierEffect::Deleted);
            }
        };
        edit.and_then(|edit| session.apply(edit))
            .map_err(|error| edit_error_text(&session.design, &error))?;
        Ok(TierEffect::Edited)
    }
}
