//! Tilt to window: how far a stone can be tipped before it opens, read from the windowing
//! curves of a whole sweep.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::{super::profile::PROFILE_AZIMUTHS_DEG, AxisProfile, FULL_TILT_DEG_INDEX};

/// The Windowing, in percent, from which a tilt counts as windowed.
pub const WINDOW_ONSET_PCT: f32 = 10.0;

/// The smallest tilt at which a stone windows.
///
/// The three states are kept apart through storage and display; no angle stands for absence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TiltToWindow {
    /// The curves are not those of a whole, measured sweep, so nothing is known.
    Unavailable,
    /// No half of an axis reaches [`WINDOW_ONSET_PCT`] up to 90 degrees.
    Never,
    /// The tilt in degrees, from 0 (the stone windows table-up) to 90, at which the first
    /// half reaches [`WINDOW_ONSET_PCT`]. Unrounded; a display rounds it.
    Crossed(#[serde(deserialize_with = "tilt_degrees")] f32),
}

impl TiltToWindow {
    /// The tilt of [`Self::Crossed`]; `None` in the two states without one.
    #[must_use]
    pub const fn degrees(self) -> Option<f32> {
        match self {
            Self::Crossed(degrees) => Some(degrees),
            Self::Unavailable | Self::Never => None,
        }
    }
}

fn tilt_degrees<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    let degrees = f32::deserialize(deserializer)?;
    if (0.0..=90.0).contains(&degrees) {
        Ok(degrees)
    } else {
        Err(D::Error::custom(
            "a tilt to window lies between 0 and 90 degrees",
        ))
    }
}

/// The tilt to window of the curves of the four axes of [`PROFILE_AZIMUTHS_DEG`].
///
/// Each of the eight halves is walked from table-up outward to its first value of at least
/// [`WINDOW_ONSET_PCT`], interpolated from the value before it; the smallest of these tilts is
/// the answer. It is [`TiltToWindow::Unavailable`] unless there are four axes, each marked
/// measured and holding a finite value at every tilt. A profile cut to a narrower window holds
/// `0.0` in all three curves beyond it; a measured pose never does, since each of its cells is
/// lit, a window or extinct, so such a profile is unavailable too.
#[must_use]
pub fn tilt_to_window(axes: &[AxisProfile]) -> TiltToWindow {
    if axes.len() != PROFILE_AZIMUTHS_DEG.len() || !axes.iter().all(is_whole_sweep) {
        return TiltToWindow::Unavailable;
    }
    axes.iter()
        .flat_map(|axis| {
            let curve = &axis.windowing;
            [
                onset_of_half(curve[..=FULL_TILT_DEG_INDEX].iter().rev().copied()),
                onset_of_half(curve[FULL_TILT_DEG_INDEX..].iter().copied()),
            ]
        })
        .flatten()
        .min_by(f32::total_cmp)
        .map_or(TiltToWindow::Never, TiltToWindow::Crossed)
}

/// Whether every tilt of `axis` holds a measured pose.
fn is_whole_sweep(axis: &AxisProfile) -> bool {
    axis.measured
        && axis
            .brilliance
            .iter()
            .zip(&axis.extinction)
            .zip(&axis.windowing)
            .all(|((&brilliance, &extinction), &windowing)| {
                let pose = [brilliance, extinction, windowing];
                pose.into_iter().all(f32::is_finite) && pose != [0.0; 3]
            })
}

/// The tilt at which the curve of one half, given from table-up outward a degree apart, first
/// reaches the onset; `None` when it never does.
fn onset_of_half(half: impl Iterator<Item = f32>) -> Option<f32> {
    let mut before = None;
    for (degrees, value) in (0_u8..).zip(half) {
        if value >= WINDOW_ONSET_PCT {
            return Some(before.map_or(0.0, |below: f32| {
                f32::from(degrees - 1) + (WINDOW_ONSET_PCT - below) / (value - below)
            }));
        }
        before = Some(value);
    }
    None
}
