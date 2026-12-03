//! Applying a path: one edit, one undo step (blueprint 3.2, 5.3 and 7.1).
//!
//! A path carries its complete design. [`plan_apply`] turns it into the single edit that makes the
//! open design that design, through [`crate::variants::replacement_edit`], which tries the edit on
//! a scratch copy first. The caller holds a "Before Design Paths" trial, applies the edit with the
//! label ([`ApplyPlan::label`]) as one history step, and records a "Design Path" trial; the
//! generation check against the run is the caller's.

use super::text::path_title;
use crate::{trials::TrialOrigin, variants::replacement_edit};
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
    match replacement_edit(current, &path.design) {
        Ok(Some(edit)) => Ok(ApplyPlan {
            edit,
            label: apply_label(path),
            before_origin: TrialOrigin::BeforePaths,
            applied_origin: TrialOrigin::PathCandidate,
        }),
        Ok(None) => Err(ApplyError::SameDesign),
        Err(reason) => Err(ApplyError::Refused(reason)),
    }
}
