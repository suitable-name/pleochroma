//! Every message goes through the board of the window that shows it.

use pleochroma_cut_test_support::app_source::{
    app_root, parts, production_sources, source, sources,
};
use pleochroma_editor::{raw_text::view::WRITE_BUSY_TEXT, session::DRIVEN_ANGLE_HINT};
use pleochroma_rules::{Breach, SlintTree, SourceText, flat, production_files};

use super::{hits, keyboard_home::function_bodies, known::assert_known};

mod saved_plans;
mod window_routes;

const MESSAGE_WINDOW: &str = "message_window";
const HAND_SET: &[&str] = &[
    "set_toast_message(",
    "set_toast_type(",
    "toast_generation",
    "get_toast_generation",
    "set_toast_generation",
];
/// Every window the app creates.
const WINDOW_TYPES: [&str; 10] = [
    "MainWindow",
    "HelpWindow",
    "RoughPlannerWindow",
    "RoughColourWindow",
    "CompareWindow",
    "LocateWindow",
    "RigWindow",
    "ColorPatternWindow",
    "MaterialReferenceWindow",
    "PathsWindow",
];
const MODEL_FILE: &str = "ui/models/messages.slint";
const MODEL_PROPERTIES: [&str; 4] = ["rows", "text", "kind", "more"];
const LIVE_FILES: [&str; 3] = [
    "ui/components/toast.slint",
    "ui/components/live_text.slint",
    "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint",
];
const STATE_LINE_WINDOWS: [&str; 3] = [
    "ui/locate_window.slint",
    "ui/rig_window.slint",
    "ui/rough_colour_window.slint",
];
/// Folders whose work happens mostly in a window of its own.
const MESSAGE_FOLDERS: [&str; 5] = [
    "src/gui/rough_plan",
    "src/gui/color_pattern",
    "src/gui/material_reference",
    "src/gui/help",
    "src/gui/editor/compare",
];

fn hand_sets(source: &SourceText) -> Vec<Breach> {
    hits("toast_by_hand", source, HAND_SET)
}

/// Assignments to the message model from Slint; reading and two-way bindings are no writes.
fn model_writes(source: &SourceText) -> Vec<String> {
    let code: String = source.code().chars().filter(|ch| !ch.is_whitespace()).collect();
    let mut found = Vec::new();
    for property in MODEL_PROPERTIES {
        let name = format!("MessageModel.{property}");
        for (at, _) in code.match_indices(&name) {
            let rest = &code[at + name.len()..];
            let assigns = ["=", "+=", "-="].iter().any(|op| rest.starts_with(op))
                && !rest.starts_with("==")
                && !rest.starts_with("=>");
            if assigns {
                found.push(format!("{}: {name}", source.path()));
            }
        }
    }
    found
}

/// Functions that create a window and do not give it a message board.
fn unjoined_windows(source: &SourceText) -> Vec<String> {
    let code = source.code();
    let mut found = Vec::new();
    for (function, body) in function_bodies(&code) {
        let compact: String = body.chars().filter(|ch| !ch.is_whitespace()).collect();
        if compact.contains("messages::install(") {
            continue;
        }
        for window in WINDOW_TYPES {
            let creates = body.match_indices(&format!("{window}::new()")).any(|(at, _)| {
                !body[..at].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_')
            });
            if creates {
                found.push(format!("{}: {function} creates a {window}", source.path()));
            }
        }
    }
    found
}

/// Plain texts that show a window's error line, which a screen reader would not be told.
fn silent_state_lines(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "Text")
        .filter(|&(id, _)| {
            tree.bindings(id)
                .iter()
                .any(|binding| binding.name == "text" && binding.value.contains("root.error_text"))
        })
        .map(|(_, block)| format!("{}:{}", source.path(), block.line))
        .collect()
}

#[test]
fn no_source_sets_a_toast_by_hand() {
    let rust = sources("src", "rs");
    let slint = sources("ui", "slint");
    let scenarios = sources("tests/ui_harness", "rs");
    let by_hand: Vec<_> = rust.iter().chain(&slint).chain(&scenarios).flat_map(hand_sets).collect();
    assert!(by_hand.is_empty(), "{by_hand:?}");

    let writes: Vec<_> = slint
        .iter()
        .filter(|file| file.path() != MODEL_FILE)
        .flat_map(model_writes)
        .collect();
    assert!(writes.is_empty(), "{writes:?}");

    let unjoined: Vec<_> = production_sources().iter().flat_map(unjoined_windows).collect();
    assert!(unjoined.is_empty(), "{unjoined:?}");

    for path in LIVE_FILES {
        assert!(source(path).code().contains("accessible-live-region"), "{path}");
    }
    let silent: Vec<_> = STATE_LINE_WINDOWS
        .iter()
        .flat_map(|path| silent_state_lines(&source(path)))
        .collect();
    assert!(silent.is_empty(), "{silent:?}");

    let mut working_calls = window_routes::working_calls();
    let open: Vec<_> = MESSAGE_FOLDERS
        .iter()
        .flat_map(|folder| sources(folder, "rs"))
        .flat_map(|file| hits(MESSAGE_WINDOW, &file, &["show_toast("]))
        .filter(|hit| !working_calls.remove(&(hit.path.clone(), hit.line)))
        .collect();
    assert!(working_calls.is_empty(), "working-window calls were not scanned: {working_calls:?}");
    assert_known(MESSAGE_WINDOW, &open);
}

/// A window shown by hand is not raised when it is open already.
const SHOW_BY_HAND: &[&str] = &["window.show()", "window().show()"];

#[test]
fn the_planner_shows_no_window_by_hand() {
    // A test shows its own window to set the stage; only the shipped planner is held to this.
    let found: Vec<_> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/rough_plan"))
        .flat_map(|file| hits("show_by_hand", file, SHOW_BY_HAND))
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let count = |text: &str| {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        hits("show_by_hand", &sample, SHOW_BY_HAND).len()
    };
    assert_eq!(count("let _ = main.window().show();"), 1);
    assert_eq!(count("// let _ = main.window().show();"), 0);
    assert_eq!(count("window_front::show_in_front(&host.window)"), 0);
    let shipped_part = |text: &str| {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        hits("show_by_hand", &sample.without_test_items(&[]), SHOW_BY_HAND).len()
    };
    let in_a_test = "#[cfg(test)]\nmod tests {\n    fn f() { host.window.show(); }\n}\n";
    assert_eq!(shipped_part(in_a_test), 0);
    assert_eq!(shipped_part("fn f() { host.window.show(); }"), 1);
}

#[test]
fn the_message_rules_find_each_fault() {
    let sample = |path: &str, text: &str| {
        SourceText::new(path, text).unwrap_or_else(|| panic!("read sample"))
    };
    let set = r#"ui.set_toast_type("info".into());"#;
    assert_eq!(hand_sets(&sample("a.rs", set)).len(), 1);
    assert_eq!(hand_sets(&sample("a.rs", &format!("// {set}"))), [] as [Breach; 0]);

    let unjoined = "fn f() { let w = HelpWindow::new()?; }";
    assert_eq!(unjoined_windows(&sample("a.rs", unjoined)).len(), 1);
    let joined = "fn f() { let w = HelpWindow::new()?; messages::install(&w); }";
    assert_eq!(unjoined_windows(&sample("a.rs", joined)), [] as [String; 0]);

    let write = r#"component A { init => { MessageModel.text = "x"; } }"#;
    assert_eq!(model_writes(&sample("a.slint", write)).len(), 1);
    let read = "component A { toast <=> MessageModel.text; visible: MessageModel.more == 1; }";
    assert_eq!(model_writes(&sample("a.slint", read)), [] as [String; 0]);

    let silent = "component A inherits Window { Text { text: root.error_text; } }";
    assert_eq!(silent_state_lines(&sample("a.slint", silent)).len(), 1);
    let live = "component A inherits Window { LiveText { text: root.error_text; } }";
    assert_eq!(silent_state_lines(&sample("a.slint", live)), [] as [String; 0]);
}

/// The error of "Use Color" reaches its message through `refusal_text`, which makes one whole
/// sentence of it, never through `{error:#}`.
#[test]
fn every_place_that_tells_a_refusal_asks_for_the_sentence() {
    let places: [(&str, &[&str]); 2] = [
        ("src/gui/rough_plan/zoning_hooks.rs", &["fn run("]),
        (
            "src/gui/editor/callbacks/tier_actions/planned_stone.rs",
            &["fn land_adoption(", "fn take_back("],
        ),
    ];
    for (path, functions) in places {
        let file = source(path);
        let mut asked = 0;
        for function in functions {
            let body = crate::settle::spoken_body(&file, function)
                .unwrap_or_else(|| panic!("{path} has {function}"));
            assert!(!body.contains("{error:#}"), "{path} {function}: {body}");
            asked += body.matches("refusal_text(").count();
        }
        assert_eq!(asked, 2, "{path}");
    }
}

/// Whether a live region reads errors and warnings at once and the rest in turn.
fn announces(value: &str) -> bool {
    let assertive = value.find("AccessibleLiveness.assertive");
    let polite = value.find("AccessibleLiveness.polite");
    value.contains("\"error\"")
        && value.contains("\"warning\"")
        && matches!((assertive, polite), (Some(first), Some(second)) if first < second)
}

/// The lines of the `Text` blocks without such a live region.
fn quiet_texts(source: &SourceText) -> Vec<usize> {
    let tree = SlintTree::new(source);
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "Text")
        .filter(|&(id, _)| {
            !tree.bindings(id).iter().any(|binding| {
                binding.name == "accessible-live-region" && announces(&binding.value)
            })
        })
        .map(|(_, block)| block.line)
        .collect()
}

#[test]
fn a_failure_is_read_at_once_and_a_success_in_turn() {
    assert_eq!(
        quiet_texts(&source("ui/components/toast.slint")),
        Vec::<usize>::new()
    );
    let sample = |binding: &str| {
        let text = format!("component Card {{\n    Text {{ {binding} }}\n}}\n");
        quiet_texts(&SourceText::new("sample.slint", &text).expect("a Slint sample"))
    };
    let good = "accessible-live-region: kind == \"error\" || kind == \"warning\" ? AccessibleLiveness.assertive : AccessibleLiveness.polite;";
    let exchanged = "accessible-live-region: kind == \"error\" || kind == \"warning\" ? AccessibleLiveness.polite : AccessibleLiveness.assertive;";
    assert_eq!(sample(good), Vec::<usize>::new());
    assert_eq!(sample(exchanged), [2]);
    assert_eq!(sample("text: root.text;"), [2]);
}

/// The literals of `file` that name the log file, with their lines.
fn log_file_literals(file: &SourceText) -> Vec<(String, usize)> {
    file.literals()
        .into_iter()
        .filter(|literal| literal.text.contains("pleochroma-cut.log"))
        .map(|literal| (file.path().to_owned(), literal.line))
        .collect()
}

/// The log file is written only with `--log`, so no message of a batch sends the cutter there.
#[test]
fn no_batch_message_points_at_the_log_file() {
    let found: Vec<_> = sources("src/gui/batch", "rs")
        .iter()
        .flat_map(log_file_literals)
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let sample = SourceText::new(
        "sample.rs",
        "const T: &str = \"paused (see pleochroma-cut.log)\";",
    )
    .expect("a Rust sample");
    assert_eq!(log_file_literals(&sample).len(), 1);
}

/// The number of literals of `files` that contain `part`.
fn literal_count(files: &[SourceText], part: &str) -> usize {
    files
        .iter()
        .flat_map(SourceText::literals)
        .filter(|literal| literal.text.contains(part))
        .count()
}

#[test]
fn each_sentence_of_the_color_editor_stands_once() {
    let mut shipped = production_sources();
    // The refusals of a color match are worded in the editor crate.
    let editor = app_root().join("../../crates/pleochroma-editor");
    let worded = production_files(&editor, &[]).expect("the editor crate");
    shipped.extend(worded.iter().map(|file| {
        let text = file.text().expect("the source is UTF-8");
        SourceText::new(&file.path, text)
            .expect("a Rust source")
            .without_test_items(&[])
    }));
    for (part, expected) in [
        (concat!("The design is busy ", "right now"), 0),
        ("The material changed since this color was matched", 1),
        ("a name before saving it", 1),
    ] {
        assert_eq!(literal_count(&shipped, part), expected, "{part}");
    }
}

/// No sentence of the window sends the cutter to a control that does not exist.
#[test]
fn no_message_names_a_control_that_does_not_exist() {
    const ABSENT: [&str; 3] = [
        concat!("Refresh the ", "catalogue"),
        concat!("Reopen the ", "library"),
        concat!("The vault changed. Reopen the ", "metadata editor"),
    ];
    let found: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui"))
        .flat_map(|file| {
            file.without_test_items(&[])
                .literals()
                .into_iter()
                .filter(|literal| ABSENT.iter().any(|text| literal.text.contains(text)))
                .map(move |literal| format!("{}:{}", file.path(), literal.line))
        })
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// The retired words and typed stand-ins of `text`, a sentence of a library message.
fn retired_in_library_text(text: &str) -> Vec<&'static str> {
    const WORDS: [&str; 5] = ["catalogue", "catalog", "vault", "diagram", "diagrams"];
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .collect();
    let mut found: Vec<&'static str> = [" -- ", "(s)"]
        .into_iter()
        .filter(|form| text.contains(form))
        .collect();
    found.extend(WORDS.into_iter().filter(|word| words.contains(word)));
    found
}

/// The messages of the library say "library" and "design", and write no stand-in for a dash
/// or a plural.
#[test]
fn no_library_message_uses_a_retired_name() {
    let mut files = parts("src/gui/library/local/organize.rs");
    files.extend(
        [
            "src/bridge/library/client.rs",
            "src/gui/library/row_write.rs",
            "src/gui/library/remote.rs",
            "src/gui/render_jobs/controller/ownership.rs",
            "src/gui/render_jobs/controller/start.rs",
            "src/gui/vault_write.rs",
        ]
        .map(|path| source(path).without_test_items(&[])),
    );
    for file in files {
        let found: Vec<String> = file
            .literals()
            .into_iter()
            .filter(|literal| !retired_in_library_text(&literal.text).is_empty())
            .map(|literal| format!("{}:{}: {}", file.path(), literal.line, literal.text))
            .collect();
        assert_eq!(found, Vec::<String>::new());
    }

    assert_eq!(retired_in_library_text("The vault changed"), ["vault"]);
    assert_eq!(
        retired_in_library_text("2 design(s) -- Diagram"),
        [" -- ", "(s)", "diagram"]
    );
    assert_eq!(retired_in_library_text("SELECT id FROM diagram_details"), [] as [&str; 0]);
}

/// The list's line is a state that whoever lands a request states; nobody reads it to decide.
#[test]
fn no_code_reads_a_status_line_to_decide() {
    const LISTERS: [&str; 6] = [
        "src/gui/library/diagram_list.rs",
        "src/gui/library/local/helpers.rs",
        "src/gui/library/remote.rs",
        "src/gui/library/search/dispatch.rs",
        "src/gui/library/search/remote_search.rs",
        "src/gui/library/status.rs",
    ];
    let mut listers = Vec::new();
    for file in production_sources() {
        if !file.path().starts_with("src/gui/library") {
            continue;
        }
        let code = file.code();
        let status = file.path() == "src/gui/library/status.rs";
        for form in [
            "is_about_a_query",
            "StatusOwner::List",
            "status::get(",
            ".get_status_message()",
        ] {
            assert!(!code.contains(form), "{} holds {form}", file.path());
        }
        assert!(
            status || !code.contains(".get_list_status()"),
            "{} reads the list's line",
            file.path()
        );
        if code.contains("set_list(") {
            listers.push(file.path().to_owned());
        }
    }
    listers.sort();
    assert_eq!(listers, LISTERS);
}

/// Desktop and browser read a stored variant with the notes its text brings.
#[test]
fn the_variants_view_reads_a_variant_with_its_notes() {
    let app: String = ["actions", "comparing", "material", "store"]
        .iter()
        .map(|file| {
            flat(&source(&format!("src/gui/editor/variants/{file}.rs")).code_and_strings())
        })
        .collect();
    let web = [
        include_str!("../../../pleochroma-web/src/editor/variants/actions/open.rs"),
        include_str!("../../../pleochroma-web/src/editor/variants/compare.rs"),
    ]
    .concat();
    for text in [app.as_str(), web.as_str()] {
        assert!(!text.contains("stored_design("));
        assert!(text.contains("stored_design_with_notes("));
    }
}

/// The browser's Apply of an edited text follows the selected tier through the plan's map.
#[test]
fn the_browser_keeps_the_selected_tier_when_a_text_is_applied() {
    let text = include_str!("../../../pleochroma-web/src/editor/raw_text.rs");
    let file = SourceText::new("web/raw_text.rs", text).expect("a Rust source");
    let body = crate::settle::body(&file, "fn apply(").expect("the browser has fn apply");
    assert!(body.contains("apply_plan_mapped("), "{body}");
    assert!(body.contains("map_table_row("), "{body}");
    assert!(!body.contains("select_concave(&mut app, None)"), "{body}");
}

/// A lock fails only after a crash of its holder, so no text calls that library busy.
#[test]
fn no_text_calls_a_crashed_library_busy() {
    const SENTENCES: [&str; 2] = [
        concat!("The library is busy; ", "try again."),
        concat!("The library is ", "busy."),
    ];
    let holders: Vec<String> = sources("src", "rs")
        .iter()
        .filter(|file| {
            file.literals()
                .iter()
                .any(|literal| SENTENCES.contains(&literal.text.as_str()))
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert!(holders.is_empty(), "{holders:?}");
}

/// The literals of `file` outside its test items that repeat a sentence of the editor crate.
fn repeated_sentences(file: &SourceText) -> Vec<String> {
    file.without_test_items(&[])
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| {
            [WRITE_BUSY_TEXT, DRIVEN_ANGLE_HINT, "the original native design"]
                .contains(&text.as_str())
                || [
                    "the worker thread could not be created",
                    "L* {",
                    "Removed the relation",
                ]
                .iter()
                .any(|part| text.contains(part))
        })
        .collect()
}

/// The literals of `file` outside its test items that copy the removal sentence or the title
/// of the question before a removal, with their lines.
fn removal_copies(file: &SourceText) -> Vec<(String, usize)> {
    let title = concat!("Remove Anyway", "?");
    let sentence = concat!("Removed ", "{} (");
    file.without_test_items(&[])
        .literals()
        .into_iter()
        .filter(|literal| literal.text == title || literal.text.starts_with(sentence))
        .map(|literal| (file.path().to_owned(), literal.line))
        .collect()
}

/// The removal sentence and the question's title come from the editor crate.
#[test]
fn the_removal_texts_have_one_owner() {
    let found: Vec<_> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/"))
        .flat_map(removal_copies)
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let sample = |text: &str| SourceText::new("sample.rs", text).expect("a Rust sample");
    let copied = concat!(
        "fn f() { show_toast(ui, &format!(\"Removed ",
        "{} ({} facet{plural}), Undo\", a, b)); }"
    );
    assert_eq!(removal_copies(&sample(copied)).len(), 1);
    let titled = concat!("const T: &str = \"Remove Anyway", "?\";");
    assert_eq!(removal_copies(&sample(titled)).len(), 1);
    let button = "const B: &str = \"Remove Anyway\";";
    assert_eq!(removal_copies(&sample(button)), [] as [(String, usize); 0]);
}

/// Edit as Text, the relation rows and the Optimize results take their sentences from the
/// editor crate, and Edit as Text does not compare with the saved file on its own.
#[test]
fn the_shared_sentences_stand_in_no_app() {
    let mut files = sources("src/gui/editor/raw_text", "rs");
    files.extend(sources("src/gui/editor/relation_ui", "rs"));
    files.extend(
        [
            "src/gui/editor/optimize_solve.rs",
            "src/gui/editor/optimize_panel/results.rs",
            "../pleochroma-web/src/editor/raw_text.rs",
        ]
        .map(source),
    );
    files.retain(|file| !file.path().ends_with("tests.rs"));
    assert!(files.len() >= 6, "{}", files.len());
    for file in &files {
        assert_eq!(
            repeated_sentences(file),
            Vec::<String>::new(),
            "{}",
            file.path()
        );
    }
    for name in ["mod.rs", "comparing.rs"] {
        let code = source(&format!("src/gui/editor/raw_text/{name}"))
            .without_test_items(&[])
            .code();
        assert!(!code.contains("normalize_text"), "{name}");
        assert!(!code.contains("saved_design"), "{name}");
    }
    let sample = SourceText::new(
        "sample.rs",
        "const A: &str = \"the original native design\";",
    )
    .expect("a Rust file");
    assert_eq!(repeated_sentences(&sample).len(), 1);
}

/// Each request for the finished stone is refused with its own consequence, and no caller edits
/// the finished sentence.
#[test]
fn every_caller_names_what_it_refused() {
    let shipped = production_sources();
    let found = |form: &str| -> Vec<String> {
        shipped
            .iter()
            // The file that defines both only matches on them.
            .filter(|file| file.path() != "src/gui/editor/finished_stone.rs")
            .flat_map(|file| hits("refused", file, &[form]))
            .map(|hit| hit.path)
            .collect()
    };

    let exports = found("Refused::Export");
    let below = |folder: &str| exports.iter().filter(|path| path.starts_with(folder)).count();
    assert_eq!(below("src/gui/render/render_export/"), 1, "{exports:?}");
    assert_eq!(below("src/gui/tilt/video_export/direct.rs"), 1, "{exports:?}");
    assert_eq!(exports.len(), 2, "{exports:?}");

    let mut queued = found("Refused::AddToQueue");
    queued.sort();
    assert_eq!(
        queued,
        [
            "src/gui/render_jobs/capture_still.rs",
            "src/gui/render_jobs/check_set.rs",
            "src/gui/tilt/video_export/mod.rs",
        ]
    );

    // The definition and its two callers.
    let hover = found("unavailable(")
        .into_iter()
        .filter(|path| path == "src/gui/tilt/tilt_hover_preview.rs")
        .count();
    assert_eq!(hover, 3);

    for file in &shipped {
        let text: String = file.code_and_strings().split_whitespace().collect();
        assert!(!text.contains(".replacen(\"Nothingwas"), "{}", file.path());
        assert!(!text.contains("export_message"), "{}", file.path());
    }
}

/// The Variants view takes its sentences and its late-answer decisions from the editor crate.
mod variants_view {
    use pleochroma_cut_test_support::app_source::sources;
    use pleochroma_editor::variants::texts;
    use pleochroma_rules::SourceText;

    const SENTENCES: [&str; 14] = [
        texts::NO_DESIGN_TEXT,
        texts::WAIT_TEXT,
        texts::EDITOR_BUSY_TEXT,
        texts::STEP_GONE_TEXT,
        texts::STEP_CHANGED_TEXT,
        texts::FORM_DESIGN_CHANGED_TEXT,
        texts::VARIANT_GONE_TEXT,
        texts::RENAMED_TEXT,
        texts::NOTE_SAVED_TEXT,
        texts::NOTE_CLEARED_TEXT,
        texts::DELETED_TEXT,
        texts::STALE_COMPARE_TEXT,
        texts::OPEN_DESIGN_CHANGED_TEXT,
        texts::OPEN_DESIGN_EDITED_TEXT,
    ];

    const STARTS: [&str; 4] = [
        "Saved \"",
        "Opened \"",
        "The design is already the same",
        "Variant \"",
    ];

    /// The shipped files of the desktop's Variants view.
    fn view_files() -> Vec<SourceText> {
        sources("src/gui/editor/variants", "rs")
            .into_iter()
            .filter(|file| !file.path().contains("/tests"))
            .map(|file| file.without_test_items(&["ui-harness"]))
            .collect()
    }

    /// The literals of `file` that repeat a sentence of the crate.
    fn copies(file: &SourceText) -> Vec<String> {
        file.literals()
            .into_iter()
            .map(|literal| literal.text)
            .filter(|text| {
                SENTENCES.contains(&text.as_str())
                    || STARTS.iter().any(|start| text.starts_with(start))
            })
            .collect()
    }

    #[test]
    fn no_sentence_of_the_variants_view_is_written_twice() {
        let found: Vec<String> = view_files().iter().flat_map(copies).collect();
        assert_eq!(found, Vec::<String>::new());

        let sample = SourceText::new("sample.rs", "const A: &str = \"Saved the note.\";")
            .expect("a Rust source");
        assert_eq!(copies(&sample), vec!["Saved the note.".to_owned()]);
    }

    #[test]
    fn standing_is_judged_in_the_crate_only() {
        let web = [
            (
                "web/actions.rs",
                include_str!("../../../pleochroma-web/src/editor/variants/actions.rs"),
            ),
            (
                "web/actions/open.rs",
                include_str!("../../../pleochroma-web/src/editor/variants/actions/open.rs"),
            ),
            (
                "web/compare.rs",
                include_str!("../../../pleochroma-web/src/editor/variants/compare.rs"),
            ),
        ];
        let web = web
            .into_iter()
            .map(|(path, text)| SourceText::new(path, text).expect("a Rust source"));
        for file in view_files().into_iter().chain(web) {
            let code = file.code();
            for decision in ["Standing::", "current_answer(", "settle_late("] {
                assert!(!code.contains(decision), "{}: {decision}", file.path());
            }
        }
    }
}
