use super::*;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use pleochroma_cut_core::{material::VariantChoice, templates::TEMPLATES};
use pleochroma_editor::EditorSession;

/// The standard round brilliant template as a design.
fn template_design() -> Design {
    let template = &TEMPLATES[0];
    let mut design = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    )
    .design;
    design.meta.headers = vec!["Test Stone".to_owned()];
    design
}

#[test]
fn local_key_has_prefix_and_version() {
    assert_eq!(local_key("settings", 1), "pleochroma.settings.v1");
    assert_eq!(local_key("guide", 12), "pleochroma.guide.v12");
}

#[test]
fn sanitize_replaces_unsafe_characters() {
    assert_eq!(
        sanitize_segment("NVIDIA RTX 4090 (D3D12)"),
        "nvidia_rtx_4090__d3d12_"
    );
    assert_eq!(sanitize_segment("a.b.v9"), "a_b_v9");
    assert_eq!(sanitize_segment("keep-this_one"), "keep-this_one");
}

#[test]
fn sanitize_bounds_length_and_never_returns_empty() {
    assert_eq!(sanitize_segment(""), "_");
    let long = "x".repeat(500);
    assert_eq!(sanitize_segment(&long).chars().count(), MAX_SEGMENT_CHARS);
}

#[test]
fn sanitize_handles_non_ascii_without_panicking() {
    assert_eq!(sanitize_segment("Grüße"), "gr__e");
}

#[test]
fn marks_and_admission_keys_are_distinct_and_versioned() {
    let m = marks_key("Round Brilliant #3");
    let a = admission_key("Round Brilliant #3");
    assert_eq!(m, "pleochroma.marks.round_brilliant__3.v1");
    assert_eq!(a, "pleochroma.admission.round_brilliant__3.v1");
    assert_ne!(m, a);
    assert!(is_app_key(&m) && is_app_key(&a));
    assert!(!is_app_key("other.key"));
}

#[test]
fn sha256_matches_the_published_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // Two blocks of input (the padding spills into a second block).
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn sanitize_id_keeps_only_uuid_characters_in_lower_case() {
    assert_eq!(sanitize_id(" 8f2c-AA01/../x "), "8f2c-aa01x");
    assert_eq!(sanitize_id(""), "");
    assert_eq!(sanitize_id("  "), "");
}

#[test]
fn a_design_with_an_id_is_keyed_by_the_id_and_remembers_its_text_key() {
    let keys = mark_keys_from_text("8F2C-aa01", Some("text"));
    assert_eq!(keys.primary, "id-8f2c-aa01");
    assert_eq!(keys.legacy, Some(format!("sha-{}", sha256_hex(b"text"))));
}

/// A design marked before it had an id is filed under its text hash.
///
/// Once it has an id (every opened design gets a UUID), the id is the primary key and
/// the text hash stays the legacy stem, so the marks saved before the id are still found.
#[test]
fn a_mark_saved_under_the_text_hash_is_found_after_the_id_is_assigned() {
    let design = template_design();
    let memo = CompatColorMemo::default();
    let text = native_text(&design, &memo).expect("a template design writes");
    let before = mark_keys_from_text("", Some(&text)).primary;
    let id = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";
    let after = mark_keys(id, &design, &memo);
    assert_eq!(after.primary, format!("id-{id}"));
    assert_eq!(after.legacy.as_deref(), Some(before.as_str()));
    let expected = vec![after.primary.clone(), before];
    assert_eq!(after.into_stems(), expected);
}

#[test]
fn a_design_without_an_id_is_keyed_by_the_hash_of_its_text() {
    let keys = mark_keys_from_text("", Some("text"));
    assert_eq!(keys.primary, format!("sha-{}", sha256_hex(b"text")));
    assert_eq!(keys.legacy, None);
    // A blank id is no id.
    assert_eq!(mark_keys_from_text("   ", Some("text")), keys);
    // Another text is another key.
    assert_ne!(mark_keys_from_text("", Some("other")).primary, keys.primary);
}

#[test]
fn an_unwritable_design_shares_one_key_that_is_never_adopted() {
    let plain = mark_keys_from_text("", None);
    assert_eq!(plain.primary, UNREADABLE_TEXT_KEY);
    assert_eq!(plain.legacy, None);
    let with_id = mark_keys_from_text("abc", None);
    assert_eq!(with_id.primary, "id-abc");
    assert_eq!(with_id.legacy, None, "the shared key is not a legacy key");
}

#[test]
fn stems_list_the_current_key_first_and_skip_the_shared_key() {
    let both = MarkKeys {
        primary: "id-abc".to_owned(),
        legacy: Some("sha-123".to_owned()),
    };
    assert_eq!(both.into_stems(), ["id-abc", "sha-123"]);
    let unreadable = MarkKeys {
        primary: UNREADABLE_TEXT_KEY.to_owned(),
        legacy: None,
    };
    assert_eq!(unreadable.into_stems(), [] as [String; 0]);
}

#[test]
fn a_designs_keys_hash_its_native_text_and_follow_its_edits() {
    let mut design = template_design();
    let memo = CompatColorMemo::default();
    let keys = mark_keys("", &design, &memo);
    assert!(
        keys.primary.starts_with("sha-") && keys.primary.len() == "sha-".len() + 64,
        "{keys:?}"
    );
    assert_eq!(
        mark_keys("", &design, &memo),
        keys,
        "the same design, the same key"
    );

    let text = native_text(&design, &memo).expect("a template design writes");
    assert_eq!(mark_keys_from_text("", Some(&text)), keys);

    let with_id = mark_keys("8f2c-AA01", &design, &memo);
    assert_eq!(with_id.primary, "id-8f2c-aa01");
    assert_eq!(with_id.legacy.as_deref(), Some(keys.primary.as_str()));

    design.meta.headers = vec!["Another Stone".to_owned()];
    assert_ne!(mark_keys("", &design, &memo).primary, keys.primary);
}

/// Fails when a key solves the variant's compatibility color again for
/// the same holder, or when sharing the memo changes a key.
#[test]
fn two_keys_of_one_design_solve_the_compatibility_color_once() {
    let mut design = template_design();
    design.material.name = Some("Sapphire".to_owned());
    design.material = design.material.with_color_variant(Some(VariantChoice {
        key: "user.keys".to_owned(),
        label: "Key Test".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(580.0, 40.0, 0.4)],
            vec![AbsorptionBand::new(450.0, 30.0, 0.1)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 5.5,
    }));
    let shared = CompatColorMemo::default();

    let first = mark_keys("", &design, &shared);
    assert_eq!(mark_keys("", &design, &shared), first);
    assert_eq!(shared.solves(), 1);
    assert_eq!(mark_keys("", &design, &CompatColorMemo::default()), first);
}

#[test]
fn resolve_admission_key_handles_both_adapter_and_full_key() {
    assert_eq!(
        resolve_admission_key("intel_arc"),
        "pleochroma.admission.intel_arc.v1"
    );
    assert_eq!(
        resolve_admission_key("pleochroma.admission.custom.v1"),
        "pleochroma.admission.custom.v1"
    );
}

#[test]
fn the_stone_keys_are_safe_blob_slots() {
    let design = template_design();
    let memo = CompatColorMemo::default();
    let key = marks_key(&mark_keys("", &design, &memo).primary);
    assert!(key.starts_with("pleochroma.marks.sha-") && key.strip_suffix(".v1").is_some());
    assert_eq!(
        marks_key("id-8f2c-aa01"),
        "pleochroma.marks.id-8f2c-aa01.v1"
    );
    // A long hash key is not cut short by the segment bound.
    assert_eq!(key.len(), "pleochroma.marks.sha-.v1".len() + 64);
}

#[test]
fn stored_marks_round_trip_and_tolerate_missing_fields() {
    let marks = BTreeMap::from([
        ("t3".to_owned(), "00ff00ff00ff00ff".to_owned()),
        ("t3#12".to_owned(), "00ff00ff00ff00ff".to_owned()),
    ]);
    let stored = StoredMarks::new(marks);
    assert_eq!(stored.version, STORED_MARKS_VERSION);
    let json = serde_json::to_string(&stored).expect("serializes");
    let back: StoredMarks = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, stored);

    let empty: StoredMarks = serde_json::from_str("{}").expect("an empty object parses");
    assert_eq!(empty, StoredMarks::default());
    assert!(serde_json::from_str::<StoredMarks>("not json").is_err());
}

#[test]
fn the_tutorial_keys_are_versioned_and_distinct_from_the_old_guide_key() {
    assert_eq!(tutorials_key(), "pleochroma.tutorials.v1");
    assert_eq!(guide_place_key(), "pleochroma.guide.v2");
    assert_ne!(guide_place_key(), crate::guide::GUIDE_KEY);
    assert!(is_app_key(&tutorials_key()) && is_app_key(&guide_place_key()));
}

#[test]
fn a_finished_lesson_is_recorded_once_and_a_non_id_never() {
    let mut marks = TutorialMarks::default();
    assert!(marks.record("tiers-add-a-tier"));
    assert!(
        !marks.record("tiers-add-a-tier"),
        "the second save is a no-op"
    );
    assert!(
        marks.record("build:0a1b2c"),
        "a lesson built from a library design"
    );
    assert!(!marks.record(""));
    assert!(!marks.record("Not An Id"));
    assert!(!marks.record("a--b"));
    assert_eq!(marks.done.len(), 2);
    assert_eq!(marks.version, TUTORIALS_VERSION);
}

#[test]
fn the_finished_lessons_round_trip_and_clear() {
    let mut marks = TutorialMarks::default();
    marks.record("new-design-walkthrough");
    marks.record("solving-solve");
    let json = marks.to_json().expect("writes");
    assert_eq!(TutorialMarks::from_json(&json), Ok(marks.clone()));
    assert!(marks.clear());
    assert!(!marks.clear(), "nothing left to forget");
    assert!(marks.done.is_empty());
}

#[test]
fn a_stored_blob_loses_what_is_not_a_lesson_id_and_what_does_not_fit() {
    let dirty = TutorialMarks::from_json(
        r#"{"version":9,"done":["solving-solve","Bad Id","","x--y","output-save"]}"#,
    )
    .expect("parses");
    let ids: Vec<&str> = dirty.done.iter().map(String::as_str).collect();
    assert_eq!(ids, ["output-save", "solving-solve"]);
    assert_eq!(dirty.version, TUTORIALS_VERSION);

    let many: BTreeSet<String> = (0..MAX_TUTORIAL_MARKS + 40)
        .map(|n| format!("lesson-{n:04}"))
        .collect();
    let capped = TutorialMarks {
        version: 1,
        done: many,
    }
    .sanitized();
    assert_eq!(capped.done.len(), MAX_TUTORIAL_MARKS);
    let mut full = capped;
    assert!(
        !full.record("one-more-lesson"),
        "a full blob refuses new ids"
    );

    assert_eq!(
        TutorialMarks::from_json("{}"),
        Ok(TutorialMarks {
            version: TUTORIALS_VERSION,
            done: BTreeSet::new(),
        })
    );
    assert!(TutorialMarks::from_json("not json").is_err());
}

#[test]
fn a_fresh_place_is_a_closed_panel_on_the_walkthrough() {
    let fresh = GuidePlace::default();
    assert_eq!(fresh.guide, pleochroma_editor::guide::WORKED_EXAMPLE_ID);
    assert!(!fresh.open && !fresh.collapsed && !fresh.float_placed);
    assert_eq!(GuidePlace::from_json("{}"), Ok(fresh));
}

#[test]
fn a_place_round_trips_through_json() {
    let place = GuidePlace {
        guide: "solving-solve".to_owned(),
        open: true,
        step: 3,
        collapsed: true,
        float_placed: true,
        float_x: 512.5,
        float_y: 96.0,
    };
    let json = place.to_json().expect("writes");
    assert_eq!(GuidePlace::from_json(&json), Ok(place));
}

#[test]
fn a_bad_position_or_lesson_id_in_a_stored_place_is_repaired() {
    let lost = GuidePlace::from_json(
        r#"{"guide":"tiers-move","float_placed":true,"float_x":-5.0,"float_y":10.0}"#,
    )
    .expect("parses");
    assert!(!lost.float_placed);
    assert_eq!((lost.float_x, lost.float_y), (0.0, 0.0));
    assert_eq!(lost.guide, "tiers-move");

    let bad_id = GuidePlace::from_json(r#"{"guide":"No Such Lesson!","open":true,"step":4}"#)
        .expect("parses");
    assert_eq!(
        bad_id,
        GuidePlace::default(),
        "a bad id is a closed default place"
    );
    assert!(GuidePlace::from_json("not json").is_err());
    assert!(GuidePlace::from_json(r#"{"step":-1}"#).is_err());
}

#[test]
fn a_step_past_the_end_of_a_lesson_is_the_last_step() {
    let place = GuidePlace {
        step: 999,
        ..GuidePlace::default()
    };
    assert_eq!(place.step_within(10), 9);
    assert_eq!(place.step_within(1), 0);
    assert_eq!(place.step_within(0), 0);
    let early = GuidePlace {
        step: 2,
        ..GuidePlace::default()
    };
    assert_eq!(early.step_within(10), 2);
}

#[test]
fn the_old_walkthrough_place_becomes_a_place_in_the_walkthrough() {
    let legacy = crate::guide::GuideProgress {
        open: true,
        step: 4,
        collapsed: true,
        float_placed: true,
        float_x: 12.0,
        float_y: 34.0,
    };
    let place = GuidePlace::from_legacy(&legacy);
    assert_eq!(place.guide, pleochroma_editor::guide::WORKED_EXAMPLE_ID);
    assert_eq!(
        (place.open, place.step, place.collapsed, place.float_placed),
        (true, 4, true, true)
    );
    assert_eq!((place.float_x, place.float_y), (12.0, 34.0));
}
