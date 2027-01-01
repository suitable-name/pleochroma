//! The filename-collision confirmation flow.
//!
//! It pre-scans which file names an import would find in the catalog already, and asks with a
//! dialog of the main window (Continue or Cancel) when there are any: a file of the same design
//! updates its entry, a different design is stored under a numbered name.

use super::{
    plan::{family_of, file_name_of, needs_question},
    report::name_preview,
    scan::scan_import,
};
use crate::MainWindow;
use pleochroma_editor::material_reference::text::count_text;
use pleochroma_vault::db::sqlite::Database;
use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// Pre-scans, by file name only, what an import would import from `path`: the numbers a plan
/// of the same folder shows, without reading any file's content.
///
/// Returns how many candidates already share a name with a catalogue row, then the candidate
/// total. It uses the same name-family lookup as the plan. The catalogue is locked one name at
/// a time, never across the whole batch.
///
/// `(0, 0)` for an unreadable or empty folder. The import reports that failure itself.
pub(super) fn count_pending_collisions(
    db: &Arc<Mutex<Database>>,
    path: &Path,
    recurse: bool,
) -> (usize, usize) {
    // The start-up check is never cancelled.
    let stop = AtomicBool::new(false);
    scan_import(path, recurse, &stop).map_or((0, 0), |scan| {
        let collisions = scan
            .files
            .iter()
            .filter(|file| needs_question(family_of(db, &file_name_of(&file.path)).as_deref()))
            .count();
        (collisions, scan.files.len())
    })
}

/// The heading and the text of the question before an import: `collisions` of `total` files
/// have the name of a stored design, and `repeated` file names occur more than once in the
/// pick. `None` when nothing has to be asked.
fn collision_question(
    collisions: usize,
    total: usize,
    repeated: &[String],
) -> Option<(String, String)> {
    let existing = (collisions > 0).then(|| {
        let files = count_text(total, "file", "files");
        let have = if collisions == 1 { "has" } else { "have" };
        format!(
            "{collisions} of {files} {have} the name of a design in the library. A changed \
             file of that design updates it and keeps the details you typed. A different \
             design is stored under a numbered name beside it. Files that did not change \
             change nothing."
        )
    });
    let names = repeated_paragraph(repeated);
    let heading = match (collisions, &names) {
        (0, None) => return None,
        (0, Some(_)) => "Files with the Same Name",
        (1, _) => "Update Existing Design?",
        _ => "Update Existing Designs?",
    };
    let paragraphs: Vec<String> = existing.into_iter().chain(names).collect();
    Some((
        heading.to_owned(),
        format!("{} Continue?", paragraphs.join("\n\n")),
    ))
}

/// When `collisions` is non-zero or the pick holds `repeated` file names, asks the cutter to
/// confirm, then runs `proceed` on acceptance. Declining writes nothing, so the catalogue stays
/// untouched, and runs `declined`. With neither, `proceed` runs at once.
///
/// This uses the editor's write-confirm dialog (`native_io::ask_write_confirm_or`), which is
/// driven by the `EditorModel.write_confirm_*` properties, so no new Slint callback is needed.
pub(super) fn confirm_collisions_then(
    ui: &MainWindow,
    collisions: usize,
    total: usize,
    repeated: &[String],
    proceed: impl FnOnce(&MainWindow) + 'static,
    declined: impl FnOnce(&MainWindow) + 'static,
) {
    let Some((heading, text)) = collision_question(collisions, total, repeated) else {
        proceed(ui);
        return;
    };
    // Not suppressible: a cutter must not stop being warned before a stored design is
    // overwritten.
    crate::gui::editor::native_io::ask_write_confirm_or(
        ui,
        &heading,
        text,
        "Continue",
        proceed,
        declined,
    );
}

/// The paragraph of the question about the `names` that occur more than once in the pick;
/// `None` for no name.
fn repeated_paragraph(names: &[String]) -> Option<String> {
    let subject = match names.len() {
        0 => return None,
        1 => "1 file name occurs".to_owned(),
        count => format!("{count} file names occur"),
    };
    Some(format!(
        "{subject} more than once with different content ({}). Each file is stored as a design \
         of its own, under a numbered name. Of two versions of one .psdd design the newer file \
         is kept.",
        name_preview(names, ", ")
    ))
}

/// Asks again about files whose stored designs changed after the first question: `changes`
/// names each file and what changed. Accepting runs `proceed`; declining writes nothing and
/// runs `declined`. Not suppressible, as the first question.
pub(super) fn confirm_changed_then(
    ui: &MainWindow,
    changes: &[String],
    proceed: impl FnOnce(&MainWindow) + 'static,
    declined: impl FnOnce(&MainWindow) + 'static,
) {
    crate::gui::editor::native_io::ask_write_confirm_or(
        ui,
        "The Library Changed",
        changed_message(changes),
        "Import Now",
        proceed,
        declined,
    );
}

/// The text of [`confirm_changed_then`]: the first few changes and how many more there are.
fn changed_message(changes: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut lines = changes
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let rest = changes.len().saturating_sub(SHOWN);
    if rest > 0 {
        use std::fmt::Write as _;
        let _ = write!(lines, "\nand {rest} more");
    }
    if changes.len() == 1 {
        return format!(
            "This file was not imported, because its design in the library changed while you \
             were deciding:\n{lines}\nImport it into the library as it is now?"
        );
    }
    format!(
        "These files were not imported, because their designs in the library changed while you \
         were deciding:\n{lines}\nImport them into the library as it is now?"
    )
}

#[cfg(test)]
mod tests {
    use super::{changed_message, collision_question, repeated_paragraph};

    #[test]
    fn the_questions_are_right_for_one_and_for_many() {
        const TAIL: &str = "A changed file of that design updates it and keeps the details you \
             typed. A different design is stored under a numbered name beside it. Files that \
             did not change change nothing.";
        const PARAGRAPH: &str = "1 file name occurs more than once with different content \
             (Oval.asc). Each file is stored as a design of its own, under a numbered name. Of \
             two versions of one .psdd design the newer file is kept.";
        let oval = ["Oval.asc".to_owned()];
        let asked = |heading: &str, text: String| Some((heading.to_owned(), text));
        assert_eq!(collision_question(0, 40, &[]), None);
        assert_eq!(
            collision_question(1, 1, &[]),
            asked(
                "Update Existing Design?",
                format!("1 of 1 file has the name of a design in the library. {TAIL} Continue?")
            )
        );
        assert_eq!(
            collision_question(1, 40, &[]),
            asked(
                "Update Existing Design?",
                format!("1 of 40 files has the name of a design in the library. {TAIL} Continue?")
            )
        );
        assert_eq!(
            collision_question(3, 40, &[]),
            asked(
                "Update Existing Designs?",
                format!("3 of 40 files have the name of a design in the library. {TAIL} Continue?")
            )
        );
        assert_eq!(
            collision_question(0, 40, &oval),
            asked("Files with the Same Name", format!("{PARAGRAPH} Continue?"))
        );
        assert_eq!(
            collision_question(3, 40, &oval),
            asked(
                "Update Existing Designs?",
                format!(
                    "3 of 40 files have the name of a design in the library. {TAIL}\n\n\
                     {PARAGRAPH} Continue?"
                )
            )
        );
    }

    #[test]
    fn the_second_question_names_the_files_and_their_library() {
        const MANY: &str = "These files were not imported, because their designs in the library \
             changed while you were deciding:";
        let line = |n: usize| format!("f{n}.asc: 1 design edited");
        let lines = |count: usize| (0..count).map(line).collect::<Vec<_>>();
        assert_eq!(
            changed_message(&["a.asc: 1 design edited".to_owned()]),
            "This file was not imported, because its design in the library changed while you \
             were deciding:\na.asc: 1 design edited\nImport it into the library as it is now?"
        );
        assert_eq!(
            changed_message(&lines(2)),
            format!(
                "{MANY}\n{}\n{}\nImport them into the library as it is now?",
                line(0),
                line(1)
            )
        );
        assert_eq!(
            changed_message(&lines(11)),
            format!(
                "{MANY}\n{}\nand 3 more\nImport them into the library as it is now?",
                lines(8).join("\n")
            )
        );
    }

    #[test]
    fn the_question_names_the_repeated_files() {
        const ENDING: &str = "Each file is stored as a design of its own, under a numbered \
             name. Of two versions of one .psdd design the newer file is kept.";
        let names = |list: &[&str]| list.iter().map(|&name| name.to_owned()).collect::<Vec<_>>();
        assert_eq!(repeated_paragraph(&[]), None);
        assert_eq!(
            repeated_paragraph(&names(&["Brilliant.asc"])),
            Some(format!(
                "1 file name occurs more than once with different content (Brilliant.asc). \
                 {ENDING}"
            ))
        );
        assert_eq!(
            repeated_paragraph(&names(&["Brilliant.asc", "Oval.asc"])),
            Some(format!(
                "2 file names occur more than once with different content (Brilliant.asc, \
                 Oval.asc). {ENDING}"
            ))
        );
        let ten: Vec<String> = (0..10).map(|n| format!("f{n}.asc")).collect();
        let text = repeated_paragraph(&ten).expect("a paragraph");
        assert!(text.contains("f7.asc, and 2 more"), "{text}");
        assert!(!text.contains("f8.asc"), "{text}");
    }
}
