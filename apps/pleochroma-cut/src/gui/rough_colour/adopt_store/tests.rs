//! Staged adoption: nothing is written before the editor approves, a cutter's own material is
//! never replaced by a generated name, and a refused apply puts the vault back exactly.

use super::{AdoptRequest, HostMaterial, may_replace, refusal_text, stage_adoption};
use crate::gui::rough_colour::test_store::{adopt_stone, memory_library as db, watermelon};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_cut_core::rough_plan::{
    fit::StonePose,
    zoned_plan::{ADOPTED_SUFFIX, DesignPlacement, StonePlacement, adopt_colour},
};
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::{
        material::CustomMaterialRow,
        zoning::{MaterialPatternRow, MaterialZoningRow, StoredMaterial},
    },
};

pub(in crate::gui) fn request<'a>(
    rough: &'a ZonedAbsorption,
    host: &'a GemMaterial,
    width_mm: f64,
) -> AdoptRequest<'a> {
    AdoptRequest {
        rough_name: "Melon",
        design_title: "Round",
        rough_zoned: rough,
        placement: StonePlacement {
            pose: StonePose {
                // The width alone is not written to the vault (the rows hold the zones in the
                // stone frame). A second request must differ in what the rows hold, so the stone
                // also sits `width_mm - 7` mm off.
                center_mm: [width_mm - 7.0, 0.0, 0.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                mm_per_unit: 2.0,
            },
            design: DesignPlacement::IDENTITY,
        },
        stone_width_mm: width_mm,
        host: HostMaterial::BuiltIn(host),
    }
}

/// Every material, zone row and pattern row, and whether each zone row carries the mark.
fn everything(
    db: &Database,
) -> (
    Vec<CustomMaterialRow>,
    Vec<MaterialZoningRow>,
    Vec<MaterialPatternRow>,
    Vec<bool>,
) {
    let (materials, zonings) = rows(db);
    let patterns = materials
        .iter()
        .filter_map(|material| db.load_material_pattern(&material.name).expect("pattern"))
        .collect();
    let marks = zonings
        .iter()
        .map(|zoning| {
            db.material_zoning_adopted(&zoning.material_name)
                .expect("mark")
        })
        .collect();
    (materials, zonings, patterns, marks)
}

pub(in crate::gui) fn rows(db: &Database) -> (Vec<CustomMaterialRow>, Vec<MaterialZoningRow>) {
    (
        db.get_custom_materials().expect("materials"),
        db.all_material_zonings().expect("zonings"),
    )
}

/// Staging works the material out and writes nothing, so an editor that refuses the open
/// leaves the vault untouched; the commit then writes both rows.
#[test]
fn staging_writes_nothing_until_the_commit() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let staged = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    assert_eq!(staged.material_name(), "Melon - Round color");
    assert!(!staged.replaces());
    let (materials, zonings) = rows(&db);
    assert!(
        materials.is_empty() && zonings.is_empty(),
        "staging wrote rows"
    );

    staged.commit(&db).expect("commits");
    let (materials, zonings) = rows(&db);
    assert_eq!(materials.len(), 1);
    assert_eq!(zonings.len(), 1);
}

/// A custom material that carries the generated name but was not made by Use Color is
/// refused at staging and stays exactly as it was, whether it has no zones or the cutter gave it
/// zones of their own (a zone row alone is no proof that Use Color made it).
#[test]
fn a_same_name_material_that_use_color_did_not_make_is_never_replaced() {
    let rough = watermelon();
    let host = GemMaterial::diamond();
    for cutter_zones in [false, true] {
        let db = db();
        adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
        let (materials, zonings) = rows(&db);
        let material = materials[0].clone();
        let zoning = zonings[0].clone();
        // The cutter's own material: the same name, written by the ordinary writers.
        db.delete_material_zoning(&zoning.material_name)
            .expect("drops the zones");
        db.delete_custom_material(&material.name)
            .expect("drops the material");
        db.save_custom_material(&CustomMaterialParams::from(&material))
            .expect("the cutter's material");
        if cutter_zones {
            db.save_material_zoning(&zoning)
                .expect("the cutter's zones");
        }
        let before = rows(&db);
        assert_eq!(before.0.len(), 1);

        let error = stage_adoption(&db, &request(&rough, &host, 5.0)).expect_err("refused");
        assert_eq!(error.to_string(), REFUSAL);
        assert_eq!(rows(&db), before, "the cutter's material changed");
    }
}

/// The refusal of the material "Melon - Round color", word for word.
const REFUSAL: &str = "'Melon - Round color' is in the library and was made or edited by you, so \
                       Use Color does not replace it. Rename that material, the plan or the \
                       design first";

#[test]
fn every_refusal_of_use_color_is_a_whole_sentence() {
    let rough = watermelon();
    let host = GemMaterial::diamond();

    let unusable = stage_adoption(&db(), &request(&rough, &host, 0.0)).expect_err("width 0");

    let db_own = db();
    adopt_stone(&db_own, &request(&rough, &host, 7.0)).expect("adopts");
    db_own
        .save_material_pattern(&pattern_row())
        .expect("an edit of the cutter");
    let own = stage_adoption(&db_own, &request(&rough, &host, 5.0)).expect_err("the cutter's");

    let changed_db = db();
    let staged = stage_adoption(&changed_db, &request(&rough, &host, 7.0)).expect("stages");
    adopt_stone(&changed_db, &request(&rough, &host, 5.0)).expect("another window");
    let changed = staged.commit(&changed_db).expect_err("the destination changed");

    let back_db = db();
    let committed = stage_adoption(&back_db, &request(&rough, &host, 7.0))
        .expect("stages")
        .commit(&back_db)
        .expect("commits");
    adopt_stone(&back_db, &request(&rough, &host, 3.0)).expect("another window");
    let taken = committed.rollback(&back_db).expect_err("written by another window");

    let caused = anyhow::anyhow!("disk full.").context("The material 'X' could not be put back");
    let plain = anyhow::anyhow!("No stone");

    for (error, expected) in [
        (
            unusable,
            "This stone's color cannot be used: its pose, its size or the color zones of the \
             plan are not usable.",
        ),
        (
            own,
            "'Melon - Round color' is in the library and was made or edited by you, so Use Color \
             does not replace it. Rename that material, the plan or the design first.",
        ),
        (
            changed,
            "The material 'Melon - Round color' changed while the design was opening, so it was \
             not replaced.",
        ),
        (
            taken,
            "The material 'Melon - Round color' was changed in another window, so it was left as \
             it is.",
        ),
        (caused, "The material 'X' could not be put back: disk full."),
        (plain, "No stone."),
    ] {
        assert_eq!(refusal_text(&error), expected);
    }
}

#[test]
fn no_built_in_material_can_have_the_name_of_an_adopted_color() {
    let suffix = ADOPTED_SUFFIX.to_ascii_lowercase();
    for material in GemMaterial::built_in() {
        assert!(
            !material.name.to_ascii_lowercase().ends_with(&suffix),
            "{}",
            material.name
        );
    }
    let unnamed = adopt_colour(
        "",
        "",
        &watermelon(),
        &request(&watermelon(), &GemMaterial::diamond(), 7.0).placement,
        7.0,
    )
    .expect("adoptable");
    assert_eq!(unnamed.material_name, "Rough - design color");
    assert!(unnamed.material_name.ends_with(ADOPTED_SUFFIX));
}

fn stored_melon(db: &Database) -> StoredMaterial {
    db.stored_material("Melon - Round color")
        .expect("reads")
        .expect("stored")
}

fn pattern_row() -> MaterialPatternRow {
    MaterialPatternRow {
        material_name: "Melon - Round color".to_owned(),
        version: 1,
        pattern_json: "{}".to_owned(),
    }
}

/// Only a marked material with zones and without a color pattern may be replaced.
#[test]
fn use_color_replaces_only_what_it_made_and_nobody_edited() {
    let db = db();
    adopt_stone(&db, &request(&watermelon(), &GemMaterial::diamond(), 7.0)).expect("adopts");
    let stored = stored_melon(&db);
    assert!(may_replace(&stored));
    assert!(!may_replace(&StoredMaterial {
        adopted: false,
        ..stored.clone()
    }));
    assert!(!may_replace(&StoredMaterial {
        zoning: None,
        adopted: true,
        ..stored.clone()
    }));
    assert!(!may_replace(&StoredMaterial {
        pattern: Some(pattern_row()),
        ..stored
    }));
}

/// An edited material, also one with a pattern beside its mark, is refused and nothing is
/// written; a free name stages.
#[test]
fn use_color_refuses_a_material_the_cutter_edited() {
    let rough = watermelon();
    let host = GemMaterial::diamond();
    for pattern in [false, true] {
        let db = db();
        adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
        if pattern {
            db.save_material_pattern(&pattern_row()).expect("pattern");
        } else {
            let stored = stored_melon(&db);
            let cleared = StoredMaterial {
                adopted: false,
                ..stored.clone()
            };
            db.swap_material_if_unchanged(
                "Melon - Round color",
                Some(&stored),
                Some(&cleared),
            )
            .expect("clears the mark");
            assert!(!stored_melon(&db).adopted);
        }
        let before = everything(&db);
        let error = stage_adoption(&db, &request(&rough, &host, 5.0)).expect_err("refused");
        assert_eq!(error.to_string(), REFUSAL, "pattern {pattern}");
        assert_eq!(everything(&db), before, "pattern {pattern}");
    }

    let staged = stage_adoption(&db(), &request(&rough, &host, 7.0)).expect("stages");
    assert!(!staged.replaces());
}

/// A material Use Color made is replaced (and marked again), and the mark survives the
/// commit of a replacement so the next adoption may replace it too.
#[test]
fn a_material_use_color_made_is_replaced_and_stays_marked() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
    assert!(
        db.material_zoning_adopted("Melon - Round color")
            .expect("reads")
    );
    let (_, replaced) = adopt_stone(&db, &request(&rough, &host, 5.0)).expect("replaces");
    assert!(replaced);
    assert!(
        db.material_zoning_adopted("Melon - Round color")
            .expect("reads")
    );
}

/// When the editor refuses after the commit, the rollback restores an adopted material it
/// replaced byte for byte, and removes one that was new.
#[test]
fn a_rollback_puts_the_vault_back_exactly() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();

    // A new material: commit then rollback leaves nothing.
    let empty = everything(&db);
    let fresh = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    let committed = fresh.commit(&db).expect("commits");
    committed.rollback(&db).expect("rolls back");
    assert_eq!(everything(&db), empty, "the new rows stayed");

    // A replaced one: back to the first adoption's rows.
    adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
    let before = everything(&db);
    let again = stage_adoption(&db, &request(&rough, &host, 5.0)).expect("stages");
    assert!(again.replaces());
    let committed = again.commit(&db).expect("commits");
    assert_ne!(everything(&db), before, "the replacement wrote the other width");
    committed.rollback(&db).expect("rolls back");
    assert_eq!(
        everything(&db),
        before,
        "the replaced material is not restored"
    );
}

/// A commit is kept unless it is rolled back, and the rolled-back material that was
/// replaced keeps its adoption mark.
#[test]
fn a_refused_apply_rolls_the_vault_back_and_an_accepted_one_keeps_it() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
    let before = rows(&db);
    let staged = stage_adoption(&db, &request(&rough, &host, 5.0)).expect("stages");

    let committed = staged.commit(&db).expect("commits");
    assert_ne!(rows(&db), before, "the commit keeps the new rows");
    committed.rollback(&db).expect("rolls back");
    assert_eq!(rows(&db), before, "the cancel left the vault as it was");
    assert!(
        db.material_zoning_adopted("Melon - Round color")
            .expect("reads")
    );
}

/// The rollback touches only the commit's own write: what another window saved under the name
/// after the commit stays, for a new material and for a replaced one.
#[test]
fn a_refused_adoption_leaves_what_another_window_wrote() {
    let rough = watermelon();
    let host = GemMaterial::diamond();
    for replaced in [false, true] {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.sqlite");
        let db = Database::new(path.to_str()).expect("window A");
        if replaced {
            adopt_stone(&db, &request(&rough, &host, 7.0)).expect("adopts");
        }
        let staged = stage_adoption(&db, &request(&rough, &host, 5.0)).expect("stages");
        let committed = staged.commit(&db).expect("commits");

        let other = Database::new(path.to_str()).expect("window B");
        let mut own = other
            .get_custom_material("Melon - Round color")
            .expect("reads")
            .expect("written");
        own.refractive_index += 0.1;
        other
            .save_custom_material(&CustomMaterialParams::from(&own))
            .expect("saves");
        let mut zones = other
            .load_material_zoning("Melon - Round color")
            .expect("reads")
            .expect("written");
        zones.relative_to_stone = true;
        other.save_material_zoning(&zones).expect("saves");
        let before = everything(&other);

        let error = committed.rollback(&db).expect_err("refused");
        assert_eq!(
            format!("{error:#}"),
            "The material 'Melon - Round color' was changed in another window, so it was left \
             as it is"
        );
        assert_eq!(everything(&other), before);
    }
}

/// Another adoption under the name after the commit is not taken back with it.
#[test]
fn a_commit_can_be_taken_back_only_while_nobody_else_wrote() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let staged = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    let committed = staged.commit(&db).expect("commits");
    adopt_stone(&db, &request(&rough, &host, 3.0)).expect("another window");
    let before = rows(&db);
    let error = committed.rollback(&db).expect_err("refused");
    assert!(
        format!("{error:#}").contains("was changed in another window"),
        "{error:#}"
    );
    assert_eq!(rows(&db), before, "the foreign rows stay");
}

/// A commit that fails in the vault says which material it was and stores nothing.
#[test]
fn a_commit_that_cannot_be_written_stores_nothing() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a vault");
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let staged = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    rusqlite::Connection::open(&path)
        .expect("opens")
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON material_zoning \
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .expect("adds the trigger");
    let error = staged.commit(&db).expect_err("refused");
    assert!(
        format!("{error:#}").contains(
            "The material 'Melon - Round color' and its color zones could not be saved"
        ),
        "{error:#}"
    );
    assert_eq!(rows(&db).0.len(), 0);
}

/// A rollback that fails in the vault says which material it was, also when the name was free
/// before, and leaves the committed rows.
#[test]
fn a_rollback_that_cannot_be_written_says_so_and_changes_nothing() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a vault");
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let staged = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    let committed = staged.commit(&db).expect("commits");
    let before = everything(&db);
    rusqlite::Connection::open(&path)
        .expect("opens")
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE DELETE ON custom_gem_materials \
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .expect("adds the trigger");
    let error = committed.rollback(&db).expect_err("refused");
    assert!(
        format!("{error:#}")
            .contains("The material 'Melon - Round color' could not be put back"),
        "{error:#}"
    );
    assert_eq!(everything(&db), before);
}

/// The commit verifies the destination again; a material created under the name since
/// staging (another window) is not overwritten.
#[test]
fn the_commit_refuses_a_destination_that_changed_since_staging() {
    let db = db();
    let rough = watermelon();
    let host = GemMaterial::diamond();
    let staged = stage_adoption(&db, &request(&rough, &host, 7.0)).expect("stages");
    adopt_stone(&db, &request(&rough, &host, 5.0)).expect("another window adopts");
    let before = rows(&db);
    let error = staged.commit(&db).expect_err("refused");
    assert!(error.to_string().contains("changed while"), "{error:#}");
    assert_eq!(rows(&db), before);
}
