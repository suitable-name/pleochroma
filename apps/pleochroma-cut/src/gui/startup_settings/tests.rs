use super::*;

/// The rig table is one row per preset with every field read from the
/// preset itself: the row of rig `i` is the row `lighting_changed(i)` selects, and the Studio and
/// Stone Shadow flags the Lighting tab keys on come from the same row as the names.
#[test]
fn the_rig_table_is_one_typed_row_per_preset_in_selection_order() {
    for (index, preset) in LightingPreset::ALL.iter().enumerate() {
        let row = lighting_rig_row(*preset);
        assert_eq!(row.kind, i32::try_from(index).unwrap(), "{preset:?}");
        assert_eq!(row.full_name.as_str(), preset.title());
        assert_eq!(
            row.short_name.as_str(),
            pleochroma_editor::rating::lighting_short_name(*preset)
        );
        assert_eq!(row.blurb.as_str(), rig_blurb(*preset));
        assert_eq!(row.group, rig_group(*preset));
        assert_eq!(row.studio, preset.model() == LightingModel::Studio);
    }
    assert_eq!(
        lighting_rig_row(LightingPreset::Incandescent)
            .full_name
            .as_str(),
        "Incandescent (3200 K)"
    );
    assert!(lighting_rig_row(LightingPreset::RingLights).studio);
    assert!(!lighting_rig_row(LightingPreset::IsoHemisphere).studio);
    assert!(!lighting_rig_row(LightingPreset::UvLamp365).stone_shadow);
}

/// The Lighting tab offers neither tray option under a light that stays with the viewer.
/// Fails if the row still asks only for the contrast view.
#[test]
fn the_tray_flags_are_off_for_the_grading_tray() {
    assert!(!lighting_rig_row(LightingPreset::IsoHemisphere).stone_shadow);
    assert!(!lighting_rig_row(LightingPreset::Aset).stone_shadow);
    assert!(lighting_rig_row(LightingPreset::LightTent).stone_shadow);
}

/// The rig row carries which lights stay with the viewer. Fails if the row does not fill
/// the flag for the Grading tray or the Contrast view, or sets it for the Light Tent.
#[test]
fn the_rig_row_says_which_lights_stay_with_the_viewer() {
    assert!(lighting_rig_row(LightingPreset::IsoHemisphere).stays_with_viewer);
    assert!(lighting_rig_row(LightingPreset::Aset).stays_with_viewer);
    assert!(!lighting_rig_row(LightingPreset::LightTent).stays_with_viewer);
}

#[test]
fn the_design_preset_is_the_saved_lighting_with_equal_lighting_fields() {
    let design = LightingValues::default();
    let mut moved = design.clone();
    moved.light_yaw_deg += 20.0;
    let mut with_camera = design.clone();
    with_camera.camera_yaw = Some(0.5);
    with_camera.camera_pitch = Some(0.2);
    assert!(same_lighting(&design, &with_camera));
    assert!(!same_lighting(&design, &moved));
    assert_eq!(design_preset_index(&[], &design), -1);
}

#[test]
fn a_saved_material_that_could_not_be_read_is_not_called_deleted() {
    const SAVED: &str = "my garnet";
    const GONE: &str = "Material 'my garnet' no longer exists; using Diamond.";
    let own = |read_failed: bool, damaged: &[Option<&str>]| OwnMaterialsAtStart {
        read_failed,
        damaged: damaged
            .iter()
            .map(|name| name.map(str::to_owned))
            .collect(),
    };
    let rows = [
        (own(true, &[]), true),
        (own(false, &[Some("My Garnet")]), true),
        (own(false, &[None]), true),
        (own(false, &[Some("Other")]), false),
        (own(false, &[]), false),
    ];
    for (own, held) in rows {
        assert_eq!(own.may_hold(SAVED), held, "{own:?}");
        let said = (!held).then(|| GONE.to_owned());
        assert_eq!(missing_material_notice(SAVED, false, &own), said, "{own:?}");
    }
    assert_eq!(missing_material_notice(SAVED, true, &own(false, &[])), None);
}

/// Only a name that cannot exist any more, in a library that stays, is replaced in the
/// settings.
#[test]
fn only_a_material_that_is_surely_gone_is_replaced_in_the_settings() {
    for (replaced, may_exist, temporary, stores) in [
        (false, false, false, false),
        (false, false, true, false),
        (false, true, false, false),
        (false, true, true, false),
        (true, false, false, true),
        (true, false, true, false),
        (true, true, false, false),
        (true, true, true, false),
    ] {
        assert_eq!(
            stores_fallback(replaced, may_exist, temporary),
            stores,
            "{replaced} {may_exist} {temporary}"
        );
    }
}

#[test]
fn a_start_reports_what_it_replaced() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        const NOTICE: &str = "Material 'Gone' no longer exists; using Diamond.";
        for (saved, read_failed, replaced, traced, said) in [
            ("Sapphire", false, None, "Sapphire", ""),
            ("Gone", false, Some("Diamond"), "Diamond", NOTICE),
            ("Gone", true, None, "Diamond", ""),
        ] {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            refresh_material_options(&ui, &[]);
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let mut file = SettingsFile::default();
            file.settings.selected_material = saved.to_owned();
            let own = OwnMaterialsAtStart {
                read_failed,
                damaged: Vec::new(),
            };
            let answer = apply_loaded_settings(&ui, &ctx, &file, &own);
            assert_eq!(answer, replaced, "{saved} {read_failed}");
            assert_eq!(RenderContext::lock(&ctx).material_name, traced);
            let message = ui.global::<crate::MessageModel>().get_text();
            assert_eq!(message.as_str(), said, "{saved} {read_failed}");
        }
        crate::gui::window_local::release_all();
    });
}

/// The warning about a damaged row stays on screen beside the message that follows it at every
/// start.
#[test]
fn a_start_up_warning_survives_the_message_after_it() {
    const WARNING: &str = "The zones of 'My Garnet' could not be read; it renders in its base \
                           color. (x)";
    const INFO: &str = "Material 'Gone' no longer exists; using Diamond.";
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        show_toast(&ui, WARNING, MessageKind::Warning);
        show_toast(&ui, INFO, MessageKind::Info);

        let model = ui.global::<crate::MessageModel>();
        let rows = model.get_rows();
        assert_eq!(rows.row_count(), 2);
        assert_eq!(model.get_text(), INFO);
        let ids: Vec<i32> = rows.iter().map(|row| row.id).collect();
        for id in ids {
            model.invoke_drawn(id);
        }
        pleochroma_cut_ui_units::pump(3499);
        assert_eq!(model.get_rows().row_count(), 2);
        pleochroma_cut_ui_units::pump(1);
        assert_eq!(model.get_rows().row_count(), 1);
        assert_eq!(model.get_text(), WARNING);
        assert_eq!(model.get_kind(), "warning");
        assert!(model.get_visible());
        pleochroma_cut_ui_units::pump(60_000);
        assert_eq!(model.get_text(), WARNING);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn bounces_index_round_trips_all_six_pill_values() {
    assert_eq!(bounces_index(4), 0);
    assert_eq!(bounces_index(8), 1);
    assert_eq!(bounces_index(12), 2);
    assert_eq!(bounces_index(24), 3);
    assert_eq!(bounces_index(64), 4);
    assert_eq!(bounces_index(128), 5);
}

/// The start-up pill index and the `nearest_bounce_cap` lookup are both views of
/// `BOUNCE_LADDER`: index -> rung -> index is the identity for every rung.
#[test]
fn bounces_index_and_the_cap_lookup_agree_with_the_one_ladder() {
    use crate::settings::model::{BOUNCE_LADDER, nearest_bounce_cap};
    for (i, rung) in BOUNCE_LADDER.iter().enumerate() {
        let index = i32::try_from(i).expect("a small index");
        assert_eq!(bounces_index(*rung), index);
        assert_eq!(nearest_bounce_cap(index), *rung);
    }
}

#[test]
fn unknown_bounces_use_the_custom_display() {
    assert_eq!(bounces_index(20), -1);
    assert_eq!(bounces_index(1), -1);
    assert_eq!(bounces_index(999), -1);
    assert_eq!(bounces_index(40), -1);
    assert_eq!(bounces_index(96), -1);
    assert_eq!(bounces_index(0), -1);
}

/// Both mirror functions put the values of the settings file into the models of the controls.
#[test]
fn the_controls_show_the_loaded_settings() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        for (material, c_axis) in [("Diamond", false), ("Sapphire", true)] {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            refresh_material_options(&ui, &[]);
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let mut file = SettingsFile::default();
            file.settings.selected_material = material.to_owned();
            file.settings.exposure = 2.5;
            file.settings.env_map_yaw_deg = 370.0;
            file.settings.lighting_flags.env_map_follows_camera = true;
            file.presets = vec![saved("Bench", "bench")];
            let own = OwnMaterialsAtStart {
                read_failed: false,
                damaged: Vec::new(),
            };
            apply_loaded_settings(&ui, &ctx, &file, &own);
            refresh_lighting_preset_options(&ui, &file.presets);

            let settings = ui.global::<SettingsModel>();
            let exposure = settings.get_exposure_val();
            assert!((exposure - 2.5).abs() < 1e-6, "{exposure}");
            let turn = settings.get_env_map_yaw_deg();
            assert!((turn - 10.0).abs() < 1e-3, "{turn}");
            assert!(settings.get_env_map_follows_camera());
            assert_eq!(
                settings.get_c_axis_override_available(),
                c_axis,
                "{material}"
            );
            let presets = ui.global::<ViewportModel>().get_lighting_presets();
            assert!(presets.iter().any(|row| row.name == "Bench"));
            let traced = RenderContext::lock(&ctx).exposure;
            assert!((traced - 2.5).abs() < 1e-6, "{traced}");
        }
        crate::gui::window_local::release_all();
    });
}

#[test]
fn resolution_index_round_trips_all_four_pill_values() {
    assert_eq!(resolution_index(640, 480), 0);
    assert_eq!(resolution_index(800, 600), 1);
    assert_eq!(resolution_index(1280, 720), 2);
    assert_eq!(resolution_index(1920, 1080), 3);
}

#[test]
fn non_preset_dimensions_use_the_custom_display() {
    assert_eq!(resolution_index(1, 1), -1);
    assert_eq!(resolution_index(3840, 2160), -1);
    assert_eq!(resolution_index(640, 600), -1);
}

#[test]
fn local_preview_scale_index_round_trips_all_three_pill_values() {
    for scale in [
        LocalPreviewScale::Off,
        LocalPreviewScale::Half,
        LocalPreviewScale::Quarter,
    ] {
        let idx = local_preview_scale_index(scale);
        assert_eq!(
            local_preview_scale_from_index(idx),
            scale,
            "scale={scale:?}"
        );
    }
    assert_eq!(local_preview_scale_index(LocalPreviewScale::Off), 0);
    assert_eq!(local_preview_scale_index(LocalPreviewScale::Half), 1);
    assert_eq!(local_preview_scale_index(LocalPreviewScale::Quarter), 2);
}

#[test]
fn local_preview_scale_from_index_falls_back_to_off_for_unknown_values() {
    assert_eq!(local_preview_scale_from_index(-1), LocalPreviewScale::Off);
    assert_eq!(local_preview_scale_from_index(99), LocalPreviewScale::Off);
}

#[test]
fn local_compute_target_index_round_trips_all_three_pill_values() {
    for target in [
        LocalComputeTarget::Cpu,
        LocalComputeTarget::CpuGpu,
        LocalComputeTarget::Gpu,
    ] {
        let idx = local_compute_target_index(target);
        assert_eq!(
            local_compute_target_from_index(idx),
            target,
            "target={target:?}"
        );
    }
    assert_eq!(local_compute_target_index(LocalComputeTarget::Cpu), 0);
    assert_eq!(local_compute_target_index(LocalComputeTarget::CpuGpu), 1);
    assert_eq!(local_compute_target_index(LocalComputeTarget::Gpu), 2);
}

#[test]
fn local_compute_target_from_index_falls_back_to_cpu_gpu_for_unknown_values() {
    assert_eq!(
        local_compute_target_from_index(-1),
        LocalComputeTarget::CpuGpu
    );
    assert_eq!(
        local_compute_target_from_index(99),
        LocalComputeTarget::CpuGpu
    );
}

#[test]
fn color_space_from_index_maps_all_three_pill_values() {
    assert_eq!(color_space_from_index(0), ColorSpace::Srgb);
    assert_eq!(color_space_from_index(1), ColorSpace::DisplayP3);
    assert_eq!(color_space_from_index(2), ColorSpace::Rec2020);
}

#[test]
fn color_space_from_index_falls_back_to_srgb_for_unknown_values() {
    assert_eq!(color_space_from_index(-1), ColorSpace::Srgb);
    assert_eq!(color_space_from_index(99), ColorSpace::Srgb);
}

#[test]
fn find_option_index_locates_an_exact_match() {
    let options: ModelRc<SharedString> = ModelRc::new(VecModel::from(vec![
        SharedString::from("Diamond"),
        SharedString::from("Sapphire"),
        SharedString::from("Ruby"),
    ]));
    assert_eq!(find_option_index(&options, "Sapphire"), Some(1));
    assert_eq!(find_option_index(&options, "Ruby"), Some(2));
}

#[test]
fn find_option_index_matches_case_insensitively() {
    let options: ModelRc<SharedString> =
        ModelRc::new(VecModel::from(vec![SharedString::from("My Sapphire")]));
    assert_eq!(find_option_index(&options, "my sapphire"), Some(0));
    assert_eq!(find_option_index(&options, "MY SAPPHIRE"), Some(0));
}

#[test]
fn find_option_index_returns_none_when_absent_rather_than_guessing() {
    let options: ModelRc<SharedString> =
        ModelRc::new(VecModel::from(vec![SharedString::from("Diamond")]));
    assert_eq!(find_option_index(&options, "Moissanite"), None);
}

#[test]
fn find_option_index_on_an_empty_model_returns_none() {
    let options: ModelRc<SharedString> = ModelRc::new(VecModel::from(Vec::<SharedString>::new()));
    assert_eq!(find_option_index(&options, "anything"), None);
}

/// A saved lighting shows the picture of the rig it names; an unknown name reads as the default.
#[test]
fn a_saved_lighting_shows_the_picture_of_its_rig() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let presets = [
            "Dramatic Dark Spotlight",
            "Contrast view (ASET-style)",
            "No such rig",
        ]
        .map(|rig| SavedLightingPreset {
            name: rig.to_owned(),
            lighting_rig: rig.to_owned(),
            ..saved("base", "base")
        });
        refresh_lighting_preset_options(&ui, &presets);
        let kinds = ui.global::<ViewportModel>().get_lighting_preset_kinds();
        let kinds: Vec<i32> = (0..kinds.row_count())
            .filter_map(|row| kinds.row_data(row))
            .collect();
        assert_eq!(kinds, [11, 12, 0]);
    });
}

/// A saved lighting of the user's own, known by `identity`.
fn saved(name: &str, identity: &str) -> SavedLightingPreset {
    use crate::settings::model::{
        Backdrop, DEFAULT_HEAD_SHADOW_DEG, DEFAULT_SURFACE_GLARE, PresetFlags, PresetShadowFlags,
    };
    SavedLightingPreset {
        name: name.to_owned(),
        settings_identity: Some(identity.to_owned()),
        flags: PresetFlags::USER,
        light_yaw_deg: 10.0,
        light_pitch_deg: 20.0,
        exposure: 0.8,
        lighting_rig: "Gem Studio Ring Lights".to_owned(),
        camera_distance: 2.0,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        env_map_path: None,
        surface_glare: DEFAULT_SURFACE_GLARE,
        backdrop: Backdrop::default(),
        head_shadow_deg: DEFAULT_HEAD_SHADOW_DEG,
        shadow_flags: PresetShadowFlags::OFF,
        tray_reflection: 0.0,
        env_map_yaw_deg: 0.0,
    }
}

/// The list of saved lightings changes in place, so its rows keep the keyboard.
#[test]
fn the_saved_lightings_keep_their_list_when_one_of_them_changes() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let viewport = ui.global::<ViewportModel>();
        let (a, mut b) = (saved("A", "a"), saved("B", "b"));
        refresh_lighting_preset_options(&ui, &[a.clone(), b.clone()]);
        let list = viewport.get_lighting_presets();
        // Calls it with `presets` and says what the one list holds then.
        let shown = |presets: &[SavedLightingPreset]| {
            refresh_lighting_preset_options(&ui, presets);
            assert_eq!(viewport.get_lighting_presets(), list);
            assert_eq!(
                viewport.get_lighting_preset_kinds().row_count(),
                presets.len()
            );
            assert_eq!(viewport.get_design_lighting_preset(), -1);
            (0..list.row_count())
                .filter_map(|row| list.row_data(row))
                .map(|row| (row.id.to_string(), row.name.to_string(), row.export_usable))
                .collect::<Vec<_>>()
        };
        let row = |id: &str, name: &str, usable: bool| (id.to_owned(), name.to_owned(), usable);

        b.flags.export_usable = true;
        assert_eq!(
            shown(&[a.clone(), b.clone()]),
            [row("a", "A", false), row("b", "B", true)]
        );
        b.name = "C".to_owned();
        assert_eq!(
            shown(&[a.clone(), b.clone()]),
            [row("a", "A", false), row("b", "C", true)]
        );
        let d = saved("D", "d");
        assert_eq!(
            shown(&[d.clone(), a, b.clone()]),
            [row("d", "D", false), row("a", "A", false), row("b", "C", true)]
        );
        assert_eq!(
            shown(&[d, b]),
            [row("d", "D", false), row("b", "C", true)]
        );
        assert_eq!(shown(&[]), [] as [(String, String, bool); 0]);
    });
}

/// The stored view stays in the settings, and the program starts in Solid all the same.
#[test]
fn the_program_starts_in_the_solid_view() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let settings = crate::settings::model::AppSettings {
            solid_view_mode: 3,
            ..crate::settings::model::AppSettings::default()
        };
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<SolidPreviewModel>().set_view_mode(2);
        apply_loaded_ui_mirrors(&ui, &settings, LightingPreset::RingLights);
        assert_eq!(ui.global::<SolidPreviewModel>().get_view_mode(), 0);
        assert_eq!(settings.solid_view_mode, 3);
    });
}
