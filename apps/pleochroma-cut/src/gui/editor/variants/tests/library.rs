//! The design text, the picture and the library calls on an in-memory database.

use super::{
    super::{
        capture::{self, PICTURE_EDGE_PX},
        pictures::PictureKey,
        store::{self, LoadProblem, SaveRequest, VariantName},
    },
    UUID_A, UUID_B, changed_everywhere, memory_db, round_brilliant, save, steeper_crown,
    unsolvable_design,
};
use crate::gui::editor::{
    history_panel::{ThumbRenderer, draw_design},
    state::{EditorState, fresh_design_uuid},
};
use pleochroma_cut_core::{Design, native::CustomMaterialSnapshot};
use pleochroma_editor::variants::{capture::design_text, rows};

// --- the design text and the picture -------------------------------------------------------

#[test]
fn a_solving_design_gets_a_picture_with_a_clear_background() {
    let png = capture::picture_png(&round_brilliant()).expect("the design draws");
    let pixels = capture::decode_png(&png).expect("the picture reads back");
    assert_eq!(pixels.width(), PICTURE_EDGE_PX);
    assert_eq!(pixels.height(), PICTURE_EDGE_PX);
    let bytes = pixels.as_bytes();
    assert_eq!(bytes[3], 0, "the corner is transparent");
    assert!(
        bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0),
        "the stone is drawn"
    );
}

#[test]
fn a_design_that_does_not_solve_has_no_picture_and_a_damaged_picture_reads_as_none() {
    assert!(capture::picture_png(&unsolvable_design()).is_none());
    assert!(capture::decode_png(b"not a png").is_none());
}

/// The pixels of the stored picture of `design`.
fn pictured(design: &Design) -> capture::Pixels {
    capture::decode_png(&capture::picture_png(design).expect("it draws")).expect("it reads back")
}

#[test]
fn a_concave_variant_is_pictured_with_its_tools() {
    let carved = Design::concave_fixture();
    assert_ne!(carved.concave_tiers.len(), 0);
    let mut flat = carved.clone();
    flat.concave_tiers.clear();
    flat.concave_tier_ids.clear();
    let (grooved, shell) = (pictured(&carved), pictured(&flat));
    for picture in [&grooved, &shell] {
        assert_eq!(
            (picture.width(), picture.height()),
            (PICTURE_EDGE_PX, PICTURE_EDGE_PX)
        );
    }
    assert!(grooved.as_bytes() != shell.as_bytes());
}

#[test]
fn a_variant_and_a_step_show_the_same_picture_of_a_design() {
    for design in [round_brilliant(), Design::concave_fixture()] {
        let step = draw_design(&mut ThumbRenderer::default(), &design, PICTURE_EDGE_PX)
            .expect("the stone draws");
        assert_eq!(pictured(&design).as_slice(), step.as_slice());
    }
}

// --- the library ---------------------------------------------------------------------------

#[test]
fn a_saved_variant_comes_back_as_the_design_that_was_saved() {
    let db = memory_db();
    let design = steeper_crown();
    let text = design_text(&design).expect("written");
    let id = store::save(
        &db,
        &SaveRequest {
            uuid: UUID_A,
            name: VariantName::Typed("Steeper"),
            note: Some("Crown at 37"),
            design_text: &text,
            picture_png: None,
            parent: None,
            now: 1_000,
        },
    )
    .expect("saved")
    .id;

    let store::Loaded {
        summary: found,
        design: loaded,
        ..
    } = store::load_stored(&db, UUID_A, id).expect("loaded");
    assert_eq!(found.variant_id, id);
    assert_eq!(found.name, "Steeper");
    assert_eq!(found.note.as_deref(), Some("Crown at 37"));
    assert_eq!(found.created_at, 1_000);
    assert_eq!(found.parent_variant_id, None);
    assert_eq!(loaded.tiers.len(), design.tiers.len());
    assert_eq!(design_text(&loaded).expect("written"), text);
}

#[test]
fn the_list_holds_only_the_variants_of_the_open_design() {
    let db = memory_db();
    let one = save(&db, UUID_A, "A one", &round_brilliant(), None, 10);
    let two = save(&db, UUID_A, "A two", &steeper_crown(), None, 20);
    let other = save(&db, UUID_B, "B one", &round_brilliant(), None, 30);

    let a: Vec<i64> = store::list(&db, UUID_A)
        .expect("listed")
        .iter()
        .map(|variant| variant.variant_id)
        .collect();
    assert_eq!(a, vec![one, two]);
    let b: Vec<i64> = store::list(&db, UUID_B)
        .expect("listed")
        .iter()
        .map(|variant| variant.variant_id)
        .collect();
    assert_eq!(b, vec![other]);
    // The key is the UUID however it is written.
    let upper = store::list(&db, &UUID_A.to_uppercase()).expect("listed");
    assert_eq!(upper.len(), 2);
    // A design with no variants has an empty list, and a name that is no UUID is an error.
    assert_eq!(
        store::list(&db, "0a0a0a0a-0a0a-4a0a-8a0a-0a0a0a0a0a0a")
            .expect("listed")
            .len(),
        0
    );
    assert!(store::list(&db, "not a uuid").is_err());
}

#[test]
fn a_new_variant_remembers_the_one_it_was_made_from() {
    let db = memory_db();
    let first = save(&db, UUID_A, "First", &round_brilliant(), None, 10);
    let second = save(&db, UUID_A, "Second", &steeper_crown(), Some(first), 20);
    // A second branch from the first.
    let third = save(&db, UUID_A, "Third", &changed_everywhere(), Some(first), 30);

    let list = store::list(&db, UUID_A).expect("listed");
    let parent_of = |id: i64| {
        list.iter()
            .find(|variant| variant.variant_id == id)
            .and_then(|variant| variant.parent_variant_id)
    };
    assert_eq!(parent_of(first), None);
    assert_eq!(parent_of(second), Some(first));
    assert_eq!(parent_of(third), Some(first));

    let built = rows::build_rows(&store::entries(&list), Some(third), 40, &|seconds| seconds);
    let line = |id: i64| {
        built
            .iter()
            .find(|row| row.id == id)
            .map_or_default(|row| row.parent.clone())
    };
    assert_eq!(line(second), "from: First");
    assert_eq!(line(third), "from: First");
    assert_eq!(line(first), "");
}

#[test]
fn a_parent_that_is_gone_is_dropped_instead_of_refusing_the_save() {
    let db = memory_db();
    let first = save(&db, UUID_A, "First", &round_brilliant(), None, 10);
    store::delete(&db, first).expect("deleted");
    let second = save(&db, UUID_A, "Second", &steeper_crown(), Some(first), 20);
    let list = store::list(&db, UUID_A).expect("listed");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].variant_id, second);
    assert_eq!(list[0].parent_variant_id, None);
}

#[test]
fn a_parent_of_another_design_is_dropped_too() {
    let db = memory_db();
    let foreign = save(&db, UUID_B, "Foreign", &round_brilliant(), None, 10);
    let mine = save(&db, UUID_A, "Mine", &steeper_crown(), Some(foreign), 20);
    let list = store::list(&db, UUID_A).expect("listed");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].variant_id, mine);
    assert_eq!(list[0].parent_variant_id, None);
}

#[test]
fn a_variant_of_another_design_is_not_opened() {
    let db = memory_db();
    let theirs = save(&db, UUID_B, "Theirs", &round_brilliant(), None, 10);
    assert_eq!(
        store::load_stored(&db, UUID_A, theirs).unwrap_err(),
        LoadProblem::OtherDesign
    );
    assert_eq!(
        store::load_stored(&db, UUID_A, theirs + 100).unwrap_err(),
        LoadProblem::Missing
    );
    assert_eq!(
        LoadProblem::Missing.to_string(),
        "That variant is no longer in the list."
    );
    assert_eq!(
        LoadProblem::OtherDesign.to_string(),
        "That variant belongs to another design."
    );
}

#[test]
fn an_offered_name_is_free_in_the_design_it_is_saved_for() {
    let db = memory_db();
    save(&db, UUID_A, "Trial 1", &round_brilliant(), None, 10);
    let text = design_text(&round_brilliant()).expect("written");
    let mut now = 10;
    let mut stored = |uuid: &str, name: VariantName<'_>| {
        now += 1;
        let saved = store::save(
            &db,
            &SaveRequest {
                uuid,
                name,
                note: None,
                design_text: &text,
                picture_png: None,
                parent: None,
                now,
            },
        )
        .expect("saved");
        let list = store::list(&db, uuid).expect("listed");
        let newest = list
            .iter()
            .max_by_key(|variant| variant.variant_id)
            .expect("listed");
        assert_eq!(newest.variant_id, saved.id);
        assert_eq!(newest.name, saved.name);
        saved.name
    };
    assert_eq!(
        stored(UUID_A, VariantName::Preferred("Trial 1")),
        "Variant 2"
    );
    assert_eq!(stored(UUID_B, VariantName::Preferred("Trial 1")), "Trial 1");
    assert_eq!(stored(UUID_A, VariantName::Typed("Trial 1")), "Trial 1");
    assert_eq!(stored(UUID_A, VariantName::Preferred("Trial 9")), "Trial 9");
    assert_eq!(
        stored(UUID_A, VariantName::Preferred("Variant 2")),
        "Variant 5"
    );
    assert_eq!(
        stored(UUID_A, VariantName::Preferred("Steeper Crown (C1)")),
        "Steeper Crown (C1)"
    );
    assert_eq!(
        stored(UUID_A, VariantName::Preferred("Steeper Crown (C1)")),
        "Variant 7"
    );
    let twice = store::list(&db, UUID_A)
        .expect("listed")
        .iter()
        .filter(|variant| variant.name == "Trial 1")
        .count();
    assert_eq!(twice, 2);

    for name in [VariantName::Typed("A"), VariantName::Preferred("A")] {
        let refused = store::save(
            &db,
            &SaveRequest {
                uuid: "not a uuid",
                name,
                note: None,
                design_text: &text,
                picture_png: None,
                parent: None,
                now: 100,
            },
        );
        assert!(
            refused.is_err_and(|reason| reason.starts_with("The library could not be used."))
        );
    }
}

#[test]
fn a_variant_is_loaded_with_the_notes_of_its_text() {
    let db = memory_db();
    let damaged = format!(
        "{}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n",
        design_text(&steeper_crown()).expect("written")
    );
    let odd = store::save(
        &db,
        &SaveRequest {
            uuid: UUID_A,
            name: VariantName::Typed("Odd"),
            note: None,
            design_text: &damaged,
            picture_png: None,
            parent: None,
            now: 10,
        },
    )
    .expect("saved")
    .id;
    let ordinary = save(&db, UUID_A, "Plain", &round_brilliant(), None, 20);

    let notes = store::load_stored(&db, UUID_A, odd).expect("loaded").notes;
    assert!(notes.starts_with(" Notes: "), "{notes}");
    assert!(notes.contains("Future Silk"), "{notes}");
    assert_eq!(
        store::load_stored(&db, UUID_A, ordinary)
            .expect("loaded")
            .notes,
        ""
    );
}

#[test]
fn renaming_changing_a_note_and_deleting_work_and_say_when_the_variant_is_gone() {
    let db = memory_db();
    let id = save(&db, UUID_A, "Before", &round_brilliant(), None, 10);

    store::rename(&db, id, "  After  ").expect("renamed");
    store::set_note(&db, id, Some("A note")).expect("note set");
    let list = store::list(&db, UUID_A).expect("listed");
    assert_eq!(list[0].name, "After");
    assert_eq!(list[0].note.as_deref(), Some("A note"));

    store::set_note(&db, id, None).expect("note cleared");
    assert_eq!(store::list(&db, UUID_A).expect("listed")[0].note, None);

    store::delete(&db, id).expect("deleted");
    assert_eq!(store::list(&db, UUID_A).expect("listed").len(), 0);
    // Deleting twice is fine; the others say the variant is gone.
    store::delete(&db, id).expect("a variant that is gone is not an error");
    assert_eq!(
        store::rename(&db, id, "Again"),
        Err("That variant is no longer in the list.".to_owned())
    );
    assert_eq!(
        store::set_note(&db, id, Some("Again")),
        Err("That variant is no longer in the list.".to_owned())
    );
}

#[test]
fn an_empty_name_is_refused_by_the_library_too() {
    let db = memory_db();
    let id = save(&db, UUID_A, "Name", &round_brilliant(), None, 10);
    assert!(store::rename(&db, id, "   ").is_err());
}

/// Fails if a saved variant names a material by the open document's selection name, or loses
/// the data of the document's own material.
#[test]
fn a_variant_of_the_documents_own_material_is_written_as_a_file_would_be() {
    let snapshot = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    let restored = pleochroma_editor::embedded_material::restore_embedded(
        "Shared Material".to_owned(),
        snapshot.clone(),
        &[],
        None,
        fresh_design_uuid,
    );
    let mut design = round_brilliant();
    design.material.name = Some(restored.embedded.selection_name.clone());
    let extras = EditorState::fresh()
        .file_extras
        .with_embedded_material(Some(restored.embedded));

    let text = store::variant_text(&design, &extras, &memory_db()).expect("written");
    let (written, data) =
        pleochroma_editor::variants::capture::stored_design(&text).expect("reads back");
    assert_eq!(written.material.name.as_deref(), Some("Shared Material"));
    assert_eq!(data, Some(snapshot));
}

#[test]
fn the_library_answers_for_every_picture_it_is_asked_for() {
    let db = memory_db();
    let design = round_brilliant();
    let text = design_text(&design).expect("written");
    let png = capture::picture_png(&design).expect("drawn");
    let with = store::save(
        &db,
        &SaveRequest {
            uuid: UUID_A,
            name: VariantName::Typed("With picture"),
            note: None,
            design_text: &text,
            picture_png: Some(&png),
            parent: None,
            now: 10,
        },
    )
    .expect("saved")
    .id;
    let without = save(&db, UUID_A, "Without picture", &design, None, 20);

    let key = |id: i64| PictureKey { id, revision: 10 };
    let gone = without + 100;
    let answer =
        store::read_pictures(&db, &[key(with), key(without), key(gone)]).expect("read");
    assert_eq!(
        answer,
        vec![
            (key(with), Some(png.clone())),
            (key(without), None),
            (key(gone), None),
        ],
        "one answer per key, the stored picture byte for byte"
    );
    assert_eq!(store::read_pictures(&db, &[]), Ok(Vec::new()));
    let found = capture::decode_png(&png).expect("the picture comes back");
    assert_eq!(found.width(), PICTURE_EDGE_PX);
}
