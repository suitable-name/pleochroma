//! The stored inclusion-effects text: rows an older build wrote in another form are rewritten
//! from the stored design files when the library is opened for writing.

use super::{super::*, fixtures::temp_db_path};
use crate::local::{LOCAL_SOURCE_ID, import_native_design, surface_design_text};

/// The text of a design file that states an inclusion choice.
fn choice_text() -> String {
    format!(
        "{}\n[render_effects.inclusions]\npreset = \"Fine Silk\"\ndensity = 0.5\n",
        surface_design_text(true)
    )
}

fn save_file(db: &Database, file_name: &str, text: &str) -> i64 {
    let imported = import_native_design(file_name, text.as_bytes()).expect("imports");
    db.save_design(&imported.entry, &imported.detail, LOCAL_SOURCE_ID)
        .expect("saves")
}

/// A database whose rows hold the old (`Debug`) form is rewritten on open: a design
/// whose file states a choice gets the canonical text, a design without a readable design file
/// keeps its row, a design whose file states nothing loses it, and the next open changes
/// nothing.
#[test]
fn a_database_with_debug_form_rows_is_rewritten_from_its_design_files() {
    let path = temp_db_path("inclusion_effects_text");
    let old_form = "Some(InclusionEffectsTable { preset: \"Fine Silk\" })|None";
    let (stated, bare, silent) = {
        let db = Database::new(path.to_str()).expect("opens");
        let stated = save_file(&db, "stated.psdd", &choice_text());
        let silent = save_file(&db, "silent.psdd", &surface_design_text(false));
        let bare = db
            .save_design(
                &FacetingDiagramEntry {
                    title: "bare".to_owned(),
                    url: "local://bare.asc".to_owned(),
                    design_id: String::new(),
                },
                &FacetingDiagramDetail::default(),
                LOCAL_SOURCE_ID,
            )
            .expect("saves");
        for id in [stated, bare, silent] {
            db.set_diagram_inclusion_effects(id, Some(old_form))
                .expect("writes the old form");
        }
        (stated, bare, silent)
    };

    let db = Database::new(path.to_str()).expect("reopens");
    assert_eq!(
        db.diagram_inclusion_effects(stated).unwrap().as_deref(),
        Some("v1|i:9:Fine Silk,3fe0000000000000,-,-,-|-"),
        "a file that states a choice gives the canonical text"
    );
    assert_eq!(
        db.diagram_inclusion_effects(bare).unwrap().as_deref(),
        Some(old_form),
        "a design without a design file keeps its row"
    );
    assert_eq!(
        db.diagram_inclusion_effects(silent).unwrap(),
        None,
        "a file that states nothing removes the row"
    );
    let after_first = db.all_diagram_inclusion_effects().unwrap();
    drop(db);

    let db = Database::new(path.to_str()).expect("reopens again");
    assert_eq!(
        db.all_diagram_inclusion_effects().unwrap(),
        after_first,
        "the second open changes nothing"
    );
}
