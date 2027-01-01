//! What the browser's hand-drawn controls must have, read from their Slint sources.

mod common;
mod settle_step;

use common::{sources, web_app};
use pleochroma_rules::{MouseOnly, SlintTree, SourceText, flat, mouse_only, squeezed};

/// The Slint source `ui/<file>` of the web app: no comments, `-` in names.
fn slint_source(file: &str) -> SourceText {
    let app = web_app().expect("the web app");
    let wanted = format!("ui/{file}");
    let (path, text) = sources(&app, "ui", "slint")
        .into_iter()
        .find(|(path, _)| *path == wanted)
        .unwrap_or_else(|| panic!("no file {file}"));
    let source = SourceText::new(&path, &text).expect("a Slint file");
    SourceText::new(&path, &source.folded()).expect("a Slint file")
}

/// The code of component `name` in `ui/<file>`: no comments, `-` in names, one space between
/// words.
fn component(file: &str, name: &str) -> String {
    let tree = SlintTree::new(&slint_source(file));
    let id = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no component {name} in {file}"));
    flat(tree.text(id))
}

/// The code of the whole of `ui/<file>`, as [`component`] gives it.
fn whole_file(file: &str) -> String {
    flat(&slint_source(file).code_and_strings())
}

/// The web app's Rust source `file` (relative to the app).
fn rust_source(file: &str) -> SourceText {
    let app = web_app().expect("the web app");
    let (path, text) = sources(&app, "src", "rs")
        .into_iter()
        .find(|(path, _)| path == file)
        .unwrap_or_else(|| panic!("no file {file}"));
    SourceText::new(&path, &text).expect("a Rust file")
}

/// Only the color tiles read the tile swatches; every card shows the design's own color. A card
/// that indexes the tile list shows black for a custom color.
#[test]
fn the_cards_read_the_designs_color_and_not_a_tile() {
    let Some(app) = web_app() else {
        return;
    };
    let readers: Vec<String> = sources(&app, "ui", "slint")
        .into_iter()
        .filter(|(path, text)| {
            SourceText::new(path, text)
                .expect("a Slint file")
                .code()
                .contains("StoneModel.color-swatches")
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(readers, ["ui/editor/stone_color_tiles.slint"]);

    for (file, name) in [
        ("editor/stone_tab.slint", "StoneTab"),
        ("editor/stone_pattern_card.slint", "StonePatternCard"),
        ("editor/design_settings.slint", "DesignSettingsDialog"),
    ] {
        assert!(
            component(file, name).contains("StoneModel.design-color"),
            "{name}"
        );
    }
}

/// Fails when Face from View is switched without Rust looking under the pointer again, or the
/// hint and the tooltip at the pointer get a second writer.
#[test]
fn every_switch_of_face_from_view_looks_under_the_pointer_again() {
    let Some(app) = web_app() else {
        return;
    };
    let mut switches = 0;
    for (path, text) in sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        let folded = SourceText::new(&path, &source.folded()).expect("a Slint file");
        let code = flat(&folded.code());
        for rest in code.split("RoughPlanModel.face-from-view-armed = ").skip(1) {
            let (_, after) = rest.split_once(';').expect("the statement ends");
            assert!(
                after
                    .trim_start()
                    .starts_with("RoughPlanModel.view-toggles-changed();"),
                "{path}: {rest:.120}"
            );
            switches += 1;
        }
    }
    assert_eq!(switches, 2);

    let gizmo = rust_source("src/planner/view/axis_gizmo.rs").code();
    for banned in ["set_view_hint", "show_tip"] {
        assert!(!gizmo.contains(banned), "{banned}");
    }
    let hover = rust_source("src/planner/view/hover.rs").code();
    assert_eq!(hover.matches("set_view_hint").count(), 1);
}

/// Fails when the note field keeps a text or an owner of its own, or leaving the place settles
/// nothing.
#[test]
fn the_note_field_leaves_its_text_to_the_model() {
    if web_app().is_none() {
        return;
    }
    let field = component("editor/trials_view.slint", "TrialNoteEdit");
    for wanted in [
        "text <=> TrialsModel.note-text",
        "TrialsModel.note-typed(value)",
        "TrialsModel.commit-trial-note(",
        "if !self.has-focus { root.keep(); }",
        "TrialsModel.note-problem",
    ] {
        assert!(field.contains(wanted), "{wanted}: {field}");
    }
    for banned in ["owner", "dirty", "characters are kept"] {
        assert!(!field.contains(banned), "{banned}: {field}");
    }

    let model = whole_file("editor/inspector_model.slint");
    for wanted in [
        "changed tab => { root.place-left(); }",
        "changed history-view => { root.place-left(); }",
    ] {
        assert!(model.contains(wanted), "{wanted}");
    }

    let missing = std::panic::catch_unwind(|| component("editor/trials_view.slint", "NoSuch"))
        .expect_err("there is no such component");
    let said = missing.downcast_ref::<String>().expect("a sentence");
    assert!(said.contains("NoSuch"), "{said}");
    assert!(said.contains("editor/trials_view.slint"), "{said}");
}

const SCRIM: &str = "a press beside the dialog or menu closes it; Escape does the same";
const ROW_OF_A_LIST: &str = "a row of a list that has one Tab stop and arrow keys";

/// The places of the browser that a mouse presses and that need no keys of their own: the
/// file, the component and why. An entry covers every place of its component.
const NO_CONTROL: &[(&str, &str, &str)] = &[
    ("ui/components/still_jobs.slint", "JobMenu", SCRIM),
    ("ui/components/app_layers.slint", "ScreenLayer", SCRIM),
    ("ui/editor/color_pattern.slint", "ColorPatternDialog", SCRIM),
    (
        "ui/editor/tune_chart.slint",
        "TuneChart",
        "a picture; its keys are those of the view",
    ),
    (
        "ui/editor/path_card.slint",
        "CardPicture",
        "part of the card, which has the press",
    ),
    (
        "ui/editor/trials_view.slint",
        "TrialFigure",
        "part of the row, which has the press",
    ),
    ("ui/components/command_palette.slint", "PaletteRowView", ROW_OF_A_LIST),
    ("ui/editor/material_reference_dialog.slint", "TableRowItem", ROW_OF_A_LIST),
    ("ui/editor/sweep_dialog/sweep_table.slint", "SweepTableRow", ROW_OF_A_LIST),
    ("ui/editor/tier_table_row.slint", "TierTableRow", ROW_OF_A_LIST),
    ("ui/editor/tier_table_angle_cell.slint", "TierAngleCell", ROW_OF_A_LIST),
    ("ui/editor/cutting_mode_parts.slint", "CmSchedule", ROW_OF_A_LIST),
    ("ui/editor/cutting_mode.slint", "CmStrip", ROW_OF_A_LIST),
    ("ui/editor/paths_view.slint", "PathLine", ROW_OF_A_LIST),
    ("ui/library/library_row.slint", "LibraryRowItem", "one Tab stop with arrow keys"),
    (
        "ui/components/template_gallery.slint",
        "TemplateGallery",
        "one Tab stop with arrow keys",
    ),
];

/// What does not fit between the places found (`(file, place)`) and the entries that explain
/// them.
fn unexplained(hits: &[(String, MouseOnly)], entries: &[(&str, &str, &str)]) -> Vec<String> {
    let covers = |entry: &(&str, &str, &str), (file, place): &(String, MouseOnly)| {
        entry.0 == file && entry.1 == place.component
    };
    let mut problems: Vec<String> = hits
        .iter()
        .filter(|hit| !entries.iter().any(|entry| covers(entry, hit)))
        .map(|(file, place)| {
            format!(
                "{file}:{}: {}: build it on KitPress, or say in NO_CONTROL why it is no control",
                place.line, place.component
            )
        })
        .collect();
    for entry in entries {
        if entry.2.is_empty() {
            problems.push(format!("{}: {}: the entry has no reason", entry.0, entry.1));
        }
        if !hits.iter().any(|hit| covers(entry, hit)) {
            problems.push(format!("{}: {}: the entry has no place left", entry.0, entry.1));
        }
    }
    problems
}

/// Fails when a control of the browser can be pressed with the mouse and not with the keys.
#[test]
fn no_control_of_the_browser_answers_to_the_mouse_alone() {
    let Some(app) = web_app() else {
        return;
    };
    let mut hits = Vec::new();
    let mut read = 0;
    for (path, text) in sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        let folded = SourceText::new(&path, &source.folded()).expect("a Slint file");
        let found = mouse_only(&SlintTree::new(&folded));
        hits.extend(found.into_iter().map(|place| (path.clone(), place)));
        read += 1;
    }
    assert!(read > 100, "{read}");
    let problems = unexplained(&hits, NO_CONTROL);
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    let place = (
        "ui/a.slint".to_owned(),
        MouseOnly {
            component: "A".to_owned(),
            line: 3,
        },
    );
    let one = std::slice::from_ref(&place);
    for (found, entries, count) in [
        (one, &[][..], 1),
        (&[][..], &[("ui/a.slint", "A", "a scrim")][..], 1),
        (one, &[("ui/a.slint", "A", "")][..], 1),
        (one, &[("ui/a.slint", "A", "a scrim")][..], 0),
    ] {
        assert_eq!(unexplained(found, entries).len(), count, "{entries:?}");
    }
}

/// The hand-drawn controls built on the shared press area: the file and the component.
const ON_THE_PRESS_AREA: &[(&str, &str)] = &[
    ("editor/path_detail.slint", "SectionHead"),
    ("editor/stone_tab.slint", "LinkChip"),
    ("editor/inspector.slint", "TabPill"),
    ("components/header.slint", "LibraryButton"),
    ("editor/sweep_dialog.slint", "HeaderButton"),
];

/// Fails when one of the named controls can be reached by the mouse alone again.
#[test]
fn every_named_control_is_built_on_the_shared_press_area() {
    if web_app().is_none() {
        return;
    }
    for (file, name) in ON_THE_PRESS_AREA {
        let code = component(file, name);
        for wanted in ["KitPress {", "press.held", "accessible-action-default"] {
            assert!(code.contains(wanted), "{name} lacks {wanted}: {code}");
        }
        let described = code
            .split_once("accessible-description:")
            .and_then(|(_, rest)| rest.split_once(';'))
            .map(|(value, _)| value);
        assert!(
            described.is_some_and(|value| value.contains("press.said")),
            "{name}: {code}"
        );
        assert!(!code.contains("TouchArea"), "{name}: {code}");
    }
    let pill = component("editor/inspector.slint", "TabPill");
    for wanted in ["enabled: !root.locked", "reason: GuideModel.locked-hint"] {
        assert!(pill.contains(wanted), "{wanted}: {pill}");
    }
    let tilt = component("components/tilt_dialog.slint", "TiltDialog");
    for wanted in ["KitIconButton {", "\"Close the Tilt Performance dialog\""] {
        assert!(tilt.contains(wanted), "{wanted}: {tilt}");
    }
    assert!(!tilt.contains("close-touch"), "{tilt}");
}

/// Fails when a changed tier of a path page can end an index list in dots or gets a height of
/// its own.
#[test]
fn the_browser_never_cuts_an_index_list() {
    if web_app().is_none() {
        return;
    }
    let line = component("editor/path_detail.slint", "SheetLine");
    assert!(line.contains("WrapNote {"), "{line}");
    assert!(!line.contains("overflow: elide"), "{line}");
    assert!(!line.contains("height:"), "{line}");
    let note = component("editor/paths_controls.slint", "WrapNote");
    assert!(note.contains("wrap: word-wrap;"), "{note}");

    let row = component("editor/path_detail.slint", "SheetRow");
    assert_eq!(row.matches("SheetLine {").count(), 3, "{row}");
    for caption in ["From", "To", "Meets"] {
        let wanted = format!("SheetLine {{ caption: \"{caption}\";");
        assert!(row.contains(&wanted), "{wanted}: {row}");
    }
    let elided = row.matches("overflow: elide").count();
    assert!(elided <= 1, "{row}");
    assert!(elided == 0 || row.contains("Tooltip {"), "{row}");
    assert!(!row.contains("height:"), "{row}");

    let page = whole_file("editor/path_detail.slint");
    for banned in ["text: \"FROM\"", "width: 92px; text: root.s.from"] {
        assert!(!page.contains(banned), "{banned}");
    }
    let mapping = rust_source("src/editor/paths/detail.rs")
        .block_after("fn sheet_row(")
        .expect("the mapping of a sheet row");
    assert_eq!(
        squeezed(&mapping).matches("breakable_indices(").count(),
        2,
        "{mapping}"
    );
}

/// Fails when a click beside the Angle Sweep closes it while it runs or shows results.
#[test]
fn a_click_beside_the_browsers_sweep_keeps_its_results() {
    if web_app().is_none() {
        return;
    }
    let model = whole_file("editor/sweep_model.slint");
    assert!(
        model.contains(
            "out property <bool> nothing-to-lose: !root.running && !root.has-results && \
             !root.has-results-2d;"
        ),
        "{model}"
    );
    let dialog = component("editor/sweep_dialog.slint", "SweepDialog");
    assert!(
        dialog.contains("if SweepModel.nothing-to-lose { SweepModel.close(); }"),
        "{dialog}"
    );
    assert!(
        !dialog.contains("if !SweepModel.running { SweepModel.close(); }"),
        "{dialog}"
    );
}

/// Fails when a comparison writes a material into the document, or a reader of the comparison
/// takes its materials from anywhere but its one shared list.
#[test]
fn only_the_open_of_a_variant_takes_its_material() {
    let Some(app) = web_app() else {
        return;
    };
    let takers: Vec<String> = sources(&app, "src", "rs")
        .into_iter()
        .filter(|(path, text)| {
            let source = SourceText::new(path, text).expect("a Rust file");
            squeezed(&source.code()).contains(".hold_stored_material(")
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(takers, ["src/editor/variants/actions/open.rs"]);

    let variants = squeezed(&rust_source("src/editor/variants/compare.rs").code());
    assert_eq!(variants.matches("brought_materials(").count(), 1);
    assert_eq!(variants.matches("Rc::make_mut").count(), 0);

    let readers = [
        ("src/editor/compare/mod.rs", 1),
        ("src/editor/compare/strip.rs", 0),
        ("src/editor/compare/frames.rs", 0),
        ("src/editor/compare/frames/solid.rs", 0),
    ];
    for (file, page_reads) in readers {
        let code = squeezed(&rust_source(file).code());
        assert_eq!(
            code.matches("app.custom_materials").count(),
            page_reads,
            "{file}"
        );
        assert_eq!(code.matches("custom_materials.clone()").count(), 0, "{file}");
        assert_eq!(code.matches("s.materials").count(), 1, "{file}");
    }
    let opening = rust_source("src/editor/compare/mod.rs")
        .block_after("fn open_request(")
        .expect("the opening of a comparison");
    assert!(squeezed(&opening).contains("app.custom_materials"));
    let drawing = rust_source("src/editor/compare/frames/solid.rs")
        .block_after("fn redraw_solid(")
        .expect("the drawing of the solid pair");
    assert!(!squeezed(&drawing).contains(".to_vec()"), "{drawing}");
}

/// Fails when the Simple slider of a pattern layer is named or explained by the browser's own
/// words.
#[test]
fn the_browsers_slider_takes_its_words_from_the_shape() {
    if web_app().is_none() {
        return;
    }
    let file = "editor/color_pattern/zone_properties.slint";
    for literal in slint_source(file).literals() {
        assert_ne!(literal.text, "Size", "line {}", literal.line);
        for banned in ["How large the layer is", "The base layer fills"] {
            assert!(!literal.text.contains(banned), "{}", literal.text);
        }
    }
    let code = whole_file(file);
    assert!(
        code.contains(
            "label: ColorPatternModel.size-label; hint: ColorPatternModel.size-hint;"
        ),
        "the slider does not show the model's words"
    );
    let push = flat(&rust_source("src/editor/color_pattern/push.rs").code());
    assert_eq!(push.matches("set_size_label(").count(), 2);
    assert!(push.contains("no_size_words(selected == 0)"));
}

/// The blocks of `tree` that bind `accessible-checked` without saying that they can be checked,
/// by their lines.
fn checked_without_checkable(tree: &SlintTree) -> Vec<usize> {
    (0..tree.blocks().len())
        .filter(|&id| {
            let bindings = tree.bindings(id);
            bindings.iter().any(|one| one.name == "accessible-checked")
                && !bindings
                    .iter()
                    .any(|one| one.name == "accessible-checkable" && one.value == "true")
        })
        .map(|id| tree.blocks()[id].line)
        .collect()
}

/// Fails when a switch or a card of the Preferences does not say its state, its name or its
/// hint, or a block of the browser says it is checked without being checkable.
#[test]
fn a_preference_switch_says_its_state_and_its_hint() {
    let Some(app) = web_app() else {
        return;
    };
    let file = "components/preferences_dialog.slint";
    let switch = component(file, "PreferenceSwitch");
    for wanted in [
        "accessible-checkable: true;",
        "accessible-enabled: root.enabled;",
        "KitPress {",
        "reason: root.reason;",
    ] {
        assert!(switch.contains(wanted), "PreferenceSwitch lacks {wanted}");
    }
    for (name, code) in [
        ("PreferenceSwitch", switch),
        ("ModeChoice", component(file, "ModeChoice")),
    ] {
        assert!(code.contains("accessible-label: root.title;"), "{name}");
        assert!(code.contains("press.said"), "{name}");
        for banned in ["TouchArea", "FocusScope"] {
            assert!(!code.contains(banned), "{name} has a {banned}");
        }
    }
    assert_eq!(whole_file(file).matches("FocusScope").count(), 1);
    assert!(component(file, "PreferencesDialog").contains("FocusScope"));

    let tree = SlintTree::new(&slint_source(file));
    let scale = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].kind == "ComboBox")
        .expect("the Interface Scale list");
    assert!(
        tree.bindings(scale).iter().any(|one| {
            one.name == "accessible-description"
                && one
                    .value
                    .starts_with("\"How large the whole page is drawn.")
        }),
        "the Interface Scale list does not say its note"
    );

    for (path, text) in sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        let folded = SourceText::new(&path, &source.folded()).expect("a Slint file");
        assert_eq!(
            checked_without_checkable(&SlintTree::new(&folded)),
            [] as [usize; 0],
            "{path}"
        );
    }
    for (sample, breaches) in [
        (
            "component A inherits Rectangle { accessible-checked: root.on; }",
            1,
        ),
        (
            "component A inherits Rectangle { accessible-checkable: true; accessible-checked: root.on; }",
            0,
        ),
    ] {
        let source = SourceText::new("a.slint", sample).expect("a Slint file");
        assert_eq!(
            checked_without_checkable(&SlintTree::new(&source)).len(),
            breaches,
            "{sample}"
        );
    }
}

/// The value the block `id` of `tree` binds to `name`, empty when it binds none.
fn bound(tree: &SlintTree, id: usize, name: &str) -> String {
    tree.bindings(id)
        .into_iter()
        .find(|one| one.name == name)
        .map_or_else(String::new, |one| one.value)
}

/// Fails when a slider of the color picker has no value, range or action, or the square that
/// holds two of them is announced as one.
#[test]
fn every_slider_of_the_browsers_picker_can_be_moved() {
    if web_app().is_none() {
        return;
    }
    let tree = SlintTree::new(&slint_source("components/color_picker.slint"));
    let sliders: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| bound(&tree, id, "accessible-role").ends_with("slider"))
        .collect();
    let labels: Vec<String> = sliders
        .iter()
        .map(|&id| bound(&tree, id, "accessible-label"))
        .collect();
    assert_eq!(
        labels,
        ["\"Picker Saturation\"", "\"Picker Brightness\"", "\"Hue\""]
    );
    for &id in &sliders {
        for name in [
            "accessible-value",
            "accessible-value-minimum",
            "accessible-value-maximum",
            "accessible-value-step",
        ] {
            assert_ne!(bound(&tree, id, name), "", "slider {id}: {name}");
        }
        let handlers: Vec<&str> = tree
            .blocks()
            .iter()
            .filter(|block| block.parent == Some(id) && block.handler)
            .map(|block| block.name.as_str())
            .collect();
        for action in ["accessible-action-increment", "accessible-action-decrement"] {
            assert!(handlers.contains(&action), "slider {id}: {action}");
        }
    }

    let named = |name: &str| {
        tree.blocks()
            .iter()
            .position(|block| block.name == name)
            .unwrap_or_else(|| panic!("no block {name}"))
    };
    let square = named("sv");
    assert!(bound(&tree, square, "accessible-role").ends_with("groupbox"));
    assert_eq!(
        bound(&tree, square, "accessible-label"),
        "\"Saturation and Brightness\""
    );
    // The two sliders lie under the area that takes the pointer.
    let focus = named("sv-focus");
    assert!(sliders[..2].iter().all(|&id| id < focus), "{sliders:?}");
}

/// Whether the flat Slint code `code` assigns the row of the design's color, or binds it two
/// ways.
fn assigns_the_color_row(code: &str) -> bool {
    assigns(code, "StoneModel.color-index")
}

/// Whether the flat Slint code `code` assigns `property`, or binds it two ways.
fn assigns(code: &str, property: &str) -> bool {
    code.split(property).skip(1).any(|rest| {
        let rest = rest.trim_start();
        (rest.starts_with('=') && !rest.starts_with("==")) || rest.starts_with("<=>")
    })
}

/// Fails when a Slint file of the browser writes the row of the design's color, which only
/// Rust knows.
#[test]
fn only_rust_writes_the_row_of_the_designs_color() {
    let Some(app) = web_app() else {
        return;
    };
    let mut read = 0;
    for (path, text) in sources(&app, "ui", "slint") {
        let source = SourceText::new(&path, &text).expect("a Slint file");
        let folded = SourceText::new(&path, &source.folded()).expect("a Slint file");
        assert!(!assigns_the_color_row(&flat(&folded.code())), "{path}");
        read += 1;
    }
    assert!(read > 50, "{read}");

    assert!(assigns_the_color_row("StoneModel.color-index = 3;"));
    assert!(!assigns_the_color_row("StoneModel.color-index == 3"));
    let model = whole_file("editor/stone_model.slint");
    assert!(
        model.contains("in property <int> color-index: 0;"),
        "{model}"
    );
}
