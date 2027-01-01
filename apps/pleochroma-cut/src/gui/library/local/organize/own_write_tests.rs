//! The library actions are this window's own writes to the row the editor may have open.

use super::*;
use crate::gui::library::detail::target::local_revision;
use pleochroma_vault::model::detail::FacetingDiagramDetail;

/// After each library action of this window (tag on and off, ignore, planner
/// mark, rename, shape) a result for the loaded revision is still stored; after another
/// window's rename it is not. Fails for the action that is not recorded as this window's own.
#[test]
fn every_library_action_of_this_window_keeps_the_loaded_revision_storable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("own_actions.db");
    let db = Database::new(path.to_str()).unwrap();
    let id = db
        .save_design(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: "Actions".to_owned(),
                url: "local://actions.asc".to_owned(),
                design_id: String::new(),
            },
            &FacetingDiagramDetail::default(),
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .unwrap();
    let from = own_writes::loaded(&db, id);
    let identity = row_write::bind(&db).unwrap().identity();
    let tag = |add| RowEdit::Tag {
        name: "Mine".to_owned(),
        add,
    };
    for (action, edit) in [
        ("tag", tag(true)),
        ("untag", tag(false)),
        ("ignore", RowEdit::Ignored(true)),
        ("planner", RowEdit::PlannerExcluded(true)),
        ("rename", RowEdit::Title("Actions renamed".to_owned())),
        ("shape", RowEdit::Shape("Oval".to_owned())),
    ] {
        let row = own_writes::loaded(&db, id);
        let card = RowTarget {
            id,
            url: row.url.clone(),
            revision: local_revision(row.updated_at),
            title: Some(row.title),
        };
        let stored = apply_guarded_edit(&db, &card, &edit, &identity).unwrap();
        assert!(stored.is_some(), "{action} changes the row");
        assert!(own_writes::takes_a_result(&db, &from), "after {action}");
    }
    Database::new(path.to_str())
        .unwrap()
        .rename_diagram_entry(id, "Another window")
        .unwrap();
    assert!(!own_writes::takes_a_result(&db, &from), "a foreign write");
}
