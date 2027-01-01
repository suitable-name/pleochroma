//! What the metrics job and the tilt job answer.
//!
//! An invalid answer is refused while it is decoded: a number that is not finite, a curve
//! that does not have 181 points, a figure group on a result without figures and a tilt to
//! window whose state and degrees contradict each other.

use pleochroma::color::metrics::{
    AxisProfile, GemOpticalMetrics, PROFILE_AZIMUTHS_DEG, TiltToWindow, tilt_to_window,
};
use pleochroma_editor::rating::scored_under_caption;
use serde::{Deserialize, Serialize};

use super::{
    ActiveEnergyData, AsetSharesData, AxisExtrasData, FaceAppearanceData, HeadLadderData,
    LightBudgetData, MeasurementData, ScoredUnder, TiltToWindowStateData,
};
use crate::checked_wire::finite;

/// The pose metrics (`GemOpticalMetrics`) as plain data, what they were scored under and how
/// they were measured.
///
/// The numbers mean something only while [`Self::measurement`] has figures.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct MetricsResultData {
    /// The light the eye gets back through the stone, as a percentage of what a face that
    /// shows the white of the model in every cell would give.
    pub brilliance_pct: f32,
    /// The returned light that can show a spectral color, as a percentage of that white.
    pub fire_index: f32,
    /// The mean swing in lightness of the cells while the stone is rocked, 0 to 100.
    pub scintillation_pct: f32,
    /// The percentage of the face that reads as see-through.
    pub windowing_pct: f32,
    /// The percentage of the face that reads as dark: no window, and less than middle gray
    /// through the stone.
    pub extinction_pct: f32,
    /// The environment these were scored under.
    pub scored_under: ScoredUnder,
    /// The Doubling figure: the mean angular separation, in arc-minutes, between the two
    /// light modes of a birefringent stone (`0` for an isotropic one).
    pub doubling_arcmin: f32,
    /// The Zones (ASET-style) shares and Contrast of the pose; `None` when the pose had no
    /// geometry to trace.
    pub aset: Option<AsetSharesData>,
    /// How the figures were measured, with the reason where they were not.
    pub measurement: MeasurementData,
    /// Whether [`Self::fire_index`] is a complete measurement.
    pub fire_measured: bool,
    /// Whether [`Self::scintillation_pct`] is a complete measurement.
    pub scintillation_measured: bool,
    /// Brilliance, Glare, Brightness and head shadow; `None` without figures.
    pub active_energy: Option<ActiveEnergyData>,
    /// Where all the light goes; only a lighting that splits light into shares has it.
    pub budget: Option<LightBudgetData>,
    /// The lit, window and extinct shares of the face.
    pub appearance: Option<FaceAppearanceData>,
    /// Brilliance and Glare at the head angles of the ladder, and the comparison skies.
    pub ladder: Option<HeadLadderData>,
    /// The head shadow the figures were scored with, in degrees; `None` where they have
    /// none.
    pub head_deg: Option<f32>,
    /// Whether the view was rated as table-up, at the pose of the ratings.
    pub table_up: bool,
}
checked_wire!(MetricsResultData);

impl MetricsResultData {
    /// `metrics` as plain data, scored under `scored_under` with the head `head_deg`, at the
    /// pose of the ratings when `table_up`.
    ///
    /// The three figures the desktop shows only beside another result (the unpaired share
    /// of Fire, its spread and the rock difference) are not sent.
    #[must_use]
    pub const fn new(
        metrics: GemOpticalMetrics,
        scored_under: ScoredUnder,
        head_deg: Option<f32>,
        table_up: bool,
    ) -> Self {
        Self {
            brilliance_pct: metrics.brilliance_pct,
            fire_index: metrics.fire_index,
            scintillation_pct: metrics.scintillation_pct,
            windowing_pct: metrics.windowing_pct,
            extinction_pct: metrics.extinction_pct,
            scored_under,
            doubling_arcmin: metrics.doubling_arcmin,
            aset: match metrics.aset {
                Some(shares) => Some(AsetSharesData::from_shares(shares)),
                None => None,
            },
            measurement: MeasurementData::from_status(metrics.status, metrics.measured),
            fire_measured: metrics.fire_measured,
            scintillation_measured: metrics.fire_and_scintillation_measured,
            active_energy: match metrics.active_energy {
                Some(energy) => Some(ActiveEnergyData::from_energy(energy)),
                None => None,
            },
            budget: match metrics.budget {
                Some(budget) => Some(LightBudgetData::from_budget(budget)),
                None => None,
            },
            appearance: match metrics.appearance {
                Some(appearance) => Some(FaceAppearanceData::from_appearance(appearance)),
                None => None,
            },
            ladder: match metrics.ladder {
                Some(ladder) => Some(HeadLadderData::from_ladder(ladder)),
                None => None,
            },
            head_deg,
            table_up,
        }
    }

    /// The line of the read-out: the figures cards' caption for the lighting and head this
    /// result was scored with.
    ///
    /// `asked_map` is whether the request named an HDR map and `map_name` that map's file
    /// name. A result of such a request that was scored under a preset (the Worker holds no
    /// such map) ends with `, map not loaded`.
    #[must_use]
    pub fn read_out_caption(&self, asked_map: bool, map_name: Option<&str>) -> String {
        let caption = scored_under_caption(&self.scored_under.label(map_name), self.head_deg);
        match self.scored_under {
            ScoredUnder::Preset(_) if asked_map => format!("{caption}, map not loaded"),
            ScoredUnder::Preset(_) | ScoredUnder::HdrMap(_) => caption,
        }
    }

    /// The five figures, Doubling and the shares are finite; without figures there is no
    /// group; Scintillation is complete only where Fire is; a head has an angle.
    fn check(&self) -> Result<(), &'static str> {
        finite(
            &[
                self.brilliance_pct,
                self.fire_index,
                self.scintillation_pct,
                self.windowing_pct,
                self.extinction_pct,
                self.doubling_arcmin,
            ],
            "a figure of the view is not finite",
        )?;
        if let Some(aset) = self.aset {
            finite(
                &[
                    aset.red_pct,
                    aset.green_pct,
                    aset.blue_pct,
                    aset.leak_pct,
                    aset.lost_pct,
                    aset.contrast,
                ],
                "a zone share is not finite",
            )?;
        }
        if !self.measurement.has_figures()
            && (self.aset.is_some()
                || self.active_energy.is_some()
                || self.budget.is_some()
                || self.appearance.is_some()
                || self.ladder.is_some())
        {
            return Err("figure groups on a view without figures");
        }
        if self.scintillation_measured && !self.fire_measured {
            return Err("Scintillation measured without Fire");
        }
        if self
            .head_deg
            .is_some_and(|degrees| !(degrees > 0.0 && degrees <= 90.0))
        {
            return Err("a head shadow that is no angle above zero");
        }
        Ok(())
    }
}

/// One axis of a finished sweep: three curves of 181 points each, and the further ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TiltAxisData {
    /// The axis' azimuth in degrees (`PROFILE_AZIMUTHS_DEG`).
    pub azimuth_deg: f32,
    /// Brilliance %, 181 points.
    pub brilliance: Vec<f32>,
    /// Extinction %, 181 points.
    pub extinction: Vec<f32>,
    /// Windowing %, 181 points.
    pub windowing: Vec<f32>,
    /// The sixteen further curves; `None` for a profile without them.
    pub extras: Option<Box<AxisExtrasData>>,
}
checked_wire!(TiltAxisData);

impl TiltAxisData {
    /// The plain-data form of one `AxisProfile` at `azimuth_deg`.
    pub(crate) fn new(azimuth_deg: f32, profile: &AxisProfile) -> Self {
        Self {
            azimuth_deg,
            brilliance: profile.brilliance.to_vec(),
            extinction: profile.extinction.to_vec(),
            windowing: profile.windowing.to_vec(),
            extras: profile
                .extras
                .as_deref()
                .map(|extras| Box::new(AxisExtrasData::from_extras(extras))),
        }
    }

    /// The curves as fixed-size arrays; `None` unless each has exactly 181 points.
    ///
    /// `measured` is `true`: `run_tilt_with_geometry` never sends curves of an unmeasured
    /// sweep.
    #[must_use]
    pub fn to_profile(&self) -> Option<AxisProfile> {
        let extras = match &self.extras {
            Some(extras) => Some(Box::new(extras.to_extras()?)),
            None => None,
        };
        Some(AxisProfile {
            brilliance: self.brilliance.as_slice().try_into().ok()?,
            extinction: self.extinction.as_slice().try_into().ok()?,
            windowing: self.windowing.as_slice().try_into().ok()?,
            measured: true,
            extras,
        })
    }

    /// Three curves of 181 finite points. The further curves check themselves.
    fn check(&self) -> Result<(), &'static str> {
        const REFUSAL: &str = "a tilt curve does not have 181 finite points";
        finite(&[self.azimuth_deg], "a tilt axis has no azimuth")?;
        for curve in [&self.brilliance, &self.extinction, &self.windowing] {
            if curve.len() != 181 {
                return Err(REFUSAL);
            }
            finite(curve, REFUSAL)?;
        }
        Ok(())
    }
}

/// A finished tilt sweep: one entry per `PROFILE_AZIMUTHS_DEG` axis, in that order, and the
/// tilt at which the stone windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct TiltResultData {
    /// The four axes.
    pub axes: Vec<TiltAxisData>,
    /// Which state the tilt to window is in.
    pub tilt_to_window_state: TiltToWindowStateData,
    /// The tilt in degrees, unrounded, from 0 to 90; present in the state `Crossed` only.
    pub tilt_to_window_deg: Option<f32>,
}
checked_wire!(TiltResultData);

impl TiltResultData {
    /// The sweep of `profiles`, in the order of `PROFILE_AZIMUTHS_DEG`.
    pub(crate) fn new(profiles: &[AxisProfile]) -> Self {
        let (tilt_to_window_state, tilt_to_window_deg) =
            TiltToWindowStateData::split(tilt_to_window(profiles));
        Self {
            axes: PROFILE_AZIMUTHS_DEG
                .iter()
                .zip(profiles)
                .map(|(&azimuth, profile)| TiltAxisData::new(azimuth, profile))
                .collect(),
            tilt_to_window_state,
            tilt_to_window_deg,
        }
    }

    /// The core's tilt to window.
    #[must_use]
    pub const fn tilt_to_window(&self) -> TiltToWindow {
        match (self.tilt_to_window_state, self.tilt_to_window_deg) {
            (TiltToWindowStateData::Crossed, Some(degrees)) => TiltToWindow::Crossed(degrees),
            (TiltToWindowStateData::Never, _) => TiltToWindow::Never,
            _ => TiltToWindow::Unavailable,
        }
    }

    /// The degrees belong to the state `Crossed` and lie from 0 to 90; a known tilt to
    /// window comes from four axes.
    fn check(&self) -> Result<(), &'static str> {
        let crossed = self.tilt_to_window_state == TiltToWindowStateData::Crossed;
        if crossed != self.tilt_to_window_deg.is_some() {
            return Err("the tilt to window and its degrees contradict each other");
        }
        if self
            .tilt_to_window_deg
            .is_some_and(|degrees| !(0.0..=90.0).contains(&degrees))
        {
            return Err("a tilt to window lies between 0 and 90 degrees");
        }
        if self.tilt_to_window_state != TiltToWindowStateData::Unavailable
            && self.axes.len() != PROFILE_AZIMUTHS_DEG.len()
        {
            return Err("a tilt to window needs the four axes");
        }
        Ok(())
    }
}
