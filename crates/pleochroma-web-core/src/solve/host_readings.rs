//! The shared host sequence (`pleochroma_editor::host_readings`) as the answers the
//! browser and the phone receive.
//!
//! Compiled for tests only (`test-fixtures`).

use pleochroma::observation::ObservationReason;
use pleochroma_editor::host_readings::{HostAnswer, HostReading};

use super::{AsetSharesData, MeasurementData, MetricsResultData, ScoredUnder};

/// The answer to `reading`, scored under `scored_under`, at the pose of the ratings.
///
/// An answer without figures carries the placeholders and no group.
#[must_use]
pub const fn host_result(reading: &HostReading, scored_under: ScoredUnder) -> MetricsResultData {
    let (measurement, fire_measured) = match reading.answer {
        HostAnswer::Figures => (MeasurementData::Measured, true),
        HostAnswer::FiguresWithoutFire => (
            MeasurementData::Estimated(ObservationReason::PartialCoverage),
            false,
        ),
        HostAnswer::NoReferenceLight => (
            MeasurementData::Unavailable(ObservationReason::MissingReference),
            false,
        ),
        HostAnswer::Failure => (
            MeasurementData::Unavailable(ObservationReason::NoGeometry),
            false,
        ),
    };
    let [red_pct, green_pct, blue_pct, leak_pct, lost_pct] = reading.zones_pct;
    let aset = if measurement.has_figures() {
        Some(AsetSharesData {
            red_pct,
            green_pct,
            blue_pct,
            leak_pct,
            lost_pct,
            contrast: reading.contrast,
        })
    } else {
        None
    };
    MetricsResultData {
        brilliance_pct: reading.brilliance_pct,
        fire_index: reading.fire_pct,
        scintillation_pct: reading.scintillation_pct,
        windowing_pct: reading.windowing_pct,
        extinction_pct: reading.extinction_pct,
        scored_under,
        doubling_arcmin: 0.0,
        aset,
        measurement,
        fire_measured,
        scintillation_measured: fire_measured,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        head_deg: Some(reading.head_deg),
        table_up: true,
    }
}
