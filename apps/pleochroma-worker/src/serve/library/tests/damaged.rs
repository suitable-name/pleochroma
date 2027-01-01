//! What the worker answers for a library with rows that do not decode. The vault's own tests
//! cover reading the damaged rows; here the snapshot and the ranges are marked by hand.

use super::fixtures::populated_temp_db;
use crate::serve::library::{convert, handlers};
use pleochroma_net::library::LibraryResponse;
use pleochroma_vault::{
    db::sqlite::Database,
    model::damaged::{DamagedItem, DamagedRow},
};

fn attachment_row() -> DamagedRow {
    DamagedRow {
        entry_id: 1,
        item: DamagedItem::Attachment { id: 9, name: None },
    }
}

/// A record that leaves rows out is sent as `IncompleteDesign` naming
/// them, never as `Design`; its design files are refused. The sound record is the control. Fails
/// when the reply drops the mark.
#[test]
fn a_record_with_damaged_rows_is_sent_as_incomplete_and_serves_no_design_file() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let sound = db.read_design_snapshot(1).unwrap().unwrap();
    assert!(matches!(
        convert::design_reply(sound.clone()),
        LibraryResponse::Design(_)
    ));
    assert_eq!(handlers::refuse_damaged_files(&sound.meta.damaged), None);

    let mut damaged = sound;
    damaged.meta.damaged = vec![attachment_row()];
    let refusal = handlers::refuse_damaged_files(&damaged.meta.damaged);
    let Some(LibraryResponse::Error(error)) = refusal else {
        panic!("expected a refusal, got {refusal:?}");
    };
    assert!(
        error.message.contains("design 1, attachment 9"),
        "{error:?}"
    );
    let reply = convert::design_reply(damaged);
    let LibraryResponse::IncompleteDesign { left_out, .. } = reply else {
        panic!("expected IncompleteDesign, got {reply:?}");
    };
    assert_eq!(left_out, ["design 1, attachment 9"]);

    drop(db);
    std::fs::remove_file(&path).ok();
}

/// Filter ranges that leave values out are sent as
/// `IncompleteFilterOptions` naming them; complete ranges are sent as before. Fails when the
/// reply drops the values.
#[test]
fn ranges_with_left_out_values_are_sent_as_incomplete() {
    let path = populated_temp_db();
    let db = Database::open_read_only(path.to_str().unwrap()).unwrap();
    let mut ranges = db.get_attribute_ranges().unwrap();
    assert!(matches!(
        convert::filter_options_reply(Vec::new(), Vec::new(), &ranges),
        LibraryResponse::FilterOptions { .. }
    ));
    ranges.left_out = vec![DamagedRow {
        entry_id: 1,
        item: DamagedItem::Value {
            column: "volume".to_string(),
        },
    }];
    let reply = convert::filter_options_reply(Vec::new(), Vec::new(), &ranges);
    let LibraryResponse::IncompleteFilterOptions { left_out, .. } = reply else {
        panic!("expected IncompleteFilterOptions, got {reply:?}");
    };
    assert_eq!(left_out, ["design 1, the volume value"]);

    drop(db);
    std::fs::remove_file(&path).ok();
}
