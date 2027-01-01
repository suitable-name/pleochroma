//! Names and sentences of the editor that the source tree must, or must not, hold.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SourceText, flat, unfinished_gcs_export};

/// Files of the shared crates whose comments are held to the girdle's name as the app's are.
const ALSO: [&str; 2] = [
    "crates/pleochroma-editor/src/cutting_mode/display.rs",
    "crates/pleochroma-cut-core/src/cutting_sheet/build.rs",
];

/// The comments of the two files that print the girdle's size call it the girdle width.
#[test]
fn the_two_files_say_girdle_width() {
    let old = concat!("girdle ", "diameter");
    for path in ALSO {
        let comments: Vec<String> = source(&format!("../../{path}"))
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        assert!(!comments.is_empty(), "{path}");
        let folded = flat(&comments.join(" ")).to_lowercase();
        assert!(!folded.contains(old), "{path}");
    }
}

/// No source, test, document or script of the app, and no file of the kit, calls the Gem Cut
/// Studio export unfinished.
#[test]
fn no_text_calls_the_gem_cut_studio_export_unfinished() {
    let breaches: Vec<String> = crate::app()
        .files
        .iter()
        .flat_map(|file| {
            file.text()
                .map_or_default(|text| unfinished_gcs_export(&file.path, text))
        })
        .map(|breach| format!("{}:{}: {}", breach.path, breach.line, breach.text))
        .collect();
    assert_eq!(breaches, [] as [String; 0]);
}

/// The names of the preview that the Retarget dialog does not have.
const RETARGET_PREVIEW_NAMES: [&str; 4] = [
    "preview_enabled",
    "discard_retarget_preview",
    "revert_ghost_to_live_design",
    "latest_anchors",
];

#[test]
fn the_retarget_dialog_has_no_preview_switch() {
    let mut found = Vec::new();
    for source in sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
    {
        let code = source.code();
        for name in RETARGET_PREVIEW_NAMES {
            if code.contains(name) {
                found.push(format!("{}: {name}", source.path()));
            }
        }
        if source
            .path()
            .starts_with("src/gui/editor/callbacks/retarget_actions/")
            && code.contains("submit_preview_replan(")
        {
            found.push(format!("{}: submit_preview_replan", source.path()));
        }
    }
    assert!(found.is_empty(), "{found:?}");
}

/// The preview of a candidate belongs to `stone_preview`: nothing of an older one stands in
/// the view folder or beside it, and a toggle that shows nothing ends the candidate's preview.
#[test]
fn the_view_folder_has_no_ghost_left() {
    let mut found = Vec::new();
    for file in sources("src/gui/editor/view", "rs") {
        if file.text().to_lowercase().contains("ghost") {
            found.push(format!("{}: ghost", file.path()));
        }
    }
    let gone = [
        "submit_design_ghost_preview",
        "apply_ghost_result",
        "draw_ghost",
        "cancel_ghost_preview",
    ];
    for file in sources("src", "rs") {
        for name in gone {
            if file.text().contains(name) {
                found.push(format!("{}: {name}", file.path()));
            }
        }
    }
    assert!(found.is_empty(), "{found:?}");

    // One arm takes all that shows nothing: Preview off, no result and no candidate.
    let file = source("src/gui/editor/callbacks/solve_actions/optimize_outcome.rs");
    let toggle = crate::settle::body(&file, "fn run_optimize_preview(").expect("the toggle");
    let (_, arm) = toggle
        .split_once("PreviewStep::End(reason) =>")
        .expect("one arm for a step that shows nothing");
    assert!(arm.contains("end(&ui, &PreviewOwner::OptimizeCandidate)"), "{arm}");
}

/// A callback of the tier actions and the control of the cutter that calls it.
struct TierControl {
    /// The call as it stands in the Slint code.
    call: &'static str,
    /// The Slint file that makes the call.
    slint: &'static str,
    /// A text drawn on the control, in the same file.
    drawn: &'static str,
    /// The Rust file of the tier actions that holds the function.
    rust: &'static str,
    /// The function whose doc comment names the Slint file.
    function: &'static str,
}

const TOOLBAR: &str = "ui/components/editor_tier_table/tier_table_toolbar.slint";
const FACETS: &str = "ui/components/editor_inspector/tier_facets_section.slint";
const REMAP_DIALOG: &str = "ui/components/editor_gear_remap_dialog.slint";

const TIER_CONTROLS: [TierControl; 10] = [
    TierControl {
        call: "EditorModel.adopt_all()",
        slint: TOOLBAR,
        drawn: "Adopt All",
        rust: "adopt.rs",
        function: "setup_adopt_all_callback",
    },
    TierControl {
        call: "EditorModel.adopt_selected()",
        slint: TOOLBAR,
        drawn: "Adopt Sel.",
        rust: "adopt.rs",
        function: "setup_adopt_selected_callback",
    },
    TierControl {
        call: "EditorModel.tier_mirror_indices(",
        slint: FACETS,
        drawn: "Mirror",
        rust: "facet_editing.rs",
        function: "setup_tier_mirror_indices_callback",
    },
    TierControl {
        call: "EditorModel.facet_remove(",
        slint: FACETS,
        drawn: "Mirror",
        rust: "facet_editing.rs",
        function: "setup_facet_remove_callback",
    },
    TierControl {
        call: "EditorModel.facet_toggle_detach(",
        slint: FACETS,
        drawn: "Mirror",
        rust: "facet_editing.rs",
        function: "setup_facet_toggle_detach_callback",
    },
    TierControl {
        call: "TierTableModel.add_facet(",
        slint: FACETS,
        drawn: "+ Add",
        rust: "facet_editing.rs",
        function: "add_facet",
    },
    TierControl {
        call: "TierTableModel.rotate_tier(",
        slint: FACETS,
        drawn: "Rotate Up",
        rust: "facet_editing.rs",
        function: "rotate_tier",
    },
    TierControl {
        call: "TierTableModel.rotate_tier(",
        slint: FACETS,
        drawn: "Rotate Down",
        rust: "facet_editing.rs",
        function: "rotate_tier",
    },
    TierControl {
        call: "EditorModel.gear_remap_confirm()",
        slint: REMAP_DIALOG,
        drawn: "Confirm Remap",
        rust: "gear_remap.rs",
        function: "setup_gear_remap_confirm_callback",
    },
    TierControl {
        call: "EditorModel.gear_remap_cancel()",
        slint: REMAP_DIALOG,
        drawn: "Cancel",
        rust: "gear_remap.rs",
        function: "setup_gear_remap_cancel_callback",
    },
];

/// One file of the tier actions.
fn tier_action(file: &str) -> SourceText {
    source(&format!("src/gui/editor/callbacks/tier_actions/{file}"))
}

/// The doc comment lines that stand right above `function` in `file`.
fn doc_of(file: &SourceText, function: &str) -> String {
    let lines: Vec<&str> = file.text().lines().collect();
    let declared = format!("fn {function}(");
    let at = lines
        .iter()
        .position(|line| line.contains(declared.as_str()))
        .expect("the function is declared");
    let mut doc: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("///"))
        .collect();
    doc.reverse();
    doc.join("\n")
}

#[test]
fn the_controls_named_in_the_tier_callbacks_are_drawn() {
    for control in &TIER_CONTROLS {
        let slint = source(control.slint);
        assert!(slint.code().contains(control.call), "{}", control.call);
        assert!(
            slint
                .literals()
                .iter()
                .any(|literal| literal.text == control.drawn),
            "{}: {}",
            control.slint,
            control.drawn
        );
        let doc = doc_of(&tier_action(control.rust), control.function);
        assert!(doc.contains(control.slint), "{}: {doc}", control.function);
    }

    for file in [
        "adopt.rs",
        "facet_editing.rs",
        "frosting.rs",
        "gear_remap.rs",
        "design_forms.rs",
    ] {
        let comments: Vec<String> = tier_action(file)
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        let comments = comments.join("\n");
        assert!(!comments.contains("editor_inspector.slint"), "{file}");
        assert!(!comments.contains("editor_tier_table.slint"), "{file}");
    }
    let highlight = doc_of(
        &tier_action("facet_editing.rs"),
        "setup_highlight_tooth_callback",
    );
    assert!(highlight.contains("run_click"), "{highlight}");
    let table = source("ui/components/editor_tier_table.slint").code();
    assert!(!table.contains("EditorModel.highlight_tooth("));
}

/// How often each file of the tier actions holds `needle` in its code, in path order.
fn tier_action_hits(needle: &str) -> Vec<(String, usize)> {
    let mut hits: Vec<(String, usize)> = sources("src/gui/editor/callbacks/tier_actions", "rs")
        .iter()
        .map(|file| {
            (
                file.path().to_owned(),
                file.code().matches(needle).count(),
            )
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    hits.sort();
    hits
}

/// One function shows a group of ticked tiers. The tooth tint of the Diagram's index wheel
/// shares the overlay's field and is no tier group.
#[test]
fn the_group_is_pushed_in_one_place() {
    let at = |file: &str| format!("src/gui/editor/callbacks/tier_actions/{file}");
    assert_eq!(
        tier_action_hits("refresh_row_marks("),
        [(at("selection.rs"), 1)]
    );
    assert_eq!(
        tier_action_hits("overlay.multi_selected ="),
        [(at("facet_editing.rs"), 1), (at("selection.rs"), 1)]
    );
}

/// The stage names of a Retarget search; the shared crate that owns the search owns them.
const STAGE_WORDS: [&str; 6] = [
    "Scoring the starting stone",
    "Trying angles",
    "Fine-tuning",
    "Scoring the results",
    "Choosing starting points",
    "Moving the rows together",
];

/// How many string literals of `source` hold one of [`STAGE_WORDS`].
fn stage_word_literals(source: &SourceText) -> usize {
    source
        .literals()
        .iter()
        .filter(|literal| STAGE_WORDS.iter().any(|words| literal.text.contains(words)))
        .count()
}

#[test]
fn the_words_of_a_search_stage_stand_in_the_shared_crate_alone() {
    let samples = [
        ("fn f() -> &'static str { \"Trying angles\" }", 1),
        ("// Trying angles\nfn f() {}", 0),
    ];
    for (text, expected) in samples {
        let source = SourceText::new("src/sample.rs", text).expect("a Rust file");
        assert_eq!(stage_word_literals(&source), expected, "{text}");
    }
    let breaches: Vec<String> = production_sources()
        .iter()
        .filter(|source| stage_word_literals(source) > 0)
        .map(|source| source.path().to_string())
        .collect();
    assert!(breaches.is_empty(), "{breaches:?}");
}

/// Every string literal of the Retarget callbacks, test items left out, with its file.
fn retarget_literals() -> Vec<(String, String)> {
    production_sources()
        .iter()
        .filter(|file| {
            file.path()
                .starts_with("src/gui/editor/callbacks/retarget_actions/")
        })
        .flat_map(|file| {
            let path = file.path().to_owned();
            file.literals()
                .into_iter()
                .map(move |literal| (path.clone(), literal.text))
        })
        .collect()
}

/// Whether `text` holds the word "option" or "options", in any case.
fn says_option(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .any(|word| word == "option" || word == "options")
}

#[test]
fn a_sentence_names_recompute_only_where_the_badge_is() {
    let named: Vec<_> = retarget_literals()
        .into_iter()
        .filter(|(_, text)| text.contains("Recompute"))
        .collect();
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(
        named[0].1,
        "The design changed after this change was worked out. Press Recompute to work it out again."
    );
}

#[test]
fn a_search_result_is_a_candidate() {
    let mut written = retarget_literals();
    for file in sources("ui/components/retarget_dialog", "slint") {
        written.extend(
            file.literals()
                .into_iter()
                .map(|literal| (file.path().to_owned(), literal.text)),
        );
    }
    let hits: Vec<_> = written
        .into_iter()
        .filter(|(_, text)| says_option(text))
        .collect();
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn comments_name_functions_that_exist() {
    let gone = ["editor_retarget_", "resolve_solved_then"];
    let mut hits = Vec::new();
    for file in sources("src/gui/editor/callbacks", "rs") {
        for comment in file.comments() {
            if gone.iter().any(|name| comment.text.contains(name)) {
                hits.push((file.path().to_owned(), comment.text));
            }
        }
    }
    assert!(hits.is_empty(), "{hits:?}");
}

/// The doc comments of a load and of the angle nudge name what the code calls.
#[test]
fn the_docs_of_a_load_name_functions_that_exist() {
    let gone = [
        "get_selected_entry_id",
        "solve policy",
        "straight from `db`",
        "apply_coalescing",
        "fetch_remote_design_source",
    ];
    let mut hits = Vec::new();
    for path in [
        "src/gui/editor/callbacks/tier_actions/lifecycle.rs",
        "src/gui/editor/callbacks/tier_actions/lifecycle/selection.rs",
        "src/gui/editor/callbacks/tier_actions/lifecycle/notes.rs",
        "src/gui/editor/callbacks/tier_actions/nudge.rs",
    ] {
        for comment in source(path).comments() {
            if gone.iter().any(|words| comment.text.contains(words)) {
                hits.push((path, comment.text));
            }
        }
    }
    assert!(hits.is_empty(), "{hits:?}");

    let code: Vec<String> = sources("src", "rs")
        .into_iter()
        .map(|file| file.code())
        .collect();
    for defined in ["fn nudge_angles", "fn read_local_design", "fn read_remote_entry"] {
        assert!(code.iter().any(|text| text.contains(defined)), "{defined}");
    }
    assert!(
        !code
            .iter()
            .any(|text| text.contains("design_names_material"))
    );
}

#[test]
fn the_two_tilt_buttons_say_what_they_do() {
    let texts: Vec<String> = source("ui/components/editor_command_bar/analysis_groups.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    for hint in [
        "Tilt Batch: work out the tilt curves of this saved design (brilliance, windowing and \
         extinction over the tilt) and keep them in the library, for its filters. Takes a few \
         seconds. See the glossary.",
        "Tilt Chart: open or close the chart of brilliance, windowing and extinction as the \
         stone tilts. It follows the open design, saved or not. See the glossary.",
    ] {
        assert_eq!(texts.iter().filter(|text| *text == hint).count(), 1, "{hint}");
    }
    for old in ["Tilt Chart shows the result", "the figures Tilt Batch works out"] {
        assert!(!texts.iter().any(|text| text.contains(old)), "{old}");
    }
}

/// How often `code` calls `to_f32`: its definition and longer names that end in it do not count.
fn calls_of_to_f32(code: &str) -> usize {
    code.match_indices("to_f32(")
        .filter(|&(at, _)| {
            let before = &code[..at];
            !before.ends_with("fn ")
                && !before.ends_with(|ch: char| ch == '_' || ch.is_alphanumeric())
        })
        .count()
}

/// Whether `code` holds `name` where no longer name goes on behind it.
fn holds_name(code: &str, name: &str) -> bool {
    code.match_indices(name)
        .any(|(at, _)| !code[at + name.len()..].starts_with(crate::name_character))
}

/// A typed number of the tier table and the Tier form reaches the edit as it was read.
#[test]
fn no_typed_number_is_narrowed_on_its_way() {
    let mut found = Vec::new();
    for file in sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
    {
        let code = file.code();
        for name in ["facet_add", "tier_rotate_indices", "invoke_facet_add"] {
            if holds_name(&code, name) {
                found.push(format!("{}: {name}", file.path()));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
    assert!(holds_name("model.facet_add(1)", "facet_add"));
    assert!(holds_name("ui.invoke_facet_add ()", "invoke_facet_add"));
    assert!(!holds_name("fn facet_added(a: u8)", "facet_add"));

    // `to_f32` serves the range check of the reader only.
    let model = source("src/gui/editor/tier_table_model.rs").without_test_items(&[]);
    let reader = crate::settle::body(&model, "fn read_number(").expect("read_number is there");
    assert_eq!(calls_of_to_f32(&reader), 1);
    assert_eq!(calls_of_to_f32(&model.code()), 1);
}

/// The desktop app has no copy of the shared sentences, and the browser words a refused
/// replacement as a variant's.
#[test]
fn one_refusal_text_serves_every_app() {
    let desktop = source("src/gui/editor/variants/actions.rs").code();
    assert!(!desktop.contains("fn refusal_text"));
    let browser = source("../pleochroma-web/src/editor/variants/actions/open.rs").code();
    assert!(browser.contains("ReplacementSource::Variant"));
}

/// Both apps tell the result of Optimize in the shared sentences.
#[test]
fn the_old_words_of_optimize_are_gone() {
    let gone = [
        "tier change(s)",
        "Optimize finished: ",
        "No net improvement",
        "anchor and Solve first",
    ];
    let files = sources("src", "rs")
        .into_iter()
        .chain(sources("ui", "slint"))
        .chain(sources("../pleochroma-web/src/editor/optimize", "rs"));
    let mut hits = Vec::new();
    for file in files {
        for literal in file.literals() {
            if gone.iter().any(|words| literal.text.contains(words)) {
                hits.push(format!("{}:{} {}", file.path(), literal.line, literal.text));
            }
        }
    }
    assert!(hits.is_empty(), "{hits:#?}");

    let browser = source("../pleochroma-web/src/editor/optimize/mod.rs").code();
    for call in ["run_message(", "applied_message("] {
        assert!(browser.contains(call), "{call}");
    }
}

/// The header lines, footnotes and index offset are one function's edit in both apps; no edit
/// that holds all three at once is left.
#[test]
fn both_apps_build_the_details_edit_in_one_place() {
    let gone = concat!("Set", "Meta");
    let hits: Vec<String> = [
        "src",
        "../pleochroma-web/src",
        "../../crates/pleochroma-cut-core/src",
        "../../crates/pleochroma-editor/src",
    ]
    .into_iter()
    .flat_map(|folder| sources(folder, "rs"))
    .filter(|file| file.code().contains(gone))
    .map(|file| file.path().to_owned())
    .collect();
    assert!(hits.is_empty(), "{hits:?}");

    let browser = source("../pleochroma-web/src/editor/settings/mod.rs").code();
    assert_eq!(browser.matches("details_edit(").count(), 1);
}

/// The Deep Solve run file tests its own functions: the sentences and the per-tier comparison
/// of the shared crate are tested there.
#[test]
fn the_run_file_tests_only_its_own_functions() {
    let code = source("src/gui/editor/deep_solve.rs").code();
    let found: Vec<_> = [
        "tier_mast_deltas(",
        "format_tier_mast_deltas(",
        "format_verification_targets(",
        "edited_since_load_caveat(",
    ]
    .into_iter()
    .filter(|word| code.contains(word))
    .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// The names about the preform that follow `lead` in `code` and end right before `(`.
fn preform_names(code: &str, lead: &str) -> BTreeSet<String> {
    code.split(lead)
        .skip(1)
        .filter_map(|rest| rest.split_once('('))
        .map(|(name, _)| name)
        .filter(|name| name.chars().all(|c| c == '_' || c.is_alphanumeric()))
        .filter(|name| name.contains("preform"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_callback_of_the_preform_tab_has_a_caller() {
    let model = source("ui/models/editor.slint").code();
    let declared = preform_names(&model, "callback ");
    let functions = preform_names(&model, "function ");
    let tab = source("ui/components/editor_inspector/preform_tab.slint").code();
    let called: BTreeSet<String> = preform_names(&tab, "EditorModel.")
        .difference(&functions)
        .cloned()
        .collect();
    assert_eq!(called, declared);
    assert!(declared.contains("commit_preform"), "{declared:?}");
}

/// The Preform tab has one callback: the sources, the routes and the harness rows name no other.
#[test]
fn the_routes_name_callbacks_that_exist() {
    let gone = [
        concat!("apply_", "preform("),
        concat!("invoke_apply_", "preform"),
        concat!("EditorModel.apply_", "preform"),
        concat!("apply_preform_", "y_offset"),
    ];
    let mut hits = Vec::new();
    for file in sources("src", "rs")
        .into_iter()
        .chain(sources("ui", "slint"))
        .chain(sources("tests", "rs"))
    {
        for name in gone {
            if file.text().contains(name) {
                hits.push(format!("{}: {name}", file.path()));
            }
        }
    }
    assert!(hits.is_empty(), "{hits:?}");

    // The route that widens the rough credits the tab's callback.
    let routes = source("src/harness_routes/solving/solve.rs").code_and_strings();
    assert!(routes.contains("op.credit(\"EditorModel.commit_preform\")"));
}

/// The one callback that took a width, a material index and a gravity is gone, comments
/// included.
#[test]
fn the_old_yield_form_is_gone() {
    let names = [
        concat!("apply_yield", "_inputs"),
        concat!("setup_apply_yield", "_inputs_callback"),
    ];
    let hits: Vec<String> = sources("src", "rs")
        .into_iter()
        .chain(sources("ui", "slint"))
        .chain(sources("tests", "rs"))
        .filter(|file| names.iter().any(|name| file.text().contains(name)))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(hits.is_empty(), "{hits:?}");

    let forms = source("src/gui/editor/callbacks/tier_actions/design_forms.rs");
    let words = concat!("yield ", "inputs");
    assert!(
        forms
            .comments()
            .iter()
            .all(|comment| !comment.text.contains(words))
    );
}
