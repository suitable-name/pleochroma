//! What the library's exports say: which case a refused read is, the sentence of every result
//! and the words the messages of the library are written in.

use super::*;
use crate::gui::batch::test_records::{ASC_TEXT, gem_record, store_design_file};
use pleochroma_rules::SourceText;

/// Design `id` as the pane holds it after showing it as the library has it now.
fn shown(ui: &MainWindow, db: &Database, id: i64) -> CommittedDetail {
    let (_, binding) = ExportBinding::read(db, id)
        .expect("the design reads")
        .expect("the design is there");
    let row = binding.row();
    let entry_id = i32::try_from(id).expect("a small id");
    CommittedDetail::show_for_test(ui, entry_id, &row.url, Vec::new());
    ui.global::<LibraryModel>()
        .set_detail_revision(local_revision(row.updated_at).into());
    CommittedDetail::capture(ui).expect("committed")
}

/// Whether the read of `target` goes on, and what is told when it does not.
fn read_and_answer(
    ui: &MainWindow,
    db: &Database,
    target: &CommittedDetail,
) -> (bool, Option<(String, String)>) {
    let mut found = false;
    let message = told(ui, || {
        found = read_answer(ui, target, Ok(read_for_export(db, target))).is_some();
    });
    (found, message)
}

#[test]
fn an_export_that_finds_no_design_says_which_case_it_is() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let directory = tempfile::tempdir().expect("private vault");
        let path = directory.path().join("vault.db");
        let db = Database::new(path.to_str()).expect("vault");
        let first = store_design_file(&db, "first.asc", ASC_TEXT.into());
        let second = store_design_file(&db, "second.asc", ASC_TEXT.into());
        let ask = |target: &CommittedDetail| read_and_answer(&ui, &db, target);
        let refused = |text: &str| (false, Some(said(text, "error")));
        let changed = "This design changed in the library. Select it again, then export it.";

        let good = shown(&ui, &db, first);
        assert_eq!(ask(&good), (true, None));
        let mut older = good.clone();
        older.revision = "0".into();
        assert_eq!(ask(&older), refused(changed));
        let mut moved = good.clone();
        moved.url = "local://x.asc".into();
        assert_eq!(ask(&moved), refused(changed));
        db.delete_diagram_entry(first).expect("deletes");
        assert_eq!(
            ask(&good),
            refused("This design is no longer in the library.")
        );

        let unreadable = shown(&ui, &db, second);
        let other = rusqlite::Connection::open(&path).expect("second connection");
        pleochroma_vault::db::sqlite::register_sql_functions(&other).expect("the functions");
        other
            .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE diagram_frosting;")
            .expect("the table is dropped");
        let (found, message) = ask(&unreadable);
        assert!(!found);
        let (text, kind) = message.expect("the failed read is told");
        assert_eq!(kind, "error");
        let cause = text
            .strip_prefix("The design could not be read from the library: ")
            .unwrap_or_else(|| panic!("{text}"));
        assert!(cause.contains("diagram_frosting"), "{text}");

        let db = Arc::new(Mutex::new(db));
        let source_of_library = Arc::new(Mutex::new(LibrarySource::Local));
        setup_export_asc_callback(&ui, &db, &source_of_library);
        let library = ui.global::<LibraryModel>();
        library.set_selected_entry_id(-1);
        let none = Some(said("Select a design in the library first.", "error"));
        assert_eq!(told(&ui, || library.invoke_export_asc()), none);
        assert_eq!(told(&ui, || library.invoke_export_gcs()), none);

        // The file cards' export needs a render context: its sentence is read in the source.
        let list = source("src/gui/library/diagram_list.rs");
        assert!(
            list.literals()
                .iter()
                .any(|literal| literal.text == NO_SELECTION)
        );
        assert!(pleochroma_rules::flat(&list.code()).contains("show_toast(&ui, NO_SELECTION,"));
    });
}

/// Whether the literal at `start` is the text of a log macro: the innermost bracket still open
/// before it follows the macro's name.
fn in_log_macro(file: &SourceText, start: usize) -> bool {
    let code = file.code_in(0..start);
    let mut closed = 0_usize;
    for (at, ch) in code.char_indices().rev() {
        match ch {
            ')' => closed += 1,
            '(' if closed > 0 => closed -= 1,
            '(' => {
                let before = code[..at].trim_end();
                return ["trace!", "debug!", "info!", "warn!", "error!"]
                    .iter()
                    .any(|name| before.ends_with(name));
            }
            _ => {}
        }
    }
    false
}

#[test]
fn the_library_texts_say_design_and_library() {
    let retired = [
        "diagram ",
        "diagrams",
        concat!("cata", "logue"),
        "database",
        "\u{2026}",
    ];
    for path in [
        "src/gui/library/diagram_list.rs",
        "src/gui/library/diagram_list/filtered_set.rs",
        "src/gui/library/local/export.rs",
        "src/gui/library/local/export_write.rs",
        "src/gui/library/local/helpers.rs",
        "src/gui/library/search/dispatch.rs",
    ] {
        let shipped = source(path).without_test_items(&["ui-harness"]);
        for literal in shipped.literals() {
            if !literal.text.contains(' ') || in_log_macro(&shipped, literal.span.start) {
                continue;
            }
            let text = literal.text.to_lowercase();
            for word in retired {
                assert!(
                    !text.contains(word),
                    "{path}:{}: {}",
                    literal.line,
                    literal.text
                );
            }
        }
    }
}

/// The sentence an export of `full` ends with when it is refused.
fn asc_refusal(full: &FullDiagramRecord) -> String {
    match build_asc_export(full) {
        Ok(_) => panic!("the export is refused"),
        Err(message) => message,
    }
}

/// The sentence a finished `.asc` export of `full` reports.
fn asc_success(full: &FullDiagramRecord) -> String {
    let built = build_asc_export(full).expect("the record exports");
    (built.success)("C:/out/a.asc")
}

/// A record with one schedule row at `angle`.
fn one_row(angle: &str) -> FullDiagramRecord {
    let mut full = record_with(Vec::new());
    full.angle_settings = vec![schedule_row(0, "P1", angle, "3", "", None)];
    full
}

/// A record whose only attachment is `content` named `name`.
fn attached(name: &str, content: &[u8]) -> FullDiagramRecord {
    record_with(vec![AttachedFile {
        name: name.to_string(),
        url: String::new(),
        content: content.to_vec(),
    }])
}

#[test]
fn each_result_of_an_asc_export_has_its_sentence() {
    assert_eq!(
        asc_refusal(&record_with(Vec::new())),
        "This design has no cutting instructions to export."
    );
    for (full, start) in [
        (
            attached("broken.gem", b"not a gem"),
            "This design's file could not be read: 'broken.gem': ",
        ),
        (
            one_row("x"),
            "This design's cutting instructions could not be read: ",
        ),
        (
            one_row("1e300"),
            "The cutting instructions could not be written as .asc: ",
        ),
    ] {
        let message = asc_refusal(&full);
        assert!(message.starts_with(start), "{message}");
    }

    assert_eq!(
        asc_success(&gem_record()),
        "Exported the cutting instructions converted from this design's .gem or .gcs file to \
         C:/out/a.asc."
    );
    let rebuilt = "Exported cutting instructions rebuilt from the angle table to C:/out/a.asc. \
                   Their mast distances are placeholders: see the RECONSTRUCTED note in the file.";
    let mut full = one_row("41.00");
    assert_eq!(
        asc_success(&full),
        format!("{rebuilt} This design has no refractive index; the file carries 1.54.")
    );
    full.refractive_index = Some("1.76".to_string());
    assert_eq!(asc_success(&full), rebuilt);

    let (round, _) = standard_round_brilliant_asc();
    let export = gcs_export_for_record(&attached("round.asc", round.as_bytes()))
        .expect("a solved design exports");
    assert_eq!(
        (gcs_built_export(export).success)("C:/out/a.gcs"),
        "Exported the design as a Gem Cut Studio file to C:/out/a.gcs."
    );
    let refused = gcs_export_for_record(&attached("one.asc", ASC_TEXT.as_bytes()))
        .expect_err("one tier closes no stone");
    assert!(
        refused.starts_with("This design cannot be written as .gcs: "),
        "{refused}"
    );
}
