//! The stage check of the tutorials: the window mirror holds what the check reads, the check runs
//! once per occasion, and no lesson or view number is written a second time.

use pleochroma_cut_test_support::app_source::{folded_tree, production_sources, source, sources};
use pleochroma_editor::guide::GuideCatalog;
use pleochroma_rules::{SlintTree, SourceText, flat};

use crate::{hits, settle::body};

const STAGE_NAV: &str = "src/gui/editor/guide/stage_nav.rs";
const PANEL: &str = "ui/components/guide_panel.slint";
const GUIDE_DIR: &str = "src/gui/editor/guide";

/// The text of the body of `fn shown(` in `code`, braces included.
fn shown_body(code: &str) -> &str {
    let at = code.find("fn shown(").expect("the window is read in shown()");
    let rest = &code[at..];
    let open = rest.find('{').expect("a body");
    let mut depth = 0_usize;
    for (offset, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &rest[open..=open + offset];
                }
            }
            _ => {}
        }
    }
    &rest[open..]
}

/// The names of the getters `get_x()` called in `body`, each once.
fn getters(body: &str) -> Vec<String> {
    let mut found: Vec<String> = body
        .match_indices("get_")
        .filter_map(|(at, prefix)| {
            let rest = &body[at + prefix.len()..];
            let end = rest.find(|ch: char| !ch.is_alphanumeric() && ch != '_')?;
            rest[end..]
                .starts_with("()")
                .then(|| rest[..end].to_owned())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The getters of `shown(` in the Rust text that the Slint binding does not mention.
fn missing(rust: &str, slint: &str) -> Vec<String> {
    getters(shown_body(rust))
        .into_iter()
        .filter(|name| {
            if name == "active_tab" {
                return !slint.contains("root.place");
            }
            let wanted = format!(".{name}");
            !slint.match_indices(&wanted).any(|(at, form)| {
                !slint[at + form.len()..]
                    .starts_with(|ch: char| ch.is_alphanumeric() || ch == '_')
            })
        })
        .collect()
}

/// The value of binding `name` in the first element of `tree` that `picks` accepts.
fn bound(
    tree: &SlintTree,
    picks: impl Fn(&SlintTree, usize) -> bool,
    name: &str,
) -> Option<String> {
    (0..tree.blocks().len())
        .filter(|&id| picks(tree, id))
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == name)
        .map(|binding| binding.value)
}

#[test]
fn the_window_mirror_holds_every_property_the_stage_check_reads() {
    let rust = source(STAGE_NAV).without_test_items(&[]).code();
    let panel = SlintTree::new(&source(PANEL));
    let mirror = bound(
        &panel,
        |tree, id| tree.blocks()[id].component.as_deref() == Some("GuideOverlayLayer"),
        "shown",
    )
    .expect("the overlay mirrors what the window shows");
    assert_eq!(missing(&rust, &mirror), Vec::<String>::new());
    assert!(getters(shown_body(&rust)).len() >= 9, "{mirror}");

    let app = SlintTree::new(&source("ui/app.slint"));
    let place = bound(
        &app,
        |tree, id| tree.blocks()[id].kind == "GuideOverlayLayer",
        "place",
    );
    assert_eq!(place.as_deref(), Some("root.active_tab"));

    let sample = "fn shown(ui: &M) -> S { S { a: m.get_new_flag(), b: m.get_open() } }";
    assert_eq!(missing(sample, "M.open"), ["new_flag"]);
    assert_eq!(missing(sample, "M.new_flag + M.open"), Vec::<String>::new());
    assert_eq!(missing(sample, "M.new_flags + M.open"), ["new_flag"]);
}

#[test]
fn the_stage_check_has_one_definition_and_three_calls() {
    let calls: usize = sources(GUIDE_DIR, "rs")
        .iter()
        .map(|file| {
            file.without_test_items(&[])
                .code()
                .matches("check_stage_alignment(")
                .count()
        })
        .sum();
    // Its definition, the step entered and the window changed, and the end of the click.
    assert_eq!(calls, 4);
}

/// The lesson of a remote design is read by the loader of local designs, not by one of its
/// own.
#[test]
fn a_lesson_has_one_way_from_a_record_to_its_design() {
    let code = source("src/gui/editor/guide/build_design.rs")
        .without_test_items(&[])
        .code();
    assert!(!code.contains("design_from_asc_text"));
    assert!(!code.contains("fetch_remote_design_source"));
    // Its definition and its two callers, the local and the remote one.
    assert_eq!(code.matches("target_of(").count(), 3);
}

/// The literals of `file` that are the id of a lesson or the title of one of its steps.
fn lesson_literals(file: &SourceText, catalog: &GuideCatalog) -> Vec<String> {
    file.literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| {
            catalog.all().iter().any(|guide| {
                guide.id == *text || guide.steps.iter().any(|step| step.title == *text)
            })
        })
        .collect()
}

#[test]
fn the_browser_module_names_no_lesson_but_the_tour() {
    let catalog = GuideCatalog::new();
    let browser = source("src/gui/editor/guide/browser.rs").without_test_items(&[]);
    assert_eq!(lesson_literals(&browser, &catalog), Vec::<String>::new());

    let sample = SourceText::new("a.rs", r#"const ID: &str = "optimizing-optimize";"#)
        .expect("a Rust source");
    assert_eq!(lesson_literals(&sample, &catalog), ["optimizing-optimize"]);
}

/// The search of the tutorial browser asks for a list at each keystroke, so it takes the
/// finished ids out of the settings and copies nothing else of them.
#[test]
fn the_tutorial_list_takes_no_snapshot_of_the_settings() {
    let browser = source("src/gui/editor/guide/browser.rs")
        .without_test_items(&[])
        .code();
    assert!(!browser.contains(".snapshot()"));
    assert_eq!(browser.matches(".read(").count(), 1);

    let persist = source("src/settings/persist.rs");
    let snapshot = body(&persist, "pub fn snapshot(").expect("the persister copies the file");
    let inside = snapshot
        .split_once('{')
        .and_then(|(_, rest)| rest.strip_suffix('}'))
        .expect("a body");
    assert_eq!(inside.trim(), "self.read(SettingsFile::clone)");
}

/// The text of every comment of `file`, on one line.
fn comment_text(file: &SourceText) -> String {
    let lines: Vec<String> = file
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

/// The phrases of `text` that say a tutorial opens a library design.
fn library_start_phrases(text: &str) -> Vec<&'static str> {
    [
        "a library one",
        "a library design, possibly",
        "Load Selected button",
    ]
    .into_iter()
    .filter(|phrase| text.contains(phrase))
    .collect()
}

#[test]
fn no_comment_says_that_a_tutorial_opens_a_library_design() {
    for path in [
        "src/gui/editor/guide/mod.rs",
        "src/gui/editor/guide/launch.rs",
        "ui/models/guide.slint",
        "ui/components/guide_panel.slint",
    ] {
        let text = comment_text(&source(path));
        assert_eq!(library_start_phrases(&text), Vec::<&str>::new(), "{path}");
    }
    let module = comment_text(&source("src/gui/editor/guide/mod.rs"));
    assert!(module.contains("(a new one, or the open one)"), "{module}");

    let sample = SourceText::new("a.rs", "// a new one, or a library\n// one\n").expect("a sample");
    assert_eq!(
        library_start_phrases(&comment_text(&sample)),
        ["a library one"]
    );
}

/// Whether `word` is a short id: a capital letter, then digits and dots. `F1` to `F12` are
/// keys.
fn is_short_id(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let rest = chars.as_str();
    let key = first == 'F' && rest.parse::<u8>().is_ok_and(|key| (1..=12).contains(&key));
    first.is_ascii_uppercase()
        && rest.starts_with(|ch: char| ch.is_ascii_digit())
        && rest.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
        && !key
}

/// What a comment text holds that only a board or the history of the code explains: a bracket
/// that opens with a short id, and words about an earlier state.
fn board_marks(text: &str) -> Vec<String> {
    let brackets = text
        .split('(')
        .skip(1)
        .filter_map(|rest| rest.split([' ', ',', ';', ':', ')']).next())
        .filter(|word| is_short_id(word))
        .map(|word| format!("({word}"));
    let lower = text.to_lowercase();
    let stories = ["the old test", "the new code", "the two new"]
        .into_iter()
        .filter(|phrase| lower.contains(phrase))
        .map(str::to_owned);
    brackets.chain(stories).collect()
}

#[test]
fn the_comments_of_the_guide_name_no_board() {
    let found: Vec<String> = [
        "src/gui/editor/finished_stone.rs",
        "src/gui/editor/finished_stone/ownership_tests.rs",
        "src/gui/editor/frame_landing.rs",
        "src/gui/editor/guide/perform.rs",
        "src/gui/editor/guide/perform/tests.rs",
        "src/gui/editor/guide/runtime.rs",
        "src/gui/editor/harness_dump.rs",
    ]
    .into_iter()
    .flat_map(|path| {
        board_marks(&comment_text(&source(path)))
            .into_iter()
            .map(move |mark| format!("{path}: {mark}"))
    })
    .collect();
    assert_eq!(found, Vec::<String>::new());

    assert_eq!(board_marks("the width (A3)."), ["(A3"]);
    assert_eq!(board_marks("Read-only (K1.3.1)."), ["(K1.3.1"]);
    assert_eq!(board_marks("The old test pinned"), ["the old test"]);
    for clean in ["step (1)", "press (F3)", "(see `x`)"] {
        assert_eq!(board_marks(clean), Vec::<String>::new(), "{clean}");
    }
}

#[test]
fn steps_variants_and_trials_are_numbered_once() {
    let forms = [
        "TRIALS_VIEW",
        "VARIANTS_VIEW",
        "DIAGRAM_VIEW_MODE",
        "SOLID_VIEW_MODE",
        "fn history_view_of",
        "fn apply_history_view",
    ];
    let breaches: Vec<_> = production_sources()
        .iter()
        .flat_map(|file| hits("VIEW_NUMBER", file, &forms))
        .collect();
    assert!(breaches.is_empty(), "{breaches:?}");

    let retired: Vec<String> = sources(GUIDE_DIR, "rs")
        .iter()
        .flat_map(|file| file.without_test_items(&[]).literals())
        .map(|literal| literal.text)
        .filter(|text| text.contains("Schedule inspector"))
        .collect();
    assert_eq!(retired, Vec::<String>::new());
}

#[test]
fn the_guide_card_is_lifted_over_preferences_and_the_material_editor() {
    let state = folded_tree(&source("ui/components/app/window_state.slint"));
    let value = |name: &str| {
        bound(
            &state,
            |tree, id| tree.blocks()[id].component.as_deref() == Some("WindowState"),
            name,
        )
        .unwrap_or_else(|| panic!("WindowState has no {name}"))
        .replace('_', "-")
    };
    for (name, parts) in [
        (
            "open-dialog",
            &[
                "PreferencesModel.dialog-open",
                "ViewportModel.material-editor-open",
            ][..],
        ),
        ("dialog-open", &["root.open-dialog"][..]),
        ("overlay-open", &["root.dialog-open"][..]),
        (
            "guide-lifted",
            &["root.overlay-open", "GuideModel.open", "640px"][..],
        ),
    ] {
        let binding = value(name);
        for part in parts {
            assert!(binding.contains(part), "{name} lacks {part}: {binding}");
        }
    }
}
