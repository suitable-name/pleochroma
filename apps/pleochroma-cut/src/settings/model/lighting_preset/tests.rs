use super::*;
use pleochroma_cut_test_support::markdown::Page;

/// A preset without `camera_yaw`, `camera_pitch`, `env_map_path` or `export_usable` must
/// still deserialize, with those fields defaulted.
#[test]
fn a_preset_predating_the_view_fields_still_loads_with_them_defaulted() {
    let old_toml = r#"
        name = "Old Preset"
        built_in = false
        light_yaw_deg = 10.0
        light_pitch_deg = 20.0
        exposure = 1.0
        lighting_rig = "Gem Studio Ring Lights"
        camera_distance = 2.4
    "#;
    let preset: LightingPreset =
        toml::from_str(old_toml).expect("a pre-view-fields preset must still parse");
    assert_eq!(preset.camera_yaw, None);
    assert_eq!(preset.camera_pitch, None);
    assert_eq!(preset.env_map_path, None);
    assert!(!preset.flags.export_usable);
}

/// A preset without glare, backdrop or head shadow reads their defaults, and its `values()`
/// carry them.
#[test]
fn a_preset_predating_glare_backdrop_and_head_shadow_reads_their_defaults() {
    let old_toml = r#"
        name = "Before the full look"
        light_yaw_deg = 10.0
        light_pitch_deg = 20.0
        exposure = 1.0
        lighting_rig = "Gem Studio Ring Lights"
        camera_distance = 2.4
        camera_yaw = 0.6
        camera_pitch = 0.45
        env_map_path = "C:/env/studio.hdr"
        export_usable = true
    "#;
    let preset: LightingPreset = toml::from_str(old_toml).expect("an old preset parses");
    assert_eq!(
        preset.surface_glare.to_bits(),
        crate::settings::model::DEFAULT_SURFACE_GLARE.to_bits()
    );
    assert_eq!(preset.backdrop, Backdrop::default());
    assert_eq!(
        preset.head_shadow_deg.to_bits(),
        crate::settings::model::DEFAULT_HEAD_SHADOW_DEG.to_bits()
    );
    // What it did carry is untouched.
    assert!(preset.flags.export_usable);
    assert_eq!(preset.env_map_path.as_deref(), Some("C:/env/studio.hdr"));
    let values = preset.values();
    assert_eq!(
        values.surface_glare.to_bits(),
        preset.surface_glare.to_bits()
    );
    assert_eq!(values.backdrop, preset.backdrop);
    assert_eq!(values.camera_yaw, Some(0.6));
    assert_eq!(values.camera_pose(), Some((0.6, 0.45, 0.0)));
    assert_eq!(values.camera_distance, Some(2.4));
}

/// The zoom belongs to a captured view: a preset with a camera pose carries its distance,
/// a lighting-only one (every built-in mood) carries none, so applying it keeps the zoom.
#[test]
fn the_distance_travels_with_the_camera_pose_only() {
    for preset in built_in_presets() {
        let values = preset.values();
        assert_eq!(
            values.camera_distance.is_some(),
            values.camera_pose().is_some(),
            "{}",
            preset.name
        );
    }
    let mut shot = built_in_presets().remove(0);
    shot.camera_yaw = Some(0.2);
    shot.camera_pitch = Some(0.4);
    shot.camera_distance = 3.1;
    assert_eq!(shot.values().camera_distance, Some(3.1));
}

/// The tooltip of a saved lighting names every part of the look that applying it sets, so a
/// new part of `LightingValues` needs a word there. The camera comes back only with a pose.
#[test]
fn the_tooltip_lists_every_part_of_the_look() {
    const SECTION: &str =
        include_str!("../../../../ui/components/settings_dialog/lighting_presets_section.slint");
    const PARTS: [(&str, &str); 9] = [
        ("lighting_rig", "rig"),
        ("light_yaw_deg", "light"),
        ("exposure", "exposure"),
        ("surface_glare", "glare"),
        ("backdrop", "backdrop"),
        ("head_shadow_deg", "head shadow"),
        ("stone_shadow", "stone shadow"),
        ("tray_reflection", "tray reflection"),
        ("env_map_path", "HDR map"),
    ];
    // Not parts of their own: the format, the second angle of the light, the two settings of
    // the map and the camera, which only a view saved with its pose brings back.
    const OTHER: [&str; 10] = [
        "version",
        "light_pitch_deg",
        "env_map_yaw_deg",
        "env_map_follows_camera",
        "camera_yaw",
        "camera_pitch",
        "camera_roll",
        "camera_pan",
        "stone_pose",
        "camera_distance",
    ];
    let every_field = LightingValues {
        stone_shadow: true,
        tray_reflection: 0.3,
        env_map_path: Some("studio.hdr".to_string()),
        env_map_yaw_deg: 10.0,
        env_map_follows_camera: true,
        camera_yaw: Some(0.1),
        camera_pitch: Some(0.2),
        camera_roll: Some(0.3),
        camera_pan: Some([0.3, 0.1]),
        stone_pose: Some([90.0, 30.0, 10.0]),
        camera_distance: Some(3.0),
        ..LightingValues::default()
    };
    let value = serde_json::to_value(&every_field).expect("serializes");
    let mut left: Vec<&str> = value
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .filter(|key| !OTHER.contains(key))
        .collect();
    left.sort_unstable();
    let mut named: Vec<&str> = PARTS.iter().map(|(key, _)| *key).collect();
    named.sort_unstable();
    assert_eq!(left, named);

    let tooltip = SECTION
        .lines()
        .find(|line| line.contains("\"Use this lighting:"))
        .expect("the tooltip of a chip");
    for (_, word) in PARTS {
        assert!(tooltip.contains(word), "{word}");
    }

    let mut preset = built_in_presets().remove(0);
    preset.camera_yaw = None;
    preset.camera_pitch = None;
    assert_eq!(preset.values().camera_distance, None);
    preset.camera_yaw = Some(0.2);
    preset.camera_pitch = Some(0.4);
    assert!(preset.values().camera_distance.is_some());
}

/// The whole look goes into a preset and comes back out of it through `LightingValues`.
#[test]
fn a_saved_lighting_carries_the_whole_look_through_lighting_values() {
    let values = LightingValues {
        lighting_rig: "Daylight sky + direct sun".to_string(),
        light_yaw_deg: 100.0,
        light_pitch_deg: 40.0,
        exposure: 1.5,
        surface_glare: 0.25,
        backdrop: Backdrop::White,
        head_shadow_deg: 4.0,
        stone_shadow: false,
        tray_reflection: 0.3,
        env_map_path: Some("C:/env/studio.hdr".to_string()),
        env_map_yaw_deg: 125.0,
        env_map_follows_camera: true,
        camera_yaw: Some(0.1),
        camera_pitch: Some(0.2),
        camera_roll: None,
        camera_pan: Some([0.3, 0.1]),
        stone_pose: None,
        camera_distance: Some(3.0),
        ..LightingValues::default()
    };
    let preset = LightingPreset::from_values("Bench", &values, PresetFlags::USER);
    assert_eq!(preset.values(), values);
}

/// A saved lighting holds a camera pose only as a whole: without a yaw and a pitch it records
/// none of the pose fields, and a pose without a distance takes the default one.
#[test]
fn a_lighting_without_a_pose_records_no_part_of_one() {
    let loose = LightingValues {
        camera_roll: Some(0.5),
        camera_pan: Some([0.4, 0.6]),
        stone_pose: Some([90.0, 0.0, 0.0]),
        camera_distance: Some(3.0),
        ..LightingValues::default()
    };
    let yaw_only = LightingValues {
        camera_yaw: Some(0.2),
        ..loose.clone()
    };
    for values in [&loose, &yaw_only] {
        let preset = LightingPreset::from_values("Bench", values, PresetFlags::USER);
        assert_eq!(preset.camera_yaw, None);
        assert_eq!(preset.camera_pitch, None);
        assert_eq!(preset.camera_roll, None);
        assert_eq!(preset.camera_pan, None);
        assert_eq!(preset.stone_pose, None);
    }
    let unposed = LightingPreset::from_values("Bench", &loose, PresetFlags::USER);
    assert_eq!(unposed.camera_distance.to_bits(), 3.0_f32.to_bits());
    assert_eq!(unposed.values().camera_distance, None);

    let both = LightingValues {
        camera_pitch: Some(0.4),
        ..yaw_only
    };
    let posed = LightingPreset::from_values("Bench", &both, PresetFlags::USER);
    assert_eq!(posed.camera_yaw, Some(0.2));
    assert_eq!(posed.camera_pitch, Some(0.4));
    assert_eq!(posed.camera_roll, Some(0.5));
    assert_eq!(posed.camera_pan, Some([0.4, 0.6]));
    assert_eq!(posed.stone_pose, Some([90.0, 0.0, 0.0]));
    assert_eq!(posed.camera_distance.to_bits(), 3.0_f32.to_bits());

    let unfitted = LightingValues {
        camera_distance: None,
        ..both
    };
    let preset = LightingPreset::from_values("Bench", &unfitted, PresetFlags::USER);
    assert_eq!(
        preset.camera_distance.to_bits(),
        DEFAULT_CAMERA_DISTANCE.to_bits()
    );
}

/// The two comments on the map of a saved lighting say the same: no map clears the map.
#[test]
fn the_field_says_that_no_map_clears_the_map() {
    let comments: Vec<String> = pleochroma_rules::SourceText::new(
        "lighting_preset.rs",
        include_str!("../lighting_preset.rs"),
    )
    .expect("a Rust source")
    .comments()
    .into_iter()
    .map(|comment| comment.text)
    .collect();
    let comments = pleochroma_rules::flat(&comments.join(" "));
    assert!(
        comments.contains("`None` is a look without a map: applying it clears a loaded map."),
        "{comments}"
    );
    assert!(!comments.contains("leave it alone"), "{comments}");
}

/// The pan is part of a saved view: a preset saved with a pan carries it, and one saved before
/// pans existed reads centred.
#[test]
fn a_saved_view_carries_its_pan_and_an_older_one_reads_centred() {
    let older = r#"
        name = "Older shot"
        light_yaw_deg = 10.0
        light_pitch_deg = 20.0
        exposure = 1.0
        lighting_rig = "Gem Studio Ring Lights"
        camera_distance = 2.4
        camera_yaw = 0.6
        camera_pitch = 0.45
        camera_roll = 0.5
    "#;
    let older: LightingPreset = toml::from_str(older).expect("an older view parses");
    assert_eq!(older.camera_pan, None);
    assert_eq!(older.values().pose_pan(), Some([0.0, 0.0]));

    let mut shot = older;
    shot.camera_pan = Some([0.4, 0.6]);
    let toml_str = toml::to_string_pretty(&shot).expect("must serialize");
    let back: LightingPreset = toml::from_str(&toml_str).expect("must deserialize");
    assert_eq!(back.camera_pan, Some([0.4, 0.6]));
    assert_eq!(back.values().pose_pan(), Some([0.4, 0.6]));

    let built_in = toml::to_string_pretty(&built_in_presets().remove(0)).expect("serializes");
    assert!(!built_in.contains("camera_pan"), "{built_in}");
}

/// A saved view carries its Stone Pose through the preset and the settings file, and no
/// built-in carries one.
#[test]
fn a_saved_view_carries_its_stone_pose_and_no_built_in_does() {
    let mut shot = built_in_presets().remove(0);
    shot.camera_yaw = Some(0.2);
    shot.camera_pitch = Some(0.4);
    shot.stone_pose = Some([90.0, 30.0, 10.0]);
    let toml_str = toml::to_string_pretty(&shot).expect("must serialize");
    let back: LightingPreset = toml::from_str(&toml_str).expect("must deserialize");
    assert_eq!(back.stone_pose, Some([90.0, 30.0, 10.0]));
    assert_eq!(back.values().pose_stone_pose(), Some([90.0, 30.0, 10.0]));

    // A preset saved before the Stone Pose existed stands the stone as designed.
    let mut older = back;
    older.stone_pose = None;
    assert_eq!(older.values().pose_stone_pose(), Some([0.0, 0.0, 0.0]));

    for preset in built_in_presets() {
        assert_eq!(preset.stone_pose, None, "{}", preset.name);
        let text = toml::to_string_pretty(&preset).expect("serializes");
        assert!(!text.contains("stone_pose"), "{text}");
    }
}

/// Applying the Grading tray stands a posed stone as designed (it carries a camera pose and
/// no Stone Pose); a mood, which carries no camera pose, keeps the pose.
#[test]
fn the_grading_tray_clears_a_stone_pose_and_a_mood_keeps_it() {
    let posed = [90.0, 30.0, 10.0];
    let grading = built_in_presets()
        .into_iter()
        .find(|p| p.name == "Grading tray")
        .expect("the Grading tray built-in exists");
    assert_eq!(
        grading.values().stone_pose_after_apply(posed),
        [0.0, 0.0, 0.0]
    );
    for mood in built_in_presets()
        .into_iter()
        .filter(|p| p.name != "Grading tray")
    {
        assert_eq!(
            mood.values().stone_pose_after_apply(posed),
            posed,
            "{}",
            mood.name
        );
    }
}

/// A newly saved lighting is named after its rig and the day, so it never reads like the
/// rig itself.
#[test]
fn the_default_name_of_a_saved_lighting_is_the_rig_and_the_date() {
    let name = LightingPreset::default_save_name("Light Tent + Black Cards", "2026-10-12");
    assert_eq!(name, "Light Tent + Black Cards \u{2013} 2026-10-12");
    assert_ne!(name, "Light Tent + Black Cards");
}

/// A preset saved from the "Save as preset" viewport button round-trips its full
/// captured view -- camera pose and HDR map included -- through serialization.
#[test]
fn a_full_view_preset_round_trips_through_toml() {
    let preset = LightingPreset {
        name: "My Shot".to_string(),
        settings_identity: None,
        flags: PresetFlags {
            export_usable: true,
            ..PresetFlags::USER
        },
        light_yaw_deg: 48.0,
        light_pitch_deg: 54.0,
        exposure: 1.0,
        lighting_rig: "Gem Studio Ring Lights".to_string(),
        camera_distance: 2.4,
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        camera_roll: Some(std::f32::consts::FRAC_PI_2),
        camera_pan: Some([0.25, -0.5]),
        stone_pose: None,
        env_map_path: Some("C:/env/studio.hdr".to_string()),
        surface_glare: crate::settings::model::DEFAULT_SURFACE_GLARE,
        backdrop: crate::settings::model::Backdrop::default(),
        head_shadow_deg: crate::settings::model::DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags {
            stone_shadow: false,
            env_map_follows_camera: true,
        },
        tray_reflection: 0.04,
        env_map_yaw_deg: 125.0,
    };
    let toml_str = toml::to_string_pretty(&preset).expect("must serialize");
    let round_tripped: LightingPreset = toml::from_str(&toml_str).expect("must deserialize");
    assert_eq!(preset, round_tripped);
}

/// The "Presentation" built-in is a product shot: the studio ring lights over black velvet,
/// brighter than the meter, with the shadow and the mirror image of the tray, and the stone
/// laid out like Product Shot when it is applied. It stores no camera pose of its own (the pose
/// depends on the design).
#[test]
fn the_presentation_view_is_a_product_shot_with_ring_lights_on_black_velvet() {
    let preset = built_in_presets()
        .into_iter()
        .find(|p| p.name == "Presentation")
        .expect("the Presentation built-in must exist");
    assert!(preset.flags.built_in);
    assert_eq!(
        preset.lighting_rig,
        pleochroma::optics::raytracer::LightingPreset::RingLights.label()
    );
    assert_eq!(preset.backdrop, Backdrop::Black);
    assert!(preset.exposure > 1.0, "exposure {}", preset.exposure);
    assert!(preset.flags.product_shot);
    assert!(preset.shadow_flags.stone_shadow);
    assert_eq!(
        preset.tray_reflection.to_bits(),
        PRESENTATION_TRAY_REFLECTION.to_bits()
    );
    assert!(preset.tray_reflection > 0.0);
    assert!(preset.values().camera_pose().is_none());
    assert_eq!(preset.stone_pose, None);
}

/// Only "Presentation" lays the stone out like Product Shot and mirrors the tray; every other
/// built-in is a lighting without either.
#[test]
fn only_the_presentation_view_is_a_product_shot_with_a_tray_reflection() {
    for preset in built_in_presets() {
        let presentation = preset.name == "Presentation";
        assert_eq!(preset.flags.product_shot, presentation, "{}", preset.name);
        assert_eq!(
            preset.tray_reflection > 0.0,
            presentation,
            "{}",
            preset.name
        );
    }
}

/// A preset stored before the product-shot flag existed reads it as off, a stored flag
/// survives the settings text, and an off flag is not written.
#[test]
fn the_product_shot_flag_defaults_off_round_trips_and_is_not_written_when_off() {
    let old = r#"
        name = "Older"
        light_yaw_deg = 10.0
        light_pitch_deg = 20.0
        exposure = 1.0
        lighting_rig = "Gem Studio Ring Lights"
        camera_distance = 2.4
    "#;
    let mut preset: LightingPreset = toml::from_str(old).expect("an older preset parses");
    assert!(!preset.flags.product_shot);
    let plain = toml::to_string_pretty(&preset).expect("serializes");
    assert!(!plain.contains("product_shot"), "{plain}");
    preset.flags.product_shot = true;
    let text = toml::to_string_pretty(&preset).expect("serializes");
    assert!(text.contains("product_shot = true"), "{text}");
    let back: LightingPreset = toml::from_str(&text).expect("deserializes");
    assert!(back.flags.product_shot);
}

/// The "Window daylight" built-in exists, selects the window rig and keeps the key low
/// (0.45 to 0.6 rad, i.e. 25 to 35 degrees).
#[test]
fn window_daylight_view_preset_exists_with_a_low_light_pitch() {
    let preset = built_in_presets()
        .into_iter()
        .find(|p| p.name == "Window daylight")
        .expect("the Window daylight built-in must exist");
    assert!(preset.flags.built_in);
    assert_eq!(
        preset.lighting_rig,
        pleochroma::optics::raytracer::LightingPreset::WindowDaylight.label()
    );
    let pitch_rad = preset.light_pitch_deg.to_radians();
    assert!(
        (0.45..=0.6).contains(&pitch_rad),
        "light pitch {pitch_rad} rad"
    );
}

/// The five switches of a preset are flat keys of its record; a record
/// without them reads them off, one with all of them loads and writes back the same keys.
#[test]
fn the_preset_switches_stay_flat_keys_with_their_old_defaults() {
    let bare = r#"
        name = "Bare"
        light_yaw_deg = 10.0
        light_pitch_deg = 20.0
        exposure = 1.0
        lighting_rig = "Gem Studio Ring Lights"
        camera_distance = 2.4
    "#;
    let preset: LightingPreset = toml::from_str(bare).expect("a bare preset parses");
    assert_eq!(preset.flags, PresetFlags::USER);
    assert_eq!(preset.shadow_flags, PresetShadowFlags::OFF);
    let written: toml::Table = toml::Table::try_from(&preset).expect("serializes");
    assert!(written.contains_key("built_in") && written.contains_key("export_usable"));
    for left_out in ["product_shot", "stone_shadow", "env_map_follows_camera"] {
        assert!(
            !written.contains_key(left_out),
            "{left_out} is left out while off"
        );
    }

    let full = format!(
        "{bare}\nbuilt_in = true\nexport_usable = true\nproduct_shot = true\nstone_shadow = true\n\
         env_map_follows_camera = true\n"
    );
    let loaded: LightingPreset = toml::from_str(&full).expect("a full preset parses");
    let table: toml::Table = toml::Table::try_from(&loaded).expect("serializes");
    for key in [
        "built_in",
        "export_usable",
        "product_shot",
        "stone_shadow",
        "env_map_follows_camera",
    ] {
        assert_eq!(
            table.get(key).and_then(toml::Value::as_bool),
            Some(true),
            "{key}"
        );
    }
    assert!(
        table
            .keys()
            .all(|key| !key.ends_with("_flags") && key != "flags")
    );
    let again: LightingPreset =
        toml::from_str(&toml::to_string(&loaded).expect("writes")).expect("reads back");
    assert_eq!(again, loaded);
}

/// Every built-in has the switches of this literal table of
/// `(name, stone_shadow, product_shot)`; all are
/// built in, none is export-usable and none follows the camera with its HDR map.
#[test]
fn the_built_in_presets_keep_their_switches() {
    let old = [
        ("Studio Softbox", true, false),
        ("Daylight Bright", true, false),
        ("Dramatic Spotlight", false, false),
        ("Light Tent", true, false),
        ("Grading tray", false, false),
        ("Daylight Sun", true, false),
        ("Window daylight", true, false),
        ("Presentation", true, true),
    ];
    let presets = built_in_presets();
    assert_eq!(presets.len(), old.len());
    for (preset, (name, stone_shadow, product_shot)) in presets.iter().zip(old) {
        assert_eq!(preset.name, name);
        assert!(
            preset.flags.built_in && !preset.flags.export_usable,
            "{name}"
        );
        assert_eq!(preset.shadow_flags.stone_shadow, stone_shadow, "{name}");
        assert!(!preset.shadow_flags.env_map_follows_camera, "{name}");
        assert_eq!(preset.flags.product_shot, product_shot, "{name}");
        let table: toml::Table = toml::Table::try_from(preset).expect("serializes");
        assert_eq!(
            table.get("built_in").and_then(toml::Value::as_bool),
            Some(true)
        );
        assert_eq!(table.contains_key("stone_shadow"), stone_shadow, "{name}");
        assert_eq!(table.contains_key("product_shot"), product_shot, "{name}");
    }
}

/// The seven cells chapter 2 of the manual gives for `preset`.
fn manual_row(preset: &LightingPreset) -> Vec<String> {
    use pleochroma::optics::raytracer::{LightingPreset as Rig, camera::FACE_UP_PITCH};

    let backdrop = match preset.backdrop {
        Backdrop::White => "White",
        Backdrop::Grey => "Gray",
        Backdrop::Black => "Black",
        Backdrop::AsLit => "As Lit",
    };
    let camera = if preset.flags.product_shot {
        "product shot, see below".to_owned()
    } else if let Some((yaw, pitch)) = preset.camera_yaw.zip(preset.camera_pitch) {
        let down = if pitch.to_bits() == FACE_UP_PITCH.to_bits() {
            " (looking straight down)"
        } else {
            ""
        };
        // A built-in view with a pose is framed when it is applied.
        format!(
            "azimuth {}\u{b0}, elevation {}\u{b0}{down}, fitted to the stone",
            yaw.to_degrees().round(),
            pitch.to_degrees().round()
        )
    } else {
        "not set".to_owned()
    };
    vec![
        preset.name.clone(),
        Rig::from_label(&preset.lighting_rig).title().to_owned(),
        format!(
            "{}\u{b0} / {}\u{b0}",
            preset.light_yaw_deg, preset.light_pitch_deg
        ),
        format!("{}\u{d7}", preset.exposure),
        backdrop.to_owned(),
        if preset.shadow_flags.stone_shadow {
            "on".to_owned()
        } else {
            "off".to_owned()
        },
        camera,
    ]
}

/// Every cell of the table of chapter 2 is a value of the presets.
#[test]
fn the_manual_lists_the_built_in_views_as_they_are() {
    let wanted: Vec<Vec<String>> = built_in_presets().iter().map(manual_row).collect();
    let table = Page::open("docs/manual/02-catalogue-and-viewing.md").table_headed("View");
    assert_eq!(wanted.len(), 8);
    assert_eq!(table[1..], wanted[..]);
}

/// The camera cell follows the pose.
#[test]
fn a_view_with_another_pose_is_not_called_straight_down() {
    let mut preset = built_in_presets()
        .into_iter()
        .find(|preset| preset.name == "Grading tray")
        .expect("the Grading tray view");
    preset.camera_yaw = Some(std::f32::consts::FRAC_PI_4);
    preset.camera_pitch = Some(std::f32::consts::FRAC_PI_6);
    assert_eq!(
        manual_row(&preset)[6],
        "azimuth 45\u{b0}, elevation 30\u{b0}, fitted to the stone"
    );
}

/// Every built-in ships with no env data and is not export-usable by default, and
/// none carries a camera pose except "Grading tray" (which carries both halves).
#[test]
fn built_in_presets_carry_no_camera_or_env_data_and_are_not_export_usable() {
    for preset in built_in_presets() {
        if preset.name == "Grading tray" {
            assert_eq!(preset.camera_yaw, Some(0.0));
            // Straight down: a quarter turn above the girdle plane.
            assert_eq!(
                preset.camera_pitch.map(f32::to_bits),
                Some(std::f32::consts::FRAC_PI_2.to_bits())
            );
            assert_eq!(
                preset.head_shadow_deg.to_bits(),
                crate::settings::model::DEFAULT_HEAD_SHADOW_DEG.to_bits(),
                "the grading view shows the figures the optimizer scores"
            );
            assert_eq!(
                preset.lighting_rig,
                pleochroma::optics::raytracer::LightingPreset::IsoHemisphere.label()
            );
        } else {
            assert_eq!(
                preset.camera_yaw, None,
                "{}: only the grading tray carries a camera pose",
                preset.name
            );
            assert_eq!(
                preset.camera_pitch, None,
                "{}: only the grading tray carries a camera pose",
                preset.name
            );
        }
        assert_eq!(
            preset.env_map_path, None,
            "{}: built-ins must not carry an HDR map",
            preset.name
        );
        assert!(
            !preset.flags.export_usable,
            "{}: built-ins must default out of the export fan-out list",
            preset.name
        );
        let tray = match preset.name.as_str() {
            "Studio Softbox" => Backdrop::Grey,
            "Dramatic Spotlight" | "Presentation" => Backdrop::Black,
            _ => Backdrop::White,
        };
        assert_eq!(preset.backdrop, tray, "{}: built-in tray", preset.name);
    }
}
