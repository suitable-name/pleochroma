//! The value of a standard widget is never bound one way: such a binding ends at the first
//! keystroke, pick or drag, and the widget stops following the model. And the typed fields stand
//! only in the main window, which alone answers them.

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText, flat};

use super::{hits, known::assert_known};

const ONE_WAY_BINDING: &str = "one_way_binding";
const TYPED_FIELD_WINDOW: &str = "typed_field_window";

/// Folders of the windows besides the main one.
const OTHER_WINDOW_FOLDERS: &[&str] = &[
    "ui/components/color_pattern/",
    "ui/components/rough_planner/",
    concat!("ui/components/rough_", "col", "our", "/"),
    "ui/components/locate/",
    "ui/components/material_reference/",
];

/// The property that holds what a standard widget shows.
fn value_of(kind: &str) -> Option<&'static str> {
    match kind {
        "LineEdit" | "TextEdit" => Some("text"),
        "ComboBox" => Some("current-index"),
        "CheckBox" => Some("checked"),
        "Slider" | "SpinBox" => Some("value"),
        _ => None,
    }
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

/// Whether `code` assigns `target`, written as `id.property`.
fn assigns(code: &str, target: &str) -> bool {
    code.match_indices(target).any(|(at, _)| {
        let rest = code[at + target.len()..].trim_start();
        !code[..at].ends_with(name_character) && rest.starts_with('=') && !rest.starts_with("==")
    })
}

/// Whether a `changed` handler of the component around `element` writes `id.property`, which
/// keeps a widget of the file's own wrapper in step with its value.
fn written_back(tree: &SlintTree, element: usize, property: &str) -> bool {
    let id = &tree.blocks()[element].name;
    if id.is_empty() {
        return false;
    }
    let target = format!("{id}.{property}");
    let component = tree
        .ancestors(element)
        .into_iter()
        .find(|&outer| tree.blocks()[outer].component.is_some());
    let inside = component.map_or_else(
        || (0..tree.blocks().len()).collect(),
        |component| tree.descendants(component),
    );
    inside.into_iter().any(|block| {
        let handler = &tree.blocks()[block];
        handler.handler
            && handler.name.starts_with("changed ")
            && assigns(tree.text(block), &target)
    })
}

/// Every standard widget whose value is bound with `:` and never written back.
fn one_way(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    let lines: Vec<_> = source.text().lines().map(str::trim).collect();
    let mut found = Vec::new();
    for (element, block) in tree.blocks().iter().enumerate() {
        let Some(property) = value_of(&block.kind) else {
            continue;
        };
        for binding in tree.bindings(element) {
            if binding.name != property || binding.two_way || written_back(tree, element, property) {
                continue;
            }
            let line = lines.get(binding.line.saturating_sub(1)).copied().unwrap_or_default();
            found.push(Breach {
                path: source.path().to_owned(),
                line: binding.line,
                rule: ONE_WAY_BINDING,
                text: line.to_owned(),
                words: Vec::new(),
            });
        }
    }
    found
}

fn in_another_window(path: &str) -> bool {
    path.ends_with("_window.slint")
        || OTHER_WINDOW_FOLDERS.iter().any(|folder| path.starts_with(folder))
}

/// The typed fields of a file that belongs to another window than the main one.
fn typed_fields_of_another_window(source: &SourceText) -> Vec<Breach> {
    if !in_another_window(source.path()) {
        return Vec::new();
    }
    hits(TYPED_FIELD_WINDOW, source, &["TypedField {", "TypedText {"])
}

fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).expect("a Slint sample")
}

#[test]
fn no_control_is_bound_one_way() {
    let wrapper = |handler: &str| {
        format!(
            "component Wrapper inherits Rectangle {{\n in property <string> value;\n \
             edit := LineEdit {{ text: root.value; }}\n \
             changed value => {{ {handler} = root.value; }}\n}}"
        )
    };
    let samples: Vec<(String, usize)> = vec![
        ("LineEdit { text: Model.x; }".to_owned(), 1),
        ("TextEdit { text: Model.x; }".to_owned(), 1),
        ("ComboBox { current-index: Model.i; }".to_owned(), 1),
        ("CheckBox { checked: Model.b; }".to_owned(), 1),
        ("Slider { value: Model.v; }".to_owned(), 1),
        ("SpinBox { value: Model.v; }".to_owned(), 1),
        ("ComboBox { current_index: Model.i; }".to_owned(), 1),
        ("LineEdit { text <=> Model.x; }".to_owned(), 0),
        ("LineEdit { placeholder-text: \"x\"; }".to_owned(), 0),
        (wrapper("edit.text"), 0),
        (wrapper("other.text"), 1),
        ("// LineEdit { text: Model.x; }".to_owned(), 0),
        ("CheckBox { text: \"Mirror\"; checked <=> Model.m; }".to_owned(), 0),
        ("LineEdit { height: 20px; Rectangle { text: 1; } }".to_owned(), 0),
    ];
    for (text, expected) in samples {
        let source = sample("ui/sample.slint", &text);
        assert_eq!(one_way(&folded_tree(&source), &source).len(), expected, "{text}");
    }

    let breaches: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(|source| one_way(&folded_tree(source), source))
        .collect();
    assert_known(ONE_WAY_BINDING, &breaches);
}

/// Rust alone writes which rig a picker shows: the windows take it in, and no file binds it
/// both ways or assigns it.
#[test]
fn rust_alone_writes_the_rig_index() {
    for path in ["ui/rig_window.slint", "ui/locate_window.slint"] {
        let code = source(path).code();
        assert!(code.contains("in property <int> rig_index"), "{path}");
        assert!(!code.contains("in-out property <int> rig_index"), "{path}");
    }
    for file in sources("ui", "slint") {
        let code: String = file.code().split_whitespace().collect::<Vec<_>>().join(" ");
        for line in ["<=> root.rig_index", "rig_index <=>"] {
            assert!(!code.contains(line), "{}: {line}", file.path());
        }
        assert!(!assigns(&code, "root.rig_index"), "{}", file.path());
    }
}

/// Rust alone writes which surface pill is on: the pills only say that they were pressed.
#[test]
fn the_surface_pills_do_not_write_the_index() {
    let file = source(WIZARD_WINDOW);
    let code = flat(&file.code());
    assert!(code.contains("in property <int> surface_index"));
    assert!(!code.contains("in-out property <int> surface_index"));

    let step = source(concat!("ui/rough_", "col", "our", "_window/surfaces.slint"));
    let step_code = flat(&step.code());
    assert!(step_code.contains("in property <int> surface_index"));
    assert!(!step_code.contains("in-out property <int> surface_index"));
    let pills = SlintTree::new(&step);
    let handlers: Vec<String> = pills
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.handler && block.name == "clicked")
        .map(|(id, _)| flat(pills.text(id)))
        .filter(|text| text.contains("surface_selected("))
        .collect();
    assert_eq!(handlers.len(), 3, "{handlers:?}");
    for (index, handler) in handlers.iter().enumerate() {
        assert!(handler.contains(&format!("root.surface_selected({index});")), "{handler}");
        assert!(!assigns(handler, "root.surface_index"), "{handler}");
        assert!(!handler.contains("surface_index ="), "{handler}");
    }

    assert!(file.code_and_strings().contains(concat!(
        "import { ColourSurfacesStep } from \"rough_", "col", "our", "_window/surfaces.slint\";"
    )));
    let window = SlintTree::new(&file);
    let surfaces: Vec<_> = window
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "ColourSurfacesStep" && block.component.is_none())
        .map(|(id, _)| id)
        .collect();
    let [mounted] = surfaces.as_slice() else {
        panic!("one mounted Surfaces step: {surfaces:?}");
    };
    assert_eq!(window.condition(*mounted).as_deref(), Some("root.step == 4"));
    assert!(window.bindings(*mounted).into_iter().any(|binding| {
        binding.name == "surface-index" && binding.value == "root.surface_index" && !binding.two_way
    }));
    assert!(flat(window.text(*mounted))
        .contains("surface_selected(first) => { root.surface_selected(first); }"));
}

/// The Design sheet asks Rust for the stored printed figures and keeps no copy of one.
#[test]
fn the_sheet_keeps_no_copy_of_a_printed_figure() {
    let code = source("ui/components/editor_design_sheet.slint").code();
    let words = [
        concat!("a_", "vol"),
        concat!("a_", "lw"),
        concat!("a_", "cw"),
        concat!("a_", "pw"),
        concat!("a_", "hw"),
    ];
    for word in words {
        let count = code
            .split(|ch: char| !name_character(ch))
            .filter(|part| *part == word)
            .count();
        assert_eq!(count, 0, "{word}");
    }
}

#[test]
fn typed_fields_stay_in_the_main_window() {
    for (path, text, expected) in [
        ("ui/rig_window.slint", "TypedField { draft_id: \"x\"; }", 1),
        ("ui/components/parameters_panel/stone_tab.slint", "TypedField { draft_id: \"x\"; }", 0),
        ("ui/rig_window.slint", "// TypedField {", 0),
    ] {
        let found = typed_fields_of_another_window(&sample(path, text));
        assert_eq!(found.len(), expected, "{path}: {text}");
    }

    let found: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(typed_fields_of_another_window)
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// The shared rule reads the typed girdle width; the New Design dialog only shows its answer.
#[test]
fn no_dialog_converts_the_width_itself() {
    let dialog = source("ui/components/new_design_dialog.slint").folded();
    assert!(!dialog.contains("width-text.to-float()"));
    assert!(!dialog.contains("<= 200"));
}

/// The folder of the Rough Color wizard's Rust code.
const WIZARD_CODE: &str = concat!("src/gui/rough_", "col", "our", "/wizard");

/// The window of the Rough Color wizard.
const WIZARD_WINDOW: &str = concat!("ui/rough_", "col", "our", "_window.slint");

const NUMBER_PARSE: &str = "number_parse";

/// Only the settle rule, the push that keeps an unreadable text and the brush radius parse a
/// typed number, and only the view model reads the fields of the jobs.
#[test]
fn a_text_in_a_number_field_is_parsed_in_one_place() {
    let commented = sample("ui/sample.slint", "// parse_number(x)");
    assert_eq!(hits(NUMBER_PARSE, &commented, &["parse_number("]), [] as [pleochroma_rules::Breach; 0]);

    let parsers = ["typed.rs", "view_model/fields.rs", "actions.rs"];
    let getters = [
        "get_panel_setback_text",
        "get_panel_size_text",
        "get_roughness_text",
        "get_planned_text",
    ];
    for file in sources(WIZARD_CODE, "rs") {
        let path = file.path().to_owned();
        if path.ends_with("tests.rs") || path.contains("/tests/") || path.ends_with("test_fixtures.rs")
        {
            continue;
        }
        let code = file.without_test_items(&[]);
        if !parsers.iter().any(|name| path.ends_with(&format!("/wizard/{name}"))) {
            let found = hits(NUMBER_PARSE, &code, &["parse_number("]);
            assert!(found.is_empty(), "{found:?}");
        }
        if !path.ends_with("/wizard/view_model/fields.rs") {
            for getter in getters {
                assert!(!code.code().contains(getter), "{path}: {getter}");
            }
        }
    }
}

/// Whether `code` gives the text property `name` the empty text as its start.
fn starts_empty(code: &str, name: &str) -> bool {
    let flat: String = code.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.contains(&format!("property <string> {name}: \"\";"))
}

/// Rust fills these fields from its constants: the markup keeps no second copy of a start value.
#[test]
fn the_markup_keeps_no_start_value_of_these_fields() {
    assert!(!starts_empty("in-out property <string> a: \"3\";", "a"));
    assert!(starts_empty("in-out property <string> a: \"\";", "a"));
    for (path, names) in [
        (
            WIZARD_WINDOW,
            &[
                "panel_setback_text",
                "panel_size_text",
                "brush_radius_text",
                "edge_band_text",
                "roughness_text",
                "softness_text",
                "iterations_text",
                "planned_text",
            ][..],
        ),
        (
            "ui/rig_window.slint",
            &[
                "gen_distance",
                "gen_elevation",
                "gen_scale",
                "gen_width",
                "gen_height",
            ][..],
        ),
    ] {
        let code = source(path).code_and_strings();
        for name in names {
            assert!(starts_empty(&code, name), "{path}: {name}");
        }
    }
    let viewport = source("ui/models/viewport.slint").code_and_strings();
    assert!(viewport.contains("in property <[string]> material_options;"));
}

/// A cut field that holds a text that is no number is taken back at once, not after a wait.
#[test]
fn the_cut_editor_starts_no_timer() {
    for path in [
        "src/gui/rough_plan/editing.rs",
        "src/gui/rough_plan/editing/rows.rs",
    ] {
        let code = source(path).code();
        assert!(!code.contains("Timer"), "{path}");
        assert!(!code.contains("REVERT_DELAY"), "{path}");
    }
}
