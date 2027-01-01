//! The six degree boxes of the Lighting tab: the main light's azimuth and elevation, the HDR
//! map's rotation and the tilt, turn and spin of the Stone Pose. One place reads what was typed,
//! writes it, and ends a typed text when the value was set as a whole.

use crate::{
    LookAngle, MainWindow, SettingsModel, TypedDrafts, ViewportModel,
    gui::editor::{BUSY_EDIT_TEXT, drain_queued_edits},
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::loading::eval_number;
use slint::{ComponentHandle, SharedString};

/// The boxes of the light, the map's rotation included.
pub(in crate::gui) const LIGHT_ANGLES: [LookAngle; 3] = [
    LookAngle::LightAzimuth,
    LookAngle::LightElevation,
    LookAngle::MapRotation,
];

/// The boxes of the Stone Pose.
pub(in crate::gui) const POSE_ANGLES: [LookAngle; 3] = [
    LookAngle::StoneTilt,
    LookAngle::StoneTurn,
    LookAngle::StoneSpin,
];

/// The id under which the box of `angle` keeps a typed text.
const fn draft_id(angle: LookAngle) -> &'static str {
    match angle {
        LookAngle::LightAzimuth => "light-azimuth",
        LookAngle::LightElevation => "light-elevation",
        LookAngle::MapRotation => "map-rotation",
        LookAngle::StoneTilt => "stone-tilt",
        LookAngle::StoneTurn => "stone-turn",
        LookAngle::StoneSpin => "stone-spin",
    }
}

/// The name of the value of `angle` in a refusal.
const fn angle_name(angle: LookAngle) -> &'static str {
    match angle {
        LookAngle::LightAzimuth => "Azimuth",
        LookAngle::LightElevation => "Elevation",
        LookAngle::MapRotation => "Map Rotation",
        LookAngle::StoneTilt => "Tilt",
        LookAngle::StoneTurn => "Turn",
        LookAngle::StoneSpin => "Spin",
    }
}

/// A value as a degree box shows it, one decimal.
fn degree_text(value: f32) -> String {
    // The added zero turns "-0" into "0".
    let tenths = (f64::from(value) * 10.0).round() / 10.0 + 0.0;
    format!("{tenths}")
}

/// The text the box of `angle` holds for the value the model has now.
pub(in crate::gui) fn shown_text(ui: &MainWindow, angle: LookAngle) -> SharedString {
    let settings = ui.global::<SettingsModel>();
    degree_text(match angle {
        LookAngle::LightAzimuth => settings.get_light_yaw_deg(),
        LookAngle::LightElevation => settings.get_light_pitch_deg(),
        LookAngle::MapRotation => settings.get_env_map_yaw_deg(),
        LookAngle::StoneTilt => settings.get_stone_tilt_deg(),
        LookAngle::StoneTurn => settings.get_stone_turn_deg(),
        LookAngle::StoneSpin => settings.get_stone_spin_deg(),
    })
    .into()
}

/// The angle `text` stands for: azimuth, rotation, turn and spin go round the circle, the
/// elevation ends at the limits of the light and the tilt at 0 and 180 degrees.
fn read(angle: LookAngle, text: &str, elevation: (f32, f32)) -> Result<f32, String> {
    let name = angle_name(angle);
    let value = eval_number(text, None).map_err(|error| error.message(name, text))?;
    if !value.is_finite() {
        return Err(format!("{name} must be a finite number."));
    }
    Ok(match angle {
        LookAngle::LightElevation => f64_to_f32(value).clamp(elevation.0, elevation.1),
        LookAngle::StoneTilt => f64_to_f32(value).clamp(0.0, 180.0),
        LookAngle::LightAzimuth
        | LookAngle::MapRotation
        | LookAngle::StoneTurn
        | LookAngle::StoneSpin => f64_to_f32(value.rem_euclid(360.0)),
    })
}

/// Writes `value` the way the control of `angle` does.
fn write(ui: &MainWindow, angle: LookAngle, value: f32) {
    let settings = ui.global::<SettingsModel>();
    let viewport = ui.global::<ViewportModel>();
    let tilt = settings.get_stone_tilt_deg();
    let turn = settings.get_stone_turn_deg();
    let spin = settings.get_stone_spin_deg();
    match angle {
        LookAngle::LightAzimuth => {
            settings.set_light_yaw_deg(value);
            viewport.invoke_light_pos_changed(value, settings.get_light_pitch_deg());
        }
        LookAngle::LightElevation => {
            settings.set_light_pitch_deg(value);
            viewport.invoke_light_pos_changed(settings.get_light_yaw_deg(), value);
        }
        LookAngle::MapRotation => {
            settings.set_env_map_yaw_deg(value);
            viewport.invoke_env_map_turn_changed(value);
        }
        // The pose's handler writes the model.
        LookAngle::StoneTilt => settings.invoke_stone_pose_changed(value, turn, spin, false),
        LookAngle::StoneTurn => settings.invoke_stone_pose_changed(tilt, value, spin, false),
        LookAngle::StoneSpin => settings.invoke_stone_pose_changed(tilt, turn, value, false),
    }
}

/// Wires `SettingsModel.degree_text` and `commit_look_angle`. The text must be answered before
/// the tab is drawn for the first time: a binding that read nothing is never read again.
pub(in crate::gui) fn setup_look_angle_callbacks(ui: &MainWindow) {
    let settings = ui.global::<SettingsModel>();
    settings.on_degree_text(|value| degree_text(value).into());
    let ui_weak = ui.as_weak();
    settings.on_commit_look_angle(move |angle, text| {
        let Some(ui) = ui_weak.upgrade() else {
            return SharedString::new();
        };
        if !drain_queued_edits(&ui) {
            return BUSY_EDIT_TEXT.into();
        }
        let settings = ui.global::<SettingsModel>();
        let elevation = (
            settings.get_light_elevation_min_deg(),
            settings.get_light_elevation_max_deg(),
        );
        match read(angle, &text, elevation) {
            Ok(value) => {
                write(&ui, angle, value);
                SharedString::new()
            }
            Err(sentence) => sentence.into(),
        }
    });
}

/// Ends what is typed in the boxes of `angles`: the light or the pose was just set as a whole.
pub(in crate::gui) fn drop_typed(ui: &MainWindow, angles: &[LookAngle]) {
    let drafts = ui.global::<TypedDrafts>();
    for &angle in angles {
        drafts.invoke_discard(draft_id(angle).into());
    }
}

#[cfg(test)]
mod tests {
    use pleochroma::optics::LightingPreset;
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};

    use super::*;
    use crate::{
        gui::render::lighting_presets::push_lighting_values_to_controls,
        settings::model::LightingValues,
    };

    /// The limits of the elevation the app feeds the slider with.
    const ELEVATION: (f32, f32) = (8.6, 88.8);

    const ALL: [LookAngle; 6] = [
        LookAngle::LightAzimuth,
        LookAngle::LightElevation,
        LookAngle::MapRotation,
        LookAngle::StoneTilt,
        LookAngle::StoneTurn,
        LookAngle::StoneSpin,
    ];

    #[test]
    fn a_typed_angle_wraps_or_ends_at_its_limit() {
        use LookAngle::{
            LightAzimuth, LightElevation, MapRotation, StoneSpin, StoneTilt, StoneTurn,
        };

        let answers = [
            (LightAzimuth, "90", 90.0_f32),
            (LightAzimuth, "-10", 350.0),
            (LightAzimuth, "360", 0.0),
            (LightAzimuth, "725", 5.0),
            (LightAzimuth, "40+5", 45.0),
            (LightAzimuth, "12,5", 12.5),
            (MapRotation, "-1", 359.0),
            (StoneTurn, "361", 1.0),
            (StoneSpin, "360", 0.0),
            (LightElevation, "8.6", 8.6),
            (LightElevation, "8.5", 8.6),
            (LightElevation, "88.9", 88.8),
            (LightElevation, "999", 88.8),
            (StoneTilt, "0", 0.0),
            (StoneTilt, "180", 180.0),
            (StoneTilt, "200", 180.0),
            (StoneTilt, "-5", 0.0),
        ];
        for (angle, text, expected) in answers {
            let value = read(angle, text, ELEVATION).expect("a number");
            assert_eq!(value.to_bits(), expected.to_bits(), "{angle:?} {text}");
        }
        for angle in ALL {
            for text in ["abc", "", "1/0", "inf", "NaN"] {
                assert!(read(angle, text, ELEVATION).is_err(), "{angle:?} {text:?}");
            }
        }
        assert_eq!(
            read(LightAzimuth, "abc", ELEVATION),
            Err("Azimuth 'abc' is not a number.".to_owned())
        );
        assert_eq!(
            read(StoneTilt, "inf", ELEVATION),
            Err("Tilt must be a finite number.".to_owned())
        );
        for (angle, name) in [(StoneTilt, "Tilt"), (MapRotation, "Map Rotation")] {
            let refusal = read(angle, "abc", ELEVATION).expect_err("no number");
            assert!(refusal.starts_with(name), "{refusal}");
        }

        for (value, shown) in [
            (48.0_f32, "48"),
            (12.345, "12.3"),
            (0.25, "0.3"),
            (-0.0, "0"),
            (-0.04, "0"),
            (359.96, "360"),
        ] {
            assert_eq!(degree_text(value), shown, "{value}");
        }

        assert_eq!(
            ALL.map(draft_id),
            [
                "light-azimuth",
                "light-elevation",
                "map-rotation",
                "stone-tilt",
                "stone-turn",
                "stone-spin",
            ]
        );
    }

    #[test]
    fn an_angle_is_written_once_through_its_own_callback() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_look_angle_callbacks(&ui);
            let settings = ui.global::<SettingsModel>();
            let viewport = ui.global::<ViewportModel>();
            let light = Calls::<(f32, f32)>::default();
            let sink = light.sink();
            viewport.on_light_pos_changed(move |yaw, pitch| sink((yaw, pitch)));
            let map = Calls::<f32>::default();
            let sink = map.sink();
            viewport.on_env_map_turn_changed(sink);
            let pose = Calls::<(f32, f32, f32, bool)>::default();
            let sink = pose.sink();
            settings.on_stone_pose_changed(move |tilt, turn, spin, live| {
                sink((tilt, turn, spin, live));
            });
            settings.set_light_yaw_deg(48.0);
            settings.set_light_pitch_deg(72.0);
            settings.set_env_map_yaw_deg(10.0);
            settings.set_stone_tilt_deg(1.0);
            settings.set_stone_turn_deg(2.0);
            settings.set_stone_spin_deg(3.0);

            for angle in ALL {
                assert_eq!(settings.invoke_commit_look_angle(angle, "30".into()), "");
            }
            assert_eq!(light.take(), [(30.0, 72.0), (30.0, 30.0)]);
            assert_eq!(map.take(), [30.0]);
            assert_eq!(
                pose.take(),
                [
                    (30.0, 2.0, 3.0, false),
                    (1.0, 30.0, 3.0, false),
                    (1.0, 2.0, 30.0, false),
                ]
            );
            assert_eq!(settings.get_light_yaw_deg().to_bits(), 30.0_f32.to_bits());
            assert_eq!(settings.get_light_pitch_deg().to_bits(), 30.0_f32.to_bits());
            assert_eq!(settings.get_env_map_yaw_deg().to_bits(), 30.0_f32.to_bits());
            // The pose's handler, replaced here, writes those three.
            assert_eq!(settings.get_stone_tilt_deg().to_bits(), 1.0_f32.to_bits());
            assert_eq!(settings.get_stone_turn_deg().to_bits(), 2.0_f32.to_bits());
            assert_eq!(settings.get_stone_spin_deg().to_bits(), 3.0_f32.to_bits());

            assert_eq!(
                settings.invoke_commit_look_angle(LookAngle::LightAzimuth, "abc".into()),
                "Azimuth 'abc' is not a number."
            );
            assert_eq!(light.take(), [] as [(f32, f32); 0]);
            assert_eq!(map.take(), [] as [f32; 0]);
            assert_eq!(pose.take(), [] as [(f32, f32, f32, bool); 0]);
            assert_eq!(settings.invoke_degree_text(12.345), "12.3");
            assert_eq!(shown_text(&ui, LookAngle::LightElevation), "30");
        });
    }

    #[test]
    fn a_new_light_or_pose_drops_the_typed_angles() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let discarded = Calls::<String>::default();
            let sink = discarded.sink();
            ui.global::<TypedDrafts>()
                .on_discard(move |id| sink(id.to_string()));

            drop_typed(&ui, &[LookAngle::LightAzimuth, LookAngle::StoneTilt]);
            assert_eq!(discarded.take(), ["light-azimuth", "stone-tilt"]);
            drop_typed(&ui, &[]);
            assert_eq!(discarded.take(), [] as [String; 0]);

            push_lighting_values_to_controls(
                &ui,
                &LightingValues::default(),
                LightingPreset::IsoHemisphere,
            );
            assert_eq!(
                discarded.take(),
                ["light-azimuth", "light-elevation", "map-rotation"]
            );
        });
    }
}
