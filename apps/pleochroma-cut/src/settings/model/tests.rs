use super::*;
use pleochroma_net::messages::TransferMode;

mod stored_choices;

#[test]
fn default_settings_file_carries_all_built_ins() {
    let file = SettingsFile::default();
    assert_eq!(file.presets.len(), built_in_presets().len());
    assert!(file.presets.iter().all(|p| p.flags.built_in));
}

#[test]
fn ensure_built_in_presets_is_idempotent_and_additive() {
    let mut file = SettingsFile {
        settings: AppSettings::default(),
        presets: vec![],
        rig_profiles: Vec::new(),
    };
    file.ensure_built_in_presets();
    let after_first = file.presets.clone();
    file.ensure_built_in_presets();
    assert_eq!(
        file.presets, after_first,
        "calling twice must not duplicate entries"
    );
    assert_eq!(file.presets.len(), built_in_presets().len());
}

#[test]
fn ensure_built_in_presets_preserves_user_presets() {
    let mut file = SettingsFile {
        settings: AppSettings::default(),
        presets: vec![user_preset("My Custom Look")],
        rig_profiles: Vec::new(),
    };
    file.ensure_built_in_presets();
    assert!(file.presets.iter().any(|p| p.name == "My Custom Look"));
    assert_eq!(file.presets.len(), built_in_presets().len() + 1);
}

#[test]
fn toml_round_trip_preserves_settings_and_presets() {
    let mut file = SettingsFile::default();
    file.settings.exposure = 1.42;
    file.settings.selected_material = "Sapphire".to_string();
    let lighting = LightingPreset {
        flags: PresetFlags {
            export_usable: true,
            ..PresetFlags::USER
        },
        light_yaw_deg: 123.0,
        light_pitch_deg: 45.0,
        exposure: 1.2,
        lighting_rig: "Incandescent (3200K)".to_string(),
        camera_distance: 3.3,
        camera_yaw: Some(0.6),
        camera_pitch: Some(0.45),
        camera_pan: Some([0.5, -0.25]),
        env_map_path: Some("C:/env/studio.hdr".to_string()),
        ..user_preset("Round Trip Test")
    };
    let changed = differing_keys(&lighting, &user_preset("Round Trip Test"));
    assert!(changed >= 10, "{changed}");
    file.save_user_preset(lighting, Existing::Ask).unwrap();

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(parsed, file);
}

// ---- Remote rendering: PreviewScale / WorkerSettings / RemoteEndpoint --------

#[test]
fn preview_scale_percentages_match_their_names() {
    assert_eq!(PreviewScale::Full.percent(), 100);
    assert_eq!(PreviewScale::Half.percent(), 50);
    assert_eq!(PreviewScale::Quarter.percent(), 25);
    assert_eq!(PreviewScale::Custom(10).percent(), 10);
}

#[test]
fn preview_scale_custom_clamps_to_one_through_one_hundred() {
    assert_eq!(PreviewScale::Custom(0).percent(), 1);
    assert_eq!(PreviewScale::Custom(500).percent(), 100);
    assert_eq!(PreviewScale::Custom(1).percent(), 1);
    assert_eq!(PreviewScale::Custom(100).percent(), 100);
}

#[test]
fn preview_scale_resolve_scales_dimensions_and_floors_at_one_by_one() {
    assert_eq!(PreviewScale::Full.resolve(1920, 1080), (1920, 1080));
    assert_eq!(PreviewScale::Half.resolve(200, 100), (100, 50));
    assert_eq!(PreviewScale::Quarter.resolve(200, 100), (50, 25));
    // A tiny session resolution must never resolve to a zero-area preview.
    assert_eq!(PreviewScale::Quarter.resolve(2, 2), (1, 1));
    assert_eq!(PreviewScale::Custom(1).resolve(10, 10), (1, 1));
}

#[test]
fn worker_settings_default_is_live_progressive_500ms_quarter_preview() {
    let w = WorkerSettings::default();
    assert_eq!(w.transfer_mode, TransferMode::LiveProgressive);
    assert_eq!(w.cadence_ms, DEFAULT_WORKER_CADENCE_MS);
    assert_eq!(w.preview_scale, PreviewScale::Quarter);
}

#[test]
fn worker_settings_cert_paths_join_the_bundle_directory() {
    let w = WorkerSettings {
        cert_dir: "C:/certs/laptop".to_string(),
        ..WorkerSettings::default()
    };
    assert_eq!(w.ca_path(), std::path::Path::new("C:/certs/laptop/ca.pem"));
    assert_eq!(
        w.client_cert_path(),
        std::path::Path::new("C:/certs/laptop/client.pem")
    );
    assert_eq!(
        w.client_key_path(),
        std::path::Path::new("C:/certs/laptop/client.key")
    );
}

#[test]
fn effective_cadence_ms_never_goes_below_the_workers_advertised_floor() {
    let fast_request = WorkerSettings {
        cadence_ms: 50,
        ..WorkerSettings::default()
    };
    // The worker can only usefully do 100ms -- the UI-requested 50ms is clamped up.
    assert_eq!(fast_request.effective_cadence_ms(100), 100);

    let slow_request = WorkerSettings {
        cadence_ms: 2000,
        ..WorkerSettings::default()
    };
    assert_eq!(slow_request.effective_cadence_ms(100), 2000);
}

#[test]
fn stream_config_reflects_transfer_mode_clamped_cadence_and_scaled_preview() {
    let worker = WorkerSettings {
        transfer_mode: TransferMode::FinalOnly,
        cadence_ms: 10,
        preview_scale: PreviewScale::Half,
        ..WorkerSettings::default()
    };
    let cfg = worker.stream_config(100, 800, 600);
    assert_eq!(cfg.transfer_mode, TransferMode::FinalOnly);
    assert_eq!(cfg.cadence_ms, 100);
    assert_eq!(
        cfg.preview,
        Some(pleochroma_net::messages::PreviewConfig {
            width: 400,
            height: 300
        })
    );
}

#[test]
fn app_settings_default_has_denoise_enabled_and_no_remote() {
    let settings = AppSettings::default();
    assert!(settings.lighting_flags.denoise_enabled);
    assert_eq!(settings.remote, None);
    assert_eq!(settings.remote_worker(), None);
}

#[test]
fn toml_round_trip_preserves_the_remote_endpoint_and_denoise_toggle() {
    let mut file = SettingsFile::default();
    file.settings.lighting_flags.denoise_enabled = false;
    file.settings.remote = Some(RemoteEndpoint {
        connection: WorkerSettings {
            name: "Workstation".to_string(),
            address: "10.0.0.5:9443".to_string(),
            cert_dir: "C:/Users/me/pleochroma-certs".to_string(),
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 250,
            preview_scale: PreviewScale::Custom(33),
        },
        export_transfer: ExportTransfer::FinalPicture,
        live_transfer: LiveTransfer::FinalPicture,
        ..RemoteEndpoint::default()
    });

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(parsed, file);
    assert!(!parsed.settings.lighting_flags.denoise_enabled);
    assert_eq!(
        parsed.settings.remote_worker().map(|w| w.cadence_ms),
        Some(250)
    );
    assert!(
        !toml_str.contains("remote_workers"),
        "the retired list is never written: {toml_str}"
    );
}

/// A settings file without the remote or `denoise_enabled` keys must still load.
#[test]
fn a_settings_file_predating_remote_rendering_still_parses_with_sensible_defaults() {
    let toml_str = "[settings]\nexposure = 1.1\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert!(parsed.settings.lighting_flags.denoise_enabled);
    assert_eq!(parsed.settings.remote, None);
}

/// `quality_preset = "High / Quality"` is an old spelling of `high`. The other settings are
/// read, and a missing `target_samples` takes its default.
#[test]
fn the_old_wording_of_the_quality_preset_is_read_as_high() {
    let toml_str =
        "[settings]\nquality_preset = \"High / Quality\"\nexposure = 1.75\nmax_bounces = 20\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.target_samples, DEFAULT_TARGET_SAMPLES);
    assert_eq!(
        parsed.settings.quality_preset,
        super::QualityPreset::High
    );
    assert_eq!(parsed.settings.exposure, 1.75);
    assert_eq!(parsed.settings.max_bounces, 20);
}

/// A settings file without the render-resolution keys must still load, defaulting both to
/// `DEFAULT_RENDER_WIDTH`/`DEFAULT_RENDER_HEIGHT`.
#[test]
fn a_settings_file_predating_render_resolution_still_loads_with_800x600_defaulted() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.render_width, DEFAULT_RENDER_WIDTH);
    assert_eq!(parsed.settings.render_height, DEFAULT_RENDER_HEIGHT);
    assert_eq!(parsed.settings.exposure, 1.2);
}

#[test]
fn toml_round_trip_preserves_render_resolution() {
    let mut file = SettingsFile::default();
    file.settings.render_width = 1920;
    file.settings.render_height = 1080;

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(parsed.settings.render_width, 1920);
    assert_eq!(parsed.settings.render_height, 1080);
}

/// A well-formed but partially-specified remote entry (missing optional-ish
/// fields) must still deserialize, defaulting the rest.
#[test]
fn a_partially_specified_remote_entry_defaults_its_missing_fields() {
    let toml_str = r#"
[settings]
exposure = 1.0

[settings.remote.connection]
name = "Partial"
address = "10.0.0.9:9443"
"#;
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    let remote = parsed.settings.remote.as_ref().expect("remote parsed");
    assert_eq!(remote.export_transfer, ExportTransfer::FullData);
    assert_eq!(remote.live_transfer, LiveTransfer::FullData);
    let worker = &remote.connection;
    assert_eq!(worker.name, "Partial");
    assert_eq!(worker.transfer_mode, TransferMode::LiveProgressive);
    assert_eq!(worker.cadence_ms, DEFAULT_WORKER_CADENCE_MS);
    assert_eq!(worker.preview_scale, PreviewScale::Quarter);
}

// ---- Local preview-then-settle rendering: LocalPreviewScale -----------------

#[test]
fn local_preview_scale_divisors_match_their_names() {
    assert_eq!(LocalPreviewScale::Off.divisor(), 1);
    assert_eq!(LocalPreviewScale::Half.divisor(), 2);
    assert_eq!(LocalPreviewScale::Quarter.divisor(), 4);
}

#[test]
fn app_settings_default_has_local_preview_off() {
    assert_eq!(
        AppSettings::default().local_preview_scale,
        LocalPreviewScale::Off
    );
}

/// A settings file without this key must still load, defaulting to `Off`.
#[test]
fn a_settings_file_predating_local_preview_still_loads_with_it_off() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.local_preview_scale, LocalPreviewScale::Off);
}

#[test]
fn toml_round_trip_preserves_local_preview_scale() {
    let mut file = SettingsFile::default();
    file.settings.local_preview_scale = LocalPreviewScale::Quarter;

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(
        parsed.settings.local_preview_scale,
        LocalPreviewScale::Quarter
    );
}

// ---- Retired setting: `remote_render_samples` ------------------------------

/// A key the program does not know is ignored; every other setting is read.
#[test]
fn a_retired_key_does_not_stop_the_file_from_loading() {
    let toml_str = "[settings]\ntarget_samples = 128\nremote_render_samples = 4096\n\
                    exposure = 1.2\n[settings.future]\nknob = 1\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.target_samples, 128);
    assert!((parsed.settings.exposure - 1.2).abs() < 1e-6);
}

// ---- HDR environment maps: AppSettings::env_map_path -------------------------

#[test]
fn app_settings_default_has_no_env_map_loaded() {
    assert_eq!(AppSettings::default().env_map_path, "");
}

/// A settings file without this key must still load, defaulting to the empty
/// ("no map, use the studio rig") string.
#[test]
fn a_settings_file_predating_env_map_still_loads_with_none_loaded() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.env_map_path, "");
}

// ---- Local live-rendering compute target: AppSettings::local_compute_target ---

#[test]
fn app_settings_default_has_local_compute_target_cpu_gpu() {
    assert_eq!(
        AppSettings::default().local_compute_target,
        LocalComputeTarget::CpuGpu
    );
}

/// A settings file without this key must still load, defaulting to `CpuGpu`.
#[test]
fn a_settings_file_predating_local_compute_target_still_loads_with_cpu_gpu_defaulted() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(
        parsed.settings.local_compute_target,
        LocalComputeTarget::CpuGpu
    );
}

#[test]
fn toml_round_trip_preserves_local_compute_target() {
    let mut file = SettingsFile::default();
    file.settings.local_compute_target = LocalComputeTarget::Gpu;

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(
        parsed.settings.local_compute_target,
        LocalComputeTarget::Gpu
    );
}

// ---- Tilt video Compute pill: AppSettings::tilt_video_compute_target ---

#[test]
fn toml_round_trip_preserves_tilt_video_compute_target() {
    for choice in [
        TiltVideoCompute::Local,
        TiltVideoCompute::Remote,
        TiltVideoCompute::Both,
    ] {
        let mut file = SettingsFile::default();
        file.settings.tilt_video_compute_target = choice;

        let toml_str = toml::to_string_pretty(&file).expect("serialize");
        let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
        assert_eq!(parsed.settings.tilt_video_compute_target, choice);
    }
}

/// A settings file without this key must still load, defaulting to Local + Remote.
#[test]
fn a_settings_file_predating_the_tilt_video_compute_target_loads_as_both() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(
        parsed.settings.tilt_video_compute_target,
        TiltVideoCompute::Both
    );
    assert_eq!(
        AppSettings::default().tilt_video_compute_target,
        TiltVideoCompute::Both
    );
}

#[test]
fn tilt_video_compute_indices_round_trip_and_unknown_is_both() {
    for choice in [
        TiltVideoCompute::Local,
        TiltVideoCompute::Remote,
        TiltVideoCompute::Both,
    ] {
        assert_eq!(TiltVideoCompute::from_index(choice.index()), choice);
    }
    assert_eq!(TiltVideoCompute::from_index(-1), TiltVideoCompute::Both);
    assert_eq!(TiltVideoCompute::from_index(7), TiltVideoCompute::Both);
}

#[test]
fn toml_round_trip_preserves_env_map_path() {
    let mut file = SettingsFile::default();
    file.settings.env_map_path = "C:/hdri/studio.hdr".to_string();

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(parsed.settings.env_map_path, "C:/hdri/studio.hdr");
}

// ---- Catalogue preview thumbnails: AppSettings::preview_size/preview_spp -----

#[test]
fn app_settings_default_has_160px_256spp_previews() {
    let settings = AppSettings::default();
    assert_eq!(settings.preview_size, DEFAULT_PREVIEW_SIZE);
    assert_eq!(settings.preview_spp, DEFAULT_PREVIEW_SPP);
}

/// A settings file without these keys must still load, defaulting both.
#[test]
fn a_settings_file_predating_preview_generation_still_loads_with_defaults() {
    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert_eq!(parsed.settings.preview_size, DEFAULT_PREVIEW_SIZE);
    assert_eq!(parsed.settings.preview_spp, DEFAULT_PREVIEW_SPP);
}

#[test]
fn toml_round_trip_preserves_preview_size_and_spp() {
    let mut file = SettingsFile::default();
    file.settings.preview_size = 128;
    file.settings.preview_spp = 64;

    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert_eq!(parsed.settings.preview_size, 128);
    assert_eq!(parsed.settings.preview_spp, 64);
}

// ---- AppSettings::contribute_to_final_picture ---------------------------

/// Defaults `true` (both for a fresh install and a settings file without this key), and
/// round-trips either value through TOML.
#[test]
fn contribute_to_final_picture_defaults_true_when_absent_and_round_trips() {
    assert!(
        AppSettings::default()
            .remote_flags
            .contribute_to_final_picture
    );

    let toml_str = "[settings]\nexposure = 1.2\n";
    let parsed: SettingsFile = toml::from_str(toml_str).expect("deserialize");
    assert!(parsed.settings.remote_flags.contribute_to_final_picture);

    let mut file = SettingsFile::default();
    file.settings.remote_flags.contribute_to_final_picture = false;
    let toml_str = toml::to_string_pretty(&file).expect("serialize");
    let parsed: SettingsFile = toml::from_str(&toml_str).expect("deserialize");
    assert!(!parsed.settings.remote_flags.contribute_to_final_picture);
}

#[test]
fn reusing_a_deleted_preset_name_creates_a_new_identity() {
    let mut file = SettingsFile::default();
    let mut preset = built_in_presets().remove(0);
    preset.name = "Bench".into();
    preset.flags.built_in = false;
    file.save_user_preset(preset, Existing::Ask).unwrap();
    let old = file.find_preset("Bench").unwrap().clone();
    assert!(old.settings_identity.is_some());

    let key = file.key_of("Bench");
    file.delete_preset_by_id(&key).unwrap();
    file.save_user_preset(old.clone(), Existing::Ask)
        .unwrap();
    let new = file.find_preset("Bench").unwrap();
    assert!(new.settings_identity.is_some());
    assert_ne!(old.settings_identity, new.settings_identity);
    assert_eq!(old.values(), new.values());
}
