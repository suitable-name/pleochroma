//! Shared result type and elevation-sampling grid for the metrics module.

use super::{
    aset::AsetAreaShares,
    ledger::{EnergyRecord, FaceAppearance, HeadLadder, LightBudget},
};
use crate::observation::{
    Observation, ObservationCoverage, ObservationReason, ObservationStatus, ObservationValue,
};

/// The energy figures of one pose under the sky and head it was asked for, in percent of the
/// light on its cells.
///
/// They are held apart from [`LightBudget`], which only a sky with shares has, and from
/// [`HeadLadder`], which is read at head angles of its own.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ActiveEnergy {
    /// Brilliance: through the stone and into the eye.
    pub brilliance_pct: f32,
    /// Glare: off the surface and into the eye.
    pub glare_pct: f32,
    /// Brightness: [`Self::brilliance_pct`] plus [`Self::glare_pct`].
    pub brightness_pct: f32,
    /// Blocked by the viewer's head.
    pub head_shadow_pct: f32,
    /// The share of the light that was not followed to where it leaves the stone.
    pub unresolved_pct: f32,
    /// The number of cells on the stone the figures are a mean of.
    pub samples: u32,
    /// Whether no energy figure of the pose can be wrong by more than
    /// [`Self::unresolved_pct`] points because of the light not followed. `false` under a
    /// sky that lights a direction above the white of the model, where the missing light
    /// could count many times over.
    pub unresolved_bounds_error: bool,
}

impl<S> From<&EnergyRecord<S>> for ActiveEnergy {
    fn from(record: &EnergyRecord<S>) -> Self {
        Self {
            brilliance_pct: record.brilliance_pct,
            glare_pct: record.glare_pct,
            brightness_pct: record.brightness_pct,
            head_shadow_pct: record.head_shadow_pct,
            unresolved_pct: record.unresolved_pct,
            samples: record.samples,
            unresolved_bounds_error: record.error_bound_pct.is_some(),
        }
    }
}

/// GIA/AGSL-style optical gemological metrics for one camera/light pose.
///
/// The figures of a pose are sums over the cells of its view that lie on the stone, each cell
/// followed along every branch of its light. A percentage of the face counts cells; a
/// percentage of light is relative to a face that shows the white of the model in every cell.
#[derive(Debug, Clone, Copy)]
pub struct GemOpticalMetrics {
    /// Brilliance: the light the eye gets back through the stone, as a percentage of what a
    /// face that shows the white of the model in every cell would give. The reflection off
    /// the surface is Glare and not part of it. Lamps brighter than that white can take the
    /// figure past 100.
    pub brilliance_pct: f32,
    /// Fire: the light the eye gets back through the stone that can show a spectral color, as
    /// a percentage of the white of the model, from 0 up to [`Self::brilliance_pct`]. A leaf
    /// counts by how far its blue and its red light are spread apart.
    pub fire_index: f32,
    /// Scintillation, 0 to 100: the mean swing in lightness of the cells while the stone is
    /// rocked a few degrees four ways in front of the viewer and the light.
    pub scintillation_pct: f32,
    /// Windowing: the percentage of the face that reads as see-through, the cells on the
    /// stone that send at least [`WINDOW_LEAK_SHARE`](super::WINDOW_LEAK_SHARE) of their
    /// light out of the back.
    pub windowing_pct: f32,
    /// Extinction: the percentage of the face that reads as dark, the cells that are no
    /// window and give the eye, through the stone, less than middle gray
    /// ([`DARK_LUMINANCE_FACTOR`](super::DARK_LUMINANCE_FACTOR) of white). The lit, window
    /// and extinct cells are all the cells.
    pub extinction_pct: f32,
    /// Doubling of an anisotropic (birefringent) stone: the mean angular separation, in
    /// arc-minutes, of the ordinary and extraordinary images of the returned light.
    ///
    /// Pairs are the strongest ordinary and extraordinary ray of a cell where both leave through
    /// the same facet, weighted by the product of the two leaf weights and of the two exit
    /// cosines. `0.0` for an isotropic
    /// stone, when no pair qualifies, and for the neutral placeholders. Uses the d-line trace
    /// only, so the core set reports it too.
    pub doubling_arcmin: f32,
    /// The ASET-style zone shares and the Contrast figure of the pose ([`AsetAreaShares`]),
    /// from the d-line trace of the pose.
    ///
    /// `None` for the neutral "no geometry" placeholders and for results that did not trace
    /// the zones.
    pub aset: Option<AsetAreaShares>,
    /// How the d-line figures were measured and, where they are absent, why.
    ///
    /// `None` where the source of the result does not carry it, as a worker's reply does
    /// not for a result that is not measured.
    pub status: Option<ObservationStatus>,
    /// Brilliance, Glare, Brightness and head shadow under the sky and head of the pose.
    ///
    /// Like the three groups below it, `None` where no trace filled it. That says nothing
    /// about the figure being zero.
    pub active_energy: Option<ActiveEnergy>,
    /// Where all the light of the pose goes; only a sky that splits light into shares has it.
    pub budget: Option<LightBudget>,
    /// The lit, window and extinct shares of the face.
    pub appearance: Option<FaceAppearance>,
    /// Brilliance and Glare at the head angles of the ladder, and the comparison skies.
    pub ladder: Option<HeadLadder>,
    /// `true` when the figures come from a trace of the stone; `false` for the neutral "no
    /// geometry" placeholders (an empty plane set), whose numbers are display defaults.
    ///
    /// A filter that tests a figure against a limit must skip a result with this `false`.
    pub measured: bool,
    /// `true` when `fire_index` and `scintillation_pct` were computed; `false` for the
    /// placeholders and for the core set, which carry the neutral values for those two
    /// figures. `brilliance_pct`, `windowing_pct` and `extinction_pct` are measured whenever
    /// `measured` is.
    pub fire_and_scintillation_measured: bool,
    /// `true` when `fire_index` was computed. It can be so while
    /// [`Self::fire_and_scintillation_measured`] is `false`, because Scintillation alone
    /// could not be measured; `scintillation_pct` then holds the neutral value.
    pub fire_measured: bool,
    /// The share of the light on the face, in percent, that comes back through leaves whose
    /// spread could not be followed, so that Fire could not judge it; `None` where it was not
    /// measured.
    pub fire_unpaired_pct: Option<f32>,
    /// The mean angle in degrees between the 420 nm and the 620 nm light of the returned
    /// light; `None` where it was not measured and where no returned light has a spread.
    pub fire_spread_deg: Option<f32>,
    /// How differently a spot looks from two directions 6 degrees apart, the mean difference
    /// in lightness from 0 to 100; `None` where it was not measured.
    pub rock_difference: Option<f32>,
}

/// 19 tilt ELEVATION sample points (camera pitch, not tilt-from-table-up) in exact 5°
/// steps across 0° to 90°.
///
/// Another parameterisation than [`super::profile::TILT_ANGLES_DEG`]'s `-90..=+90°`
/// tilt-away-from-table-up domain: `0°` here is edge-on (camera pitch 0) and `90°` is
/// table-up (camera pitch 90), the reverse of where those poses sit there. Do not unify the
/// two domains.
pub const PROFILE_ANGLES_DEG: [f32; 19] = [
    0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0, 55.0, 60.0, 65.0, 70.0, 75.0,
    80.0, 85.0, 90.0,
];

/// Optical values derived from the d-line trace at one pose.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DLineMetrics {
    /// Brilliance: the light the eye gets back through the stone, as a percentage of the white
    /// of the model; 0 or more, past 100 under lamps brighter than that white.
    pub brilliance_pct: f32,
    /// Windowing: the percentage of the face, 0 to 100, that reads as see-through.
    pub windowing_pct: f32,
    /// Extinction: the percentage of the face, 0 to 100, that is no window and reads as dark.
    pub extinction_pct: f32,
    /// Mean angular separation of the two eigenmode images in arcminutes.
    pub doubling_arcmin: f32,
    /// ASET-style zone shares and Contrast of the pose.
    pub aset: AsetAreaShares,
    /// The energy figures under the sky and head of the pose; `None` where no trace filled
    /// it, as for the three groups below.
    #[serde(default)]
    pub active_energy: Option<ActiveEnergy>,
    /// Where all the light of the pose goes, under a sky that splits light into shares.
    #[serde(default)]
    pub budget: Option<LightBudget>,
    /// The lit, window and extinct shares of the face.
    #[serde(default)]
    pub appearance: Option<FaceAppearance>,
    /// The figures at the head angles of the ladder and under the comparison skies.
    #[serde(default)]
    pub ladder: Option<HeadLadder>,
}

impl ObservationValue for DLineMetrics {
    fn is_finite(&self) -> bool {
        [
            self.brilliance_pct,
            self.windowing_pct,
            self.extinction_pct,
            self.doubling_arcmin,
        ]
        .is_finite()
            && self.aset.is_finite()
            && self.active_energy.is_none_or(|group| group.is_finite())
            && self.budget.is_none_or(|group| group.is_finite())
            && self.appearance.is_none_or(|group| group.is_finite())
            && self.ladder.is_none_or(|group| group.is_finite())
    }
}

impl ObservationValue for ActiveEnergy {
    fn is_finite(&self) -> bool {
        // Every field is named, so that a new figure cannot be left out.
        let Self {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
            samples: _,
            unresolved_bounds_error: _,
        } = *self;
        [
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
        ]
        .is_finite()
    }
}

impl ObservationValue for LightBudget {
    fn is_finite(&self) -> bool {
        let Self {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            samples: _,
        } = *self;
        [
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
        ]
        .is_finite()
    }
}

impl ObservationValue for FaceAppearance {
    fn is_finite(&self) -> bool {
        let Self {
            lit_pct,
            window_pct,
            extinct_pct,
            extinct_by_head_pct,
        } = *self;
        [lit_pct, window_pct, extinct_pct, extinct_by_head_pct].is_finite()
    }
}

impl ObservationValue for HeadLadder {
    fn is_finite(&self) -> bool {
        let Self {
            brilliance,
            glare,
            sky_brightness,
        } = self;
        brilliance.is_finite() && glare.is_finite() && sky_brightness.is_finite()
    }
}

/// What a pass counted of the samples of one pose.
#[derive(Debug, Clone, Copy)]
pub(super) struct RayCounts {
    /// The samples the pose was asked for.
    pub(super) expected: u32,
    /// Those that meet the stone.
    pub(super) hit: u32,
    /// Hits whose required measurements are all finite.
    pub(super) valid: u32,
    /// Hits with a measurement that is not finite.
    pub(super) invalid: u32,
}

/// The coverage of one pose, the one rule of every pass.
///
/// The population of a figure is the hits: `expected_samples` is their number and
/// `valid_samples` the number of them a figure is a mean of. Counts that contradict each
/// other (more hits or invalid samples than were asked for, or more valid and invalid
/// samples than hits) are a failure for invalid input.
pub(super) const fn ray_coverage(counts: RayCounts) -> ObservationCoverage {
    let RayCounts {
        expected,
        hit,
        valid,
        invalid,
    } = counts;
    let consistent = hit <= expected
        && invalid <= expected
        && matches!(valid.checked_add(invalid), Some(judged) if judged <= hit);
    if !consistent {
        return ObservationCoverage::new(
            ObservationStatus::Failed(ObservationReason::InvalidInput),
            0,
            expected as usize,
        );
    }
    let status = match (hit, valid) {
        (0, _) => return ObservationCoverage::unavailable(ObservationReason::NoHits, 0),
        (_, 0) => ObservationStatus::Failed(ObservationReason::NonFinite),
        _ if valid < hit => ObservationStatus::Estimated(ObservationReason::PartialCoverage),
        _ => ObservationStatus::Measured,
    };
    ObservationCoverage::new(status, valid as usize, hit as usize)
}

/// Fire and scintillation measured from the additional wavelength and rock-angle samples.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FireAndScintillation {
    /// Fire: the returned light that can show a spectral color, as a percentage of the white
    /// of the model ([`GemOpticalMetrics::fire_index`]).
    pub fire_index: f32,
    /// Scintillation; `None` when it could not be measured although Fire was, as when the
    /// views of a rock have no cell of the stone in common.
    #[serde(default)]
    pub scintillation_pct: Option<f32>,
    /// The share of the light on the face that Fire could not judge, in percent; `None` where
    /// it was not measured.
    #[serde(default)]
    pub fire_unpaired_pct: Option<f32>,
    /// The mean spread of the returned light in degrees; `None` where it was not measured and
    /// where no returned light has a spread.
    #[serde(default)]
    pub fire_spread_deg: Option<f32>,
    /// The mean difference in lightness between opposite views of the rock, 0 to 100; `None`
    /// where it was not measured.
    #[serde(default)]
    pub rock_difference: Option<f32>,
}

impl ObservationValue for FireAndScintillation {
    fn is_finite(&self) -> bool {
        // Every field is named, so that a new figure cannot be left out.
        let Self {
            fire_index,
            scintillation_pct,
            fire_unpaired_pct,
            fire_spread_deg,
            rock_difference,
        } = *self;
        fire_index.is_finite()
            && [
                scintillation_pct,
                fire_unpaired_pct,
                fire_spread_deg,
                rock_difference,
            ]
            .into_iter()
            .all(|figure| figure.is_none_or(f32::is_finite))
    }
}

/// Pose metrics with typed coverage and no numeric defaults for absent results.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ObservedOpticalMetrics {
    /// Optical metrics measured at the d-line wavelength.
    pub d_line: Observation<DLineMetrics>,
    /// Optional Fire and Scintillation measurements.
    pub fire_and_scintillation: Observation<FireAndScintillation>,
}

#[cfg(test)]
mod tests;
