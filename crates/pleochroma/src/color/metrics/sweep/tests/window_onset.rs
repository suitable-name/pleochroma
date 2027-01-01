//! Tests of tilt to window: the interpolation, the eight halves and the three states.

use serde::{Deserialize, Serialize};

use super::*;

/// Four whole, measured axes without a window anywhere.
fn closed() -> Vec<AxisProfile> {
    vec![AxisProfile::from(([50.0; 181], [0.0; 181], [0.0; 181])); 4]
}

/// [`closed`] with the Windowing `values`, as `(axis, tilt in degrees, percent)`.
fn with(values: &[(usize, i16, f32)]) -> Vec<AxisProfile> {
    let mut axes = closed();
    for &(axis, tilt, value) in values {
        let index = usize::try_from(90 + tilt).expect("a tilt of the profile");
        axes[axis].windowing[index] = value;
    }
    axes
}

/// The angle of a crossing, within the rounding of the interpolation.
fn crosses(axes: &[AxisProfile], degrees: f32) {
    let got = tilt_to_window(axes);
    let angle = got.degrees().unwrap_or_else(|| panic!("{got:?}"));
    assert!((angle - degrees).abs() < 1.0e-4, "{angle} and {degrees}");
}

/// A flat curve below the onset never crosses, one above it is windowed table-up, and a
/// ramp from 8 at 14 degrees to 12 at 15 crosses 10 halfway.
#[test]
fn tilt_to_window_of_flat_and_ramp_curves() {
    assert_eq!(tilt_to_window(&closed()), TiltToWindow::Never);
    let mut open = closed();
    for axis in &mut open {
        axis.windowing = [20.0; 181];
    }
    assert_eq!(tilt_to_window(&open), TiltToWindow::Crossed(0.0));
    let mut ramp = closed();
    ramp[0].windowing[90 + 15..181].fill(12.0);
    ramp[0].windowing[90 + 14] = 8.0;
    crosses(&ramp, 14.5);
}

/// The negative half of the fourth axis alone counts; 10 reached exactly at 90 and an
/// interpolated 89.6 are both crossings, apart from "never", also after storage and although
/// both print as 90. Fails when an endpoint stands for absence or a half is skipped.
#[test]
fn tilt_to_window_endpoints_are_distinct() {
    #[derive(Debug, Serialize, Deserialize)]
    struct Stored {
        onset: TiltToWindow,
    }

    let at_90 = with(&[(3, -89, 4.0), (3, -90, 10.0)]);
    assert_eq!(tilt_to_window(&at_90), TiltToWindow::Crossed(90.0));
    // 4 at 89 and 14 at 90: 10 is six tenths of the way.
    let near = with(&[(3, -89, 4.0), (3, -90, 14.0)]);
    crosses(&near, 89.6);

    let states = [
        TiltToWindow::Unavailable,
        TiltToWindow::Never,
        TiltToWindow::Crossed(89.6),
        TiltToWindow::Crossed(90.0),
    ];
    for onset in states {
        let text = toml::to_string(&Stored { onset }).expect("serializes");
        let back: Stored = toml::from_str(&text).expect("decodes");
        assert_eq!(back.onset, onset, "{text}");
    }
    assert_eq!(
        states.map(TiltToWindow::degrees),
        [None, None, Some(89.6), Some(90.0)]
    );
    assert_eq!(format!("{:.0}", 89.6_f32), format!("{:.0}", 90.0_f32));
    for bad in ["nan", "91.0", "-1.0"] {
        let text = format!("onset = {{ Crossed = {bad} }}\n");
        assert!(toml::from_str::<Stored>(&text).is_err(), "{bad}");
    }
}

/// A plateau at exactly 10 counts at its first degree, a curve that crosses again later
/// counts at its first crossing, and the smallest of the halves is the answer.
#[test]
fn tilt_to_window_takes_the_first_crossing() {
    // 6 at 19, then 10 from 20 to 25.
    let mut plateau = with(&[(1, 19, 6.0)]);
    plateau[1].windowing[90 + 20..=90 + 25].fill(10.0);
    crosses(&plateau, 20.0);
    // 8 at 29, 12 at 30, closed again, open again at 60.
    let twice = with(&[(2, 29, 8.0), (2, 30, 12.0), (2, 60, 40.0)]);
    crosses(&twice, 29.5);
    // The negative half of the third axis is earlier than the first axis.
    let earlier = with(&[(0, 39, 8.0), (0, 40, 12.0), (2, -9, 8.0), (2, -10, 12.0)]);
    crosses(&earlier, 9.5);
}

/// Without four whole measured axes nothing is known, which is not "never". Fails when a
/// missing or partial sweep reads as closed.
#[test]
fn tilt_to_window_of_an_incomplete_sweep_is_unavailable() {
    assert_eq!(tilt_to_window(&closed()), TiltToWindow::Never, "control");
    assert_eq!(tilt_to_window(&[]), TiltToWindow::Unavailable);
    assert_eq!(tilt_to_window(&closed()[..3]), TiltToWindow::Unavailable);
    let mut five = closed();
    five.push(five[0].clone());
    assert_eq!(tilt_to_window(&five), TiltToWindow::Unavailable);

    let mut unmeasured = with(&[(0, 0, 30.0)]);
    unmeasured[3].measured = false;
    assert_eq!(tilt_to_window(&unmeasured), TiltToWindow::Unavailable);

    // A hole in one half, although another half crosses table-up.
    let holed = with(&[(0, 0, 30.0), (3, -50, f32::NAN)]);
    assert_eq!(tilt_to_window(&holed), TiltToWindow::Unavailable);
    // A pose whose other curves hold no number was not measured either.
    let mut broken = with(&[(0, 0, 30.0)]);
    broken[2].extinction[17] = f32::NAN;
    assert_eq!(tilt_to_window(&broken), TiltToWindow::Unavailable);

    // A window of 30 degrees: all three curves are 0 beyond it.
    let mut partial = closed();
    for axis in &mut partial {
        for index in (0..60).chain(121..181) {
            axis.brilliance[index] = 0.0;
        }
    }
    assert_eq!(tilt_to_window(&partial), TiltToWindow::Unavailable);
}
