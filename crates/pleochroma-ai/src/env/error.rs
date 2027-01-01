//! The error an environment constructor returns instead of training on a broken design.

use pleochroma_cut_core::DesignSolveError;
use std::fmt;

/// Why an environment could not be built from a design and a configuration.
///
/// Constructors reject unsolvable, open, unscorable or frozen designs and designs whose
/// immutable preservation baseline cannot be captured. A no-light base design is valid and is
/// scored normally.
#[derive(Debug)]
pub enum EnvError {
    /// The design exceeds an explicit observation capacity or cannot be represented.
    UnsupportedDesign(String),
    /// The base design does not solve into masts.
    Unsolvable(DesignSolveError),
    /// The base design solves but its planes do not bound a closed solid.
    NotClosed,
    /// The base design is a closed solid but its optical score is not a finite number.
    NonFiniteScore,
    /// The owning run withdrew this in-flight environment operation.
    Cancelled,
    /// The immutable preservation baseline could not be captured from the base design.
    InvalidBaseline(String),
    /// No tier has an executable policy coordinate after geometry, hinge, requested
    /// bounds and numeric representation are checked.
    NoMovableTiers,
    /// Kept for compatibility. No current constructor returns it: no-light designs are valid.
    NoLightReturn,
    /// A configuration value is out of range; the text names it.
    InvalidConfig(&'static str),
}

impl fmt::Display for EnvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedDesign(reason) => write!(f, "unsupported design inputs: {reason}"),
            Self::Unsolvable(error) => write!(f, "the base design does not solve: {error}"),
            Self::NotClosed => f.write_str("the base design does not bound a closed solid"),
            Self::Cancelled => f.write_str("environment operation cancelled"),
            Self::NonFiniteScore => {
                f.write_str("the base design's optical score is not a finite number")
            }
            Self::InvalidBaseline(reason) => {
                write!(f, "the base design has no valid preservation baseline: {reason}")
            }
            Self::NoMovableTiers => f.write_str("the base design has no tier the policy can move"),
            Self::NoLightReturn => f.write_str(
                "the base design returns no light face-up (tilt brilliance 0 %): nothing to optimise",
            ),
            Self::InvalidConfig(what) => write!(f, "invalid environment configuration: {what}"),
        }
    }
}

impl std::error::Error for EnvError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unsolvable(error) => Some(error),
            _ => None,
        }
    }
}

/// Why prepared environment work could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedWorkError {
    /// The environment is different or its state has changed since preparation.
    Stale,
    /// The work still has pending phases or optical results.
    NotReady,
}

impl fmt::Display for StagedWorkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stale => "staged work belongs to a different or changed environment",
            Self::NotReady => "staged work is not ready to complete",
        })
    }
}

impl std::error::Error for StagedWorkError {}

/// An externally supplied evaluation total cannot be represented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvaluationCountOverflow;

impl fmt::Display for EvaluationCountOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("candidate evaluation count overflow")
    }
}

impl std::error::Error for EvaluationCountOverflow {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dead_stone_error_names_its_cause() {
        assert_eq!(
            EnvError::NoLightReturn.to_string(),
            "the base design returns no light face-up (tilt brilliance 0 %): nothing to optimise"
        );
    }

    #[test]
    fn invalid_baseline_error_preserves_the_capture_diagnostic() {
        let error = EnvError::InvalidBaseline("fixture capture failure".to_owned());
        assert_eq!(
            error.to_string(),
            "the base design has no valid preservation baseline: fixture capture failure"
        );
    }
}
