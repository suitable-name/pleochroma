//! The browser says the one name of every thing.

mod common;

use common::{sources, web_app};
use pleochroma_editor::{
    commands::{recents::Recents, state::CommandState},
    guide::{GuideCatalog, InspectorTab, Platform},
};
use pleochroma_rules::{
    RETIRED, Retired, SlintTree, SourceText, flat, is_technical, retired_among,
};
use pleochroma_web_core::palette::{WEB_COMMANDS, web_rows};
use std::{collections::BTreeSet, fs, path::Path};

/// Names that are wrong in the browser although the shared table does not have them.
const ALSO: &[Retired] = &[
    Retired {
        old: "Tier list",
        say: "tier table",
    },
    Retired {
        old: "Tilt Curve",
        say: "Tilt Chart",
    },
    Retired {
        old: "Design Library",
        say: "Library",
    },
    Retired {
        old: "Design library",
        say: "Library",
    },
    Retired {
        old: "design library",
        say: "library",
    },
    Retired {
        old: "environment maps",
        say: "HDR map",
    },
    Retired {
        old: "Environment map",
        say: "HDR map",
    },
    Retired {
        old: "Environment maps",
        say: "HDR map",
    },
    Retired {
        old: "Environment Map",
        say: "HDR map",
    },
    Retired {
        old: "thumbnails",
        say: "preview images",
    },
    Retired {
        old: "Design Dock",
        say: "side panel",
    },
];

/// The palette table of the browser, as the findings name it.
const TABLE: &str = "crates/pleochroma-web-core/src/palette/table.rs";

/// Old names that are right where they stand: the file, the name and why.
const STAYS: &[(&str, &str, &str)] = &[
    (
        "README.md",
        "remote worker",
        "The sentence says what the browser version does not have.",
    ),
    (
        TABLE,
        "design library",
        "Words a cutter may type to find the command.",
    ),
];

/// The old names of both tables in `text`.
fn old_names(text: &str) -> Vec<&'static str> {
    retired_among(RETIRED, text)
        .into_iter()
        .chain(retired_among(ALSO, text))
        .map(|retired| retired.old)
        .collect()
}

/// The old names in the strings of the source `text` of the file `path`: comments, import
/// paths, test items and the identifiers of the table of technical strings are passed over.
fn found_in(path: &str, text: &str) -> Vec<&'static str> {
    let source = SourceText::new(path, text).unwrap_or_else(|| panic!("cannot read {path}"));
    source
        .without_test_items(&[])
        .literals()
        .iter()
        .filter(|literal| !literal.import && !is_technical(&literal.text))
        .flat_map(|literal| old_names_in_literal(path, &literal.text))
        .collect()
}

fn old_names_in_literal(path: &str, text: &str) -> Vec<&'static str> {
    let mut names = old_names(text);
    if path.starts_with("ui/")
        && text.contains("scale-reference")
        && !names.contains(&"scale-reference")
    {
        names.push("scale-reference");
    }
    let planner = path.starts_with("ui/planner/") || path.starts_with("src/planner/");
    if !planner && flat(text).contains("3D view") {
        names.push("3D view");
    }
    names
}

/// Every old name the browser shows, with its file, and the numbers of Slint and Rust files
/// that were read.
fn found(app: &Path) -> (Vec<(String, &'static str)>, usize, usize) {
    let slint = sources(app, "ui", "slint");
    let rust = sources(app, "src", "rs");
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/palette/table.rs");
    let table = fs::read_to_string(table).expect("the palette table");
    let mut hits = Vec::new();
    for (path, text) in slint.iter().chain(&rust) {
        hits.extend(
            found_in(path, text)
                .into_iter()
                .map(|old| (path.clone(), old)),
        );
    }
    hits.extend(
        found_in(TABLE, &table)
            .into_iter()
            .map(|old| (TABLE.to_owned(), old)),
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    hits.extend(
        old_names(&readme)
            .into_iter()
            .map(|old| ("README.md".to_owned(), old)),
    );
    (hits, slint.len(), rust.len())
}

/// The findings that `stays` does not cover, and the entries of `stays` without a finding.
fn problems(hits: &[(String, &str)], stays: &[(&str, &str, &str)]) -> Vec<String> {
    let covers = |entry: &(&str, &str, &str), hit: &(String, &str)| {
        entry.0 == hit.0 && entry.1 == hit.1
    };
    let open = hits
        .iter()
        .filter(|hit| !stays.iter().any(|entry| covers(entry, hit)))
        .map(|(path, old)| format!("{path}: {old:?}"));
    let stale = stays
        .iter()
        .filter(|entry| !hits.iter().any(|hit| covers(entry, hit)))
        .map(|(path, old, _)| format!("delete the entry: {path}: {old:?}"));
    open.chain(stale).collect()
}

/// Pins that no old name is in what the browser shows, and which strings count as shown.
#[test]
fn the_browser_says_the_one_name_of_every_thing() {
    for (path, text, expected) in [
        ("a.slint", r#"text: "Path Traced";"#, &["Path Traced"][..]),
        ("a.slint", "// Path Traced", &[][..]),
        (
            "a.slint",
            r#"import { X } from "Path Traced.slint";"#,
            &[][..],
        ),
        ("a.slint", r#"text: "Path-Traced";"#, &[][..]),
        ("a.rs", r#"let a = "the tier list";"#, &["tier list"][..]),
        (
            "ui/editor/a.slint",
            r#"hint: "See the 3D view.";"#,
            &["3D view"][..],
        ),
        ("ui/planner/a.slint", r#"hint: "See the 3D view.";"#, &[][..]),
        ("ui/editor/a.slint", "// scale-reference and 3D view", &[][..]),
    ] {
        assert_eq!(found_in(path, text), expected, "{text}");
    }
    let hit = |path: &str, old: &'static str| (path.to_owned(), old);
    let stays: &[(&str, &str, &str)] = &[("a.md", "Snapshot", "a sample")];
    assert_eq!(
        problems(&[hit("b.md", "Snapshot"), hit("a.md", "Snapshot")], stays),
        [r#"b.md: "Snapshot""#]
    );
    assert_eq!(problems(&[hit("a.md", "Snapshot")], stays), [] as [&str; 0]);
    assert_eq!(
        problems(&[], stays),
        [r#"delete the entry: a.md: "Snapshot""#]
    );

    let Some(app) = web_app() else {
        return;
    };
    let (hits, slint_files, rust_files) = found(&app);
    assert!(slint_files > 50, "only {slint_files} Slint files");
    assert!(rust_files > 100, "only {rust_files} Rust files");
    assert_eq!(problems(&hits, STAYS), [] as [String; 0]);
}

#[test]
fn the_browser_pin_hint_calls_the_pinned_mast_an_anchor() {
    let Some(app) = web_app() else {
        return;
    };
    let path = "ui/editor/tier_table_row.slint";
    let text = fs::read_to_string(app.join(path)).expect("the browser tier row");
    let hint = ") as an anchor at an exact scale value.";
    assert_eq!(text.matches(hint).count(), 1);
    assert_eq!(found_in(path, &text), [] as [&str; 0]);

    let old = text.replacen(
        hint,
        ") as a scale-reference anchor at an exact scale value.",
        1,
    );
    assert_eq!(found_in(path, &old), ["scale-reference"]);
}

/// A Slint file of the web app.
struct Slint {
    tree: SlintTree,
    literals: Vec<String>,
}

fn slint_of(path: &Path) -> Slint {
    let name = path.to_string_lossy().replace('\\', "/");
    let text = fs::read_to_string(path).unwrap_or_else(|error| panic!("{name}: {error}"));
    let source = SourceText::new(&name, &text).unwrap_or_else(|| panic!("cannot read {name}"));
    let literals = source
        .literals()
        .into_iter()
        .filter(|literal| !literal.import)
        .map(|literal| literal.text)
        .collect();
    Slint {
        tree: SlintTree::new(&source),
        literals,
    }
}

impl Slint {
    /// The value of the binding `name` of the block `id`, as written.
    fn binding(&self, id: usize, name: &str) -> Option<String> {
        self.tree
            .bindings(id)
            .into_iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value)
    }

    /// The elements of type `kind`, without the declarations of components.
    fn elements(&self, kind: &str) -> Vec<usize> {
        (0..self.tree.blocks().len())
            .filter(|&id| {
                let block = &self.tree.blocks()[id];
                block.kind == kind && block.component.is_none()
            })
            .collect()
    }

    /// The declaration of the component `name`.
    fn component(&self, name: &str) -> usize {
        (0..self.tree.blocks().len())
            .find(|&id| self.tree.blocks()[id].component.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no component {name}"))
    }

    /// The elements of type `kind` inside the block `id`.
    fn inside(&self, id: usize, kind: &str) -> Vec<usize> {
        self.tree
            .descendants(id)
            .into_iter()
            .filter(|&child| self.tree.blocks()[child].kind == kind)
            .collect()
    }

    /// The code of the handlers of the block `id` itself.
    fn handlers(&self, id: usize) -> String {
        self.tree
            .descendants(id)
            .into_iter()
            .filter(|&child| {
                let block = &self.tree.blocks()[child];
                block.handler && block.parent == Some(id)
            })
            .map(|child| flat(self.tree.code(child)))
            .collect()
    }
}

/// Pins that the comparison and the Render Settings spell the two renderers alike.
#[test]
fn the_comparison_names_the_renderers_like_the_render_settings() {
    let Some(app) = web_app() else {
        return;
    };
    let view = slint_of(&app.join("ui/components/compare_view.slint"));
    let pills = view.inside(view.component("RendererPills"), "ChoicePill");
    let labels: Vec<_> = pills
        .iter()
        .filter_map(|&id| view.binding(id, "label"))
        .collect();
    assert_eq!(
        labels,
        [r#""Solid""#, r#""Path-Traced""#, r#""Ray-Traced""#]
    );
    let hint = view.binding(pills[1], "hint").expect("the second hint");
    assert!(hint.contains("the Path-Traced renderer"), "{hint}");

    let panel = slint_of(&app.join("ui/components/render_settings_panel.slint"));
    let choices: Vec<_> = (0..panel.tree.blocks().len())
        .filter_map(|id| panel.binding(id, "labels"))
        .filter(|value| value.contains("Path-Traced"))
        .collect();
    assert_eq!(choices, [r#"["Path-Traced", "Ray-Traced"]"#]);
}

/// Pins that every row of the shortcut list stands under a heading that is drawn.
#[test]
fn every_shortcut_stands_under_a_heading_of_the_list() {
    let Some(app) = web_app() else {
        return;
    };
    let path = app.join("ui/components/shortcut_overlay.slint");
    let text = fs::read_to_string(path).expect("the shortcut list");
    let source = SourceText::new("shortcut_overlay.slint", &text).expect("a Slint source");
    let code = flat(&source.code_and_strings());
    let quoted = |after: &str| -> Vec<String> {
        code.split(after)
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .map(str::to_owned)
            .collect()
    };
    let groups = quoted("group: \"");
    let headings = quoted("ShortcutGroup { name: \"");
    let names = BTreeSet::from([
        "Anywhere",
        "The Tier Table",
        "Solid and Diagram Views",
        "Cutting Mode",
    ]);
    let set = |list: &[String]| -> BTreeSet<String> { list.iter().cloned().collect() };
    let wanted: BTreeSet<String> = names.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(set(&groups), wanted);
    assert_eq!(set(&headings), wanted);
    assert_eq!(headings.len(), names.len(), "a heading stands twice");
    let rows = groups.iter().filter(|group| *group == "The Tier Table");
    assert_eq!(rows.count(), 10);
}

/// The `text` of the pill of `file` that opens the tilt dialog.
fn tilt_button(file: &Slint) -> String {
    let found: Vec<_> = (0..file.tree.blocks().len())
        .filter(|&id| file.handlers(id).contains("TiltModel.toggle-dialog()"))
        .filter_map(|id| file.binding(id, "text"))
        .collect();
    let [label] = &found[..] else {
        panic!("one pill opens the tilt dialog, found {found:?}");
    };
    label.clone()
}

/// Pins one label for the tilt chart on the buttons, in the palette and as on the desktop.
#[test]
fn the_tilt_chart_has_one_label_everywhere() {
    let Some(app) = web_app() else {
        return;
    };
    for file in [
        "ui/views/render.slint",
        "ui/components/solid_toolbar.slint",
    ] {
        assert_eq!(
            tilt_button(&slint_of(&app.join(file))),
            r#""Tilt Chart""#,
            "{file}"
        );
    }
    let command = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "view.tilt_curve")
        .expect("the command");
    assert_eq!(command.title, "Tilt Chart");
    let (order, _) = web_rows("tilt curve", &Recents::default(), &CommandState::ready());
    assert!(
        order
            .iter()
            .any(|&index| WEB_COMMANDS[index].id == "view.tilt_curve")
    );
    let desktop = app.join("../pleochroma-cut/ui/components/gem_viewport/toolbar_actions.slint");
    let desktop = slint_of(&desktop);
    assert!(desktop.literals.iter().any(|text| text == "Tilt Chart"));
    let dialog = slint_of(&app.join("ui/components/tilt_dialog.slint"));
    assert!(dialog.literals.iter().any(|text| text == "Tilt Performance"));
}

/// Pins that the library button is spoken as it is drawn, and named so in menu and palette.
#[test]
fn the_library_button_is_spoken_as_it_is_drawn() {
    let Some(app) = web_app() else {
        return;
    };
    let header = slint_of(&app.join("ui/components/header.slint"));
    let button = header.component("LibraryButton");
    let spoken = header.binding(button, "accessible-label");
    assert_eq!(spoken.as_deref(), Some(r#""Library""#));
    let drawn: Vec<_> = header
        .inside(button, "Text")
        .into_iter()
        .filter_map(|id| header.binding(id, "text"))
        .collect();
    assert_eq!(drawn, [r#""Library""#]);

    let window = slint_of(&app.join("ui/app.slint"));
    let titles: Vec<_> = window
        .elements("MenuItem")
        .into_iter()
        .filter(|&id| window.handlers(id).contains("LibraryModel.open-library()"))
        .filter_map(|id| window.binding(id, "title"))
        .collect();
    assert_eq!(titles, [r#""Library... (Alt+L)""#]);

    let command = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "file.library")
        .expect("the command");
    assert_eq!(command.title, "Library...");
}

/// Pins one title for the `.gcs` export in the menu, the palette, the lesson and the User Guide.
#[test]
fn the_gcs_export_has_one_title_in_menu_palette_and_lessons() {
    let Some(app) = web_app() else {
        return;
    };
    let window = slint_of(&app.join("ui/app.slint"));
    let titles: Vec<_> = window
        .elements("MenuItem")
        .into_iter()
        .filter(|&id| window.handlers(id).contains("AppModel.save-gcs()"))
        .filter_map(|id| window.binding(id, "title"))
        .collect();
    assert_eq!(titles, [r#""Export .gcs""#]);

    let command = WEB_COMMANDS
        .iter()
        .find(|command| command.id == "file.export_gcs")
        .expect("the command");
    assert_eq!(command.title, "Export .gcs");

    let guides = GuideCatalog::new().guides_for(Platform::Web);
    let step = guides
        .iter()
        .find(|guide| guide.id == "output-export-gcs")
        .and_then(|guide| guide.steps.iter().find(|step| step.title == "Export it"))
        .expect("the export step");
    assert_eq!(
        step.actions.first().map(String::as_str),
        Some("Choose File > Export .gcs.")
    );

    let user_guide = slint_of(&app.join("ui/components/user_guide_dialog.slint"));
    assert!(
        user_guide
            .literals
            .iter()
            .any(|text| text.contains("Export .gcs, the Baseline menu"))
    );
}

/// Pins that each inspector pill has the name the lessons use for its tab, and the one tab
/// that no lesson names has the name of the cutting instructions.
#[test]
fn the_inspector_names_the_cutting_instructions() {
    let Some(app) = web_app() else {
        return;
    };
    let inspector = slint_of(&app.join("ui/editor/inspector.slint"));
    let mut numbers = Vec::new();
    for id in inspector.elements("TabPill") {
        let label = inspector.binding(id, "label").expect("a pill has a label");
        let handlers = inspector.handlers(id);
        let number: i32 = handlers
            .split_once("InspectorModel.tab = ")
            .and_then(|(_, rest)| rest.split(';').next())
            .and_then(|number| number.trim().parse().ok())
            .unwrap_or_else(|| panic!("{label} opens no tab: {handlers}"));
        let name = InspectorTab::from_index(number)
            .map_or("Cutting Instructions", InspectorTab::label);
        assert_eq!(label, format!("\"{name}\""), "tab {number}");
        numbers.push(number);
    }
    assert_eq!(numbers, [0, 1, 5, 2, 3, 4]);
    assert_eq!(InspectorTab::from_index(3), None);

    let tab = slint_of(&app.join("ui/editor/inspector_schedule.slint"));
    let heading: Vec<_> = tab
        .elements("SectionTitle")
        .into_iter()
        .filter_map(|id| tab.binding(id, "text"))
        .collect();
    assert_eq!(heading, [r#""Cutting Instructions""#]);
    let cutting = slint_of(&app.join("ui/editor/cutting_mode.slint"));
    let card: Vec<_> = cutting
        .inside(cutting.component("CmScheduleCard"), "Text")
        .into_iter()
        .filter_map(|id| cutting.binding(id, "text"))
        .collect();
    assert_eq!(card, [r#""Cutting Instructions""#]);
}

/// Pins the visible and the spoken name of the gravity field.
#[test]
fn the_gravity_field_is_named_as_on_the_desktop() {
    let Some(app) = web_app() else {
        return;
    };
    let web = slint_of(&app.join("ui/editor/inspector_preform.slint"));
    let name = "SG (carat estimate only)";
    let label: Vec<_> = web
        .elements("FieldLabel")
        .into_iter()
        .filter_map(|id| web.binding(id, "text"))
        .filter(|value| value.contains("SG"))
        .collect();
    assert_eq!(label, [format!("\"{name}\"")]);
    let spoken: Vec<_> = web
        .elements("LineEdit")
        .into_iter()
        .filter_map(|id| web.binding(id, "accessible-label"))
        .filter(|value| value.contains("SG"))
        .collect();
    assert_eq!(spoken, [format!("\"{name}\"")]);
    assert!(
        !web.literals
            .iter()
            .any(|text| text.contains("Specific Gravity Override"))
    );
    assert!(web.literals.iter().any(|text| text == "Specific Gravity Used: "));
    let desktop = app.join("../pleochroma-cut/ui/components/editor_inspector/preform_tab.slint");
    let desktop = slint_of(&desktop);
    for text in ["SG", "Specific Gravity Used"] {
        assert!(desktop.literals.iter().any(|literal| literal == text), "{text}");
    }
}
