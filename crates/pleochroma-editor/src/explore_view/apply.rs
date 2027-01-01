//! Applying a path: one edit, one undo step.
//!
//! A path carries its complete design. [`plan_apply`] turns it into the single edit that makes the
//! open design that design, through [`crate::variants::replacement_edit`], which tries the edit on
//! a scratch copy first. The caller holds a "Before Design Paths" trial, applies the edit with the
//! label ([`ApplyPlan::label`]) as one history step, and records a "Design Path" trial; the
//! generation check against the run is the caller's. A path of several steps can also be applied
//! up to one of its steps ([`plan_apply_step`]), as one history step named by the chain up to there.

use super::text::path_title;
use crate::{
    trials::TrialOrigin,
    variants::{ReplacementSource, replacement_edit},
};
use pleochroma_cut_core::{Design, Edit, explore::Path};

/// Why a path cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The open design already is the path's design: there is no step to undo.
    SameDesign,
    /// The design cannot take the path; the sentence says why.
    Refused(String),
}

impl ApplyError {
    /// The sentence for the toast.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::SameDesign => "This path is already your design.".to_owned(),
            Self::Refused(reason) => reason.clone(),
        }
    }
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

/// What the caller does to apply a path.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyPlan {
    /// The one edit that turns the open design into the path's.
    pub edit: Edit,
    /// The words of the history step: `Apply Design Path "Culet facets"`.
    pub label: String,
    /// The origin of the trial held just before the apply: "Before Design Paths".
    pub before_origin: TrialOrigin,
    /// The origin of the trial recorded after it: "Design Path".
    pub applied_origin: TrialOrigin,
}

/// The words of the history step for applying `path`.
#[must_use]
pub fn apply_label(path: &Path) -> String {
    format!(
        "Apply Design Path \"{}\"",
        path_title(&path.chain, path.family)
    )
}

/// The plan to apply `path` to `current`.
///
/// # Errors
///
/// [`ApplyError::SameDesign`] when `current` already is the path's design, and
/// [`ApplyError::Refused`] with the replacement's own sentence when the design cannot take it.
pub fn plan_apply(current: &Design, path: &Path) -> Result<ApplyPlan, ApplyError> {
    plan_for(current, &path.design, apply_label(path))
}

/// The title of `path` up to its `step`, counted from 1, as its card would read.
///
/// The chain is the Explore Further prefix and the first `step` steps of this run.
#[must_use]
pub fn step_title(path: &Path, step: usize) -> String {
    let prefix = path.chain.len().saturating_sub(path.steps.len());
    let end = prefix.saturating_add(step).min(path.chain.len());
    let family = step
        .checked_sub(1)
        .and_then(|index| path.steps.get(index))
        .map_or(path.family, |entry| entry.family);
    let chain = path.chain.get(..end).unwrap_or(path.chain.as_slice());
    path_title(chain, family)
}

/// The words of the history step for applying `path` up to its `step`, counted from 1.
///
/// The title is [`step_title`]. The last step gives the words of [`apply_label`].
#[must_use]
pub fn apply_step_label(path: &Path, step: usize) -> String {
    format!("Apply Design Path \"{}\"", step_title(path, step))
}

/// The plan to apply `path` up to its `step` (counted from 1) to `current`.
///
/// The design is the one after that step. The last step gives the plan of [`plan_apply`].
///
/// # Errors
///
/// [`ApplyError::Refused`] ("This step is not part of the path.") for a step the path does not
/// have, [`ApplyError::SameDesign`] when `current` already is that step's design, and
/// [`ApplyError::Refused`] with the replacement's own sentence when the design cannot take it.
pub fn plan_apply_step(
    current: &Design,
    path: &Path,
    step: usize,
) -> Result<ApplyPlan, ApplyError> {
    let entry = step
        .checked_sub(1)
        .and_then(|index| path.steps.get(index))
        .ok_or_else(|| ApplyError::Refused("This step is not part of the path.".to_owned()))?;
    plan_for(current, &entry.design, apply_step_label(path, step))
}

/// The plan that makes `current` the design `target`, with the history step's `label`.
fn plan_for(current: &Design, target: &Design, label: String) -> Result<ApplyPlan, ApplyError> {
    match replacement_edit(current, target) {
        Ok(Some(edit)) => Ok(ApplyPlan {
            edit,
            label,
            before_origin: TrialOrigin::BeforePaths,
            applied_origin: TrialOrigin::PathCandidate,
        }),
        Ok(None) => Err(ApplyError::SameDesign),
        Err(refusal) => Err(ApplyError::Refused(
            refusal.sentence(ReplacementSource::DesignPath),
        )),
    }
}
