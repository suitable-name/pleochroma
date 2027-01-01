//! What the window asks about a destination, and what each answer of the look runs.

use super::{
    FinalApproval, PickedDestination, answer_first, ask_in_order, land_destination_check,
    plan_final_path, setup_write_confirm_dialog_callbacks,
};
use super::super::save::picked_design;
use crate::{EditorModel, MainWindow, gui::background::Lost, publish::FinalTarget};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;
use std::{cell::Cell, collections::VecDeque, fs, path::Path, rc::Rc};

#[test]
fn questions_are_answered_in_the_order_they_were_asked() {
    let mut waiting = VecDeque::new();
    assert!(ask_in_order(&mut waiting, 'A'), "the first one is shown");
    assert!(!ask_in_order(&mut waiting, 'B'), "the second one waits");
    assert_eq!(answer_first(&mut waiting, |_| false), None);
    assert_eq!(waiting, ['A', 'B']);
    assert_eq!(answer_first(&mut waiting, |_| true), Some('A'));
    assert_eq!(answer_first(&mut waiting, |_| true), Some('B'));
    assert_eq!(answer_first(&mut waiting, |_| true), None);
}

fn picked(
    picked: &Path,
    path: &Path,
    native_backup: bool,
    dialog_asked: bool,
) -> PickedDestination {
    PickedDestination {
        picked: picked.to_path_buf(),
        path: path.to_path_buf(),
        native_backup,
        library: None,
        dialog_asked,
    }
}

/// The heading, message and button of the question `answer` asks; `None` for a plain write.
fn question(answer: FinalApproval) -> Option<(&'static str, String, &'static str)> {
    match answer {
        FinalApproval::Write(_) => None,
        FinalApproval::Ask {
            heading,
            accept_label,
            message,
            ..
        } => Some((heading, message, accept_label)),
        FinalApproval::Refuse(sentence) => panic!("refused: {sentence}"),
    }
}

#[test]
fn the_plan_refuses_the_library_file_before_it_looks_at_the_destination() {
    const REFUSAL: &str = "Choose a destination outside the library file and the files beside it \
                           that belong to it.";
    let folder = tempfile::tempdir().expect("folder");
    let vault = folder.path().join("vault.sqlite");
    fs::write(&vault, b"library").expect("library file");
    let with_library = |path: &Path| PickedDestination {
        library: Some(vault.clone()),
        ..picked(path, path, false, false)
    };
    for path in [vault.clone(), folder.path().join("vault.sqlite-wal")] {
        let answer = plan_final_path(&with_library(&path));
        assert!(
            matches!(&answer, FinalApproval::Refuse(sentence) if sentence == REFUSAL),
            "{}",
            path.display()
        );
    }
    let new = folder.path().join("new.pdf");
    for destination in [with_library(&new), picked(&new, &new, false, false)] {
        assert!(matches!(
            plan_final_path(&destination),
            FinalApproval::Write(_)
        ));
    }
    let answer = plan_final_path(&with_library(folder.path()));
    assert!(matches!(
        &answer,
        FinalApproval::Refuse(sentence)
            if sentence.contains(&folder.path().display().to_string())
    ));
}

#[test]
fn the_window_asks_only_what_the_dialog_did_not() {
    /// picked, path, files that exist, native backup, dialog asked
    type Row = (&'static str, &'static str, &'static [&'static str], bool, bool);
    let rows: [Row; 8] = [
        ("s.pdf", "s.pdf", &["s.pdf"], false, true),
        ("s.pdf", "s.pdf", &["s.pdf"], false, false),
        ("ring", "ring.pdf", &["ring.pdf"], false, true),
        ("r.psdd", "r.psdd", &["r.psdd", "r.psdd.bak"], true, true),
        ("r.psdd", "r.psdd", &["r.psdd"], true, true),
        ("r", "r.psdd", &["r.psdd", "r.psdd.bak"], true, true),
        ("new.pdf", "new.pdf", &[], false, true),
        ("new.psdd", "new.psdd", &["new.psdd.bak"], true, true),
    ];
    for (number, (name, written, files, backup, asked)) in (1..).zip(rows) {
        let folder = tempfile::tempdir().expect("folder");
        for file in files {
            fs::write(folder.path().join(file), b"x").expect("existing file");
        }
        let path = folder.path().join(written);
        let answer = plan_final_path(&picked(
            &folder.path().join(name),
            &path,
            backup,
            asked,
        ));
        let shown = path.display();
        let expected = match number {
            2 | 3 => Some((
                "Replace Existing File?",
                format!("Replace the existing file at {shown}?"),
                "Replace File",
            )),
            4 => Some((
                "Replace the Backup Too?",
                format!(
                    "The backup {} holds an earlier version of this design. Saving replaces it \
                     with the version that is in the file now.",
                    folder.path().join("r.psdd.bak").display()
                ),
                "Replace Both",
            )),
            6 => Some((
                "Replace Existing File?",
                format!(
                    "Replace the existing file at {shown} and its backup at {}?",
                    folder.path().join("r.psdd.bak").display()
                ),
                "Replace File",
            )),
            _ => None,
        };
        assert_eq!(question(answer), expected, "row {number}");
    }
}

/// A Save As keeps the name as the dialog gave it, so the window asks when the extension it
/// adds names a file the dialog did not show.
#[test]
fn save_as_asks_about_a_name_the_dialog_did_not_show() {
    let bare = picked_design("d/ring".into());
    assert_eq!(bare.picked, Path::new("d/ring"));
    assert_eq!(bare.path, Path::new("d/ring.psdd"));
    assert!(bare.native_backup);
    assert!(bare.library.is_none());
    let full = picked_design("d/ring.psdd".into());
    assert_eq!(full.picked, Path::new("d/ring.psdd"));
    assert_eq!(full.path, Path::new("d/ring.psdd"));

    let folder = tempfile::tempdir().expect("folder");
    fs::write(folder.path().join("ring.psdd"), b"x").expect("existing file");
    let mut destination = picked_design(folder.path().join("ring"));
    destination.dialog_asked = true;
    let asked = question(plan_final_path(&destination)).expect("the window asks");
    assert_eq!(asked.0, "Replace Existing File?");
    assert!(asked.1.contains("ring.psdd"), "{}", asked.1);
}

#[test]
fn a_folder_in_the_way_is_named_as_a_folder() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    fs::create_dir(&path).expect("a folder in the way");
    let answer = plan_final_path(&picked(&path, &path, true, true));
    let expected = format!("{} is a folder. Choose another name.", path.display());
    assert!(matches!(&answer, FinalApproval::Refuse(sentence) if *sentence == expected));
}

#[test]
fn the_dialogs_answer_is_bound_to_the_version_seen() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("s.pdf");
    fs::write(&path, b"x").expect("existing file");
    let FinalApproval::Write(target) = plan_final_path(&picked(&path, &path, false, true)) else {
        panic!("the dialog asked already");
    };
    fs::write(&path, "written later").expect("changed");
    let error = target.write(b"new").expect_err("a changed file");
    assert!(error.contains("changed after it was selected"), "{error}");
    assert_eq!(fs::read_to_string(&path).expect("file"), "written later");
}

#[derive(Clone, Copy)]
enum Answered {
    Nothing,
    Accept,
    Cancel,
}

/// Counts how often it was dropped, so that a continuation that holds it shows when it goes.
struct Dropped(Rc<Cell<u32>>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn each_answer_of_the_check_runs_exactly_one_continuation() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_write_confirm_dialog_callbacks(&ui);
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("a.pdf");
        let target = || FinalTarget::observe(path.clone(), false).expect("observe");
        let ask = || FinalApproval::Ask {
            heading: "Replace Existing File?",
            accept_label: "Replace File",
            message: "Replace?".to_owned(),
            target: target(),
        };
        let rows = [
            (
                Ok(FinalApproval::Write(target())),
                Answered::Nothing,
                (1, 1),
                None,
            ),
            (Ok(ask()), Answered::Accept, (1, 1), None),
            (Ok(ask()), Answered::Cancel, (0, 1), None),
            (
                Ok(FinalApproval::Refuse("no".to_owned())),
                Answered::Nothing,
                (0, 1),
                Some("no"),
            ),
            (
                Err(Lost::Closed),
                Answered::Nothing,
                (0, 1),
                Some("The destination could not be checked: the work was stopped before it ended."),
            ),
        ];
        for (answer, reply, expected, said) in rows {
            let accepted = Rc::new(Cell::new(0_u32));
            let dropped = Rc::new(Cell::new(0_u32));
            let count_accept = Rc::clone(&accepted);
            let held = Dropped(Rc::clone(&dropped));
            land_destination_check(&ui, answer, move |_, _| {
                count_accept.set(count_accept.get() + 1);
                drop(held);
            });
            let model = ui.global::<EditorModel>();
            match reply {
                Answered::Nothing => {}
                Answered::Accept => {
                    assert!(model.get_write_confirm_open());
                    assert_eq!((accepted.get(), dropped.get()), (0, 0));
                    model.invoke_write_confirm_accept();
                }
                Answered::Cancel => {
                    assert!(model.get_write_confirm_open());
                    model.invoke_write_confirm_cancel();
                }
            }
            assert_eq!((accepted.get(), dropped.get()), expected);
            assert!(!model.get_write_confirm_open());
            if let Some(said) = said {
                assert_eq!(ui.get_toast_message().as_str(), said);
            }
        }
    });
}
