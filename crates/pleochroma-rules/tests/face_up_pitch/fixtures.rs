//! What the rule must report and what it must let pass, on sources written here.

use super::*;

const RUST: &str = "crates/x/src/view.rs";
const SLINT: &str = "apps/x/ui/view.slint";

fn found(path: &str, code: &str) -> Vec<String> {
    let (findings, _) = findings_in(&Source::new(path, code));
    findings.into_iter().map(|finding| finding.found).collect()
}

fn assert_passes(path: &str, code: &str) {
    assert_eq!(found(path, code), [] as [String; 0], "{code}");
}

/// Hand-worked values: 1.48 in five spellings; 84.8 degrees are `84.8 * 0.017453293 =
/// 1.480039` rad and 84.1 degrees are 1.467822 rad, below the reach of 1.469.
#[test]
fn every_spelling_of_a_literal_reads_as_its_value() {
    for spelling in ["1.480", "1.48_f32", "1.48f32", "148e-2", "1_480e-3"] {
        let number = literal(spelling, Language::Rust).expect("a number");
        assert!((number.value - 1.48).abs() < 1e-12, "{spelling}");
        assert!(number.float && !number.degrees, "{spelling}");
        assert!(reaches_the_pole(number, false, false), "{spelling}");
    }
    let whole = literal("90", Language::Rust).expect("a number");
    assert!(!whole.float);
    let near = literal("84.8", Language::Rust).expect("a number");
    assert!(reaches_the_pole(near, true, false));
    assert!(!reaches_the_pole(near, false, false), "84.8 rad");
    let short = literal("84.1", Language::Rust).expect("a number");
    assert!(!reaches_the_pole(short, true, false));
    for (spelling, degrees) in [("90deg", 90.0), ("0.25turn", 90.0)] {
        let angle = literal(spelling, Language::Slint).expect("an angle");
        assert!(angle.degrees && (angle.value - degrees).abs() < 1e-12);
    }
    assert_eq!(literal("60px", Language::Slint), None);
    assert_eq!(literal("pitch", Language::Rust), None);
}

#[test]
fn a_hard_coded_limit_is_reported_in_every_spelling_and_on_both_sides() {
    for spelling in ["1.48", "1.480", "1.48_f32", "1.48f32", "148e-2"] {
        let code = format!("fn f() {{ scene.pitch = pitch.clamp(-{spelling}, {spelling}); }}");
        assert_eq!(found(RUST, &code), [spelling, spelling], "{code}");
    }
    for (code, expected) in [
        ("fn f() { let pitch = x.max(-1.48f32); }", "1.48f32"),
        ("fn f() { camera.pitch = -148e-2; }", "148e-2"),
        (
            "fn f() { let camera_pitch = std::f32::consts::FRAC_PI_2; }",
            "FRAC_PI_2",
        ),
        ("fn f() { let pitch = -84.8_f32.to_radians(); }", "84.8_f32"),
        ("fn f() { let cam_pitch_deg = 89.9; }", "89.9"),
        ("fn wrap_pitch(v: f32) -> f32 { v.min(1.48) }", "1.48"),
        (
            "fn f() { let pitch = if up { 1.48 } else { 0.45 }; }",
            "1.48",
        ),
        (
            "fn f() { let pitch = if up { 0.45 } else { 1.48 }; }",
            "1.48",
        ),
    ] {
        assert_eq!(found(RUST, code), [expected], "{code}");
    }
}

#[test]
fn a_local_constant_that_repeats_the_value_is_reported() {
    let code = "const STOP: f32 = 1.48;\n\
                fn f(pitch: f32) -> f32 { pitch.clamp(-STOP, STOP) }\n";
    assert_eq!(found(RUST, code), ["STOP", "STOP"]);
    let negative = "const LOW: f32 = -1.48;\nfn f(pitch: f32) -> f32 { pitch.max(LOW) }\n";
    assert_eq!(found(RUST, negative), ["LOW"]);
    let local = "fn f(pitch: f32) -> f32 { let top = 1.48; pitch.min(top) }";
    assert_eq!(found(RUST, local), ["top"]);
    let renamed = "const FACE_UP_PITCH: f32 = 1.48;";
    assert_eq!(found(RUST, renamed), ["const FACE_UP_PITCH", "1.48"]);
}

#[test]
fn the_table_up_pose_written_out_is_reported_without_the_word_pitch() {
    let degrees = "fn f() { measure(stone, 0.0, 90.0_f32.to_radians(), sky); }";
    assert_eq!(found(RUST, degrees), ["90.0_f32"]);
    let below = "fn f() { rate((0.0, -std::f32::consts::FRAC_PI_2)); }";
    assert_eq!(found(RUST, below), ["FRAC_PI_2"]);
}

#[test]
fn a_slint_limit_is_reported_on_both_sides_and_in_degrees() {
    let drag = "AppModel.pitch = Math.max(-1.48, Math.min(1.48, AppModel.pitch));";
    assert_eq!(found(SLINT, drag), ["1.48", "1.48"]);
    assert_eq!(found(SLINT, "property <float> pitch-deg: 90;"), ["90"]);
    let held = "property <float> stop: 84.8deg;\n\
                clicked => { AppModel.pitch = root.stop; }\n";
    assert_eq!(found(SLINT, held), ["stop"]);
}

#[test]
fn the_shared_bound_and_unrelated_numbers_pass() {
    for code in [
        "fn f() { let pitch = raw.clamp(-FACE_UP_PITCH, FACE_UP_PITCH); }",
        "fn f() { let lw = 1.480; let turn = FRAC_PI_2; let index = 90; }",
        "// pitch.clamp(-1.48, 1.48)\nfn f() { let note = \"pitch 1.48\"; }",
        "#[cfg(test)]\nmod tests { fn f(pitch: f32) { pitch.clamp(-1.48, 1.48); } }",
        "fn f() { let light_pitch = raw.clamp(0.15, 1.55); }",
        "fn f() { let pitch = (90.0 - tilt).to_radians(); let pitch_deg = 90.0 - tilt_deg; }",
        "fn f() { let pitch = 0.45; let pose = (0.45, 0.0); let row_pitch = 1.5; }",
        "fn f() { let pitches = [0.0f32; 90]; }",
    ] {
        assert_passes(RUST, code);
    }
    for code in [
        "out property <length> pitch: 60px; // 1.48\n",
        "AppModel.pitch = Math.max(-AppModel.pitch-limit, AppModel.pitch);",
    ] {
        assert_passes(SLINT, code);
    }
}

const CLAMP: &[Site] = &[site(RUST, "pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH)", 1)];
const IMPORT: &str = "use pleochroma::optics::raytracer::camera::FACE_UP_PITCH;\n";

#[test]
fn a_correct_import_beside_a_wrong_runtime_limit_fails() {
    let good = format!("{IMPORT}fn f() {{ pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH); }}\n");
    assert_eq!(
        problems(&[Source::new(RUST, &good)], &[], CLAMP),
        [] as [String; 0]
    );
    let wrong = format!("{IMPORT}fn f() {{ pitch.clamp(-1.48, 1.48); }}\n");
    let reported = problems(&[Source::new(RUST, &wrong)], &[], CLAMP);
    assert_eq!(reported.len(), 3, "the site and both limits: {reported:?}");
    assert!(reported[1].starts_with(RUST) && reported[1].contains("clamp ( - 1.48"));
    let own = "const FACE_UP_PITCH: f32 = 1.0;\n\
               fn f() { pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH); }\n";
    let reported = problems(&[Source::new(RUST, own)], &[], CLAMP);
    assert_eq!(
        reported.len(),
        2,
        "no camera path, a second constant: {reported:?}"
    );
}

#[test]
fn a_migration_passes_with_its_row_and_a_stale_row_or_an_empty_scan_fails() {
    const ROW: &[Row] = &[Row {
        path: RUST,
        found: "LEGACY",
        reason: "versioned migration",
    }];
    let migration = "const LEGACY: f32 = 1.48;\n\
                     fn f(pitch: f32) -> bool { pitch.to_bits() == LEGACY.to_bits() }\n";
    let sources = [Source::new(RUST, migration)];
    assert_eq!(problems(&sources, ROW, &[]), [] as [String; 0]);
    assert_eq!(problems(&sources, &[], &[]).len(), 1, "without its row");
    let clean = [Source::new(RUST, "fn f() {}\n")];
    let stale = problems(&clean, ROW, &[]);
    assert!(
        stale.len() == 1 && stale[0].contains("matches nothing"),
        "{stale:?}"
    );
    assert_eq!(problems(&[], &[], &[]), ["the scan read no file"]);
}

#[test]
fn test_files_and_projects_out_of_scope_are_not_read() {
    let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
    let files = [
        file(
            "crates/x/src/lib.rs",
            "#[cfg(test)]\nmod probe;\nmod ship;\n",
        ),
        file("crates/x/src/probe.rs", ""),
        file("crates/x/src/ship.rs", ""),
        file("crates/x/tests/drive.rs", ""),
        file(concat!("crates/pleochroma-a", "i/src/lib.rs"), ""),
        file("apps/x/ui/view.slint", ""),
    ];
    let read: Vec<String> = production_sources(&files)
        .into_iter()
        .map(|source| source.path)
        .collect();
    assert_eq!(
        read,
        [
            "crates/x/src/lib.rs",
            "crates/x/src/ship.rs",
            "apps/x/ui/view.slint"
        ]
    );
}
