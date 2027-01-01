//! Tests of the autosave and of the restore at a start.

use std::fs;

use pleochroma_cut_core::native::CustomMaterialSnapshot;

use super::*;

#[test]
fn the_autosave_skips_an_untouched_start_up_design() {
    let (mut state, mock) = self::state();
    autosave(&mut state).expect("nothing to write is fine");
    assert!(!mock.app_dirs().files.join("autosave").exists());
}

#[test]
fn the_autosave_writes_only_when_something_changed() {
    let (mut state, mock) = brilliant();
    let design_path = mock.app_dirs().files.join("autosave").join("current.psdd");
    autosave(&mut state).expect("writes");
    assert!(design_path.is_file());
    assert!(design_path.with_file_name("current.json").is_file());

    fs::remove_file(&design_path).expect("removable");
    autosave(&mut state).expect("nothing changed");
    assert!(
        !design_path.exists(),
        "an unchanged design is not rewritten"
    );

    edit_girdle(&mut state, 7.0);
    autosave(&mut state).expect("writes again");
    assert!(design_path.is_file());
}

#[test]
fn the_autosave_restores_an_unsaved_design() {
    let (mut state, mock) = brilliant();
    edit_girdle(&mut state, 7.0);
    mark_saved(&mut state, "Mine.psdd");
    edit_girdle(&mut state, 8.0);
    assert!(state.session.is_dirty());
    autosave(&mut state).expect("writes");
    let expected = plain_text(&state);

    let mut restarted = state_on(&mock);
    assert!(!restarted.document.has_design(&restarted.session.design));
    let report = restore(&mut restarted).expect("restores");
    assert!(report.dirty);
    assert_eq!(report.title, "Standard Round Brilliant");
    assert_eq!(plain_text(&restarted), expected);
    assert!(restarted.session.is_dirty());
    assert_eq!(
        restarted.document.origin,
        DocumentOrigin::Document {
            display_name: "Mine.psdd".to_owned()
        }
    );
    assert_eq!(
        restarted.document.display_name.as_deref(),
        Some("Mine.psdd")
    );
    // Nothing changed since the restore, so the next autosave writes nothing.
    let design_path = mock.app_dirs().files.join("autosave").join("current.psdd");
    fs::remove_file(&design_path).expect("removable");
    autosave(&mut restarted).expect("cheap");
    assert!(!design_path.exists());
}

#[test]
fn a_clean_design_restores_clean() {
    let (mut state, mock) = self::state();
    open_picked(&mut state, vec![picked("x.asc", TINY_ASC.as_bytes())]).expect("opens");
    autosave(&mut state).expect("writes");
    let mut restarted = state_on(&mock);
    let report = restore(&mut restarted).expect("restores");
    assert!(!report.dirty);
    assert!(!restarted.session.is_dirty());
    assert_eq!(tier_count(&restarted), 1);
}

/// Opening a design file with a value the loader cannot use names it in the open message,
/// and so does the restore of its autosave; a whole file gets no "Notes:".
#[test]
fn load_notes_are_told_on_open_and_on_restore() {
    let (mut origin, _origin_mock) = brilliant();
    let saved = save_bytes(&mut origin).expect("saves");
    let whole = String::from_utf8(saved.file.bytes).expect("text");
    let damaged =
        format!("{whole}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");

    for (text, noted) in [(whole, false), (damaged, true)] {
        let (mut state, mock) = self::state();
        let report =
            open_picked(&mut state, vec![picked("x.psdd", text.as_bytes())]).expect("opens");
        let message = report.message();
        assert_eq!(message.contains("Notes: "), noted, "{message}");
        assert_eq!(message.matches("Future Silk").count(), usize::from(noted));
        assert_eq!(report.is_warning(), noted, "{message}");

        autosave(&mut state).expect("writes");
        let mut restarted = state_on(&mock);
        let restored = restore(&mut restarted).expect("restores");
        let message = restored.message();
        assert_eq!(message.contains("Notes: "), noted, "{message}");
        assert_eq!(message.matches("Future Silk").count(), usize::from(noted));
        assert!(
            message.starts_with("Restored your last design"),
            "{message}"
        );
    }
}

/// The `.psdd` text of the standard round brilliant cut from a material "Zorbium" whose data
/// the file carries, with `pattern` as the text of its color pattern.
fn own_material_file(pattern: Option<&str>) -> String {
    let (state, _mock) = brilliant();
    let mut design = state.session.design;
    design.material.name = Some("Zorbium".to_owned());
    let mut snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, 0.008, Some(3.9), "trigonal", "uniaxial");
    snapshot.pattern = pattern.map(str::to_owned);
    design_to_string(
        &design,
        None,
        &DesignExtras {
            custom_material: Some(&snapshot),
            ..DesignExtras::default()
        },
    )
    .expect("a design serializes")
}

/// Which material a design uses was said when it was opened; a start repeats only what is
/// wrong with it. Fails when a usable own material is mentioned again at a restore, or when
/// material data that cannot be used is restored without a word.
#[test]
fn a_restore_names_the_own_material_only_when_something_is_wrong_with_it() {
    for (pattern, wrong) in [(None, false), (Some("{ not json"), true)] {
        let (mut state, mock) = self::state();
        let file = own_material_file(pattern);
        let report =
            open_picked(&mut state, vec![picked("z.psdd", file.as_bytes())]).expect("opens");
        let opened = report.message();
        assert!(
            opened.contains("'Zorbium' uses the embedded material"),
            "{opened}"
        );

        autosave(&mut state).expect("writes");
        let mut restarted = state_on(&mock);
        let restored = restore(&mut restarted).expect("restores");
        assert_eq!(
            restarted.session.design.material.name.as_deref(),
            Some("Zorbium (from design file)")
        );
        let message = restored.message();
        if wrong {
            assert!(
                message.contains("'Zorbium'")
                    && message.contains("could not apply the embedded material pattern"),
                "{message}"
            );
        } else {
            assert_eq!(message, "Restored your last design");
        }
    }
}

/// The restore message carries every sentence of the report: the draft's and the material's
/// too.
#[test]
fn the_restore_message_shows_every_note() {
    let mut report = RestoreReport {
        title: "Stone".to_owned(),
        dirty: false,
        notes: Vec::new(),
    };
    assert_eq!(report.message(), "Restored your last design");
    report.notes = vec!["Material.".to_owned(), "Draft.".to_owned()];
    assert_eq!(
        report.message(),
        "Restored your last design. Material. Draft."
    );
}

#[test]
fn restoring_without_files_does_nothing() {
    let (mut state, _mock) = self::state();
    assert!(restore(&mut state).is_none());
    assert!(!state.document.has_design(&state.session.design));
}

#[test]
fn a_damaged_autosave_is_moved_aside() {
    let (mut state, mock) = self::state();
    let dir = mock.app_dirs().files.join("autosave");
    fs::create_dir_all(&dir).expect("creates");
    fs::write(dir.join("current.psdd"), b"this is not a design").expect("writes");
    fs::write(dir.join("current.json"), b"{").expect("writes");
    assert!(restore(&mut state).is_none());
    assert!(!dir.join("current.psdd").exists());
    let moved: Vec<String> = fs::read_dir(&dir)
        .expect("reads")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        moved
            .iter()
            .any(|name| name.starts_with("current.psdd.corrupt-")),
        "{moved:?}"
    );
    assert!(!state.document.has_design(&state.session.design));
}

#[test]
fn a_design_file_without_its_note_restores_as_a_new_design() {
    let (mut state, mock) = brilliant();
    autosave(&mut state).expect("writes");
    let dir = mock.app_dirs().files.join("autosave");
    fs::remove_file(dir.join("current.json")).expect("removable");
    let mut restarted = state_on(&mock);
    let report = restore(&mut restarted).expect("restores");
    assert!(!report.dirty);
    assert_eq!(restarted.document.origin, DocumentOrigin::New);
    assert_eq!(tier_count(&restarted), tier_count(&state));
}
