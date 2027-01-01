//! Stored Preferences in the session payload.

use super::{CURRENT_SETTINGS_VERSION, SessionPayload, WebPreferences, keep_look_default};
use pleochroma_editor::guide::Interface;

/// A payload as the page wrote it before the Preferences existed: no `preferences` key.
const PAYLOAD_WITHOUT_PREFERENCES: &str = r#"{"render":{"material":"Sapphire","exposure":1.25},"design_name":null,"design_unsaved":false,"auto_solve_budget_ms":300,"settings_version":1}"#;

#[test]
fn a_payload_without_preferences_reads_the_defaults() {
    let payload = SessionPayload::from_json(PAYLOAD_WITHOUT_PREFERENCES).expect("parses");
    assert_eq!(payload.preferences, WebPreferences::default());
    assert!(!payload.preferences.snap_off);
    // A payload whose Preferences object lacks a field reads that field's default too.
    let partial = SessionPayload::from_json(r#"{"preferences":{}}"#).expect("parses");
    assert_eq!(partial.preferences, WebPreferences::default());
    // The Preferences add no migration of their own: versions 1 (GPU) and 2 (camera pitch)
    // are the only steps.
    assert_eq!(CURRENT_SETTINGS_VERSION, 2);
}

#[test]
fn the_preferences_survive_a_round_trip() {
    let payload = SessionPayload {
        preferences: WebPreferences {
            snap_off: true,
            ..WebPreferences::DEFAULT
        },
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"snap_off\":true"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert_eq!(
        back.preferences,
        WebPreferences {
            snap_off: true,
            ..WebPreferences::DEFAULT
        }
    );
    assert!(back.preferences.snap_off);
    assert_eq!(back, payload);
}

#[test]
fn a_browser_without_a_stored_choice_starts_in_simple() {
    assert_eq!(WebPreferences::default().interface, Interface::Simple);
    let advanced =
        SessionPayload::from_json(r#"{"preferences":{"interface":"advanced"}}"#).expect("parses");
    assert_eq!(advanced.preferences.interface, Interface::Advanced);
    let unknown =
        SessionPayload::from_json(r#"{"preferences":{"interface":"expert"}}"#).expect("parses");
    assert_eq!(unknown.preferences.interface, Interface::Simple);
    let number = SessionPayload::from_json(r#"{"preferences":{"interface":3}}"#).expect("parses");
    assert_eq!(number.preferences.interface, Interface::Simple);
    let mut preferences = WebPreferences::default();
    assert!(preferences.set_interface(Interface::Advanced));
    let payload = SessionPayload {
        preferences,
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"interface\":\"advanced\""), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert_eq!(back.preferences.interface, Interface::Advanced);
    let mut simple = back.preferences;
    assert!(simple.set_interface(Interface::Simple));
    let payload = SessionPayload {
        preferences: simple,
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"interface\":\"simple\""), "{json}");
}

#[test]
fn picking_the_lit_mode_changes_nothing() {
    let mut preferences = WebPreferences::default();
    assert!(!preferences.set_interface(Interface::Simple));
    assert_eq!(preferences.interface, Interface::Simple);
    assert!(preferences.set_interface(Interface::Advanced));
    assert_eq!(preferences.interface, Interface::Advanced);
    assert!(!preferences.set_interface(Interface::Advanced));
}

#[test]
fn keep_the_designs_look_follows_the_mode_at_start() {
    assert!(keep_look_default(Interface::Simple));
    assert!(!keep_look_default(Interface::Advanced));
    let stored = SessionPayload::from_json(r#"{"preferences":{}}"#).expect("parses");
    assert!(keep_look_default(stored.preferences.interface));
    let advanced =
        SessionPayload::from_json(r#"{"preferences":{"interface":"advanced"}}"#).expect("parses");
    assert!(!keep_look_default(advanced.preferences.interface));
}

#[test]
fn larger_handles_defaults_to_off_and_survives_a_round_trip() {
    assert!(!WebPreferences::default().large_handles);
    let payload = SessionPayload {
        preferences: WebPreferences {
            large_handles: true,
            ..WebPreferences::DEFAULT
        },
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"large_handles\":true"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert!(back.preferences.large_handles);
    assert_eq!(back, payload);
    let stored =
        SessionPayload::from_json(r#"{"preferences":{"large_handles":true}}"#).expect("parses");
    assert!(stored.preferences.large_handles);
}

#[test]
fn high_contrast_defaults_to_off_and_survives_a_round_trip() {
    assert!(!WebPreferences::default().high_contrast);
    let payload = SessionPayload {
        preferences: WebPreferences {
            high_contrast: true,
            ..WebPreferences::DEFAULT
        },
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"high_contrast\":true"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert!(back.preferences.high_contrast);
    assert_eq!(back, payload);
    let stored =
        SessionPayload::from_json(r#"{"preferences":{"high_contrast":true}}"#).expect("parses");
    assert!(stored.preferences.high_contrast);
    let partial =
        SessionPayload::from_json(r#"{"preferences":{"interface":"advanced"}}"#).expect("parses");
    assert!(!partial.preferences.high_contrast);
}

#[test]
fn an_unknown_scale_reads_as_automatic() {
    assert_eq!(WebPreferences::default().ui_scale_percent, 0);
    let kept =
        SessionPayload::from_json(r#"{"preferences":{"ui_scale_percent":125}}"#).expect("parses");
    assert_eq!(kept.preferences.ui_scale_percent, 125);
    let unknown =
        SessionPayload::from_json(r#"{"preferences":{"ui_scale_percent":133}}"#).expect("parses");
    assert_eq!(unknown.preferences.ui_scale_percent, 0);
    let negative =
        SessionPayload::from_json(r#"{"preferences":{"ui_scale_percent":-5}}"#).expect("parses");
    assert_eq!(negative.preferences.ui_scale_percent, 0);
    let text =
        SessionPayload::from_json(r#"{"preferences":{"ui_scale_percent":"125"}}"#).expect("parses");
    assert_eq!(text.preferences.ui_scale_percent, 0);
    let mut preferences = WebPreferences::default();
    assert!(preferences.set_ui_scale_percent(125));
    assert_eq!(preferences.ui_scale_percent, 125);
    assert!(!preferences.set_ui_scale_percent(125));
    assert!(preferences.set_ui_scale_percent(133));
    assert_eq!(preferences.ui_scale_percent, 0);
    assert!(!preferences.set_ui_scale_percent(0));
    let payload = SessionPayload {
        preferences: WebPreferences {
            ui_scale_percent: 150,
            ..WebPreferences::DEFAULT
        },
        ..SessionPayload::default()
    };
    let json = payload.to_json().expect("writes");
    assert!(json.contains("\"ui_scale_percent\":150"), "{json}");
    let back = SessionPayload::from_json(&json).expect("parses");
    assert_eq!(back.preferences.ui_scale_percent, 150);
}
