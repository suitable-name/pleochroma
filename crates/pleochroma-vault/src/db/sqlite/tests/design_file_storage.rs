//! A stored `.psdd` holds no payload its attached-file rows hold: the save chokepoint, the
//! one-time repair of libraries an older build wrote, and the `library_repairs` markers that
//! keep the repairs from reading the design files on every open.

use super::{super::*, fixtures::temp_db_path};
use crate::{
    local::{LOCAL_SOURCE_ID, import_native_design, surface_design_text},
    model::file::AttachedFile,
};
use pleochroma_formats::native::design::{self, AttachmentBlob, AttachmentRole};

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

/// The text of a design file carrying `blobs`.
fn whole_text(blobs: &[AttachmentBlob]) -> String {
    let file = design::parse(&surface_design_text(false))
        .expect("parses")
        .with_attachments(blobs);
    design::to_string(&file).expect("serializes")
}

fn pdf() -> Vec<u8> {
    vec![b'%'; 4096]
}

fn pdf_blob() -> AttachmentBlob {
    AttachmentBlob::new("big.pdf", AttachmentRole::Pdf, pdf())
}

/// How many attachments the design file `content` embeds.
fn embedded(content: &[u8]) -> usize {
    design::parse_structure(std::str::from_utf8(content).expect("text"))
        .expect("reads")
        .attachments
        .len()
}

/// Saves an entry with an empty detail and returns its id and the detail's id.
fn save_empty(db: &Database, title: &str) -> (i64, i64) {
    let entry = FacetingDiagramEntry {
        title: title.to_string(),
        url: format!("local://{title}.psdd"),
        design_id: String::new(),
    };
    let id = db
        .save_design(&entry, &FacetingDiagramDetail::default(), LOCAL_SOURCE_ID)
        .expect("saves");
    let detail_id = db
        .conn
        .query_row(
            "SELECT id FROM diagram_details WHERE entry_id = ?1",
            [id],
            |row| row.get(0),
        )
        .expect("the detail row");
    (id, detail_id)
}

/// Writes an attached-file row behind the save chokepoint, as an older build stored it.
fn insert_raw(db: &Database, detail_id: i64, name: &str, content: &[u8]) {
    db.conn
        .execute(
            "INSERT INTO attached_files (detail_id, name, url, content) VALUES (?1, ?2, '', ?3)",
            rusqlite::params![detail_id, name, content],
        )
        .expect("inserts");
}

/// The attached files of design `id`, in row order.
fn files_of(db: &Database, id: i64) -> Vec<AttachedFile> {
    db.get_diagram_full(id)
        .expect("reads")
        .expect("the row")
        .attached_files
}

/// Forgets both repairs, as a library an older build wrote has not had them.
fn forget_repairs(db: &Database) {
    db.conn
        .execute("DELETE FROM library_repairs", [])
        .expect("clears the markers");
}

fn markers(db: &Database) -> Vec<String> {
    let mut stmt = db
        .conn
        .prepare("SELECT name FROM library_repairs ORDER BY name")
        .expect("prepares");
    stmt.query_map([], |row| row.get(0))
        .expect("runs")
        .collect::<rusqlite::Result<_>>()
        .expect("reads")
}

/// A detail saved with a whole `.psdd` as its only file (as an older mirror or
/// client writes it) is stored without the payload: the file keeps its document, the PDF and the
/// diagram image become rows of their own.
#[test]
fn saving_a_whole_design_file_stores_it_stripped_and_lifts_its_files() {
    let db = in_memory_db();
    let text = whole_text(&[
        pdf_blob(),
        AttachmentBlob::new("pic.png", AttachmentRole::DiagramImage, vec![1, 2, 3]),
    ]);
    let imported =
        import_native_design("w.psdd", surface_design_text(false).as_bytes()).expect("imports");
    let mut detail = imported.detail.clone();
    detail.attached_files = vec![AttachedFile {
        name: "w.psdd".to_string(),
        url: String::new(),
        content: text.clone().into_bytes(),
    }];
    let id = db
        .save_design(&imported.entry, &detail, LOCAL_SOURCE_ID)
        .expect("saves");

    let full = db.get_diagram_full(id).expect("reads").expect("the row");
    let names: Vec<&str> = full
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["w.psdd", "big.pdf"]);
    assert_eq!(full.attached_files[1].content, pdf());
    assert_eq!(embedded(&full.attached_files[0].content), 0);
    assert!(full.attached_files[0].content.len() < text.len());
    assert_eq!(full.diagram_image_name.as_deref(), Some("pic.png"));
    assert_eq!(full.diagram_image_data.as_deref(), Some(&[1_u8, 2, 3][..]));
}

/// Opening a library that holds whole design files strips them once. A file whose
/// PDF has a row already only loses the payload; one whose PDF has no row gets it as a row; a file
/// that does not read stays byte for byte; a second open changes nothing.
#[test]
fn opening_a_library_with_whole_design_files_strips_them_once() {
    let path = temp_db_path("design_file_storage_migration");
    let path = path.to_str().expect("path");
    let text = whole_text(&[pdf_blob()]).into_bytes();
    let broken = b"not toml\n[[attachments]]\n".to_vec();
    let db = Database::new(Some(path)).expect("creates");
    let (with_row, d1) = save_empty(&db, "with-row");
    let (without_row, d2) = save_empty(&db, "without-row");
    let (unreadable, d3) = save_empty(&db, "unreadable");
    insert_raw(&db, d1, "a.psdd", &text);
    insert_raw(&db, d1, "big.pdf", &pdf());
    insert_raw(&db, d2, "b.psdd", &text);
    insert_raw(&db, d3, "c.psdd", &broken);
    forget_repairs(&db);
    drop(db);

    let db = Database::new(Some(path)).expect("reopens and repairs");
    let first = files_of(&db, with_row);
    assert_eq!(first.len(), 2, "its rows are unchanged");
    assert_eq!(first[1].content, pdf());
    assert_eq!(embedded(&first[0].content), 0);
    assert!(first[0].content.len() < text.len());

    let second = files_of(&db, without_row);
    let names: Vec<&str> = second.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["b.psdd", "big.pdf"], "the missing row is lifted");
    assert_eq!(second[1].content, pdf());
    assert_eq!(embedded(&second[0].content), 0);

    let third = files_of(&db, unreadable);
    assert_eq!(third.len(), 1);
    assert_eq!(
        third[0].content, broken,
        "an unreadable file is left as it is"
    );

    let before: Vec<Vec<AttachedFile>> = [with_row, without_row, unreadable]
        .iter()
        .map(|id| files_of(&db, *id))
        .collect();
    drop(db);
    let db = Database::new(Some(path)).expect("reopens again");
    for (id, old) in [with_row, without_row, unreadable].iter().zip(&before) {
        let now = files_of(&db, *id);
        assert_eq!(now.len(), old.len());
        for (new, old) in now.iter().zip(old) {
            assert_eq!((&new.name, &new.content), (&old.name, &old.content));
        }
    }
}

/// A library that has both repairs recorded reads
/// no design file when it is opened. The design file here keeps an embedded attachment the row
/// does not hold (a second `.asc`), so it would be a candidate on every open without the marker.
#[test]
fn a_second_open_with_the_markers_set_reads_no_design_file() {
    use super::super::{design_file_storage::DESIGN_FILE_READS, surface_finish::GEAR_TWIN_SCANS};

    let path = temp_db_path("design_file_storage_markers");
    let path = path.to_str().expect("path");
    let text = whole_text(&[
        AttachmentBlob::new("a.asc", AttachmentRole::Asc, b"first".to_vec()),
        AttachmentBlob::new("b.asc", AttachmentRole::Asc, b"second".to_vec()),
    ]);
    let db = Database::new(Some(path)).expect("creates");
    let (id, detail_id) = save_empty(&db, "two-asc");
    insert_raw(&db, detail_id, "x.psdd", text.as_bytes());
    forget_repairs(&db);
    drop(db);

    DESIGN_FILE_READS.with(|reads| reads.set(0));
    GEAR_TWIN_SCANS.with(|scans| scans.set(0));
    let db = Database::new(Some(path)).expect("repairs");
    assert_eq!(DESIGN_FILE_READS.with(std::cell::Cell::get), 1);
    assert_eq!(GEAR_TWIN_SCANS.with(std::cell::Cell::get), 1);
    assert_eq!(markers(&db), ["gear_twin_facets", "stand_in_preview_materials", "stored_design_files"]);
    assert_eq!(
        embedded(&files_of(&db, id)[0].content),
        1,
        "b.asc stays inline"
    );
    drop(db);

    DESIGN_FILE_READS.with(|reads| reads.set(0));
    GEAR_TWIN_SCANS.with(|scans| scans.set(0));
    let db = Database::new(Some(path)).expect("opens");
    assert_eq!(DESIGN_FILE_READS.with(std::cell::Cell::get), 0);
    assert_eq!(GEAR_TWIN_SCANS.with(std::cell::Cell::get), 0);
    drop(db);
}

/// A fresh library has both repairs recorded at
/// creation, and a library without the markers but with nothing to repair gets them when it is
/// opened.
#[test]
fn a_library_with_nothing_to_repair_gets_the_markers() {
    let path = temp_db_path("design_file_storage_fresh");
    let path = path.to_str().expect("path");
    let db = Database::new(Some(path)).expect("creates");
    assert_eq!(markers(&db), ["gear_twin_facets", "stand_in_preview_materials", "stored_design_files"]);
    forget_repairs(&db);
    drop(db);

    let db = Database::new(Some(path)).expect("opens");
    assert_eq!(markers(&db), ["gear_twin_facets", "stand_in_preview_materials", "stored_design_files"]);
}
