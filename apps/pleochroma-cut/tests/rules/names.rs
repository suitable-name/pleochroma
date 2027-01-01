use pleochroma_cut_test_support::app_source::{parts, production_sources, read, source, sources};
use pleochroma_rules::{
    Breach, ForbiddenName, SlintTree, SourceText, doc_block, flat, forbidden_names,
};
use std::path::Path;

mod colors;
mod computer_share;
mod editor;
mod job_screens;
mod lighting;
mod planner;
mod shared;
mod tilt;
mod widths;

/// The sentence over the Design place has one home, and the two texts that could never show
/// are gone.
#[test]
fn the_two_dead_texts_are_gone() {
    const NONE: &str = "No preview is available for the current selection.";
    let mut binary = Vec::new();
    let mut sentence = Vec::new();
    for file in sources("ui", "slint") {
        for literal in file.literals() {
            if literal.text == "Binary Content" {
                binary.push(file.path().to_owned());
            } else if literal.text == NONE {
                sentence.push(file.path().to_owned());
            }
        }
    }
    assert_eq!(binary, [] as [String; 0]);
    assert_eq!(sentence, ["ui/models/library.slint"]);

    let tree = SlintTree::new(&source("ui/components/app/workspace_pane.slint"));
    let messages: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "PreviewCover")
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "message")
        .map(|binding| binding.value)
        .collect();
    assert_eq!(messages, ["LibraryModel.detail_placeholder"]);
}

/// The Files & Downloads place speaks of a design, names no folder the cutter cannot find, and
/// leaves the lock of a lesson to the command table.
#[test]
fn the_files_place_speaks_of_designs_and_of_no_hidden_folder() {
    let file = source("ui/components/attachments_view.slint");
    let literals: Vec<String> = file
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    assert!(
        literals
            .iter()
            .any(|text| text == "No files or GemCAD data attached to this design")
    );
    let wrong: Vec<&String> = literals
        .iter()
        .filter(|text| {
            ["diagram", "./exports", "Design view"]
                .iter()
                .any(|word| text.contains(word))
        })
        .collect();
    assert_eq!(wrong, [] as [&String; 0]);
    assert!(!file.code().contains("allows_file_ops"));
}

/// The names the app has given up beside those of the whole workspace (`FORBIDDEN_NAMES`).
pub const NAMES: &[ForbiddenName] = &[
    ForbiddenName {
        form: concat!("min stone ", "width"),
        say: "min girdle width",
    },
    ForbiddenName {
        form: concat!("minimum stone ", "width"),
        say: "minimum girdle width",
    },
    ForbiddenName {
        form: concat!("planned stone ", "width"),
        say: "planned girdle width",
    },
    ForbiddenName {
        form: concat!("Save ", "Tier"),
        say: "the Tier form's commit",
    },
    ForbiddenName {
        form: concat!("Vol/W", "3"),
        say: "Vol/W³",
    },
];

/// Phrases that must not stand in the comments of a file: (file, phrase).
const GONE: &[(&str, &str)] = &[
    (
        "ui/components/editor_inspector/preform_tab.slint",
        "draws the last sensible size",
    ),
    (
        "ui/components/editor_inspector/wrap_note.slint",
        "pinned Save button",
    ),
];

/// Comments of the tier table that named a key, a window or a control wrongly: (file, phrase).
const GONE_ABOUT_TIERS: &[(&str, &str)] = &[
    ("ui/components/editor_tier_table.slint", "Ctrl+F focuses"),
    (
        "ui/components/editor_tier_table.slint",
        "scrolled into view by its own",
    ),
    (
        "ui/components/editor_tier_table/tier_table_toolbar.slint",
        "(Ctrl+F)",
    ),
    ("ui/components/editor_view.slint", "(Ctrl+F,"),
    ("ui/models/editor.slint", "Bumped by Ctrl+F"),
    ("ui/components/editor_status_strip.slint", "The Log's list"),
    (
        "ui/components/editor_tier_table/tier_row_actions.slint",
        "every item",
    ),
    (
        "ui/components/editor_tier_table/tier_row_actions.slint",
        "removed Tier 1",
    ),
    (
        "src/gui/editor/callbacks/tier_actions/tier_crud.rs",
        "Backspace",
    ),
    (
        "src/gui/editor/callbacks/tier_actions/tier_crud.rs",
        "\"x\" button",
    ),
];

/// Fails when a comment of `file` holds its `phrase` again.
fn assert_gone(table: &[(&str, &str)]) {
    for &(file, phrase) in table {
        let comments: Vec<_> = source(file)
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        assert!(!flat(&comments.join(" ")).contains(phrase), "{file}: {phrase}");
    }
}

#[test]
fn the_comments_say_what_the_preform_picture_and_the_warning_do() {
    assert_gone(GONE);
}

#[test]
fn the_comments_name_the_keys_and_the_window_as_they_are() {
    assert_gone(GONE_ABOUT_TIERS);
}

/// The comments of the start-up settings name the models that hold the values, and each mirror
/// function has its own doc.
#[test]
fn the_comments_name_the_models() {
    let settings = source("src/gui/startup_settings.rs");
    let comments = joined_comments(&settings);
    for phrase in [
        "MainWindow.c_axis_override_available",
        "MainWindow.lighting_presets",
        "hoisted onto",
        "nearest rung",
    ] {
        assert!(!comments.contains(phrase), "{phrase}");
    }
    for (item, start) in [
        ("fn apply_loaded_env_map_mirrors", "The HDR map's turn"),
        (
            "fn apply_loaded_ui_mirrors",
            "Shows every value of the settings file",
        ),
    ] {
        let doc = doc_block(settings.text(), item).expect("the function has a doc");
        assert!(doc.starts_with(start), "{item}: {doc}");
    }
    let close = source("src/gui/window_close.rs");
    assert!(!close.text().contains("joined_risk"));
}

/// The names the anchor card puts in quotes are names on the screen.
#[test]
fn the_anchor_card_names_the_segments_that_are_drawn() {
    let explained: std::collections::BTreeSet<String> =
        source("ui/components/anchor_explainer.slint")
            .literals()
            .iter()
            .flat_map(|literal| {
                literal
                    .text
                    .split('"')
                    .skip(1)
                    .step_by(2)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            // The solver's own words and the menu button, not controls.
            .filter(|name| !["mast", "this meets that", "..."].contains(&name.as_str()))
            .collect();
    let names: Vec<&str> = explained.iter().map(String::as_str).collect();
    assert_eq!(names, ["Add Anchor", "Center", "Scale"]);

    let drawn: Vec<String> = [
        "ui/components/editor_inspector/tier_form_tab.slint",
        "ui/components/editor_tier_table/tier_row_actions.slint",
    ]
    .into_iter()
    .flat_map(parts)
    .flat_map(|part| part.literals())
    .map(|literal| literal.text)
    .collect();
    for name in names {
        assert!(drawn.iter().any(|text| text == name), "{name} is not drawn");
    }
}

/// A sweep stores one table, when it lands, and no text speaks of a partial one.
#[test]
fn the_tilt_table_is_filed_by_the_landed_sweep_alone() {
    let worker = source("src/gui/tilt/tilt_profile/sweep_worker.rs");
    assert_eq!(worker.code().matches("store_measurements(").count(), 1);
    let partial: Vec<String> = source("src/gui/tilt/measurements.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| text.contains("partial sweep"))
        .collect();
    assert_eq!(partial, [] as [String; 0]);
}

#[test]
fn the_tier_form_commit_is_not_called_a_button() {
    let named = concat!("// until Save ", "Tier.");
    assert_eq!(forbidden_names("sample.slint", named, NAMES).len(), 1);
    let called = "EditorModel.save_tier(row);";
    assert_eq!(forbidden_names("sample.slint", called, NAMES), [] as [Breach; 0]);
}

/// The comments of `file` joined, so that a phrase broken over two lines is found.
fn joined_comments(file: &SourceText) -> String {
    let lines: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

/// The margins are read at the effective index, so no comment of the editor crate names a
/// lowest index outside the Material Reference, or a function that does not exist.
#[test]
fn no_doc_names_the_removed_index_function() {
    const REMOVED: &str = concat!("windowing_index", "_with");
    const LOWEST: &str = "lowest principal index";
    let sample = SourceText::new(
        "sample.rs",
        "// the lowest principal\n// index at the D line\nfn a() {}",
    )
    .expect("a Rust sample");
    assert!(joined_comments(&sample).contains(LOWEST));

    let mut found = Vec::new();
    for file in sources("../../crates/pleochroma-editor/src", "rs") {
        let text = joined_comments(&file);
        if text.contains(REMOVED) {
            found.push(format!("{}: {REMOVED}", file.path()));
        }
        if text.contains(LOWEST) && !file.path().contains("/material_reference/") {
            found.push(format!("{}: {LOWEST}", file.path()));
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// The figure is written as on the controls; an identifier such as `vol_w3` is no name of it.
#[test]
fn the_figure_has_one_spelling() {
    let commented = concat!("// Vol/W", "3");
    assert_eq!(forbidden_names("sample.slint", commented, NAMES).len(), 1);
    for (path, text) in [
        ("sample.slint", "// Vol/W\u{b3}"),
        ("sample.rs", "let vol_w3 = 1.0;"),
    ] {
        assert!(forbidden_names(path, text, NAMES).is_empty(), "{text}");
    }
}

/// The comment lines of `file` that name a loader only the tests have.
fn test_only_loaders(file: &SourceText) -> Vec<(String, usize, String)> {
    const LOADERS: [&str; 2] = [
        concat!("load_with", "_outcome"),
        concat!("load_or", "_default"),
    ];
    file.comments()
        .into_iter()
        .filter(|comment| LOADERS.iter().any(|name| comment.text.contains(name)))
        .map(|comment| (file.path().to_owned(), comment.line, comment.text))
        .collect()
}

#[test]
fn no_shipped_comment_names_a_test_only_loader() {
    let commented = concat!("/// Called by `load_with", "_outcome`.\nfn a() {}");
    let sample = SourceText::new("sample.rs", commented).expect("a Rust sample");
    assert_eq!(test_only_loaders(&sample).len(), 1);
    let called = concat!("fn a() { load_or", "_default(); }");
    let sample = SourceText::new("sample.rs", called).expect("a Rust sample");
    assert_eq!(test_only_loaders(&sample), [] as [(String, usize, String); 0]);

    let found: Vec<_> = production_sources()
        .iter()
        .flat_map(test_only_loaders)
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// "lane" is a word of the code; the cutter sees pictures.
#[test]
fn no_preview_text_speaks_of_lanes() {
    let speaks = |text: &str| text.contains("lane") || text.contains("Legacy");
    assert!(speaks("2 lane(s) busy"));

    let file = source("ui/components/preview_batch_dialog.slint");
    let literals: Vec<String> = file
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| speaks(text))
        .collect();
    assert_eq!(literals, [] as [String; 0]);
    let comments: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .filter(|text| text.contains("Legacy"))
        .collect();
    assert_eq!(comments, [] as [String; 0]);
}

/// Whether `text` words the end of a batch itself. The hints of the Cancel buttons say what
/// stays, not how a batch ended.
fn fixes_an_end(text: &str) -> bool {
    text.contains("finished")
        && !text.starts_with("Stop computing")
        && !text.starts_with("Stop generating")
}

/// Each batch dialog takes the words of its end from Rust, which puts a dialog on its last step
/// in one function.
#[test]
fn the_batch_headings_come_from_rust() {
    let fixed: Vec<_> = [
        "ui/components/preview_batch_dialog.slint",
        "ui/components/tilt_batch_dialog.slint",
        "ui/components/ri_range_batch_dialog.slint",
    ]
    .into_iter()
    .map(source)
    .flat_map(|file| {
        file.literals()
            .into_iter()
            .filter(|literal| fixes_an_end(&literal.text))
            .map(|literal| (file.path().to_owned(), literal.line, literal.text))
            .collect::<Vec<_>>()
    })
    .collect();
    assert!(fixed.is_empty(), "{fixed:?}");

    let batches: [(&[&str], &str); 3] = [
        (
            &[
                "src/gui/batch/preview/wiring.rs",
                "src/gui/batch/preview/wiring/ending.rs",
            ],
            "set_preview_done(true)",
        ),
        (&["src/gui/batch/tilt/wiring.rs"], "set_tilt_done(true)"),
        (&["src/gui/batch/ri_range/wiring.rs"], "set_done(true)"),
    ];
    for (files, call) in batches {
        let code: String = files
            .iter()
            .map(|&file| source(file).code())
            .collect();
        assert_eq!(code.matches(call).count(), 1, "{call}");
        let body = code
            .split_once("fn end_dialog(")
            .and_then(|(_, rest)| rest.split_once("\n}"))
            .map(|(body, _)| body);
        assert!(body.is_some_and(|body| body.contains(call)), "{call}");
    }

    let single = source("src/gui/editor/callbacks/solve_actions/batch_tilt.rs");
    assert!(!single.code().contains("set_tilt_done(true)"));
}

/// Whether `text` uses the code's word for the rays of Anti-Aliasing.
fn speaks_of_taps(text: &str) -> bool {
    let text = text.to_lowercase();
    ["fixed tap", "taps per pixel", "the taps", "anti-aliasing tap", "aa tap"]
        .iter()
        .any(|form| text.contains(form))
}

#[test]
fn no_text_on_screen_speaks_of_fixed_taps() {
    for hit in [
        "Trace 8 fixed taps per pixel.",
        "(follow the taps):",
        "Eight anti-aliasing taps.",
        "Raise the AA taps.",
    ] {
        assert!(speaks_of_taps(hit), "{hit}");
    }
    for clean in [
        "Tap the picture",
        "8 rays at fixed places in every pixel.",
    ] {
        assert!(!speaks_of_taps(clean), "{clean}");
    }

    let literals: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(|file| {
            file.literals()
                .into_iter()
                .map(|literal| (file.path().to_owned(), literal.line, literal.text))
                .collect::<Vec<_>>()
        })
        .collect();
    let found: Vec<_> = literals
        .iter()
        .filter(|(_, _, text)| speaks_of_taps(text))
        .collect();
    assert!(found.is_empty(), "{found:?}");

    let sentences: Vec<_> = literals
        .iter()
        .filter(|(_, _, text)| text.contains(" rays at fixed places"))
        .map(|(path, _, _)| path.as_str())
        .collect();
    assert_eq!(sentences, ["ui/models/settings.slint"]);

    for folder in ["../pleochroma-web/ui", "../pleochroma-mobile-android/ui"] {
        for file in sources(folder, "slint") {
            for literal in file.literals() {
                assert!(
                    !speaks_of_taps(&literal.text),
                    "{}:{}: {}",
                    file.path(), literal.line, literal.text,
                );
            }
        }
    }

    let readme = read("../pleochroma-web/README.md");
    assert!(!speaks_of_taps(&flat(&readme)), "browser README");
    let manual: Vec<_> = crate::app()
        .files
        .iter()
        .filter(|file| {
            file.path.starts_with("docs/manual/")
                && Path::new(&file.path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        })
        .collect();
    assert!(!manual.is_empty(), "the desktop manual is included in the scan");
    for file in manual {
        let text = std::str::from_utf8(&file.bytes)
            .unwrap_or_else(|error| panic!("{}: {error}", file.path));
        assert!(!speaks_of_taps(&flat(text)), "{}", file.path);
    }
}

#[test]
fn the_preview_backdrop_has_one_name() {
    let old_name = concat!("Thumbnail ", "Backdrop");
    let found: Vec<_> = sources("src", "rs").into_iter()
        .chain(sources("tests", "rs"))
        .chain(sources("ui", "slint"))
        .filter(|file| file.text().contains(old_name))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(found.is_empty(), "{found:?}");
    let card = source("ui/components/parameters_panel/render_output_tab.slint");
    assert!(card.literals().iter().any(|literal| literal.text == "Preview Backdrop"));
}

/// The names a private copy of an inspector tab's number went by.
const TAB_NUMBERS: [&str; 4] = ["OPTIMIZE_TAB", "HISTORY_TAB", "PREFORM_TAB", "TIER_TAB"];

/// Whether a line of code declares its own number for an inspector tab.
fn numbers_a_tab(line: &str) -> bool {
    TAB_NUMBERS
        .iter()
        .any(|name| line.contains(&format!("const {name}: i32")))
}

#[test]
fn inspector_tabs_are_numbered_in_one_place() {
    assert!(numbers_a_tab("const OPTIMIZE_TAB: i32 = 2;"));
    assert!(!numbers_a_tab("pub const OPTIMIZE_TAB: &str = \"a-page\";"));

    let numbered: Vec<_> = sources("src", "rs")
        .iter()
        .filter(|file| file.code().lines().any(numbers_a_tab))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(numbered.is_empty(), "{numbered:?}");

    let retired = [
        "SCHEDULE_TAB",
        "schedule-tab",
        "Schedule tab",
        "leave_hidden_tab",
    ];
    let left: Vec<_> = crate::app()
        .files
        .iter()
        .filter(|file| {
            ["src/", "ui/", "docs/manual/"]
                .iter()
                .any(|dir| file.path.starts_with(dir))
        })
        .filter(|file| {
            let text = String::from_utf8_lossy(&file.bytes);
            retired.iter().any(|word| text.contains(word))
        })
        .map(|file| file.path.clone())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// The literals of `file` that take for granted which side of a comparison is which.
fn sides_taken_for_granted(file: &SourceText) -> Vec<String> {
    file.literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| {
            let text = text.to_ascii_lowercase();
            ["current design", "changed one", "changed design"]
                .iter()
                .any(|said| text.contains(said))
        })
        .collect()
}

#[test]
fn no_text_of_the_comparison_assumes_which_side_is_current() {
    let sample = SourceText::new("sample.slint", "text: \"Left of it is the Current Design.\";")
        .expect("a Slint sample");
    assert_eq!(sides_taken_for_granted(&sample).len(), 1);

    for path in [
        "ui/components/compare_view.slint",
        "../../apps/pleochroma-web/ui/components/compare_view.slint",
    ] {
        let file = source(path);
        let found = sides_taken_for_granted(&file);
        assert!(found.is_empty(), "{path}: {found:?}");
        let code = file.code_and_strings();
        assert!(code.contains("property <string> sides:"), "{path}");
        assert!(
            code.contains(r#"@markdown("Drag the divider to compare. \{root.sides}")"#),
            "{path}"
        );
    }
}

#[test]
fn the_comparison_names_the_renderers_like_the_toolbar() {
    let tree = SlintTree::new(&source("ui/components/compare_view.slint"));
    let blocks = tree.blocks();
    let component = |name: &str| {
        blocks
            .iter()
            .position(|block| block.component.as_deref() == Some(name))
            .expect("the component is there")
    };
    let labels: Vec<String> = tree
        .descendants(component("RendererPills"))
        .into_iter()
        .filter(|&id| blocks[id].kind == "ChoicePill")
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "label")
        .map(|binding| binding.value)
        .collect();
    assert_eq!(labels, ["\"Solid\"", "\"Path-Traced\"", "\"Ray-Traced\""]);

    let toolbar = source("ui/components/solid_viewport/toolbar.slint").literals();
    for name in ["Path-Traced", "Ray-Traced"] {
        assert!(toolbar.iter().any(|literal| literal.text == name), "{name}");
    }

    let tip_bound = (0..blocks.len())
        .filter(|&id| blocks[id].kind == "ChoicePill")
        .flat_map(|id| tree.bindings(id))
        .any(|binding| binding.name == "tip");
    assert!(!tip_bound, "a pill binds tip");
    assert!(!tree.text(component("ChoicePill")).contains("<string> tip"));
}

/// The name of the HDR map comes from its path, never from the status line.
#[test]
fn no_code_reads_a_status_sentence() {
    let shipped = production_sources();
    let components = sources("ui", "slint");
    for file in shipped.iter().chain(components.iter()) {
        let code = file.code();
        for word in [
            "env_map_name_from_status",
            "env_map_status_changed",
            "env_map_status_text",
        ] {
            assert!(!code.contains(word), "{}: {word}", file.path());
        }
    }
    let comments = source("src/gui/render/design_lighting/deferred.rs").comments();
    assert!(
        comments
            .into_iter()
            .all(|comment| !comment.text.contains("parenthes"))
    );
}

