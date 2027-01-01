//! Rules about the components of `ui/components/`: which ink stands on which fill, what a
//! component may not know, and that no part is left without a user.

mod unused;

use pleochroma_cut_test_support::app_source::{parts, production_sources, source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText};

use crate::known::assert_known;

/// The rule name of the list of texts that spell a button in another way than the button does.
pub const BUTTON_LABEL: &str = "button_label";

const HEADER: &str = "ui/components/header.slint";
const CHIP: &str = "ui/components/material_chip.slint";
const TIERS_VIEW: &str = "ui/components/library_tiers_view.slint";
const IMPORT: &str = "ui/components/import_dialog.slint";
const GLOSSARY: &str = "ui/components/glossary_dialog.slint";

/// The ink for text and marks on an amber fill.
const AMBER_INK: &str = "Theme.text-on-amber";
/// The properties an ink is written to.
const INKS: [&str; 4] = ["color", "colorize", "ink", "background"];

/// `value` with every run of white space written as one space.
fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The condition under which `value` draws in the ink for amber.
fn amber_condition(value: &str) -> Option<&str> {
    let (condition, rest) = value.split_once(" ? ")?;
    rest.strip_prefix(AMBER_INK)?
        .trim_start()
        .starts_with(':')
        .then_some(condition)
}

/// What the nearest element around `id` whose fill depends on `condition` draws while it holds.
fn fill_under(tree: &SlintTree, id: usize, condition: &str) -> Option<String> {
    let start = format!("{condition} ? ");
    tree.ancestors(id).into_iter().find_map(|around| {
        tree.bindings(around)
            .into_iter()
            .filter(|binding| binding.name == "background")
            .find_map(|binding| {
                let value = one_line(&binding.value);
                let rest = value.strip_prefix(&start)?;
                Some(rest.split_once(':').map_or(rest, |(first, _)| first).to_owned())
            })
    })
}

/// The inks for amber that stand on a fill that is not amber, one line each.
fn wrong_inks(path: &str, tree: &SlintTree) -> Vec<String> {
    let mut found = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind.is_empty() {
            continue;
        }
        for binding in tree.bindings(id) {
            if !INKS.contains(&binding.name.as_str()) {
                continue;
            }
            let value = one_line(&binding.value);
            let Some(condition) = amber_condition(&value) else {
                continue;
            };
            if !fill_under(tree, id, condition).is_some_and(|fill| fill.contains("amber")) {
                found.push(format!("{path}:{} {condition}", binding.line));
            }
        }
    }
    found
}

#[test]
fn an_ink_belongs_to_the_fill_it_stands_on() {
    let button = |condition: &str, fill: &str, ink: &str| {
        let text = format!(
            "export component A inherits Rectangle {{ Rectangle {{ \
             background: {condition} ? {fill} : Theme.bg-input; \
             Text {{ color: {condition} ? {ink} : Theme.text-secondary; }} }} }}"
        );
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        wrong_inks("sample.slint", &SlintTree::new(&sample)).len()
    };
    assert_eq!(button("root.filters_open", "Theme.accent-cyan", AMBER_INK), 1);
    assert_eq!(
        button("root.filters_open", "Theme.accent-cyan", "Theme.text-on-accent"),
        0
    );
    assert_eq!(button("root.on", "Theme.accent-amber", AMBER_INK), 0);
    let bare = SourceText::new(
        "sample.slint",
        "export component A inherits Rectangle { Text { \
         color: root.on ? Theme.text-on-amber : Theme.text-secondary; } }",
    )
    .expect("a Slint sample");
    assert_eq!(
        wrong_inks("sample.slint", &SlintTree::new(&bare)).len(),
        1
    );

    let found: Vec<String> = sources("ui", "slint")
        .iter()
        .flat_map(|file| wrong_inks(file.path(), &SlintTree::new(file)))
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(!source(HEADER).text().contains("text-on-amber"));
}

/// Whether `literal` holds the words of `label` in another letter case. The "..." of a label is
/// not part of its words.
fn misspelt(literal: &str, label: &str) -> bool {
    let name = label.trim_end_matches("...");
    let lower = literal.to_ascii_lowercase();
    let wanted = name.to_ascii_lowercase();
    let word = |ch: Option<char>| ch.is_some_and(char::is_alphanumeric);
    lower.match_indices(&wanted).any(|(at, _)| {
        let end = at + wanted.len();
        !word(lower[..at].chars().next_back())
            && !word(lower[end..].chars().next())
            && &literal[at..end] != name
    })
}

/// Whether two hyphens stand in `literal` as a word of their own, where a dash is meant.
pub fn typed_dash(literal: &str) -> bool {
    literal.split_whitespace().any(|word| word == "--")
}

/// The buttons the texts name, each with the file that draws it.
const LABELS: [(&str, &str); 4] = [
    (CHIP, "Back to Design"),
    (TIERS_VIEW, "Back to My View"),
    (IMPORT, "Choose File..."),
    (IMPORT, "Choose Folder..."),
];

/// Whether an element of `path` draws `label` as its text.
fn draws_label(path: &str, label: &str) -> bool {
    let tree = SlintTree::new(&source(path));
    (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .any(|binding| {
            binding.name == "text" && binding.value.trim_matches(['"', ';', ' ']) == label
        })
}

/// Every text of the screen, and every comment of the files that draw the buttons, that spells
/// one of them in another way.
fn misspelt_places() -> Vec<Breach> {
    let mut found = Vec::new();
    for file in sources("ui", "slint") {
        let mut texts: Vec<(usize, String)> = file
            .literals()
            .into_iter()
            .map(|literal| (literal.line, literal.text))
            .collect();
        if file.path() == GLOSSARY || LABELS.iter().any(|&(path, _)| path == file.path()) {
            texts.extend(
                file.comments()
                    .into_iter()
                    .map(|comment| (comment.line, comment.text)),
            );
        }
        for (line, text) in texts {
            for (_, label) in LABELS {
                if misspelt(&text, label) {
                    found.push(Breach {
                        path: file.path().to_owned(),
                        line,
                        rule: BUTTON_LABEL,
                        text: text.clone(),
                        words: Vec::new(),
                    });
                }
            }
        }
    }
    found
}

#[test]
fn a_text_calls_a_button_by_its_label() {
    for (literal, label, expected) in [
        ("Press Back to design to return.", "Back to Design", true),
        ("Press Back to Design to return.", "Back to Design", false),
        ("BACK TO DESIGN", "Back to Design", true),
        ("you press Choose folder, because", "Choose Folder...", true),
        ("Choose folders", "Choose Folder...", false),
        ("", "Back to Design", false),
    ] {
        assert_eq!(misspelt(literal, label), expected, "{literal}");
    }
    for (literal, expected) in [
        ("a -- b", true),
        ("-- at the start", true),
        ("at the end --", true),
        ("started with --render can", false),
        ("a---b", false),
        ("", false),
    ] {
        assert_eq!(typed_dash(literal), expected, "{literal}");
    }

    for (path, label) in LABELS {
        assert!(draws_label(path, label), "{path} draws no \"{label}\"");
    }
    let dashed: Vec<_> = source(IMPORT)
        .literals()
        .into_iter()
        .filter(|literal| typed_dash(&literal.text))
        .map(|literal| (literal.line, literal.text))
        .collect();
    assert!(dashed.is_empty(), "{dashed:?}");
    assert_known(BUTTON_LABEL, &misspelt_places());
}

#[test]
fn the_corrected_texts_stand_word_for_word() {
    let texts = |path: &str| -> Vec<String> {
        source(path)
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect()
    };
    for (path, sentence) in [
        (
            CHIP,
            "Previewing another material: the picture, exports and tilt videos use it, but the design keeps its own material. Press Back to Design to return.",
        ),
        (
            CHIP,
            "The picture, exports and tilt videos use this preview material. Back to Design returns to the design's own material.",
        ),
        (
            GLOSSARY,
            "The words that the manual and the program use for cutting and for optics.",
        ),
        (
            IMPORT,
            "Pick a .psdd, .asc, .gem or .gcs file, or a folder of them. The import starts at once.",
        ),
        (
            IMPORT,
            "Also import the designs in the folders inside the one you pick. Set this before you press Choose Folder..., because the import starts as soon as you pick.",
        ),
    ] {
        assert!(
            texts(path).iter().any(|text| text == sentence),
            "{path}: {sentence}"
        );
    }
    assert!(!texts(GLOSSARY).iter().any(|text| text.contains("this manual")));
}

#[test]
fn the_import_dialog_is_closed_in_one_place() {
    let mut files = sources("ui", "slint");
    files.extend(production_sources());
    let mut closes = Vec::new();
    for file in &files {
        let code = file.code();
        for _ in code.matches("import_open = false") {
            closes.push(file.path().to_owned());
        }
        assert!(!code.contains("set_import_open(false)"), "{}", file.path());
    }
    assert_eq!(closes, ["ui/models/library.slint"]);
    let header = source(HEADER).code();
    assert!(header.contains("import_open = true"));
    assert!(!header.contains("import_result_text"));
}

/// The header mounts the filter panel and nothing of a dialog.
#[test]
fn the_header_mounts_one_popup() {
    let header = source(HEADER);
    let tree = SlintTree::new(&header);
    let panels = tree
        .blocks()
        .iter()
        .filter(|block| block.kind == "FilterPanel")
        .count();
    assert_eq!(panels, 1);
    let code = header.code();
    for gone in [
        "import_popup",
        "remote_popup",
        "remote_open",
        "remote_closed_serial",
        "use_remote_asked",
        "remote_open_requests",
        "ImportDialog",
        "RemoteWorkerDialog",
        "LineEdit",
    ] {
        assert!(!code.contains(gone), "{gone}");
    }
}

/// The line of a held library row names a run only by `EditorModel.busy_action`: the view has no
/// words of its own for one.
#[test]
fn the_view_knows_no_run_of_its_own() {
    let view = source(TIERS_VIEW).code_and_strings();
    for word in ["SweepModel", "action_name", "an action"] {
        assert!(!view.contains(word), "{word}");
    }
}

/// One component draws every search box, under one name for its clear button.
#[test]
fn there_is_one_search_box() {
    let old_name = concat!("\"Clear ", "Search\"");
    let importers: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| file.code_and_strings().contains("import { SearchInput }"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(importers, ["ui/components/search_box.slint"]);
    let mut files = sources("ui", "slint");
    files.extend(sources("src", "rs"));
    files.extend(sources("tests", "rs"));
    for file in &files {
        assert!(!file.code_and_strings().contains(old_name), "{}", file.path());
    }
    assert!(
        source(HEADER)
            .code_and_strings()
            .contains("outlined: GuideModel.highlight_target == \"library_search\"")
    );
    assert!(
        source("ui/components/search_box.slint")
            .code()
            .contains("border-width: root.outlined ? 2px : 1px")
    );
}

/// The bodies of the `edited` handlers of the search boxes of `path`, on one line each.
fn search_handlers(path: &str) -> Vec<String> {
    let tree = SlintTree::new(&source(path));
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| {
            block.handler
                && block.name == "edited"
                && block
                    .parent
                    .is_some_and(|parent| tree.blocks()[parent].kind == "SearchBox")
        })
        .map(|(id, _)| one_line(tree.text(id)))
        .collect()
}

/// A new search starts its list at the top, before the list is filled anew.
#[test]
fn the_box_resets_before_it_searches() {
    for (path, reset, call) in [
        (
            "ui/components/help_window.slint",
            "reader.results_to_top();",
            "HelpModel.search(text);",
        ),
        (
            GLOSSARY,
            "term_list.content-y = 0px;",
            "HelpModel.glossary_search(text);",
        ),
    ] {
        let handlers = search_handlers(path);
        assert_eq!(handlers.len(), 1, "{path}");
        let at = |part: &str| handlers[0].find(part).unwrap_or_else(|| panic!("{path}: {part}"));
        assert!(at(reset) < at(call), "{path}");
        let text = source(path).code_and_strings();
        for (from, _) in text.match_indices("HelpModel.search(") {
            let rest = &text[from..];
            assert!(
                rest.starts_with("HelpModel.search(\"\")") || rest.starts_with(call),
                "{path}"
            );
        }
    }
}

/// Which name the material has on screen is decided by `EditorModel.shown_material` alone.
#[test]
fn the_shown_material_is_decided_once() {
    let readers: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| {
            file.code()
                .replace('-', "_")
                .contains("body_color_readout")
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(readers, ["ui/models/editor.slint"]);
    let chip = source(CHIP).code();
    assert!(!chip.contains("render_color_targets_design"));
    assert_eq!(chip.matches("EditorModel.shown_material()").count(), 2);
}

/// The blocks of `tree` that use one of `kinds`.
fn uses_of(tree: &SlintTree, kinds: &[&str]) -> Vec<usize> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.component.is_none() && kinds.contains(&block.kind.as_str()))
        .map(|(id, _)| id)
        .collect()
}

/// The value bound to `name` in the block `id`, on one line and without its semicolon.
fn bound(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| one_line(binding.value.trim().trim_end_matches(';')))
}

/// The RI chip and the two menu entries of the Stone tab open a section, and say so.
#[test]
fn the_stone_tab_announces_its_two_sections() {
    let mut expandable = Vec::new();
    for part in parts("ui/components/parameters_panel/stone_tab.slint") {
        let tree = SlintTree::new(&part);
        for id in uses_of(&tree, &["StoneChipButton", "StoneMenuItem"]) {
            for gone in ["active", "on"] {
                assert_eq!(bound(&tree, id, gone), None, "{gone}");
            }
            let open = bound(&tree, id, "open");
            match bound(&tree, id, "expandable") {
                Some(value) => {
                    assert_eq!(value, "true");
                    let text = bound(&tree, id, "text").unwrap_or_default();
                    expandable.push((text, open.unwrap_or_default()));
                }
                None => assert_eq!(open, None),
            }
        }
    }
    assert_eq!(expandable.len(), 3, "{expandable:?}");
    let open_of = |start: &str| {
        expandable
            .iter()
            .find(|(text, _)| text.starts_with(start))
            .map_or_else(|| panic!("no {start}"), |(_, open)| open.clone())
    };
    assert!(open_of("\"RI \" +").contains("root.ri_open"));
    assert!(open_of("\"RI Override\"").contains("root.ri_open"));
    assert_eq!(open_of("\"Preview Color\""), "root.preview_color_open");
}

/// The three windows with a photo name it.
#[test]
fn every_photo_of_the_app_has_a_name() {
    let mut mounts = Vec::new();
    for file in sources("ui", "slint") {
        let tree = SlintTree::new(&file);
        for id in uses_of(&tree, &["PhotoCanvas"]) {
            mounts.push((file.path().to_owned(), bound(&tree, id, "label")));
        }
    }
    mounts.sort();
    let expected = [
        ("ui/locate_window.slint", "\"Photo, \" + root.view_title"),
        ("ui/rig_window.slint", "\"Photo, \" + root.view_title"),
        (
            concat!("ui/rough_", "col", "our", "_window.slint"),
            "\"Photo of the Chosen View\"",
        ),
    ]
    .map(|(path, label)| (path.to_owned(), Some(label.to_owned())));
    assert_eq!(mounts, expected);
}

/// The page keeps its own scroll position: nothing saves it, and only the jump to a heading and
/// the keys write it.
#[test]
fn the_window_keeps_no_reading_place_of_its_own() {
    let window = source("ui/components/help_window.slint").code();
    let reader = source("ui/components/help_reader.slint").code();
    let model = source("ui/models/help.slint").code();
    for text in [&window, &reader, &model] {
        for gone in [
            "page_y_chapter",
            "restore_page_y",
            "page_height_before",
            "try_restore_page_scroll",
            "in_search",
        ] {
            assert!(!text.contains(gone), "{gone}");
        }
    }
    assert!(!model.contains("page_y"));
    assert_eq!(reader.matches("page.content-y =").count(), 2);
    assert!(!window.contains("page.content-y ="));
}

/// A code block of the manual lines its columns up: its text takes the theme's fixed-width face,
/// which names a font for each system.
#[test]
fn a_code_block_is_set_in_the_themes_font() {
    let tree = SlintTree::new(&source("ui/components/help_reader.slint"));
    let block = (0..tree.blocks().len())
        .find(|&id| tree.condition(id).as_deref() == Some("root.block.kind == 4"))
        .expect("the code block");
    let faces: Vec<Option<String>> = tree
        .descendants(block)
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == "Text")
        .map(|id| bound(&tree, id, "font-family"))
        .collect();
    assert_eq!(faces, [Some("Theme.font-mono".to_owned())]);

    let theme = source("../../crates/pleochroma-ui-kit/ui/theme.slint").code_and_strings();
    let declared = theme
        .lines()
        .find(|line| line.contains("out property <string> font-mono:"))
        .expect("the theme's fixed-width face");
    for face in ["\"Consolas\"", "\"Menlo\"", "\"monospace\""] {
        assert!(declared.contains(face), "{face} is missing: {declared}");
    }
}

/// The files where an element around a `StyledText` speaks for it, each with the reason. None.
const SPOKEN_FOR: [(&str, &str); 0] = [];

/// The lines of the `StyledText` elements that a screen reader does not hear: Slint gives such
/// an element no role and no label of its own.
fn silent_texts(tree: &SlintTree) -> Vec<usize> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "StyledText")
        .filter(|&(id, _)| {
            let bindings = tree.bindings(id);
            ["accessible-role", "accessible-label"]
                .iter()
                .any(|&name| bindings.iter().all(|binding| binding.name != name))
        })
        .map(|(_, block)| block.line)
        .collect()
}

#[test]
fn no_styled_text_is_silent() {
    let sample = |element: &str| {
        let text = format!("component A inherits Rectangle {{ {element} }}");
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        silent_texts(&SlintTree::new(&sample))
    };
    assert_eq!(sample("StyledText { accessible-role: text; accessible-label: \"a\"; }"), [] as [usize; 0]);
    assert_eq!(sample("StyledText { accessible-role: text; }"), [1]);
    assert_eq!(sample("StyledText { }"), [1]);
    assert_eq!(sample("Text { }"), [] as [usize; 0]);

    let mut files = sources("ui", "slint");
    files.push(
        SourceText::new(
            "pleochroma-web/ui/components/glossary_dialog.slint",
            include_str!("../../../pleochroma-web/ui/components/glossary_dialog.slint"),
        )
        .expect("a Slint source"),
    );
    let silent: Vec<String> = files
        .iter()
        .filter(|file| !SPOKEN_FOR.iter().any(|&(path, _)| path == file.path()))
        .flat_map(|file| {
            silent_texts(&SlintTree::new(file))
                .into_iter()
                .map(|line| format!("{}:{line}", file.path()))
        })
        .collect();
    assert!(silent.is_empty(), "{}", silent.join("\n"));
    let rows = SourceText::new(
        "glossary.rs",
        include_str!("../../../pleochroma-web/src/app/glossary.rs"),
    )
    .expect("a Rust source");
    assert!(rows.code().contains("words: entry.plain"));
}

/// The glossary's row binds its entry directly: a row that moves in the model shows its new
/// term.
#[test]
fn a_glossary_row_holds_no_state() {
    let dialog = source(GLOSSARY);
    let code = dialog.code();
    let at = code
        .lines()
        .position(|line| line.contains("for entry in HelpModel.glossary_rows:"))
        .expect("the list of terms")
        + 1;
    let tree = SlintTree::new(&dialog);
    let row = tree
        .blocks()
        .iter()
        .position(|block| block.line == at && block.kind == "VerticalLayout")
        .expect("the row");
    let body = tree.text(row);
    assert!(!body.contains("property"), "{body}");
    assert!(!body.contains("changed "), "{body}");
    let texts: Vec<String> = tree
        .descendants(row)
        .into_iter()
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "text")
        .map(|binding| binding.value)
        .collect();
    assert_eq!(texts, ["entry.term", "entry.text"]);
    let head = code
        .lines()
        .position(|line| line.contains("export component GlossaryDialog"))
        .expect("the component");
    assert!(
        dialog
            .comments()
            .iter()
            .any(|comment| comment.line <= head
                && comment.text.contains("gui::help::glossary_dialog"))
    );
}

/// The sentences about a search stand once, in `HelpModel`.
#[test]
fn the_two_files_word_no_search_of_their_own() {
    let reader = "ui/components/help_reader.slint";
    for path in ["ui/components/help_window.slint", reader, GLOSSARY] {
        for literal in source(path).literals() {
            for words in ["matches", "match ", "could not be loaded", "Loading"] {
                assert!(!literal.text.contains(words), "{path}: {}", literal.text);
            }
        }
    }
    let reader = source(reader).code();
    let glossary = source(GLOSSARY).code();
    assert_eq!(reader.matches("HelpModel.search_line()").count(), 1);
    assert!(glossary.contains("HelpModel.glossary_count()"));
    assert!(glossary.contains("HelpModel.glossary_line()"));
}

/// The path that `to`, written in the file `from`, names.
pub fn imported_path(from: &str, to: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in to.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

/// A rail button is lit while its tab is open, so it is a toggle for a screen reader too.
#[test]
fn a_lit_rail_button_is_a_toggle() {
    let tree = SlintTree::new(&source("ui/components/design_panel.slint"));
    let lit: Vec<usize> = uses_of(&tree, &["IconButton"])
        .into_iter()
        .filter(|&id| bound(&tree, id, "lit").is_some())
        .collect();
    assert_eq!(lit.len(), 8);
    for id in lit {
        assert_eq!(bound(&tree, id, "checkable").as_deref(), Some("true"));
    }
}
