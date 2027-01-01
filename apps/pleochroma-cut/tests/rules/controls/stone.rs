//! The look tabs and the page of a path: removed parts stay removed, each part of a path exists
//! once, a row of "What Changes on the Sheet" cuts no list, the light dome has its tooltip and
//! every row of the look tabs has a hint.

use pleochroma_cut_test_support::app_source::{parts, source, sources};
use pleochroma_rules::{SlintTree, SourceText, assert_breaches_allowed, flat};

use super::{binding, children, declared};
use crate::hits;

mod color_editor;
mod material_editor;
mod path_comments;
mod pattern_colors;

fn unread_color_variant_fields(model: &SourceText, component: &SourceText) -> Vec<String> {
    let row = model
        .block_after("export struct ColorVariantRow")
        .expect("ColorVariantRow is declared once");
    let code = component.code();
    row.split(',')
        .filter_map(|field| field.split_once(':').map(|(name, _)| name.trim()))
        .filter(|name| {
            let access = format!("variant.{name}");
            !code.match_indices(&access).any(|(at, _)| {
                let name_part = |ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_');
                !code[..at].chars().next_back().is_some_and(name_part)
                    && !code[at + access.len()..].chars().next().is_some_and(name_part)
            })
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_field_of_a_color_variant_row_is_read() {
    let model = source("ui/models/color_variants.slint");
    let view = source("ui/components/material_editor/color_variants_section.slint");
    assert_eq!(unread_color_variant_fields(&model, &view), [] as [String; 0]);

    for (field, kind) in [("material", "string"), ("saved", "bool")] {
        let added = format!("key: string,\n    {field}: {kind},");
        let old_model = model.text().replacen("key: string,", &added, 1);
        let old_model = SourceText::new(model.path(), &old_model).expect("a Slint model");
        assert_eq!(unread_color_variant_fields(&old_model, &view), [field]);
    }
}

const PATH_CARD: &str = "ui/components/path_card.slint";
const PATH_DETAIL: &str = "ui/components/path_detail.slint";

/// The names the layer callbacks of the pattern had while they took a row number.
const BY_ROW: [&str; 7] = [
    "select_row",
    "duplicate_row",
    "delete_row",
    "move_row",
    "reorder_row",
    "toggle_hidden",
    "rename_row",
];

/// The entries of [`BY_ROW`] that `code` declares, calls or handles under one of `forms`.
fn by_row(code: &str, forms: &[&str]) -> Vec<String> {
    BY_ROW
        .iter()
        .flat_map(|name| forms.iter().map(move |form| format!("{form}{name}(")))
        .filter(|needle| code.contains(needle.as_str()))
        .collect()
}

#[test]
fn no_callback_of_the_pattern_model_takes_a_row() {
    let model = source("ui/models/color_pattern.slint").code();
    assert_eq!(by_row(&model, &["callback "]), Vec::<String>::new());

    let mut found = Vec::new();
    for (folder, extension) in [("src", "rs"), ("tests", "rs"), ("ui", "slint")] {
        for file in sources(folder, extension) {
            let path = file.path();
            let of_the_pattern = path.contains("color_pattern")
                || path.contains("scenarios/pattern_")
                || path.ends_with("secondary_windows_pattern.rs");
            if of_the_pattern {
                found.extend(
                    by_row(&file.code(), &["invoke_", "on_", "ColorPatternModel."])
                        .into_iter()
                        .map(|needle| format!("{path}: {needle}")),
                );
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());

    assert_eq!(
        by_row("callback delete_row(int);", &["callback "]),
        ["callback delete_row("]
    );
}

#[test]
fn the_gallery_is_closed_in_one_place() {
    let found: Vec<_> = ["session.rs", "session/layers.rs", "session/settings.rs"]
        .iter()
        .flat_map(|file| {
            let path = format!("../../crates/pleochroma-editor/src/color_pattern/{file}");
            hits("GALLERY_CLOSED_BESIDE", &source(&path), &["open.gallery = false"])
        })
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].path.ends_with("color_pattern/session.rs"), "{found:?}");
}

/// What the color picker covers is covered by the floor of its popover: nothing beside it asks
/// whether the picker is open over it.
#[test]
fn nothing_asks_whether_the_picker_covers_it() {
    let asking: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| file.code().contains("under_picker"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(asking, Vec::<String>::new());

    let picker = SlintTree::new(&source("ui/components/color_pattern/color_picker.slint"));
    let first = children(&picker, component(&picker, "PatternPicker"))
        .next()
        .expect("the picker has parts");
    assert_eq!(picker.blocks()[first].kind, "Shield");
}

/// The result of the picker is amber for a refusal, dimmed while a solve runs and bright
/// otherwise.
#[test]
fn the_ink_of_the_picker_result_follows_the_state() {
    let picker = SlintTree::new(&source("ui/components/color_pattern/color_picker.slint"));
    let result = (0..picker.blocks().len())
        .find(|&id| picker.blocks()[id].name == "result-text")
        .expect("the result of the picker");
    assert_eq!(
        binding(&picker, result, "text-color").as_deref(),
        Some(
            "ColorPatternModel.picker_problem != \"\" ? Theme.accent-amber : (ColorPatternModel.picker_solving ? Theme.text-secondary : Theme.text-primary)"
        )
    );
}

/// `code` without its white space.
fn packed(code: &str) -> String {
    code.chars().filter(|ch| !ch.is_whitespace()).collect()
}

/// How often `code` (packed) assigns to `name`: a comparison is no assignment.
fn writes_to(code: &str, name: &str) -> usize {
    let needle = format!("{name}=");
    code.match_indices(&needle)
        .filter(|&(at, found)| !code[at + found.len()..].starts_with('='))
        .count()
}

/// The block that declares the component `name`.
fn component(tree: &SlintTree, name: &str) -> usize {
    declared(tree)
        .find(|&(_, found)| found == name)
        .map_or_else(|| panic!("{name} is not declared"), |(id, _)| id)
}

#[test]
fn unused_parts_of_the_look_tabs_stay_gone() {
    let mut found = Vec::new();
    for file in sources("ui", "slint") {
        found.extend(hits("UNUSED_PART", &file, &["GroupHeader"]));
    }
    assert_breaches_allowed(&found, &[]);

    assert!(!source(PATH_DETAIL).code().contains("property <bool> advanced"));

    let parts = SlintTree::new(&source("ui/components/parameters_panel/parts.slint"));
    let button = component(&parts, "FooterButton");
    for gone in ["kind == 1", "root.icon"] {
        assert!(!parts.text(button).contains(gone), "{gone}");
    }
}

#[test]
fn the_parts_of_a_path_card_exist_once() {
    let mut captions = 0;
    let mut links = 0;
    let mut sentences = 0;
    for path in [PATH_CARD, PATH_DETAIL] {
        let file = source(path);
        let text = file.code_and_strings();
        captions += text.matches("caption: \"Face up\"").count();
        links += text.matches("\"Open the page of this path:").count();
        let tree = SlintTree::new(&file);
        sentences += (0..tree.blocks().len())
            .filter(|&id| {
                binding(&tree, id, "text").is_some_and(|value| {
                    value.contains("d.sentence") || value.contains("cards[root.index].sentence")
                })
            })
            .count();
    }
    assert_eq!((captions, links, sentences), (1, 1, 1));
}

#[test]
fn a_sheet_row_never_cuts_an_index_list() {
    let tree = SlintTree::new(&source(PATH_DETAIL));
    let mut elided = Vec::new();
    let mut shown = Vec::new();
    for name in ["SheetRow", "SheetLine"] {
        let top = component(&tree, name);
        for id in std::iter::once(top).chain(tree.descendants(top)) {
            assert_eq!(binding(&tree, id, "height"), None, "{name}");
            if binding(&tree, id, "overflow").is_some_and(|value| value.contains("elide")) {
                elided.push(id);
            }
            if name == "SheetLine"
                && binding(&tree, id, "text").is_some_and(|value| value == "root.text")
            {
                shown.push(tree.blocks()[id].kind.clone());
            }
        }
    }
    assert_eq!(elided.len(), 1, "only the name may end in dots");
    assert!(children(&tree, elided[0]).any(|child| tree.blocks()[child].kind == "Tooltip"));
    assert_eq!(shown, ["WrapNote"]);

    let section = (0..tree.blocks().len())
        .find(|&id| {
            tree.condition(id)
                .is_some_and(|test| test.contains("detail_sheet_open"))
        })
        .expect("the section of the sheet");
    assert!(
        tree.descendants(section)
            .into_iter()
            .all(|id| tree.blocks()[id].kind != "ColumnHead")
    );
}

/// The rows of the look tabs that reach a screen reader and the pointer without a hint: a bare
/// kit row, a wrapper that binds none, and a wrapper with a second tooltip beside it.
fn rows_without_a_hint(tree: &SlintTree) -> Vec<String> {
    let mut found = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        let kind = block.kind.as_str();
        if ["KitInlineSlider", "KitSwitchRow"].contains(&kind) {
            found.push(format!("{kind} has no hint of its own"));
        }
        if !["StoneSlider", "StoneSwitchRow"].contains(&kind) {
            continue;
        }
        if binding(tree, id, "hint").is_none() {
            found.push(format!("{kind} binds no hint"));
        }
        if let Some(parent) = block.parent
            && tree.blocks()[parent].kind == "Rectangle"
            && children(tree, parent).any(|child| tree.blocks()[child].kind == "Tooltip")
        {
            found.push(format!("{kind} stands beside a tooltip"));
        }
    }
    found
}

#[test]
fn a_kit_row_of_the_look_tabs_has_a_hint() {
    let none: Vec<String> = Vec::new();
    for file in sources("ui/components/parameters_panel", "slint") {
        assert_eq!(rows_without_a_hint(&SlintTree::new(&file)), none, "{}", file.path());
    }
    let sample = SourceText::new("sample.slint", "component A { StoneSlider { label: \"X\"; } }")
        .expect("a Slint sample");
    assert_eq!(
        rows_without_a_hint(&SlintTree::new(&sample)),
        ["StoneSlider binds no hint"]
    );
}

#[test]
fn a_kit_row_shows_one_tooltip() {
    let inputs = SlintTree::new(&source(
        "../../crates/pleochroma-ui-kit/ui/components/kit/inputs.slint",
    ));
    let panel = SlintTree::new(&source(
        "../../crates/pleochroma-ui-kit/ui/components/kit/panel.slint",
    ));
    let stone = SlintTree::new(&source("ui/components/kit/stone.slint"));
    let inside = |tree: &SlintTree, name: &str, kind: &str| {
        tree.descendants(component(tree, name))
            .into_iter()
            .find(|&id| tree.blocks()[id].kind == kind)
            .unwrap_or_else(|| panic!("{name} holds no {kind}"))
    };

    for (tree, name) in [(&inputs, "KitSlider"), (&panel, "KitSwitch")] {
        let tip = inside(tree, name, "Tooltip");
        assert!(
            tree.condition(tip)
                .is_some_and(|test| test.contains("root.show_hint && root.hint != ")),
            "{name}"
        );
    }

    let slider = inside(&panel, "KitInlineSlider", "KitSlider");
    assert_eq!(binding(&panel, slider, "hint").as_deref(), Some("root.hint"));
    assert_eq!(binding(&panel, slider, "show-hint").as_deref(), Some("false"));

    let switch = inside(&panel, "KitSwitchRow", "KitSwitch");
    assert!(binding(&panel, switch, "hint").is_some_and(|value| {
        value.starts_with("root.reason != ") && value.ends_with("? root.reason : root.hint")
    }));
    assert!(
        binding(&panel, switch, "show-hint")
            .is_some_and(|value| value.starts_with("root.hint == "))
    );

    for (name, kind) in [("StoneSlider", "KitInlineSlider"), ("StoneSwitchRow", "KitSwitchRow")] {
        let row = inside(&stone, name, kind);
        assert_eq!(binding(&stone, row, "hint").as_deref(), Some("root.hint"), "{name}");
    }
}

/// The template selector says when it loaded a template, and the curves start from the numbers
/// the dialog shows.
#[test]
fn the_dialog_resets_its_curves_when_a_template_was_loaded() {
    let tree = SlintTree::new(&source("ui/components/material_editor_dialog.slint"));
    let used = |kind: &str| {
        (0..tree.blocks().len())
            .find(|&id| tree.blocks()[id].component.is_none() && tree.blocks()[id].kind == kind)
            .unwrap_or_else(|| panic!("the dialog holds no {kind}"))
    };
    let both = [
        "disp_section.reset_to_simple()",
        "curves_section.reset_to_simple()",
    ];

    let selector = used("MaterialTemplateSelector");
    let loaded = children(&tree, selector)
        .find(|&id| tree.blocks()[id].handler && tree.blocks()[id].name == "loaded")
        .expect("the selector's `loaded` handler");
    for call in both {
        assert!(tree.text(loaded).contains(call), "{call}");
    }

    let handlers: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].handler && tree.blocks()[id].name.starts_with("changed "))
        .collect();
    assert!(
        handlers
            .iter()
            .all(|&id| tree.blocks()[id].name != "changed selected-template-idx")
    );
    let proposed = handlers
        .iter()
        .copied()
        .find(|&id| tree.blocks()[id].name == "changed prefill-serial")
        .expect("the host crystal's handler");
    for call in both {
        assert!(tree.text(proposed).contains(call), "{call}");
    }

    let curves = used("MaterialAxisCurves");
    assert_eq!(
        binding(&tree, curves, "ri-val").as_deref(),
        Some("disp_section.index_now")
    );
    assert_eq!(
        binding(&tree, curves, "disp-val").as_deref(),
        Some("disp_section.dispersion_now")
    );
}

/// Whether the Slint file `file` writes the color row of the Stone tab: an assignment or a
/// two-way binding.
fn writes_the_color_row(file: &SourceText) -> bool {
    let code = packed(&file.code());
    writes_to(&code, "EditorModel.body_color_index") > 0
        || code.contains("<=>EditorModel.body_color_index")
        || code.contains("EditorModel.body_color_index<=>")
}

#[test]
fn no_slint_file_writes_the_color_row() {
    let writing: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| writes_the_color_row(file))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(writing, Vec::<String>::new());
    let model = packed(&source("ui/models/editor.slint").code());
    assert!(model.contains("inproperty<int>body_color_index:"), "the row is Rust's to write");

    let sample = SourceText::new(
        "sample.slint",
        "export component A { init => { EditorModel.body_color_index = 1; } }",
    )
    .expect("a Slint source");
    assert!(writes_the_color_row(&sample));
}

#[test]
fn the_card_reads_no_row_of_the_tile_list() {
    let needle = "body_color_swatches[";
    let mut declared_swatch = false;
    let mut in_tiles = 0;
    let mut reads = 0;
    for file in parts("ui/components/parameters_panel/stone_tab.slint") {
        let code = packed(&file.code());
        declared_swatch |=
            code.contains("property<color>body_swatch:EditorModel.design_color_swatch;");
        reads += code.matches(needle).count();
        let tree = SlintTree::new(&file);
        in_tiles += (0..tree.blocks().len())
            .filter(|&id| {
                tree.blocks()[id].component.is_none() && tree.blocks()[id].kind == "StoneColorTile"
            })
            .map(|id| packed(tree.text(id)).matches(needle).count())
            .sum::<usize>();
    }
    assert!(declared_swatch);
    assert!(in_tiles > 0, "the tiles read their swatches");
    assert_eq!(reads, in_tiles);
}

/// The tooltip of the "..." button names every entry of its menu, and the tab names its parts as
/// they are drawn.
#[test]
fn the_stone_tabs_menu_tooltip_names_its_entries() {
    let trees: Vec<SlintTree> = parts("ui/components/parameters_panel/stone_tab.slint")
        .iter()
        .map(SlintTree::new)
        .collect();
    let entries: Vec<String> = trees
        .iter()
        .flat_map(|tree| {
            (0..tree.blocks().len())
                .filter(|&id| tree.blocks()[id].kind == "StoneMenuItem")
                .filter_map(|id| binding(tree, id, "text"))
        })
        .map(|text| {
            text.trim_matches('"')
                .replace("\\u{2026}", "")
                .trim_end_matches(['.', '\u{2026}'])
                .to_owned()
        })
        .collect();
    let hint = trees
        .iter()
        .find_map(|tree| {
            (0..tree.blocks().len())
                .filter(|&id| binding(tree, id, "label").as_deref() == Some("\"Material Menu\""))
                .find_map(|id| binding(tree, id, "hint"))
        })
        .expect("the menu button has a tooltip");
    let texts: Vec<&str> = hint.split('"').skip(1).step_by(2).collect();
    assert_eq!(texts.len(), 2, "{hint}");
    assert!(entries.len() >= 6, "{entries:?}");
    for entry in &entries {
        let named = if entry == "Preview Color" {
            "the preview color"
        } else {
            entry.as_str()
        };
        assert!(texts[0].contains(named), "Advanced: {entry}");
        assert_eq!(texts[1].contains(named), entry != "RI Override", "Simple: {entry}");
    }

    for file in sources("ui/components/parameters_panel", "slint") {
        for literal in file.literals() {
            let text = literal.text;
            assert!(
                text != "Back to design" && !text.contains("Unlock the design"),
                "{}: {text}",
                file.path()
            );
        }
    }
}

fn misnames_the_girdle_width_field(text: &str) -> bool {
    let text = flat(text);
    text == "Girdle width"
        || [
            "Girdle width (mm)",
            "\"Girdle width\"",
            "Girdle width field",
            "Girdle width on the Stone tab",
            "Girdle width in the Stone tab",
            "Girdle width on the Preform tab",
            "Girdle width in the Preform tab",
        ].iter().any(|name| text.contains(name))
}

#[test]
fn the_width_field_has_one_name() {
    for wrong in [
        "Girdle width",
        "Girdle width (mm)",
        "Same value as Girdle width on the Stone tab.",
        "The Girdle width field sets the stone's size.",
    ] {
        assert!(misnames_the_girdle_width_field(wrong), "{wrong}");
    }
    for kept in [
        "Girdle Width (mm)",
        "Girdle width, edge rounding, lighting and camera are kept.",
        "Girdle width must be a positive, finite number.",
    ] {
        assert!(!misnames_the_girdle_width_field(kept), "{kept}");
    }
    for file in sources("ui", "slint") {
        for literal in file.literals() {
            assert!(
                !misnames_the_girdle_width_field(&literal.text),
                "{}:{}: {}", file.path(), literal.line, literal.text,
            );
        }
    }
}

/// The three look tabs end alike, and the panel reserves no room for a wrong reason.
#[test]
fn the_look_tabs_reserve_no_room() {
    let file = source("ui/components/parameters_panel/parameters_panel.slint");
    let tree = SlintTree::new(&file);
    for tab in ["StoneTab", "LightingTab", "RenderOutputTab"] {
        let used = (0..tree.blocks().len())
            .find(|&id| tree.blocks()[id].component.is_none() && tree.blocks()[id].kind == tab)
            .unwrap_or_else(|| panic!("the panel holds no {tab}"));
        assert_eq!(
            binding(&tree, used, "padding-bottom").as_deref(),
            Some("12px"),
            "{tab}"
        );
    }
    for comment in file.comments() {
        for gone in ["by its first line only", "120 px"] {
            assert!(!comment.text.contains(gone), "{gone}");
        }
    }
}

/// Every place that names the design's material reads its title, not the row the list stands on.
#[test]
fn the_open_question_does_not_rename_the_material() {
    let mut found = Vec::new();
    for file in sources("ui", "slint") {
        found.extend(hits(
            "MATERIAL_BY_ROW",
            &file,
            &["EditorModel.material_combo_options[EditorModel.material_combo_index]"],
        ));
    }
    assert_breaches_allowed(&found, &[]);
    for path in [
        "ui/components/parameters_panel/stone_tab.slint",
        "ui/components/editor_design_settings.slint",
        "ui/components/editor_inspector/tier_form_tab.slint",
    ] {
        assert!(
            parts(path)
                .iter()
                .any(|part| part.code().contains("EditorModel.material_title")),
            "{path}"
        );
    }
}

/// The names of the components `file` declares, each with the file's path.
fn component_names(file: &SourceText) -> Vec<(String, String)> {
    declared(&SlintTree::new(file))
        .map(|(_, name)| (name.to_owned(), file.path().to_owned()))
        .collect()
}

#[test]
fn there_is_one_wrapped_text() {
    let wrapped: Vec<(String, String)> = sources("ui", "slint")
        .iter()
        .chain(&sources("../../crates/pleochroma-ui-kit/ui", "slint"))
        .flat_map(component_names)
        .filter(|(name, _)| name.ends_with("WrapText"))
        .collect();
    assert_eq!(wrapped.len(), 1, "{wrapped:?}");
    assert_eq!(wrapped[0].0, "WrapText");
    assert_eq!(
        wrapped[0].1,
        "../../crates/pleochroma-ui-kit/ui/components/kit/wrap_text.slint"
    );

    let gone = [
        concat!("Pattern", "WrapText"),
        concat!("show_", "split"),
        concat!("show-", "split"),
        concat!("show_", "metrics"),
        concat!("show-", "metrics"),
    ];
    let folders = [
        ("ui", "slint"),
        ("../../crates/pleochroma-ui-kit/ui", "slint"),
        ("test-support", "slint"),
        ("test-support", "rs"),
        ("tests", "rs"),
        ("src", "rs"),
    ];
    let mut found = Vec::new();
    for (folder, extension) in folders {
        for file in sources(folder, extension) {
            found.extend(
                gone.iter()
                    .filter(|name| file.text().contains(**name))
                    .map(|name| format!("{}: {name}", file.path())),
            );
        }
    }
    assert_eq!(found, Vec::<String>::new());

    let picker = source("ui/components/color_pattern/color_picker.slint").code_and_strings();
    let from_the_model: Vec<String> = picker
        .split(';')
        .filter(|statement| statement.contains("models/color_pattern.slint"))
        .map(|statement| flat(statement).trim().to_owned())
        .collect();
    assert_eq!(
        from_the_model,
        ["import { ColorPatternModel } from \"../../models/color_pattern.slint\""]
    );
}

/// The notes of the Material Reference are 12 px of primary ink unless they say otherwise, so
/// each states its size and its color.
#[test]
fn the_reference_notes_keep_their_size() {
    let mut notes = 0;
    let mut bare = Vec::new();
    for file in sources("ui/components/material_reference", "slint") {
        let tree = SlintTree::new(&file);
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_some() || block.kind != "WrapText" {
                continue;
            }
            notes += 1;
            let stated = binding(&tree, id, "font-size").is_some()
                && binding(&tree, id, "text-color").is_some();
            if !stated || binding(&tree, id, "ink").is_some() {
                bare.push(format!("{}:{}", file.path(), block.line));
            }
        }
    }
    assert!(notes > 0, "the reference shows no note");
    assert_eq!(bare, Vec::<String>::new());
}

#[test]
fn the_light_dome_has_a_tooltip() {
    let dome = SlintTree::new(&source("ui/components/parameters_panel/light_dome.slint"));
    let last = children(&dome, component(&dome, "LightDome"))
        .last()
        .expect("the dome has parts");
    assert_eq!(dome.blocks()[last].kind, "Tooltip");
    assert!(dome.text(last).contains("root.hint"));

    let tab = SlintTree::new(&source("ui/components/parameters_panel/lighting_tab.slint"));
    let hint = (0..tab.blocks().len())
        .filter(|&id| tab.blocks()[id].kind == "LightDome")
        .find_map(|id| binding(&tab, id, "hint"))
        .expect("the tab gives the dome a hint");
    for sentence in [
        "Drag the dot to move the main light. Its angle is the azimuth; nearer to the middle is higher.",
        "Drag the dot to turn the HDR map around the stone.",
    ] {
        assert!(hint.contains(sentence), "{hint}");
    }
}

