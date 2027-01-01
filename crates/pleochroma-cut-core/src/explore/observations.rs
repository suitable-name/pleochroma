//! Eligibility and reporting for the observations used by design exploration.

use super::types::{ScoredOn, TableUpFigures};
use pleochroma::{
    color::metrics::{
        ObservedOpticalMetrics, PROFILE_AZIMUTHS_DEG, PatternFigures, TILT_ANGLES_DEG, TiltMeans,
        TiltWindow, observe_tilt_window_means, small_tilt_windowing,
    },
    observation::{Observation, ObservationReason, ObservationStatus, ObservationValue},
};
use serde::{Deserialize, Serialize};

/// The observation outcomes of a design exploration run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExploreObservations {
    /// Whether the base's sensing and screening completed with eligible measurements.
    #[serde(with = "status_serde")]
    pub base: ObservationStatus,
    /// The scoring passes in execution order, including attempts discarded before fallback.
    pub finalist_batches: Vec<FinalistObservationBatch>,
}

impl Default for ExploreObservations {
    fn default() -> Self {
        Self {
            base: ObservationStatus::Unavailable(ObservationReason::NotRequested),
            finalist_batches: Vec::new(),
        }
    }
}

/// One full-scoring pass over unique finalist stones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalistObservationBatch {
    /// The search step under which the scoring pass ran, starting at one.
    pub step: usize,
    /// The scorer that received the measurement requests.
    pub scored_on: ScoredOn,
    /// Outcomes in job order. Includes stones the pass was stopped before measuring.
    #[serde(with = "statuses_serde")]
    pub statuses: Vec<ObservationStatus>,
}

/// `ObservationStatus` as a plain enum for serde: the typed status is adjacently tagged, and
/// its unit variant writes one struct field where serde's reader asks for two, which a
/// positional format such as postcard cannot decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum StatusWire {
    Measured,
    Estimated(ObservationReason),
    Unavailable(ObservationReason),
    Cancelled(ObservationReason),
    Failed(ObservationReason),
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

/// Serde for one [`ObservationStatus`] field.
mod status_serde {
    use pleochroma::observation::ObservationStatus;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::borrow::Borrow;

    use super::StatusWire;

    pub fn serialize<S, T>(status: T, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        T: Borrow<ObservationStatus>,
    {
        StatusWire::from(*status.borrow()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ObservationStatus, D::Error> {
        StatusWire::deserialize(deserializer).map(ObservationStatus::from)
    }
}

/// Serde for a list of [`ObservationStatus`] values.
mod statuses_serde {
    use pleochroma::observation::ObservationStatus;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::StatusWire;

    pub fn serialize<S: Serializer>(
        statuses: &[ObservationStatus],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let wire: Vec<StatusWire> = statuses.iter().copied().map(StatusWire::from).collect();
        wire.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<ObservationStatus>, D::Error> {
        let wire = Vec::<StatusWire>::deserialize(deserializer)?;
        Ok(wire.into_iter().map(ObservationStatus::from).collect())
    }
}

pub(super) const CANCELLED: ObservationStatus =
    ObservationStatus::Cancelled(ObservationReason::CallerStopped);
pub(super) const NO_SAMPLES: ObservationStatus =
    ObservationStatus::Unavailable(ObservationReason::NoSamples);
pub(super) const INVALID_INPUT: ObservationStatus =
    ObservationStatus::Failed(ObservationReason::InvalidInput);

pub(super) fn required<T: ObservationValue>(
    observation: Observation<T>,
) -> Result<T, ObservationStatus> {
    let status = observation.coverage.status;
    observation
        .measured_value()
        .ok_or(if status == ObservationStatus::Measured {
            INVALID_INPUT
        } else {
            status
        })
}

pub(super) fn finite(values: impl IntoIterator<Item = f32>) -> Result<(), ObservationStatus> {
    if values.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        Err(ObservationStatus::Failed(ObservationReason::NonFinite))
    }
}

pub(super) fn percentages(values: impl IntoIterator<Item = f32>) -> Result<(), ObservationStatus> {
    for value in values {
        finite([value])?;
        if !(0.0..=100.0).contains(&value) {
            return Err(INVALID_INPUT);
        }
    }
    Ok(())
}

pub(super) fn observed_table_up(
    reading: &ObservedOpticalMetrics,
    full: bool,
) -> Result<TableUpFigures, ObservationStatus> {
    required(reading.d_line)?;
    if full {
        required(reading.fire_and_scintillation)?;
    }
    let table_up = TableUpFigures::from(reading.into_display());
    validate_table_up(&table_up, full)?;
    Ok(table_up)
}

pub(super) fn validate_table_up(
    table_up: &TableUpFigures,
    full: bool,
) -> Result<(), ObservationStatus> {
    percentages([
        table_up.brilliance_pct,
        table_up.windowing_pct,
        table_up.extinction_pct,
    ])?;
    finite([table_up.doubling_arcmin])?;
    if !table_up.measured {
        return Err(NO_SAMPLES);
    }
    let aset = table_up.aset.ok_or(NO_SAMPLES)?;
    percentages([
        aset.red_pct,
        aset.green_pct,
        aset.blue_pct,
        aset.leak_pct,
        aset.lost_pct,
        aset.contrast,
    ])?;
    if full {
        finite([table_up.fire_index])?;
        percentages([table_up.scintillation_pct])?;
        if !table_up.fire_and_scintillation_measured {
            return Err(NO_SAMPLES);
        }
    }
    Ok(())
}

pub(super) fn validate_pattern(pattern: &PatternFigures) -> Result<(), ObservationStatus> {
    for region in [pattern.center, pattern.mid, pattern.rim, pattern.face] {
        percentages([
            region.lit_pct,
            region.observer_pct,
            region.dark_pct,
            region.static_pct,
            region.flip_pct,
            region.grain_pct,
            region.edge_pct,
            region.overhead_contrast,
        ])?;
        percentages(region.zone_pct)?;
        finite([region.zone_evenness, region.direction_spread_deg])?;
        let total = region.lit_pct + region.observer_pct + region.dark_pct;
        if total <= 0.0 {
            return Err(NO_SAMPLES);
        }
        // Three rounded shares and two additions can each incur binary32 rounding error.
        if (total - 100.0).abs() > 5.0 * f32::EPSILON * 100.0 {
            return Err(INVALID_INPUT);
        }
    }
    Ok(())
}

pub(super) fn validate_lightness(
    readings: Option<[f32; 3]>,
    required: bool,
) -> Result<(), ObservationStatus> {
    match readings {
        Some(values) => finite(values),
        None if required => Err(NO_SAMPLES),
        None => Ok(()),
    }
}

pub(super) struct RatedTilt {
    pub means: TiltMeans,
    pub small_windowing_pct: Option<[f32; 4]>,
}

pub(super) fn rated_tilt(window: &TiltWindow, range: u16) -> Result<RatedTilt, ObservationStatus> {
    if window.axes.len() > PROFILE_AZIMUTHS_DEG.len() || window.max_tilt_deg > 90 {
        return Err(INVALID_INPUT);
    }
    for axis in window.axes.iter().filter(|axis| axis.measured) {
        for (slot, &degrees) in TILT_ANGLES_DEG.iter().enumerate() {
            if degrees.abs() <= f32::from(range) {
                percentages([
                    axis.brilliance[slot],
                    axis.windowing[slot],
                    axis.extinction[slot],
                ])?;
            }
        }
    }
    let means = required(observe_tilt_window_means(window, range))?;
    let small_windowing_pct = if range >= 20 {
        let small = small_tilt_windowing(window).ok_or(NO_SAMPLES)?;
        percentages(small)?;
        Some(small)
    } else {
        None
    };
    Ok(RatedTilt {
        means,
        small_windowing_pct,
    })
}
