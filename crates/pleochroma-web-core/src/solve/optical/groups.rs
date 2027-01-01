//! The measurement state, the figure groups of a pose, the further tilt curves and the tilt
//! to window as plain data.
//!
//! Every conversion takes its source apart in full, so a field added to a source type fails
//! to compile here instead of being dropped from the wire. A group refuses a number that is
//! not finite and a group without a sample while it is decoded.

use pleochroma::{
    color::metrics::{
        ActiveEnergy, AxisExtras, FaceAppearance, HeadLadder, LightBudget, NO_EXTRA_READING,
        TiltToWindow,
    },
    observation::{ObservationReason, ObservationStatus},
};
use serde::{Deserialize, Serialize};

use crate::checked_wire::finite;

/// How the d-line figures of a result were measured: [`ObservationStatus`] on the wire,
/// with a reason for everything but a complete measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeasurementData {
    /// Every sample was measured.
    Measured,
    /// The figures are there, from a fallback or from incomplete coverage.
    Estimated(ObservationReason),
    /// The figures could not be taken.
    Unavailable(ObservationReason),
    /// The measurement was stopped.
    Cancelled(ObservationReason),
    /// The computation gave no valid result.
    Failed(ObservationReason),
}

impl MeasurementData {
    /// The state of `status`. A source without a status is complete when `measured`, and
    /// else has no sample.
    #[must_use]
    pub const fn from_status(status: Option<ObservationStatus>, measured: bool) -> Self {
        match status {
            Some(ObservationStatus::Measured) => Self::Measured,
            Some(ObservationStatus::Estimated(reason)) => Self::Estimated(reason),
            Some(ObservationStatus::Unavailable(reason)) => Self::Unavailable(reason),
            Some(ObservationStatus::Cancelled(reason)) => Self::Cancelled(reason),
            Some(ObservationStatus::Failed(reason)) => Self::Failed(reason),
            None if measured => Self::Measured,
            None => Self::Unavailable(ObservationReason::NoSamples),
        }
    }

    /// The core's status.
    #[must_use]
    pub const fn to_status(self) -> ObservationStatus {
        match self {
            Self::Measured => ObservationStatus::Measured,
            Self::Estimated(reason) => ObservationStatus::Estimated(reason),
            Self::Unavailable(reason) => ObservationStatus::Unavailable(reason),
            Self::Cancelled(reason) => ObservationStatus::Cancelled(reason),
            Self::Failed(reason) => ObservationStatus::Failed(reason),
        }
    }

    /// Whether the result has figures. Without them its numbers are placeholders, which are
    /// neither shown nor copied.
    #[must_use]
    pub const fn has_figures(self) -> bool {
        matches!(self, Self::Measured | Self::Estimated(_))
    }

    /// Why there are no figures, as the end of a sentence; `None` when there are.
    #[must_use]
    pub const fn absence_text(self) -> Option<&'static str> {
        let reason = match self {
            Self::Measured | Self::Estimated(_) => return None,
            Self::Unavailable(reason) | Self::Cancelled(reason) | Self::Failed(reason) => reason,
        };
        Some(match reason {
            ObservationReason::MissingReference => "this lighting gives white paper no light",
            ObservationReason::NoGeometry => "there is no usable stone to measure",
            ObservationReason::NoHits => "no ray hit the stone",
            ObservationReason::NotRequested => "the figures were not requested",
            ObservationReason::CallerStopped => "the measurement was stopped",
            ObservationReason::PartialCoverage => "some required samples are missing",
            ObservationReason::NoSamples => "there is no valid sample",
            ObservationReason::ScorerUnavailable => "the scorer is unavailable",
            ObservationReason::NonFinite => "a value is not a number",
            ObservationReason::InvalidInput => "the input is invalid",
            ObservationReason::FitFallback => "a geometric fit supplied the value",
            ObservationReason::SolverFailed => "the solver gave no usable result",
        })
    }
}

/// [`ActiveEnergy`] as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct ActiveEnergyData {
    /// Brilliance, percent.
    pub brilliance_pct: f32,
    /// Glare, percent.
    pub glare_pct: f32,
    /// Brightness, percent.
    pub brightness_pct: f32,
    /// Blocked by the viewer's head, percent.
    pub head_shadow_pct: f32,
    /// Not followed further, percent.
    pub unresolved_pct: f32,
    /// The cells on the stone, at least one.
    pub samples: u32,
    /// Whether the unresolved share bounds the error of the figures.
    pub unresolved_bounds_error: bool,
}
checked_wire!(ActiveEnergyData);

impl ActiveEnergyData {
    /// `energy` as plain data.
    #[must_use]
    pub const fn from_energy(energy: ActiveEnergy) -> Self {
        let ActiveEnergy {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
            samples,
            unresolved_bounds_error,
        } = energy;
        Self {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
            samples,
            unresolved_bounds_error,
        }
    }

    /// The core's figures.
    #[must_use]
    pub const fn to_energy(self) -> ActiveEnergy {
        let Self {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
            samples,
            unresolved_bounds_error,
        } = self;
        ActiveEnergy {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct,
            unresolved_pct,
            samples,
            unresolved_bounds_error,
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.samples == 0 {
            return Err("energy figures without a sample");
        }
        finite(
            &[
                self.brilliance_pct,
                self.glare_pct,
                self.brightness_pct,
                self.head_shadow_pct,
                self.unresolved_pct,
            ],
            "an energy figure is not finite",
        )
    }
}

/// [`LightBudget`] as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct LightBudgetData {
    /// Through the stone and into the eye, percent.
    pub brilliance_pct: f32,
    /// Off the surface and into the eye, percent.
    pub glare_pct: f32,
    /// Blocked by the viewer's head, percent.
    pub head_shadow_pct: f32,
    /// Out of the back of the stone, percent.
    pub leak_pct: f32,
    /// Out of the front toward the dark part of the sky, percent.
    pub dark_sky_pct: f32,
    /// Not followed further, percent.
    pub unresolved_pct: f32,
    /// The cells on the stone, at least one.
    pub samples: u32,
}
checked_wire!(LightBudgetData);

impl LightBudgetData {
    /// `budget` as plain data.
    #[must_use]
    pub const fn from_budget(budget: LightBudget) -> Self {
        let LightBudget {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            samples,
        } = budget;
        Self {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            samples,
        }
    }

    /// The core's budget.
    #[must_use]
    pub const fn to_budget(self) -> LightBudget {
        let Self {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            samples,
        } = self;
        LightBudget {
            brilliance_pct,
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            samples,
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.samples == 0 {
            return Err("a light budget without a sample");
        }
        finite(
            &[
                self.brilliance_pct,
                self.glare_pct,
                self.head_shadow_pct,
                self.leak_pct,
                self.dark_sky_pct,
                self.unresolved_pct,
            ],
            "a share of the light budget is not finite",
        )
    }
}

/// [`FaceAppearance`] as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FaceAppearanceData {
    /// Cells lit through the stone, percent.
    pub lit_pct: f32,
    /// See-through cells, percent.
    pub window_pct: f32,
    /// Dark cells, percent.
    pub extinct_pct: f32,
    /// The dark cells whose light the head takes, percent.
    pub extinct_by_head_pct: f32,
}
checked_wire!(FaceAppearanceData);

impl FaceAppearanceData {
    /// `appearance` as plain data.
    #[must_use]
    pub const fn from_appearance(appearance: FaceAppearance) -> Self {
        let FaceAppearance {
            lit_pct,
            window_pct,
            extinct_pct,
            extinct_by_head_pct,
        } = appearance;
        Self {
            lit_pct,
            window_pct,
            extinct_pct,
            extinct_by_head_pct,
        }
    }

    /// The core's shares.
    #[must_use]
    pub const fn to_appearance(self) -> FaceAppearance {
        let Self {
            lit_pct,
            window_pct,
            extinct_pct,
            extinct_by_head_pct,
        } = self;
        FaceAppearance {
            lit_pct,
            window_pct,
            extinct_pct,
            extinct_by_head_pct,
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        finite(
            &[
                self.lit_pct,
                self.window_pct,
                self.extinct_pct,
                self.extinct_by_head_pct,
            ],
            "an area share of the face is not finite",
        )
    }
}

/// [`HeadLadder`] as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct HeadLadderData {
    /// Brilliance at each head angle of the ladder.
    pub brilliance: [f32; 5],
    /// Glare at each head angle of the ladder.
    pub glare: [f32; 5],
    /// Brightness under the three comparison skies.
    pub sky_brightness: [f32; 3],
}
checked_wire!(HeadLadderData);

impl HeadLadderData {
    /// `ladder` as plain data.
    #[must_use]
    pub const fn from_ladder(ladder: HeadLadder) -> Self {
        let HeadLadder {
            brilliance,
            glare,
            sky_brightness,
        } = ladder;
        Self {
            brilliance,
            glare,
            sky_brightness,
        }
    }

    /// The core's ladder.
    #[must_use]
    pub const fn to_ladder(self) -> HeadLadder {
        let Self {
            brilliance,
            glare,
            sky_brightness,
        } = self;
        HeadLadder {
            brilliance,
            glare,
            sky_brightness,
        }
    }

    fn check(&self) -> Result<(), &'static str> {
        const REFUSAL: &str = "a figure of the head ladder is not finite";
        finite(&self.brilliance, REFUSAL)?;
        finite(&self.glare, REFUSAL)?;
        finite(&self.sky_brightness, REFUSAL)
    }
}

/// The sixteen further curves of one tilt axis ([`AxisExtras`]), 181 points each.
///
/// A point without a value holds [`NO_EXTRA_READING`]; a zero is a measured zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct AxisExtrasData {
    /// Glare.
    pub glare_pct: Vec<f32>,
    /// Head shadow.
    pub head_shadow_pct: Vec<f32>,
    /// Leak.
    pub leak_pct: Vec<f32>,
    /// Dark sky.
    pub dark_sky_pct: Vec<f32>,
    /// Unresolved.
    pub unresolved_pct: Vec<f32>,
    /// Brilliance with no head.
    pub open_brilliance_pct: Vec<f32>,
    /// Brilliance when the viewer walks around the stone.
    pub other_brilliance_pct: Vec<f32>,
    /// Windowing of that motion.
    pub other_windowing_pct: Vec<f32>,
    /// Extinction of that motion.
    pub other_extinction_pct: Vec<f32>,
    /// Brightness under the even dome.
    pub even_brightness_pct: Vec<f32>,
    /// Brightness under the fading dome.
    pub fading_brightness_pct: Vec<f32>,
    /// Brilliance of the table cells.
    pub table_brilliance_pct: Vec<f32>,
    /// Windowing of the table cells.
    pub table_windowing_pct: Vec<f32>,
    /// Head shadow of the table cells.
    pub table_head_shadow_pct: Vec<f32>,
    /// Brightness of the table cells under the even dome.
    pub even_table_brightness_pct: Vec<f32>,
    /// Brightness of the table cells under the fading dome.
    pub fading_table_brightness_pct: Vec<f32>,
}
checked_wire!(AxisExtrasData);

impl AxisExtrasData {
    /// `extras` as plain data.
    #[must_use]
    pub fn from_extras(extras: &AxisExtras) -> Self {
        let AxisExtras {
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            open_brilliance_pct,
            other_brilliance_pct,
            other_windowing_pct,
            other_extinction_pct,
            even_brightness_pct,
            fading_brightness_pct,
            table_brilliance_pct,
            table_windowing_pct,
            table_head_shadow_pct,
            even_table_brightness_pct,
            fading_table_brightness_pct,
        } = extras;
        Self {
            glare_pct: glare_pct.to_vec(),
            head_shadow_pct: head_shadow_pct.to_vec(),
            leak_pct: leak_pct.to_vec(),
            dark_sky_pct: dark_sky_pct.to_vec(),
            unresolved_pct: unresolved_pct.to_vec(),
            open_brilliance_pct: open_brilliance_pct.to_vec(),
            other_brilliance_pct: other_brilliance_pct.to_vec(),
            other_windowing_pct: other_windowing_pct.to_vec(),
            other_extinction_pct: other_extinction_pct.to_vec(),
            even_brightness_pct: even_brightness_pct.to_vec(),
            fading_brightness_pct: fading_brightness_pct.to_vec(),
            table_brilliance_pct: table_brilliance_pct.to_vec(),
            table_windowing_pct: table_windowing_pct.to_vec(),
            table_head_shadow_pct: table_head_shadow_pct.to_vec(),
            even_table_brightness_pct: even_table_brightness_pct.to_vec(),
            fading_table_brightness_pct: fading_table_brightness_pct.to_vec(),
        }
    }

    /// The curves as the core's fixed-size arrays; `None` unless each has 181 points.
    #[must_use]
    pub fn to_extras(&self) -> Option<AxisExtras> {
        let curve = |values: &[f32]| -> Option<[f32; 181]> { values.try_into().ok() };
        let Self {
            glare_pct,
            head_shadow_pct,
            leak_pct,
            dark_sky_pct,
            unresolved_pct,
            open_brilliance_pct,
            other_brilliance_pct,
            other_windowing_pct,
            other_extinction_pct,
            even_brightness_pct,
            fading_brightness_pct,
            table_brilliance_pct,
            table_windowing_pct,
            table_head_shadow_pct,
            even_table_brightness_pct,
            fading_table_brightness_pct,
        } = self;
        Some(AxisExtras {
            glare_pct: curve(glare_pct)?,
            head_shadow_pct: curve(head_shadow_pct)?,
            leak_pct: curve(leak_pct)?,
            dark_sky_pct: curve(dark_sky_pct)?,
            unresolved_pct: curve(unresolved_pct)?,
            open_brilliance_pct: curve(open_brilliance_pct)?,
            other_brilliance_pct: curve(other_brilliance_pct)?,
            other_windowing_pct: curve(other_windowing_pct)?,
            other_extinction_pct: curve(other_extinction_pct)?,
            even_brightness_pct: curve(even_brightness_pct)?,
            fading_brightness_pct: curve(fading_brightness_pct)?,
            table_brilliance_pct: curve(table_brilliance_pct)?,
            table_windowing_pct: curve(table_windowing_pct)?,
            table_head_shadow_pct: curve(table_head_shadow_pct)?,
            even_table_brightness_pct: curve(even_table_brightness_pct)?,
            fading_table_brightness_pct: curve(fading_table_brightness_pct)?,
        })
    }

    /// 181 points on each curve, each a figure (finite, not negative) or the mark of a
    /// point without one.
    fn check(&self) -> Result<(), &'static str> {
        let Some(extras) = self.to_extras() else {
            return Err("a further tilt curve does not have 181 points");
        };
        let readable = |curve: &[f32; 181]| {
            curve.iter().all(|&value| {
                value.is_finite() && (value >= 0.0 || value.to_bits() == NO_EXTRA_READING.to_bits())
            })
        };
        let curves = [
            &extras.glare_pct,
            &extras.head_shadow_pct,
            &extras.leak_pct,
            &extras.dark_sky_pct,
            &extras.unresolved_pct,
            &extras.open_brilliance_pct,
            &extras.other_brilliance_pct,
            &extras.other_windowing_pct,
            &extras.other_extinction_pct,
            &extras.even_brightness_pct,
            &extras.fading_brightness_pct,
            &extras.table_brilliance_pct,
            &extras.table_windowing_pct,
            &extras.table_head_shadow_pct,
            &extras.even_table_brightness_pct,
            &extras.fading_table_brightness_pct,
        ];
        if curves.into_iter().all(readable) {
            Ok(())
        } else {
            Err("a point of a further tilt curve is neither a figure nor absent")
        }
    }
}

/// Which of the three states of [`TiltToWindow`] a sweep gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TiltToWindowStateData {
    /// The curves are not those of a whole, measured sweep.
    Unavailable,
    /// No half of an axis windows up to 90 degrees.
    Never,
    /// The stone windows from the tilt the result states in degrees.
    Crossed,
}

impl TiltToWindowStateData {
    /// `window` as its state and, for a crossing, its degrees.
    #[must_use]
    pub const fn split(window: TiltToWindow) -> (Self, Option<f32>) {
        match window {
            TiltToWindow::Unavailable => (Self::Unavailable, None),
            TiltToWindow::Never => (Self::Never, None),
            TiltToWindow::Crossed(degrees) => (Self::Crossed, Some(degrees)),
        }
    }
}
