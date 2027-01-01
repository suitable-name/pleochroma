//! Source rules about opening design files.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat};

use super::hits;

const DESIGN_FILES: &str = "design_files";

/// The window thread only puts a finished design in: parsing and measuring belong to the
/// reader's worker, and the worker job itself holds the continuation.
#[test]
fn the_window_thread_parses_no_file() {
    let commit = source("src/gui/editor/native_io/open_commit.rs");
    let found = hits(
        DESIGN_FILES,
        &commit,
        &["design_from_asc_text(", "design_from_str(", "parse_asc("],
    );
    assert!(found.is_empty(), "{found:?}");
    let picker = source("src/gui/editor/native_io/open_picker.rs");
    let found = hits(DESIGN_FILES, &picker, &["PENDING_OPEN_READS"]);
    assert!(found.is_empty(), "{found:?}");
}

/// Showing the Open dialog starts no load, so a cancelled dialog cannot stop one that runs:
/// the request begins with the chosen file.
#[test]
fn opening_the_dialog_starts_no_load() {
    let native = source("src/gui/editor/native_io/open_native.rs");
    let body = crate::settle::body(&native, "fn do_open_native(")
        .unwrap_or_else(|| panic!("do_open_native is gone"));
    assert!(!body.contains("begin_load_request("), "{body}");
    let pick = body
        .find("pick_file(")
        .unwrap_or_else(|| panic!("no dialog is shown: {body}"));
    let chosen = body
        .find("open_chosen(")
        .unwrap_or_else(|| panic!("the chosen file is not opened: {body}"));
    let mut depth = 0_usize;
    let mut end = None;
    for (at, ch) in body[pick..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = Some(pick + at);
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(
        end.is_some_and(|end| pick < chosen && chosen < end),
        "the file is opened inside the dialog's continuation: {body}"
    );
}

/// No end of a Save has to remember the close prompt: only the dropped or answered decision
/// talks to it, and a destination has no second continuation for a refusal.
#[test]
fn only_the_decision_talks_to_the_close_prompt() {
    let mut told = Vec::new();
    for file in production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/native_io/"))
    {
        let calls = hits(DESIGN_FILES, file, &["notify_close_save_receipt("]);
        told.extend(calls.into_iter().map(|hit| hit.path));
        let refusals = hits(DESIGN_FILES, file, &["on_refused"]);
        assert!(refusals.is_empty(), "{refusals:?}");
    }
    told.sort_unstable();
    // The definition and the one call.
    assert_eq!(
        told,
        [
            "src/gui/editor/native_io/mod.rs",
            "src/gui/editor/native_io/save_decision.rs",
        ]
    );
}

/// Every Save and export asks whether a design is open, before it does anything else.
#[test]
fn every_save_and_export_asks_for_a_design_first() {
    let save = source("src/gui/editor/native_io/save.rs");
    let export = source("src/gui/editor/native_io/export.rs");
    for (file, item) in [
        (&save, ".on_save_native("),
        (&save, ".on_save_native_as("),
        (&export, "fn export_cutting_sheet("),
        (&export, ".on_export_diagram("),
        (&export, "fn export_edited_schedule("),
    ] {
        let body = crate::settle::body(file, item).unwrap_or_else(|| panic!("{item} is gone"));
        let asked = body
            .find("design_is_open(")
            .unwrap_or_else(|| panic!("{item} asks for no design"));
        for later in [
            "drain_pending_edits(",
            "take_native_save_decision(",
            "known_save_target(",
            "snapshot_custom_materials(",
        ] {
            assert!(
                body.find(later).is_none_or(|at| asked < at),
                "{item}: {later} comes before the question"
            );
        }
    }
}

/// No copy of the design is made before the file name of a Save As is known.
#[test]
fn the_design_is_copied_after_the_dialog() {
    let save = source("src/gui/editor/native_io/save.rs");
    let asked = crate::settle::body(&save, "fn save_native_via_dialog(")
        .unwrap_or_else(|| panic!("save_native_via_dialog is gone"));
    for copy in ["design.clone()", "SavedState::capture("] {
        assert!(!asked.contains(copy), "{copy}: {asked}");
    }
    let approved = crate::settle::body(&save, "fn save_to_approved(")
        .unwrap_or_else(|| panic!("save_to_approved is gone"));
    let drain = approved.find("drain_pending_edits(");
    let capture = approved.find("SavedState::capture(");
    assert!(
        matches!((drain, capture), (Some(drain), Some(capture)) if drain < capture),
        "{approved}"
    );
}

/// Behind the file dialog of a Save As stands one look at the destination and no question of
/// its own.
#[test]
fn save_as_looks_at_its_destination_once() {
    let save = source("src/gui/editor/native_io/save.rs");
    let mut both = String::new();
    for item in ["fn save_native_via_dialog(", "fn save_to_approved("] {
        both.push_str(
            &crate::settle::body(&save, item).unwrap_or_else(|| panic!("{item} is gone")),
        );
    }
    assert_eq!(both.matches("approve_final_path(").count(), 1, "{both}");
    assert!(!both.contains("ask_write_confirm"), "{both}");
}

/// The text of `comments` without the parts in backticks and in link brackets.
fn prose(comments: &str) -> String {
    let mut code = false;
    let mut brackets = 0_usize;
    let mut prose = String::new();
    for ch in comments.chars() {
        match ch {
            '`' => code = !code,
            '[' if !code => brackets += 1,
            ']' if !code => brackets = brackets.saturating_sub(1),
            _ if !code && brackets == 0 => prose.push(ch),
            _ => {}
        }
    }
    prose
}

/// The files of Save call the library by its one name.
#[test]
fn the_comments_of_saving_say_library() {
    for path in [
        "src/gui/editor/native_io/save.rs",
        "src/gui/editor/native_io/save/preparation.rs",
        "src/gui/editor/native_io/save/writing.rs",
        "src/gui/editor/native_io/save_finish.rs",
        "src/gui/editor/native_io/save_helpers.rs",
        "src/gui/editor/native_io/save_worker.rs",
    ] {
        let comments: Vec<String> = source(path)
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let said = prose(&comments.join("\n")).to_lowercase();
        assert!(!said.contains("catalog"), "{path}: {said}");
    }
    assert_eq!(prose("a `catalog` [catalog] library"), "a   library");
}

/// The comments of `file` as one line.
fn said(file: &SourceText) -> String {
    let comments: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&comments.join(" "))
}

/// The comments of saving, solving and opening name no function that only tests call, and no
/// check or message that is not there.
#[test]
fn comments_name_no_test_only_function() {
    const NATIVE_IO: &str = "src/gui/editor/native_io/";
    let shipped: Vec<_> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with(NATIVE_IO))
        .filter(|file| file.path() != "src/gui/editor/native_io/catalogue.rs")
        .collect();
    assert!(shipped.len() > 10, "the files of saving are not read");
    let menu = source("ui/components/editor_command_bar/file_menu.slint");
    let mut breaches = Vec::new();
    for file in shipped.iter().chain([&menu]) {
        if said(file).contains("write_back_to_catalogue") {
            breaches.push((file.path().to_owned(), "write_back_to_catalogue"));
        }
    }
    let preparation = [
        "is dropped (see [`land_prepared_native_save`])",
        "(see the worker)",
    ];
    let table: [(&str, &[&str]); 7] = [
        (
            "src/gui/editor/native_io/solve.rs",
            &["setup_snapshot_callbacks", "tier-count proxy", "Compare Saved"],
        ),
        ("src/gui/editor/native_io/open_picker.rs", &["already toasted"]),
        ("src/gui/editor/native_io/open_native.rs", &["already toasted"]),
        ("src/gui/editor/native_io/save.rs", &preparation),
        ("src/gui/editor/native_io/save/preparation.rs", &preparation),
        (
            "src/gui/editor/callbacks/retarget_actions/snapshot.rs",
            &["resolve_solved_then"],
        ),
        (
            "src/gui/editor/native_io/confirm.rs",
            &["resolve_solved_then"],
        ),
    ];
    for (path, texts) in table {
        let comments = said(&source(path));
        for &text in texts {
            if comments.contains(text) {
                breaches.push((path.to_owned(), text));
            }
        }
    }
    assert!(breaches.is_empty(), "{breaches:?}");
}

/// The helpers that only tests used are gone: a test runs what ships.
#[test]
fn the_helpers_that_only_tests_used_are_gone() {
    let mut found = Vec::new();
    for folder in ["src/gui/editor/native_io", "src/publish"] {
        for file in &sources(folder, "rs") {
            found.extend(hits(
                DESIGN_FILES,
                file,
                &[
                    "native_io_temp_dir",
                    "write_autosave(",
                    "write_synced(",
                    "temp_sibling(",
                ],
            ));
        }
    }
    for file in &sources("src", "rs") {
        found.extend(hits(DESIGN_FILES, file, &["FinalTarget::replace("]));
    }
    assert!(found.is_empty(), "{found:?}");
}

/// Open and the library's Import take their filter from one place.
#[test]
fn import_and_open_offer_the_same_files() {
    let wiring = source("src/gui/library/local/import/importer.rs");
    let calls = hits(DESIGN_FILES, &wiring, &["all_designs_filter("]);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let lists = hits(DESIGN_FILES, &wiring, &["DESIGN_READ_EXTENSIONS"]);
    assert!(lists.is_empty(), "{lists:?}");
}

/// The exports folder is named in one file, and no name is proposed by asking the disk on the
/// window thread.
#[test]
fn one_file_names_the_exports_folder() {
    let mut named = Vec::new();
    for file in &production_sources() {
        for literal in file.without_test_items(&[]).literals() {
            if literal.text == "exports" {
                named.push(file.path().to_owned());
            }
        }
    }
    assert_eq!(named, ["src/gui/exports_folder.rs"]);
    for path in [
        "src/gui/library/local/export.rs",
        "src/gui/library/detail/attachments.rs",
    ] {
        let looks = hits(DESIGN_FILES, &source(path), &[".exists()"]);
        assert!(looks.is_empty(), "{looks:?}");
    }
}

/// Opening a draft states the fact; it names no remedy, because the file holds no cause.
#[test]
fn an_opened_draft_states_the_fact_only() {
    let literals = source("src/gui/editor/native_io/open_commit.rs").literals();
    assert!(literals.iter().any(|literal| {
        literal.text == " It was saved as a draft, because it did not solve at that time."
    }));
    for literal in &literals {
        assert!(!literal.text.contains("scale-reference"), "{:?}", literal.text);
    }
}

/// The solver module delivers a failure; the caller, which knows what was not done, speaks.
#[test]
fn the_solver_module_shows_no_message() {
    let solve = source("src/gui/editor/native_io/solve.rs");
    let found = hits(DESIGN_FILES, &solve, &["show_toast(", "tell_in("]);
    assert!(found.is_empty(), "{found:?}");
}

/// The question about a color changed after its recipe was saved names no program version.
#[test]
fn the_color_question_names_no_program_version() {
    let literals = source("ui/components/app/window_dialogs.slint").literals();
    for wanted in [
        "Which Color Should Stay?",
        "Use the changed color, and leave the recipe out.",
    ] {
        assert!(
            literals.iter().any(|literal| literal.text == wanted),
            "the text {wanted:?} is missing"
        );
    }
    let version_words = [
        concat!("older ", "version"),
        concat!("Older ", "Version"),
        concat!("older ", "build"),
    ];
    for literal in &literals {
        for words in version_words {
            assert!(!literal.text.contains(words), "{:?}", literal.text);
        }
    }
}
