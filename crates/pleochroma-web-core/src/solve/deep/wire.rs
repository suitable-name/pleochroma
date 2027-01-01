//! The wire form of the Deep Solve scores.
//!
//! `pleochroma`'s `Observation` and `ObservationCoverage` serialize through `serde(flatten)`,
//! which writes a map of unknown length, and postcard refuses that (`SerializeSeqLengthUnknown`):
//! a report carrying them could not be encoded at all. The Worker boundary therefore carries
//! these plain mirrors. Every field is a fixed-layout value (varint enum tags, `f64` little
//! endian, `u32` varints, an `Option` tag byte), and the conversion back refuses a score whose
//! counts contradict its status, as the typed `Observation` does.

use pleochroma::{
    geometry::meet_solver::VerificationScore,
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
};
use serde::{Deserialize, Serialize};

/// `ObservationStatus` as a plain enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum StatusWire {
    Measured,
    Estimated(ObservationReason),
    Unavailable(ObservationReason),
    Cancelled(ObservationReason),
    Failed(ObservationReason),
}

/// `ObservationCoverage` as a plain struct; the counts saturate at `u32::MAX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CoverageWire {
    status: StatusWire,
    valid_samples: u32,
    expected_samples: u32,
}

/// `VerificationScore` as a plain struct.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct ScoreWire {
    value: Option<f64>,
    proportions: CoverageWire,
    masts: CoverageWire,
}

impl From<ObservationStatus> for StatusWire {
    fn from(status: ObservationStatus) -> Self {
        match status {
            ObservationStatus::Measured => Self::Measured,
            ObservationStatus::Estimated(reason) => Self::Estimated(reason),
            ObservationStatus::Unavailable(reason) => Self::Unavailable(reason),
            ObservationStatus::Cancelled(reason) => Self::Cancelled(reason),
            ObservationStatus::Failed(reason) => Self::Failed(reason),
        }
    }
}

impl From<StatusWire> for ObservationStatus {
    fn from(status: StatusWire) -> Self {
        match status {
            StatusWire::Measured => Self::Measured,
            StatusWire::Estimated(reason) => Self::Estimated(reason),
            StatusWire::Unavailable(reason) => Self::Unavailable(reason),
            StatusWire::Cancelled(reason) => Self::Cancelled(reason),
            StatusWire::Failed(reason) => Self::Failed(reason),
        }
    }
}

impl From<ObservationCoverage> for CoverageWire {
    fn from(coverage: ObservationCoverage) -> Self {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            status: coverage.status.into(),
            valid_samples: count(coverage.valid_samples),
            expected_samples: count(coverage.expected_samples),
        }
    }
}

impl From<CoverageWire> for ObservationCoverage {
    fn from(coverage: CoverageWire) -> Self {
        Self::new(
            coverage.status.into(),
            coverage.valid_samples as usize,
            coverage.expected_samples as usize,
        )
    }
}

impl From<VerificationScore> for ScoreWire {
    fn from(score: VerificationScore) -> Self {
        Self {
            value: score.proportions.value,
            proportions: score.proportions.coverage.into(),
            masts: score.masts.into(),
        }
    }
}

/// The observation `Observation::new` keeps unchanged, or the refusal of one it would turn
/// into a failure (a value missing or present against its status, or counts against it).
fn checked(value: Option<f64>, coverage: ObservationCoverage) -> Result<Observation<f64>, String> {
    let observation = Observation::new(value, coverage);
    if observation.value == value && observation.coverage == coverage {
        Ok(observation)
    } else {
        Err("a Deep Solve score contradicts its own status".to_owned())
    }
}

impl TryFrom<ScoreWire> for VerificationScore {
    type Error = String;

    fn try_from(wire: ScoreWire) -> Result<Self, String> {
        let proportions = checked(wire.value, wire.proportions.into())?;
        // The masts carry no value; a placeholder checks their counts against their status.
        let masts: ObservationCoverage = wire.masts.into();
        let needs_value = matches!(
            masts.status,
            ObservationStatus::Measured | ObservationStatus::Estimated(_)
        );
        let masts = checked(needs_value.then_some(0.0), masts)?.coverage;
        Ok(Self { proportions, masts })
    }
}
