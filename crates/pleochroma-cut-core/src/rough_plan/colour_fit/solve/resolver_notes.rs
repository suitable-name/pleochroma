//! What the catalogue resolver did not apply as given.
//!
//! A fit resolves the recipe thousands of times; the warnings of those calls are not collected
//! there. [`FitModel::resolver_notes`](super::models::FitModel::resolver_notes) resolves once at the
//! fitted parameters and turns the outcome into sentences for the report.

use pleochroma::optics::chromophore::{ResolveError, ResolveWarning};

/// What a catalogue resolution says about a recipe that was not applied as given: a skipped
/// treatment, an ignored entry, or a failure (the stone then counts as clear). The band budget
/// and relation notes are not about the input being ignored and are left out.
pub(super) fn resolution_notes(outcome: &Result<Vec<ResolveWarning>, ResolveError>) -> Vec<String> {
    match outcome {
        Ok(warnings) => warnings
            .iter()
            .filter_map(|warning| match warning {
                ResolveWarning::TreatmentSkipped { id, reason } => {
                    Some(format!("the treatment {id} was skipped: {reason}"))
                }
                ResolveWarning::UnknownEntry { id } => Some(format!(
                    "the entry {id} is not selectable in the host and was ignored"
                )),
                _ => None,
            })
            .collect(),
        Err(error) => vec![format!(
            "the recipe could not be resolved ({error}); the stone counts as clear"
        )],
    }
}
