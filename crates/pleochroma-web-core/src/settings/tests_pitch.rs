//! The camera pitch of a stored session: the pole views and the stored values around them.
//!
//! The fixtures are the texts a page stores. A pitch of exactly 1.48 or -1.48 rad in a record
//! below settings version 2 is a stop of the orbit drag of that page and reads as the pole on
//! its side; every other value, and every value of a record from version 2 on, is kept bit for
//! bit. The expected numbers are written here: the bit patterns of the `f32` values, and the
//! sine and cosine of each stored pitch worked out by hand.

use super::{CURRENT_SETTINGS_VERSION, RenderSettings, SessionPayload};
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};
use std::f32::consts::FRAC_PI_2;

/// The `f32` nearest pi / 2, the table-up pitch.
const TABLE_UP_BITS: u32 = 0x3FC9_0FDB;
/// Its negative, the view from below.
const TABLE_DOWN_BITS: u32 = 0xBFC9_0FDB;

/// The sine and cosine of 1.48 rad. With `d = pi / 2 - 1.48 = 0.090_796_3`:
/// `cos 1.48 = sin d = d - d^3 / 6 = 0.090_671_6` and
/// `sin 1.48 = cos d = 1 - d^2 / 2 + d^4 / 24 = 0.995_880_8`.
const STOP: (f32, f32) = (0.995_880_8, 0.090_671_6);

/// One stored pitch.
struct Stored {
    /// The number as the stored text holds it.
    text: &'static str,
    /// The `f32` the text reads as.
    bits: u32,
    /// The `f32` a record below version 2 holds once it is migrated.
    migrated: u32,
    /// `(sin, cos)` of the stored value.
    sin_cos: (f32, f32),
}

const fn stored(text: &'static str, bits: u32, migrated: u32, sin_cos: (f32, f32)) -> Stored {
    Stored {
        text,
        bits,
        migrated,
        sin_cos,
    }
}

/// Both stops, the `f32` below and above each in magnitude, zero, the default pitch and both
/// poles. 1.48 is `0x3FBD_70A4`; its neighbours are 1.2e-7 away, far inside the tolerance of
/// the basis.
const FIXTURES: [Stored; 10] = [
    stored("1.48", 0x3FBD_70A4, TABLE_UP_BITS, STOP),
    stored("-1.48", 0xBFBD_70A4, TABLE_DOWN_BITS, (-STOP.0, STOP.1)),
    stored("1.4799999", 0x3FBD_70A3, 0x3FBD_70A3, STOP),
    stored("1.4800001", 0x3FBD_70A5, 0x3FBD_70A5, STOP),
    stored("-1.4799999", 0xBFBD_70A3, 0xBFBD_70A3, (-STOP.0, STOP.1)),
    stored("-1.4800001", 0xBFBD_70A5, 0xBFBD_70A5, (-STOP.0, STOP.1)),
    stored("0.0", 0, 0, (0.0, 1.0)),
    // sin 1.15 and cos 1.15.
    stored("1.15", 0x3F93_3333, 0x3F93_3333, (0.912_764, 0.408_487_4)),
    stored("1.5707964", TABLE_UP_BITS, TABLE_UP_BITS, (1.0, 0.0)),
    stored("-1.5707964", TABLE_DOWN_BITS, TABLE_DOWN_BITS, (-1.0, 0.0)),
];

/// The camera basis `(forward, right, up)` of a pitch with the sine and cosine `(sp, cp)` in
/// `[-pi / 2, pi / 2]` at `yaw`: the eye lies along `(cp sin yaw, sp, cp cos yaw)` and looks
/// back at the origin, `right` is level and `up = right x forward`.
fn basis_of((sp, cp): (f32, f32), yaw: f32) -> [glam::Vec3; 3] {
    let (sy, cy) = yaw.sin_cos();
    [
        glam::Vec3::new(-cp * sy, -sp, -cp * cy),
        glam::Vec3::new(cy, 0.0, -sy),
        glam::Vec3::new(-sp * sy, cp, -sp * cy),
    ]
}

fn camera(yaw: f32, pitch: f32) -> Camera {
    Camera::new(yaw, pitch, 2.4, DEFAULT_FOV_DEG).expect("a valid pose")
}

fn assert_basis(pitch: f32, yaw: f32, expected: [glam::Vec3; 3]) {
    let camera = camera(yaw, pitch);
    for (name, found, wanted) in [
        ("forward", camera.forward, expected[0]),
        ("right", camera.right, expected[1]),
        ("up", camera.up, expected[2]),
    ] {
        assert!(
            found.abs_diff_eq(wanted, 1e-6),
            "{name} of pitch {pitch} at yaw {yaw}: {found:?}, expected {wanted:?}"
        );
    }
}

/// A stored record with the GPU switched off, the pitch `pitch` and, with a `version`, that
/// settings version.
fn record(pitch: &str, version: Option<u32>) -> String {
    let version = version.map_or_else(String::new, |v| format!(",\"settings_version\":{v}"));
    format!(r#"{{"render":{{"gpu_enabled":false,"camera_pitch":{pitch}}}{version}}}"#)
}

fn read(text: &str) -> SessionPayload {
    SessionPayload::from_json(text).expect("parses")
}

fn pitch_bits(payload: &SessionPayload) -> u32 {
    payload.render.camera_pitch.to_bits()
}

/// The range of the stored pitch ends at the poles. Fails when the clamp stops
/// at 1.48, so that a table-up view does not pass with its bits.
#[test]
fn the_pitch_clamp_reaches_table_up() {
    let sanitized = |pitch: f32| {
        let settings = RenderSettings {
            camera_pitch: pitch,
            ..RenderSettings::default()
        };
        settings.sanitized().camera_spec().pitch.to_bits()
    };
    assert_eq!(sanitized(FRAC_PI_2), TABLE_UP_BITS);
    assert_eq!(sanitized(-FRAC_PI_2), TABLE_DOWN_BITS);
    // The next `f32` past a pole, and far past it.
    assert_eq!(sanitized(f32::from_bits(TABLE_UP_BITS + 1)), TABLE_UP_BITS);
    assert_eq!(
        sanitized(f32::from_bits(TABLE_DOWN_BITS + 1)),
        TABLE_DOWN_BITS
    );
    assert_eq!(sanitized(2.0), TABLE_UP_BITS);
    assert_eq!(sanitized(-3.0), TABLE_DOWN_BITS);
    // Every value inside the range stays, the old stops among them.
    for fixture in &FIXTURES {
        assert_eq!(
            sanitized(f32::from_bits(fixture.bits)),
            fixture.bits,
            "{}",
            fixture.text
        );
    }
    // 1.15, the default.
    assert_eq!(sanitized(f32::NAN), 0x3F93_3333);
}

/// A record below version 2 has an old drag stop read as the pole, once, and
/// nothing else moves. Fails when the step is missing, takes a value next to a stop, runs on a
/// record from version 2 on, runs again on a saved record, or runs instead of the GPU step.
#[test]
fn a_stored_pitch_at_the_old_limit_becomes_table_up_once() {
    assert_eq!(CURRENT_SETTINGS_VERSION, 2);
    for fixture in &FIXTURES {
        for version in [None, Some(1)] {
            let stored = read(&record(fixture.text, version));
            assert_eq!(pitch_bits(&stored), fixture.bits, "read as written");
            // Writing an unmigrated record back keeps its bits.
            let rewritten = read(&stored.to_json().expect("writes"));
            assert_eq!(pitch_bits(&rewritten), fixture.bits, "{}", fixture.text);

            let migrated = stored.migrated();
            let what = format!("{} from version {version:?}", fixture.text);
            assert_eq!(pitch_bits(&migrated), fixture.migrated, "{what}");
            assert_eq!(migrated.settings_version, 2, "{what}");
            // A record without a version also gets the GPU step, one of version 1 had it.
            assert_eq!(migrated.render.gpu_enabled, version.is_none(), "{what}");
            assert_eq!(migrated.clone().migrated(), migrated, "{what}");
            let restored = read(&migrated.to_json().expect("writes")).migrated();
            assert_eq!(pitch_bits(&restored), fixture.migrated, "{what}");
            assert_eq!(restored, migrated, "{what}");
            assert_eq!(
                restored.render.sanitized().camera_pitch.to_bits(),
                fixture.migrated,
                "{what}"
            );
        }
        for version in [2, 3] {
            let kept = read(&record(fixture.text, Some(version))).migrated();
            assert_eq!(pitch_bits(&kept), fixture.bits, "{}", fixture.text);
            assert_eq!(kept.settings_version, version);
            assert!(!kept.render.gpu_enabled);
        }
    }
    // A pitch of 1.48 set after the migration is the person's: it stays through a reload.
    for stop in [1.48_f32, -1.48] {
        let mut live = read(&record("1.48", Some(1))).migrated();
        live.render.camera_pitch = stop;
        let reloaded = read(&live.to_json().expect("writes")).migrated();
        assert_eq!(pitch_bits(&reloaded), stop.to_bits());
    }
}

/// Fails when a fixture text does not read as its bit pattern.
#[test]
fn each_stored_pitch_text_reads_as_its_bits() {
    for fixture in &FIXTURES {
        let read: f32 = serde_json::from_str(fixture.text).expect("a number");
        assert_eq!(read.to_bits(), fixture.bits, "{}", fixture.text);
    }
}

/// Each stored value looks along its own direction. Fails when the camera takes a value
/// next to a pole for the pole, or the pole for a value next to it: at 1.48 `forward` is 0.09
/// away from straight down.
#[test]
fn each_stored_pitch_has_the_hand_worked_basis() {
    for fixture in &FIXTURES {
        for yaw in [0.0_f32, 0.7] {
            assert_basis(
                f32::from_bits(fixture.bits),
                yaw,
                basis_of(fixture.sin_cos, yaw),
            );
        }
    }
}

/// At either pole the camera looks along the vertical axis, its basis turns with the
/// yaw and joins the views beside the pole. Fails when the basis degenerates at the pole or
/// the picture flips there, and when the old stop looks the same way as the pole.
#[test]
fn the_pole_views_are_orthogonal_and_turn_with_the_yaw() {
    for (pitch, side) in [(FRAC_PI_2, 1.0_f32), (-FRAC_PI_2, -1.0)] {
        for yaw in [0.0_f32, 0.7, -2.0] {
            assert_basis(pitch, yaw, basis_of((side, 0.0), yaw));
            let pole = camera(yaw, pitch);
            for beside in [pitch - 1e-3, pitch + 1e-3] {
                let near = camera(yaw, beside);
                assert!(near.right.abs_diff_eq(pole.right, 1e-3), "yaw {yaw}");
                assert!(near.up.abs_diff_eq(pole.up, 2e-3), "yaw {yaw}");
            }
            // 2 sin(d / 2) = 0.090_765 with d = pi / 2 - 1.48.
            let stop = camera(yaw, 1.48 * side);
            assert!(((stop.forward - pole.forward).length() - 0.090_765).abs() < 1e-5);
        }
    }
}
