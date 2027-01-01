use super::{
    opening::lookup_from_row,
    stored::{EXPOSURE_RANGE, FORMAT_VERSION, known_rig},
    *,
};
use crate::settings::model::{AppSettings, Backdrop};
use pleochroma_vault::{db::sqlite::Database, model::design_lighting::opening::Decision};

mod lookups;
mod message_notes;
mod session;

#[test]
fn an_hdr_decode_preserves_its_result_or_explains_the_loss() {
    assert_eq!(decoded_or_why(Ok(Ok(1))), Ok(1));
    assert_eq!(decoded_or_why::<u8>(Ok(Err("x".into()))), Err("x".into()));
    for (lost, why) in [
        (
            Lost::NotStarted("no".into()),
            "the program could not start the work",
        ),
        (Lost::Panicked, "the file could not be decoded"),
        (Lost::Closed, "the work was stopped"),
    ] {
        assert_eq!(decoded_or_why::<u8>(Err(lost)), Err(why.to_owned()));
    }
}

#[test]
fn a_stale_hdr_decode_loss_keeps_the_newer_path_pending() {
    use pleochroma_cut_ui_units::{on_ui_thread, pump};

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a test window");
        crate::gui::messages::install(&ui);
        let message = ui.global::<crate::MessageModel>();
        let directory = tempfile::tempdir().expect("settings directory");
        let handles = Handles {
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            settings_store: Arc::new(SettingsPersister::spawn(
                directory.path().join("settings.toml"),
                crate::settings::model::SettingsFile::default(),
            )),
        };
        let normal = capture_normal(&handles);
        SESSION.with_mut(|session| {
            session.normal = Some(normal);
            session.handles = Some(handles);
        });
        let delay = u64::try_from(NOTE_DELAY.as_millis()).expect("test delay fits") + 1;
        let g1 = begin_generation();
        let d1 = begin_env_decode("a.hdr");
        let g2 = begin_generation();
        let d2 = begin_env_decode("b.hdr");

        env_decoded(&ui, "a.hdr", decoded_or_why(Err(Lost::Panicked)), g1, d1);
        assert_eq!(pending_env_path().as_deref(), Some("b.hdr"));
        pump(delay);
        assert_eq!(message.get_text(), "");

        env_decoded(&ui, "b.hdr", decoded_or_why(Err(Lost::Panicked)), g2, d2);
        assert_eq!(pending_env_path(), None);
        pump(delay);
        assert!(message.get_text().contains("the file could not be decoded"));
        crate::gui::window_local::release_all();
    });
}

const DESIGN: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

pub(super) fn tent() -> LightingValues {
    LightingValues {
        version: FORMAT_VERSION,
        lighting_rig: "Light tent + black cards".to_string(),
        light_yaw_deg: 120.0,
        light_pitch_deg: 40.0,
        exposure: 1.5,
        surface_glare: 0.5,
        backdrop: Backdrop::White,
        head_shadow_deg: 12.0,
        stone_shadow: false,
        tray_reflection: 0.04,
        env_map_path: Some("C:/hdr/studio.hdr".to_string()),
        env_map_yaw_deg: 0.0,
        env_map_follows_camera: false,
        camera_yaw: None,
        camera_pitch: None,
        camera_roll: None,
        camera_pan: None,
        stone_pose: None,
        camera_distance: None,
    }
}

fn memory_db() -> Database {
    Database::new(Some(":memory:")).expect("open an in-memory library")
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

// --- the stored JSON ---

#[test]
fn the_stored_values_round_trip_through_json() {
    let values = tent();
    let json = values.to_json().expect("serializes");
    assert_eq!(LightingValues::from_json(&json), Ok(values));
}

#[test]
fn a_row_with_only_the_required_keys_gets_defaults_for_the_rest() {
    let json = r#"{"lighting_rig":"Gem Studio Ring Lights","light_yaw_deg":10.0,
                       "light_pitch_deg":30.0,"exposure":1.0}"#;
    let values = LightingValues::from_json(json).expect("loads");
    assert_eq!(values.version, FORMAT_VERSION);
    assert!(close(values.surface_glare, 1.0), "full glare by default");
    assert_eq!(values.backdrop, Backdrop::default());
    assert_eq!(values.env_map_path, None);
}

#[test]
fn keys_a_newer_version_added_are_ignored() {
    let json = r#"{"version":7,"lighting_rig":"ISO hemisphere","light_yaw_deg":10.0,
                       "light_pitch_deg":30.0,"exposure":1.0,"a_new_setting":{"x":1}}"#;
    let values = LightingValues::from_json(json).expect("loads");
    assert_eq!(values.lighting_rig, "ISO hemisphere");
}

#[test]
fn text_that_is_not_the_stored_format_does_not_load() {
    assert!(LightingValues::from_json("not json").is_err());
    assert!(
        LightingValues::from_json("{}").is_err(),
        "the rig is required"
    );
    assert!(LightingValues::from_json(r#"{"lighting_rig":"x"}"#).is_err());
}

#[test]
fn values_are_limited_like_the_live_controls_and_never_not_a_number() {
    let wild = LightingValues {
        light_yaw_deg: 400.0,
        light_pitch_deg: 0.0,
        exposure: 99.0,
        surface_glare: 7.0,
        env_map_path: Some("   ".to_string()),
        ..tent()
    }
    .sanitised();
    assert!(
        close(wild.light_yaw_deg, 40.0),
        "yaw wraps: {}",
        wild.light_yaw_deg
    );
    assert!(
        close(wild.light_pitch_deg, PITCH_RANGE_RAD.0.to_degrees()),
        "pitch is raised to the lowest the controls allow: {}",
        wild.light_pitch_deg
    );
    assert!(close(wild.exposure, EXPOSURE_RANGE.1));
    assert!(close(wild.surface_glare, 1.0));
    assert_eq!(wild.env_map_path, None, "a blank path is no path");

    let nan = LightingValues {
        light_yaw_deg: f32::NAN,
        light_pitch_deg: f32::INFINITY,
        exposure: f32::NAN,
        ..tent()
    }
    .sanitised();
    let defaults = AppSettings::default();
    assert!(close(nan.light_yaw_deg, defaults.light_yaw_deg));
    assert!(nan.light_pitch_deg.is_finite());
    assert!(close(nan.exposure, defaults.exposure));
}

#[test]
fn the_normal_lighting_is_read_from_the_settings() {
    let mut app = AppSettings::default();
    let normal = lighting_values_from_app_settings(&app);
    assert_eq!(normal.lighting_rig, app.lighting_rig);
    assert!(close(normal.light_yaw_deg, app.light_yaw_deg));
    assert_eq!(normal.env_map_path, None, "no map is stored as no path");

    app.env_map_path = "C:/hdr/studio.hdr".to_string();
    app.backdrop = Backdrop::White;
    let with_map = lighting_values_from_app_settings(&app);
    assert_eq!(with_map.env_map_path.as_deref(), Some("C:/hdr/studio.hdr"));
    assert_eq!(with_map.backdrop, Backdrop::White);
}

#[test]
fn the_live_view_is_captured_from_the_render_context() {
    let ctx = RenderContext {
        light_yaw: 120.0_f32.to_radians(),
        light_pitch: 40.0_f32.to_radians(),
        exposure: 1.5,
        lighting_preset: LightingPreset::LightTent,
        surface_glare: 0.5,
        backdrop: Backdrop::White,
        tray_reflection: 0.04,
        ..RenderContext::default()
    };
    let values = from_live(&ctx, Some("C:/hdr/studio.hdr".to_string()));
    assert_eq!(values.tray_reflection.to_bits(), 0.04f32.to_bits());
    assert_eq!(values.lighting_rig, "Light tent + black cards");
    assert!(
        close(values.light_yaw_deg, 120.0),
        "{}",
        values.light_yaw_deg
    );
    assert!(
        close(values.light_pitch_deg, 40.0),
        "{}",
        values.light_pitch_deg
    );
    assert!(close(values.exposure, 1.5));
    assert!(close(values.surface_glare, 0.5));
    assert_eq!(values.backdrop, Backdrop::White);
    assert_eq!(values.env_map_path.as_deref(), Some("C:/hdr/studio.hdr"));
}

/// A design's own lighting never carries the Stone Pose: it is not captured from a posed live
/// view and not part of the stored row.
#[test]
fn a_designs_lighting_never_carries_the_stone_pose() {
    let ctx = RenderContext {
        stone_pose: pleochroma::render_setup::StonePose::from_array([90.0, 30.0, 10.0]),
        ..RenderContext::default()
    };
    let values = from_live(&ctx, None);
    assert_eq!(values.stone_pose, None);
    assert!(!values.to_json().expect("serializes").contains("stone_pose"));
}

#[test]
fn a_path_typed_but_never_loaded_is_not_stored() {
    assert_eq!(env_path_for_capture(false, "C:/hdr/studio.hdr"), None);
    assert_eq!(env_path_for_capture(true, "   "), None);
    assert_eq!(
        env_path_for_capture(true, "  C:/hdr/studio.hdr "),
        Some("C:/hdr/studio.hdr".to_string())
    );
}

#[test]
fn the_summary_says_what_was_saved_in_plain_words() {
    let text = tent().summary();
    assert!(text.contains("Light Tent + Black Cards"), "{text}");
    assert_eq!(tent().lighting_rig, "Light tent + black cards");
    assert!(text.contains("120°"), "{text}");
    assert!(text.contains("40°"), "{text}");
    assert!(text.contains("1.50x"), "{text}");
    assert!(text.contains("with an HDR map"), "{text}");
    assert!(text.ends_with('.'), "{text}");

    let plain = LightingValues {
        env_map_path: None,
        ..tent()
    }
    .summary();
    assert!(!plain.contains("HDR"), "{plain}");
}

// --- is the rig still there ---

#[test]
fn every_rig_this_build_has_is_known_under_its_own_label() {
    for rig in LightingPreset::ALL {
        // A UV lamp is a rig only of a build with the `physical-color` feature.
        let expected = (!rig.is_uv_lamp() || cfg!(feature = "physical-color")).then_some(rig);
        assert_eq!(known_rig(rig.label()), expected, "{}", rig.label());
    }
}

#[test]
fn older_labels_the_parser_migrates_are_still_known() {
    assert_eq!(
        known_rig("D65 Daylight (5500K)"),
        Some(LightingPreset::Daylight)
    );
    assert_eq!(
        known_rig("ISO hemisphere (GemRay-style)"),
        Some(LightingPreset::IsoHemisphere)
    );
    assert_eq!(
        known_rig("Soft dome + ring lights"),
        Some(LightingPreset::LightTent)
    );
}

#[test]
fn a_rig_this_build_does_not_have_is_not_known() {
    assert_eq!(known_rig("Ring flash"), None);
    assert_eq!(known_rig(""), None);
}

// --- reading a row ---

#[test]
fn a_stored_row_becomes_a_lookup() {
    assert_eq!(lookup_from_row(None), Lookup::NoRow);
    let json = tent().to_json().expect("serializes");
    assert_eq!(lookup_from_row(Some(&json)), Lookup::Row(tent()));

    let gone = LightingValues {
        lighting_rig: "Ring flash".to_string(),
        ..tent()
    }
    .to_json()
    .expect("serializes");
    assert_eq!(
        lookup_from_row(Some(&gone)),
        Lookup::UnknownRig("Ring flash".to_string())
    );
    assert!(matches!(
        lookup_from_row(Some("garbage")),
        Lookup::Unreadable(_)
    ));
}

#[test]
fn only_a_missing_row_has_no_row() {
    assert!(!Lookup::NoRow.has_row());
    assert!(Lookup::Row(tent()).has_row());
    assert!(Lookup::UnknownRig("x".to_string()).has_row());
    assert!(Lookup::Unreadable("x".to_string()).has_row());
}

#[test]
fn the_dialog_line_explains_an_unusable_row() {
    assert_eq!(Lookup::NoRow.summary_text(), "");
    assert_eq!(Lookup::Row(tent()).summary_text(), tent().summary());
    let unknown = Lookup::UnknownRig("Ring flash".to_string()).summary_text();
    assert!(unknown.contains("Ring flash"), "{unknown}");
    assert!(unknown.contains("normal lighting"), "{unknown}");
    let unreadable = Lookup::Unreadable("bad".to_string()).summary_text();
    assert!(unreadable.contains("bad"), "{unreadable}");
}

// --- what opening a design does ---

#[test]
fn saved_lighting_is_applied_whether_or_not_another_designs_is_showing() {
    for active in [false, true] {
        let decision = decide(&Lookup::Row(tent()), active);
        assert_eq!(decision.plan, Plan::Apply(tent()));
        assert_eq!(decision.note, Some(Note::UsingSaved));
    }
}

#[test]
fn a_design_without_lighting_changes_nothing_unless_another_designs_is_showing() {
    assert_eq!(
        decide(&Lookup::NoRow, false),
        Decision {
            plan: Plan::Keep,
            note: None
        }
    );
    assert_eq!(
        decide(&Lookup::NoRow, true),
        Decision {
            plan: Plan::Restore,
            note: Some(Note::BackToNormal)
        }
    );
}

#[test]
fn unusable_lighting_falls_back_to_the_normal_lighting_and_says_so() {
    let unknown = Lookup::UnknownRig("Ring flash".to_string());
    assert_eq!(
        decide(&unknown, false),
        Decision {
            plan: Plan::Keep,
            note: Some(Note::UnknownRig("Ring flash".to_string()))
        }
    );
    assert_eq!(decide(&unknown, true).plan, Plan::Restore);

    let unreadable = Lookup::Unreadable("bad".to_string());
    assert_eq!(decide(&unreadable, false).plan, Plan::Keep);
    assert_eq!(decide(&unreadable, true).plan, Plan::Restore);
    assert_eq!(
        decide(&unreadable, true).note,
        Some(Note::Unreadable("bad".to_string()))
    );
}

#[test]
fn the_notes_are_plain_sentences_and_problems_are_warnings() {
    use super::opening::NoteKind;

    assert_eq!(message_kind(NoteKind::Info), MessageKind::Info);
    assert_eq!(message_kind(NoteKind::Warning), MessageKind::Warning);
    assert_eq!(
        note_text(&Note::UsingSaved),
        (
            "Using this design's saved lighting.".to_string(),
            NoteKind::Info
        )
    );
    assert_eq!(note_text(&Note::BackToNormal).1, NoteKind::Info);
    let (text, kind) = note_text(&Note::UnknownRig("Ring flash".to_string()));
    assert!(text.contains("Ring flash"), "{text}");
    assert_eq!(kind, NoteKind::Warning);
    assert_eq!(
        note_text(&Note::Unreadable("bad".to_string())).1,
        NoteKind::Warning
    );
}

#[test]
fn a_problem_is_reported_once_per_design() {
    let mut told = HashSet::new();
    assert!(first_time_for(&mut told, DESIGN));
    assert!(!first_time_for(&mut told, DESIGN), "not again");
    assert!(first_time_for(
        &mut told,
        "1c9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10"
    ));
}

// --- the library ---

#[test]
fn saved_lighting_is_read_back_and_forgotten() {
    let db = memory_db();
    assert_eq!(read_lookup(&db, DESIGN), Lookup::NoRow);

    store_values(&db, DESIGN, &tent(), 1_700_000_000).expect("stores");
    assert_eq!(read_lookup(&db, DESIGN), Lookup::Row(tent()));

    let changed = LightingValues {
        exposure: 2.0,
        ..tent()
    };
    store_values(&db, DESIGN, &changed, 1_700_000_100).expect("replaces");
    assert_eq!(read_lookup(&db, DESIGN), Lookup::Row(changed));

    forget_values(&db, DESIGN).expect("forgets");
    assert_eq!(read_lookup(&db, DESIGN), Lookup::NoRow);
    forget_values(&db, DESIGN).expect("forgetting nothing is not an error");
}

#[test]
fn the_row_is_filed_under_the_rig_name_and_the_design() {
    let db = memory_db();
    store_values(&db, DESIGN, &tent(), 5).expect("stores");
    let row = db.design_lighting(DESIGN).expect("reads").expect("a row");
    assert_eq!(row.preset_name, "Light tent + black cards");
    assert_eq!(row.updated_at, 5);
    // Another design has its own (no) lighting.
    assert_eq!(
        read_lookup(&db, "1c9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10"),
        Lookup::NoRow
    );
}

#[test]
fn a_stored_rig_this_build_lacks_reads_as_unknown() {
    let db = memory_db();
    let gone = LightingValues {
        lighting_rig: "Ring flash".to_string(),
        ..tent()
    };
    store_values(&db, DESIGN, &gone, 1).expect("stores");
    assert_eq!(
        read_lookup(&db, DESIGN),
        Lookup::UnknownRig("Ring flash".to_string())
    );
}

#[test]
fn a_damaged_row_and_a_bad_design_id_are_reported_not_trusted() {
    let db = memory_db();
    db.set_design_lighting(DESIGN, "Light tent + black cards", "{broken", 1)
        .expect("the library keeps the text as given");
    assert!(matches!(read_lookup(&db, DESIGN), Lookup::Unreadable(_)));

    assert!(store_values(&db, "not-a-uuid", &tent(), 1).is_err());
    assert!(forget_values(&db, "not-a-uuid").is_err());
    assert!(matches!(
        read_lookup(&db, "not-a-uuid"),
        Lookup::Unreadable(_)
    ));
}

// --- the session ---

pub(super) fn remember_normal(awaited: Option<&str>) {
    SESSION.with_mut(|session| {
        session.normal = Some(Normal {
            values: tent(),
            env_map: None,
            env_source: None,
            map_line: MapLine::Studio,
            awaited_map: awaited.map(str::to_owned),
            later: None,
        });
    });
}
