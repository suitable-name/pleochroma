//! Save CSV of both sweep modes: asks for a file and writes the table to it on a thread.

use crate::{
    MainWindow,
    gui::{
        background::{self, Lost, run_in_background},
        messages::MessageKind,
        pickers::{PickerFilter, PickerKind, PickerRequest, pick},
        show_toast,
    },
    publish::write_picked,
};
use pleochroma_editor::sweep::{SAVE_CSV_TITLE, csv_saved_text};
use std::path::Path;

/// Asks for a file and writes `csv` to it on a thread. The earlier file stays until the new
/// one is complete.
pub(super) fn save(ui: &MainWindow, csv: String, file_name: String) {
    pick(ui, request(file_name), move |ui, picked| {
        // A dismissed dialog is the cutter's own cancel: nothing is said.
        let Some(path) = picked else {
            return;
        };
        run_in_background(
            "sweep-csv",
            ui,
            move || write_table(&path, &csv),
            |ui, answer| {
                let (kind, text) = saved_message(answer);
                show_toast(ui, &text, kind);
            },
        );
    });
}

/// The save dialog that suggests `file_name`.
fn request(file_name: String) -> PickerRequest {
    PickerRequest {
        kind: PickerKind::SaveFile,
        title: Some(SAVE_CSV_TITLE.to_owned()),
        filters: vec![PickerFilter::single("csv")],
        default_file_name: Some(file_name),
        start_at: None,
    }
}

/// Writes the table; the answer is the path as it is shown, or the sentence why not. For a
/// worker.
fn write_table(path: &Path, csv: &str) -> Result<String, String> {
    write_picked(path, csv.as_bytes()).map(|()| path.display().to_string())
}

/// The message of a finished save.
fn saved_message(answer: Result<Result<String, String>, Lost>) -> (MessageKind, String) {
    match background::settled(answer, "The sweep could not be saved") {
        Ok(shown) => (MessageKind::Success, csv_saved_text(&shown)),
        Err(sentence) => (MessageKind::Error, sentence),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_net::atomic_write::refuse_hard_links_in;
    use std::fs;

    #[test]
    fn a_failed_csv_save_leaves_the_earlier_file() {
        let dir = tempfile::tempdir().expect("a folder");
        let first = dir.path().join("a.csv");
        for text in ["one\n", "two\n"] {
            assert_eq!(write_table(&first, text), Ok(first.display().to_string()));
            assert_eq!(fs::read_to_string(&first).expect("read"), text);
        }
        let links = refuse_hard_links_in(dir.path());
        let second = dir.path().join("b.csv");
        assert_eq!(
            write_table(&second, "three\n"),
            Ok(second.display().to_string())
        );
        assert!(links.refused() > 0);
        drop(links);
        assert_eq!(fs::read_to_string(&second).expect("read"), "three\n");

        let folder = dir.path().join("folder.csv");
        fs::create_dir(&folder).expect("a folder in the way");
        fs::write(folder.join("kept.txt"), "kept").expect("a file in it");
        let no_folder = first.join("c.csv");
        for target in [&folder, &no_folder] {
            let sentence = write_table(target, "four\n").expect_err("refused");
            assert!(
                sentence.contains(&target.display().to_string()),
                "{sentence}"
            );
        }
        assert_eq!(
            fs::read_to_string(folder.join("kept.txt")).expect("read"),
            "kept"
        );
        for entry in fs::read_dir(dir.path()).expect("list") {
            let name = entry.expect("an entry").file_name();
            assert!(
                !name.to_string_lossy().starts_with(".pleochroma-stage-"),
                "{name:?}"
            );
        }
    }

    #[test]
    fn the_message_of_a_save_names_the_file_or_the_reason() {
        let (kind, text) = saved_message(Ok(Ok("C:/a.csv".to_owned())));
        assert!(matches!(kind, MessageKind::Success));
        assert_eq!(text, csv_saved_text("C:/a.csv"));
        let (kind, text) = saved_message(Ok(Err("Could not write C:/a.csv.".to_owned())));
        assert!(matches!(kind, MessageKind::Error));
        assert_eq!(text, "Could not write C:/a.csv.");
        let (kind, text) = saved_message(Err(Lost::Panicked));
        assert!(matches!(kind, MessageKind::Error));
        assert_eq!(
            text,
            Lost::Panicked.sentence("The sweep could not be saved")
        );
        let (kind, text) = saved_message(Err(Lost::NotStarted("x".to_owned())));
        assert!(matches!(kind, MessageKind::Error));
        assert!(text.starts_with("The sweep could not be saved"), "{text}");
        assert!(text.contains('x'), "{text}");
    }

    #[test]
    fn both_modes_ask_with_their_own_file_name() {
        let asked = request("a.csv".to_owned());
        assert_eq!(asked.title.as_deref(), Some(SAVE_CSV_TITLE));
        assert_eq!(asked.filters.len(), 1);
        assert_eq!(asked.filters[0].extensions, ["csv"]);
        assert_eq!(asked.default_file_name.as_deref(), Some("a.csv"));
        assert!(matches!(asked.kind, PickerKind::SaveFile));
    }
}
