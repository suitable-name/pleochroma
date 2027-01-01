//! The counting rules of the `manufacturability_corpus_probe` example, kept here so they are tested.
//!
//! An example is not run by the test gate. The rules are: how the catalogue is found, how a
//! solve's error is counted, which count divides a time or a share.
//!
//! Compiled for this crate's tests and with the `test-fixtures` feature, which the examples get
//! through the crate's own dev-dependency.

use crate::DesignSolveError;
use std::time::Duration;

/// A share in percent: `n` of `total`, `0` when `total` is zero.
#[must_use]
pub fn pct(n: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        100.0 * n as f64 / total as f64
    }
}

/// Why no catalogue was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogueError {
    /// A path was given (argument or `FACET_DIAGRAMS_DB`) and no file is there.
    Missing(String),
    /// Nothing was given and no `facet_diagrams.sqlite` is in the working directory or one of
    /// its two parents.
    NotFound,
}

impl std::fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "No catalogue file at {path}."),
            Self::NotFound => write!(
                f,
                "No facet_diagrams.sqlite found. Pass its path as the first argument, set \
                 FACET_DIAGRAMS_DB, or run from a directory that holds it (or whose parent does)."
            ),
        }
    }
}

/// The catalogue to read: the argument `given`, else the `FACET_DIAGRAMS_DB` value `from_env`.
///
/// Else `facet_diagrams.sqlite` in the working directory or one of its two parents. `exists`
/// says whether a file is there.
///
/// # Errors
///
/// [`CatalogueError::Missing`] for a given path with no file, [`CatalogueError::NotFound`]
/// when nothing was given and no default exists.
pub fn catalogue_path(
    given: Option<String>,
    from_env: Option<String>,
    exists: impl Fn(&str) -> bool,
) -> Result<String, CatalogueError> {
    if let Some(path) = given.or(from_env) {
        return if exists(&path) {
            Ok(path)
        } else {
            Err(CatalogueError::Missing(path))
        };
    }
    [
        "facet_diagrams.sqlite",
        "../facet_diagrams.sqlite",
        "../../facet_diagrams.sqlite",
    ]
    .into_iter()
    .find(|candidate| exists(candidate))
    .map(str::to_owned)
    .ok_or(CatalogueError::NotFound)
}

/// What became of the designs of the solve sample.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SolveTally {
    /// Designs whose file parsed: the ones that were solved.
    pub attempted: usize,
    /// Files that did not parse.
    pub parse_failed: usize,
    /// Designs that solved.
    pub solved_ok: usize,
    /// Designs whose solve stopped for a missing anchor.
    pub missing_anchor: usize,
    /// Designs whose solve stopped for any other reason.
    pub other_solve_error: usize,
}

impl SolveTally {
    /// Counts one file: one that parsed is to be solved.
    pub const fn file(&mut self, parsed: bool) {
        if parsed {
            self.attempted += 1;
        } else {
            self.parse_failed += 1;
        }
    }

    /// Counts the outcome of one solve and hands the solution on when there is one.
    pub fn solve<T>(&mut self, result: Result<T, DesignSolveError>) -> Option<T> {
        match result {
            Ok(solved) => {
                self.solved_ok += 1;
                Some(solved)
            }
            Err(DesignSolveError::MissingAnchor(_)) => {
                self.missing_anchor += 1;
                None
            }
            Err(_) => {
                self.other_solve_error += 1;
                None
            }
        }
    }

    /// The average time per design: `elapsed` over the designs that parsed, because only
    /// those were solved.
    #[must_use]
    pub fn seconds_per_design(&self, elapsed: Duration) -> f64 {
        elapsed.as_secs_f64() / self.attempted.max(1) as f64
    }
}

/// The designs of the whole corpus that parsed, and how many of them name a meet or order one
/// out of turn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MeetTally {
    /// Files that parsed.
    pub parsed: usize,
    /// Designs with at least one named meet.
    pub with_named: usize,
    /// Designs with at least one meet that refers forward or to itself.
    pub with_out_of_order: usize,
}

impl MeetTally {
    /// The share of the parsed designs that name a meet.
    #[must_use]
    pub fn named_pct(&self) -> f64 {
        pct(self.with_named, self.parsed)
    }

    /// The share, among the designs that name a meet, that order one out of turn.
    #[must_use]
    pub fn out_of_order_pct(&self) -> f64 {
        pct(self.with_out_of_order, self.with_named)
    }
}

#[cfg(test)]
mod tests;
