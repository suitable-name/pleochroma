//! Status and coverage of numerical observations and their reductions.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::Error as _};

/// Why an observation is an estimate or could not be measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationReason {
    /// There was no geometry to evaluate.
    NoGeometry,
    /// No sample hit the geometry.
    NoHits,
    /// The caller did not request the computation.
    NotRequested,
    /// The progress hook declined or the cancellation flag was set.
    CallerStopped,
    /// A required observation was missing from an otherwise valid set.
    PartialCoverage,
    /// There were no valid observations to reduce.
    NoSamples,
    /// A remote scorer could not supply an observation because its transport was unavailable.
    ScorerUnavailable,
    /// An input or result was non-finite.
    NonFinite,
    /// A supplied observation failed its structural contract.
    InvalidInput,
    /// A geometric fit supplied the value.
    FitFallback,
    /// A required reference value was unavailable or could not be used.
    MissingReference,
    /// The solver could not produce a usable result.
    SolverFailed,
}

/// Whether a numerical value can be used as evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum ObservationStatus {
    /// All required measurements completed.
    Measured,
    /// A value was obtained with a fallback or incomplete coverage.
    Estimated(ObservationReason),
    /// The observation could not be taken.
    Unavailable(ObservationReason),
    /// The caller stopped the computation.
    Cancelled(ObservationReason),
    /// The computation could not produce a valid result.
    Failed(ObservationReason),
}

/// Measured coverage and intended denominator of an observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservationCoverage {
    /// How the value was obtained or why it is absent.
    pub status: ObservationStatus,
    /// Number of valid observations in the input.
    pub valid_samples: usize,
    /// Number of input observations in the requested population.
    pub expected_samples: usize,
}

impl ObservationCoverage {
    /// Records a status and its sample counts.
    #[must_use]
    pub const fn new(
        status: ObservationStatus,
        valid_samples: usize,
        expected_samples: usize,
    ) -> Self {
        Self {
            status,
            valid_samples,
            expected_samples,
        }
    }

    /// Records an unavailable observation with no valid samples.
    #[must_use]
    pub const fn unavailable(reason: ObservationReason, expected_samples: usize) -> Self {
        Self::new(ObservationStatus::Unavailable(reason), 0, expected_samples)
    }

    /// Whether this result may be used where a complete measurement is required.
    #[must_use]
    pub const fn is_measured(self) -> bool {
        matches!(self.status, ObservationStatus::Measured)
            && self.valid_samples > 0
            && self.valid_samples == self.expected_samples
    }

    const fn consistent(self) -> bool {
        match self.status {
            ObservationStatus::Measured => self.is_measured(),
            ObservationStatus::Estimated(_) => self.valid_samples < self.expected_samples,
            ObservationStatus::Unavailable(_)
            | ObservationStatus::Cancelled(_)
            | ObservationStatus::Failed(_) => self.valid_samples == 0,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct CoverageFields {
    #[serde(flatten)]
    status: ObservationStatus,
    valid_samples: usize,
    expected_samples: usize,
}

impl Serialize for ObservationCoverage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !self.consistent() {
            return Err(S::Error::custom("observation counts contradict its status"));
        }
        CoverageFields {
            status: self.status,
            valid_samples: self.valid_samples,
            expected_samples: self.expected_samples,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ObservationCoverage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = CoverageFields::deserialize(deserializer)?;
        let coverage = Self::new(fields.status, fields.valid_samples, fields.expected_samples);
        if !coverage.consistent() {
            return Err(D::Error::custom("observation counts contradict its status"));
        }
        Ok(coverage)
    }
}

/// A numerical observation payload whose fields can be checked for finiteness.
pub trait ObservationValue {
    /// Returns true when every numeric component of the payload is finite.
    fn is_finite(&self) -> bool;
}

impl ObservationValue for f32 {
    fn is_finite(&self) -> bool {
        Self::is_finite(*self)
    }
}

impl ObservationValue for f64 {
    fn is_finite(&self) -> bool {
        Self::is_finite(*self)
    }
}

impl<const N: usize> ObservationValue for [f32; N] {
    fn is_finite(&self) -> bool {
        self.iter().copied().all(f32::is_finite)
    }
}

/// A value and its coverage, with absent values kept out of the numeric domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observation<T> {
    /// Measured or estimated value, if one is available.
    pub value: Option<T>,
    /// Whether the value is measured and how much of the population it covers.
    pub coverage: ObservationCoverage,
}

impl<T> Observation<T> {
    /// Records a result with no available value.
    #[must_use]
    pub const fn unavailable(reason: ObservationReason, expected_samples: usize) -> Self {
        Self {
            value: None,
            coverage: ObservationCoverage::unavailable(reason, expected_samples),
        }
    }
}

impl<T: ObservationValue> Observation<T> {
    /// Packages a result, recording nonfinite or contradictory input as a failure.
    #[must_use]
    pub fn new(value: Option<T>, coverage: ObservationCoverage) -> Self {
        if let Some(reason) = observation_problem(value.as_ref(), coverage) {
            return Self {
                value: None,
                coverage: ObservationCoverage::new(
                    ObservationStatus::Failed(reason),
                    0,
                    coverage.expected_samples,
                ),
            };
        }
        Self { value, coverage }
    }

    /// Returns a finite value only when the observation has complete measured coverage.
    #[must_use]
    pub fn measured_value(self) -> Option<T> {
        self.value
            .filter(|value| self.coverage.is_measured() && value.is_finite())
    }
}

fn observation_problem<T: ObservationValue>(
    value: Option<&T>,
    coverage: ObservationCoverage,
) -> Option<ObservationReason> {
    let requires_value = matches!(
        coverage.status,
        ObservationStatus::Measured | ObservationStatus::Estimated(_)
    );
    if !coverage.consistent() || value.is_some() != requires_value {
        return Some(ObservationReason::InvalidInput);
    }
    value
        .filter(|value| !value.is_finite())
        .map(|_| ObservationReason::NonFinite)
}

#[derive(Serialize, Deserialize)]
struct ObservationFields<T> {
    value: Option<T>,
    #[serde(flatten)]
    coverage: ObservationCoverage,
}

impl<T: ObservationValue + Serialize> Serialize for Observation<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(reason) = observation_problem(self.value.as_ref(), self.coverage) {
            return Err(S::Error::custom(format_args!(
                "invalid observation: {reason:?}"
            )));
        }
        ObservationFields {
            value: self.value.as_ref(),
            coverage: self.coverage,
        }
        .serialize(serializer)
    }
}

impl<'de, T: ObservationValue + Deserialize<'de>> Deserialize<'de> for Observation<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = ObservationFields::deserialize(deserializer)?;
        if let Some(reason) = observation_problem(fields.value.as_ref(), fields.coverage) {
            return Err(D::Error::custom(format_args!(
                "invalid observation: {reason:?}"
            )));
        }
        Ok(Self {
            value: fields.value,
            coverage: fields.coverage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialization_rejects_missing_measured_values_and_impossible_counts() {
        for encoded in [
            "status = 'measured'\nvalid_samples = 1\nexpected_samples = 1\n",
            "value = 0.0\nstatus = 'measured'\nvalid_samples = 0\nexpected_samples = 0\n",
            "value = 0.0\nstatus = 'measured'\nvalid_samples = 1\nexpected_samples = 2\n",
            "value = 0.0\nstatus = 'failed'\nreason = 'solver_failed'\nvalid_samples = 0\nexpected_samples = 1\n",
        ] {
            assert!(
                toml::from_str::<Observation<f64>>(encoded).is_err(),
                "{encoded}"
            );
        }
    }

    #[test]
    fn nonfinite_scalar_observations_are_rejected_at_every_boundary() {
        for encoded in [
            "value = nan\nstatus = 'measured'\nvalid_samples = 1\nexpected_samples = 1\n",
            "value = inf\nstatus = 'estimated'\nreason = 'partial_coverage'\nvalid_samples = 1\nexpected_samples = 2\n",
        ] {
            assert!(
                toml::from_str::<Observation<f64>>(encoded).is_err(),
                "{encoded}"
            );
        }
        let coverage = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        let corrupted = Observation {
            value: Some(f64::NAN),
            coverage,
        };
        assert_eq!(corrupted.measured_value(), None);
        assert!(toml::to_string(&corrupted).is_err());
        assert_eq!(
            Observation::new(Some(f64::NAN), coverage),
            Observation {
                value: None,
                coverage: ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::NonFinite),
                    0,
                    1,
                ),
            },
        );
    }

    #[test]
    fn observation_constructor_records_invalid_input_and_preserves_partial_zero() {
        let inconsistent = ObservationCoverage::new(ObservationStatus::Measured, 1, 3);
        assert!(toml::to_string(&inconsistent).is_err());
        assert!(
            toml::to_string(&Observation {
                value: Some(0.0_f64),
                coverage: inconsistent
            })
            .is_err()
        );

        let complete = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
        assert!(
            toml::to_string(&Observation::<f64> {
                value: None,
                coverage: complete
            })
            .is_err()
        );
        assert_eq!(
            Observation::<f64>::new(None, complete).coverage.status,
            ObservationStatus::Failed(ObservationReason::InvalidInput),
        );

        let coverage = ObservationCoverage::new(
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            1,
            2,
        );
        let zero = Observation::new(Some(0.0_f64), coverage);
        let encoded = toml::to_string(&zero).expect("serializes");
        let decoded: Observation<f64> = toml::from_str(&encoded).expect("decodes");
        assert_eq!(decoded, zero);
        assert_eq!(decoded.value.map(f64::to_bits), Some(0.0_f64.to_bits()));
        assert_eq!(decoded.measured_value(), None);
    }
}
