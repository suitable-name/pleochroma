//! Helpers shared by the compare window's tests and the other figure tests: tilt averages
//! and zone shares built from plain numbers.

use pleochroma::color::metrics::AsetAreaShares;

use crate::sweep::TiltAverages;

/// Tilt averages with the three figures given.
pub fn tilt(brilliance: f32, windowing: f32, extinction: f32) -> TiltAverages {
    TiltAverages {
        brilliance_pct: brilliance,
        windowing_pct: windowing,
        extinction_pct: extinction,
    }
}

/// Zone shares with all six figures given.
pub fn shares(
    red: f32,
    green: f32,
    blue: f32,
    leak: f32,
    lost: f32,
    contrast: f32,
) -> AsetAreaShares {
    AsetAreaShares {
        red_pct: red,
        green_pct: green,
        blue_pct: blue,
        leak_pct: leak,
        lost_pct: lost,
        contrast,
    }
}

/// Zone shares of the standard split (red 40, green 20, blue 20, leak 10, lost 10) with
/// `contrast`.
pub fn standard_shares(contrast: f32) -> AsetAreaShares {
    shares(40.0, 20.0, 20.0, 10.0, 10.0, contrast)
}
