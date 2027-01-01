//! What the app's own words promise about how a control works.

use std::path::Path;

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::app_source::{parts, production_sources, source, sources};
use pleochroma_editor::templates::{GalleryCard, gallery_cards};
use pleochroma_rules::{SlintTree, SourceText, flat};

const SHEET: &str = "ui/components/editor_design_sheet.slint";
const ROW: &str = "ui/components/editor_design_settings.slint";

/// What no text of the app says: these name a column, a place or a count that is not there.
const GONE_FROM_TEXTS: [&str; 4] = [
    "MARGIN column",
    "color in Design settings",
    "one render job per material",
    "shown in red",
];

/// What no comment of a Slint file says, for the same reason.
const GONE_FROM_COMMENTS: [&str; 2] = ["MARGIN", "five presets"];

/// `path: needle` for every one of `needles` that `text` of `path` holds.
fn named(path: &str, text: &str, needles: &[&str]) -> Vec<String> {
    let text = flat(text);
    needles
        .iter()
        .filter(|needle| text.contains(*needle))
        .map(|needle| format!("{path}: {needle}"))
        .collect()
}

/// The one string of `path` that starts with `start`, white space folded.
fn hint_starting(path: &str, start: &str) -> String {
    let hints: Vec<String> = parts(path)
        .iter()
        .flat_map(SourceText::literals)
        .map(|literal| flat(&literal.text))
        .filter(|text| text.starts_with(start))
        .collect();
    let [hint] = &hints[..] else {
        panic!("{path}: one string starts with {start:?}, found {hints:?}");
    };
    hint.clone()
}

/// The hints send the cutter to marks, places and tabs that exist.
#[test]
fn hints_point_to_things_that_exist() {
    const PROMISE: &str =
        "A position that falls between two teeth of the new gear is rounded, and its row says so.";
    let sheet = source(SHEET);
    let tree = SlintTree::new(&sheet);
    let gear = (0..tree.blocks().len())
        .find(|&id| {
            tree.bindings(id).iter().any(|binding| {
                binding.name == "group-label" && binding.value.contains("Index Gear")
            })
        })
        .expect("the gear segments");
    let gear = SourceText::new("block.slint", tree.text(gear)).expect("a Slint block");
    assert!(
        gear.literals()
            .iter()
            .any(|literal| literal.text.contains(PROMISE))
    );
    assert!(
        source("ui/components/editor_gear_remap_dialog.slint")
            .literals()
            .iter()
            .any(|literal| literal.text == "Rounded")
    );

    let mut read = 0;
    let mut found = Vec::new();
    for file in sources("ui", "slint") {
        let design = file.path().starts_with("ui/components/editor_design");
        for literal in file.literals() {
            read += 1;
            let text = flat(&literal.text);
            found.extend(named(file.path(), &text, &GONE_FROM_TEXTS));
            assert!(!design || !text.contains("in red"), "{}: {text}", file.path());
        }
        for comment in file.comments() {
            found.extend(named(file.path(), &comment.text, &GONE_FROM_COMMENTS));
        }
        if design {
            for comment in file.comments() {
                assert!(
                    !comment.text.contains("in red"),
                    "{}: {}",
                    file.path(),
                    comment.text
                );
            }
        }
    }
    assert!(read > 500, "only {read} literals were read");
    assert_eq!(found, [] as [String; 0]);

    let critical = hint_starting(
        "ui/components/parameters_panel/stone_tab.slint",
        "Critical angle: below this angle light leaks out of a pavilion facet instead",
    );
    assert!(
        critical.contains(
            "The mark at the right end of a tier's row shows how far the tier is above it."
        ),
        "{critical}"
    );
    let tone = hint_starting(
        "ui/components/editor_inspector/optimize_tab.slint",
        "Pull the face-up color lighter",
    );
    assert!(
        tone.contains("from the body color in the Stone tab; see the glossary."),
        "{tone}"
    );
}

/// A row of the Color Variants section is a "variant" everywhere; "color" names the color itself.
#[test]
fn no_text_of_the_section_says_saved_color() {
    let files = [
        source("src/gui/optics/color_variant_store.rs"),
        source("src/gui/optics/color_variants_section.rs"),
        source("ui/components/material_editor/color_variants_section.slint"),
    ];
    for file in &files {
        for literal in file.literals() {
            let text = flat(&literal.text).to_lowercase();
            assert!(!text.contains("saved color"), "{}: {text}", file.path());
        }
    }

    let blank = production_sources()
        .iter()
        .flat_map(SourceText::literals)
        .filter(|literal| literal.text == "Give the variant a name before saving it")
        .count();
    assert_eq!(blank, 1, "the blank name has one sentence");
}

/// Whether a string literal of `file` holds `needle`; a comment does not count.
fn says(file: &SourceText, needle: &str) -> bool {
    file.literals()
        .iter()
        .any(|literal| flat(&literal.text).contains(needle))
}

/// The solve goes to the background by the size of the whole design, so no number of tiers
/// stands on screen, in a lesson or in the manual.
#[test]
fn no_text_names_a_tier_limit_of_the_solve() {
    let needle = concat!("16 ", "tiers");
    let lessons = sources("../../crates/pleochroma-editor/src/guide", "rs");
    for file in sources("ui", "slint").iter().chain(&lessons) {
        assert!(!says(file, needle), "{}", file.path());
    }
    for chapter in manual::CHAPTERS {
        assert!(!flat(chapter.source).contains(needle), "{}", chapter.stem);
    }

    let sample = |text: &str| SourceText::new("sample.slint", text).expect("a Slint sample");
    let literal = format!("component A {{ property <string> a: \"above {needle}.\"; }}");
    assert!(says(&sample(&literal), needle));
    let comment = format!("// above {needle}.\ncomponent A {{}}");
    assert!(!says(&sample(&comment), needle));
}

/// The words of the material search stand in one Rust file and the manual: no Slint file of
/// either app and no test types them again.
#[test]
fn the_search_words_stand_in_one_place() {
    let words = concat!("Search by ", "name");
    for file in sources("ui", "slint").iter().chain(&sources("tests", "rs")) {
        assert!(!says(file, words), "{}", file.path());
    }
    let web = include_str!("../../../pleochroma-web/ui/editor/material_reference_dialog.slint");
    let web =
        SourceText::new("material_reference_dialog.slint", web).expect("a Slint source");
    assert!(!says(&web, words));
}

/// What a Slint file does is tested in the running app or a unit, never by a test of the optics
/// that reads its text.
#[test]
fn no_test_of_the_optics_reads_a_slint_file() {
    for file in sources("src/gui/optics", "rs") {
        for literal in file.literals() {
            let names_slint = Path::new(&literal.text)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("slint"));
            assert!(!names_slint, "{}: {}", file.path(), literal.text);
        }
    }
}

/// The hint of Head Shadow names the group of rigs, not the rigs in it, and no comment
/// counts them: `offered_lighting` holds which rigs the group has.
#[test]
fn the_head_shadow_hint_names_the_group_of_its_rigs() {
    let file = source("ui/components/parameters_panel/lighting_tab.slint");
    let tab = file.text();
    let hint = tab
        .split_once("label: \"Head Shadow\";")
        .and_then(|(_, after)| after.split_once("hint: \""))
        .and_then(|(_, after)| after.split_once("\";"))
        .map(|(hint, _)| hint)
        .expect("the slider has a hint");
    assert!(hint.contains("The rigs under STUDIO in the rig gallery"), "{hint}");
    for name in ["Daylight", "Incandescent", "Ring", "Spotlight"] {
        assert!(!hint.contains(name), "{name}: {hint}");
    }
    let comment = tab
        .split_once("property <bool> studio_rig")
        .and_then(|(before, _)| before.rsplit_once("property <int>"))
        .map(|(_, comment)| comment)
        .expect("the property is declared");
    assert!(!comment.contains("four"), "{comment}");
}

/// The bindings whose strings are shown to the cutter.
const SHOWN: [&str; 5] = ["hint", "text", "reason", "tooltip", "placeholder"];

/// The strings of the shown bindings of `source`, line breaks read as blanks.
fn visible_texts(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| SHOWN.contains(&binding.name.as_str()))
        .flat_map(|binding| {
            SourceText::new("value.slint", &binding.value)
                .expect("a Slint value")
                .literals()
        })
        .map(|literal| literal.text.replace('\n', " "))
        .collect()
}

/// The shown strings of `source` that contain `words`.
fn visible_texts_with(source: &SourceText, words: &str) -> Vec<String> {
    visible_texts(source)
        .into_iter()
        .filter(|text| text.contains(words))
        .collect()
}

/// No visible text calls the Design panel "Design Settings"; spoken names may.
#[test]
fn the_hints_send_the_user_to_the_place_of_the_setting() {
    const WORDS: &str = "Design Settings";
    for (sample, hits) in [
        (r#"hint: "in Design Settings";"#, 1),
        (r#"hint: "Design\nSettings";"#, 1),
        (r#"reader_label: "Edit Design Settings";"#, 0),
        ("// hint: \"in Design Settings\";\n", 0),
    ] {
        let text = format!("component A {{ B {{ {sample} }} }}");
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        assert_eq!(visible_texts_with(&sample, WORDS).len(), hits, "{text}");
    }

    let mut read = 0;
    for file in sources("ui", "slint") {
        read += visible_texts(&file).len();
        let found = visible_texts_with(&file, WORDS);
        assert!(found.is_empty(), "{}: {found:?}", file.path());
    }
    assert!(read > 500, "only {read} texts were read");
}

/// Every string of `path`, line breaks read as blanks.
fn strings_of(path: &str) -> Vec<String> {
    parts(path)
        .iter()
        .flat_map(SourceText::literals)
        .map(|literal| literal.text.replace('\n', " "))
        .collect()
}

#[test]
fn the_named_places_have_the_settings() {
    const METADATA: &str = "ui/components/metadata_editor_dialog.slint";
    const NEW_DESIGN: &str = "ui/components/new_design_dialog.slint";
    const PREFORM: &str = "ui/components/editor_inspector/preform_tab.slint";
    for (path, sentence) in [
        (
            METADATA,
            "These details do not include how the design is cut. Open the design to change that: \
             index gear, symmetry order and mirror under Edit... in the Tiers tab (symmetry order \
             and mirror in the Advanced interface), material and refractive index in the Stone \
             tab.",
        ),
        (
            NEW_DESIGN,
            "The material the new design starts with. You can change it at any time in the Stone \
             tab, also to a material of your own.",
        ),
        (
            NEW_DESIGN,
            "The material the new design starts with. You can change it later in the Stone tab.",
        ),
        (
            ROW,
            "Open the Design sheet: index gear, symmetry, title, header lines and the printed \
             proportions. It also shows the material, which you change in the Stone tab. Each \
             field applies when you press Enter or leave it; a typed gear or symmetry order \
             starts with Enter or its button.",
        ),
        (
            PREFORM,
            "The refractive index this design is judged and drawn with, and where it comes from: \
             a typed override, a custom catalog material, a built-in material, or the value the \
             file came with. You change it in the Stone tab. See the glossary.",
        ),
    ] {
        assert!(
            strings_of(path).iter().any(|text| text == sentence),
            "{path}: {sentence}"
        );
    }

    let stone = "ui/components/parameters_panel/stone_tab.slint";
    for name in ["RI Override", "Material"] {
        assert!(strings_of(stone).iter().any(|text| text == name), "{name}");
    }
    let sheet = strings_of(SHEET);
    assert!(sheet.iter().any(|text| text == "Edit in Stone Tab"));
    assert!(!sheet.iter().any(|text| text == "RI Override"));
    let row = strings_of(ROW);
    for name in ["Design", "Edit..."] {
        assert!(row.iter().any(|text| text == name), "{name}");
    }
}

const GEM_SECTION: &str = "ui/components/material_editor/gem_data_section.slint";
const FAMILIES: &str = "ui/components/material_editor/inclusion_families.slint";

/// The limits of the Material Editor come from Rust, so no Slint file types them.
#[test]
fn no_limit_of_the_editor_is_typed_in_slint() {
    // Describes the scale itself, which is not a limit Rust could change.
    const SCALE: &str = "The hardness range on the Mohs scale, 1 to 10. Fill only";
    for path in [GEM_SECTION, FAMILIES] {
        for text in strings_of(path) {
            if text.starts_with(SCALE) {
                continue;
            }
            for limit in ["200 characters", "1 to 10.", "up to four"] {
                assert!(!text.contains(limit), "{path}: {text}");
            }
        }
        let code = source(path).code();
        for typed in ["care_limit", "max_families: 4"] {
            assert!(!code.contains(typed), "{path}: {typed}");
        }
    }
}

/// The Gem Data section passes each typed text to Rust and reads no number itself.
#[test]
fn the_gem_section_reads_no_number_itself() {
    let code = source(GEM_SECTION).code();
    for reader in ["is-float", "to-float", "input-type"] {
        assert!(!code.contains(reader), "{reader}");
    }
    for file in sources("ui", "slint") {
        let code = file.code();
        for kind in ["input-type: decimal", "InputType.decimal"] {
            assert!(!code.contains(kind), "{}: {kind}", file.path());
        }
    }
}

/// Rust gives the reason the apply button of a comparison is off, and no code sets the flag.
/// The pane cannot be mounted as a unit, so the button is read as source.
#[test]
fn the_apply_button_takes_the_reason_rust_gives() {
    let path = "ui/components/optimizer_compare_pane.slint";
    let label = "\"Apply This Candidate\"";
    let file = source(path);
    let tree = SlintTree::new(&file);
    let button = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "ActionButton")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.name == "text" && binding.value == label)
        })
        .unwrap_or_else(|| panic!("{path}: no {label}"));
    for (name, value) in [
        ("enabled", "CompareModel.can_keep"),
        ("reason", "CompareModel.keep_problem"),
    ] {
        assert!(
            button
                .iter()
                .any(|binding| binding.name == name && binding.value == value),
            "{path}: {name}"
        );
    }
    for file in production_sources() {
        assert!(!file.code().contains("set_can_keep("), "{}", file.path());
    }
}

#[test]
fn new_design_uses_the_words_of_the_gallery() {
    let texts = strings_of("ui/components/new_design_dialog.slint");
    for text in &texts {
        assert!(!text.contains("Blank") && !text.contains(" -- "), "{text}");
    }
    assert!(
        texts
            .iter()
            .any(|text| text == "Pick a ready-made stone, or Empty to build the tiers yourself.")
    );
    // The dialog lists the blank card last, so it is found by its index.
    let mut cards = gallery_cards();
    assert_eq!(blank_card_name(&cards), Some("Empty"));
    cards.reverse();
    assert_eq!(blank_card_name(&cards), Some("Empty"));
    cards.retain(|card| card.template_index != 0);
    assert_eq!(blank_card_name(&cards), None);
}

/// The name of the card that starts without tiers.
fn blank_card_name(cards: &[GalleryCard]) -> Option<&str> {
    cards
        .iter()
        .find(|card| card.template_index == 0)
        .map(|card| card.name.as_str())
}

/// The two angle lines of the Preform tab say where their figures come from, and no text of
/// the design's settings calls the facets by the retired name.
#[test]
fn the_preform_tab_names_the_source_of_its_angles() {
    let tab = source("ui/components/editor_inspector/preform_tab.slint");
    let tree = SlintTree::new(&tab);
    let binding = |id: usize, name: &str| {
        tree.bindings(id)
            .into_iter()
            .find(|binding| binding.name == name)
            .map_or_else(String::new, |binding| flat(&binding.value))
    };
    for (line, facets) in [
        ("Crown angle (main facet)", "crown"),
        ("Pavilion angle (main facet)", "pavilion"),
    ] {
        let rows: Vec<usize> = (0..tree.blocks().len())
            .filter(|&id| binding(id, "name").contains(line))
            .collect();
        let [row] = rows[..] else {
            panic!("one line is named {line}, found {rows:?}");
        };
        let value = binding(row, "value");
        assert!(
            value.contains("\"from the tiers\"") && value.contains("\"-\""),
            "{value}"
        );
        let tooltip = binding(row, "tooltip");
        let expected = format!(
            "\"The angle of the main {facets} facets, read from the cutting \
             instructions\\nand compared with the usual range for the material.\""
        );
        assert!(tooltip.contains(&expected), "{tooltip}");
    }
    for path in [SHEET, ROW] {
        for literal in source(path).literals() {
            assert!(
                !literal.text.to_lowercase().contains("schedule"),
                "{path}: {}",
                literal.text
            );
        }
    }
}

#[test]
fn the_edit_hint_and_sheet_name_the_same_typed_field_exception() {
    const EXCEPTION: &str = "a typed gear or symmetry order starts with Enter or its button.";
    let hint = hint_starting(ROW, "Open the Design sheet:");
    let footnote = hint_starting(SHEET, "Each field applies when you press Enter");
    assert!(hint.ends_with(EXCEPTION), "{hint}");
    assert!(footnote.contains(EXCEPTION), "{footnote}");
}

#[test]
fn the_sheet_says_how_a_field_applies_and_how_to_drop_it() {
    let texts: Vec<String> = [SHEET, ROW]
        .iter()
        .flat_map(|path| source(path).literals())
        .map(|literal| literal.text)
        .collect();
    let count = |sentence: &str| texts.iter().filter(|text| *text == sentence).count();

    assert_eq!(
        count(
            "Each field applies when you press Enter or leave it, as one step you can undo; a \
             typed gear or symmetry order starts with Enter or its button. Esc in a field puts \
             the design's text back."
        ),
        1
    );
    assert_eq!(count("Apply what you typed and close the sheet."), 2);
    assert!(
        texts
            .iter()
            .any(|text| text.ends_with("Escape in a field puts the design's text back."))
    );
    for retired in ["Esc drops", "Escape drops", "X keeps", "Keeps what the open field holds"] {
        assert!(!texts.iter().any(|text| text.contains(retired)), "{retired}");
    }
    let sheet = source(SHEET).code();
    assert_eq!(sheet.matches("DesignSheetModel.open = false").count(), 1);
}
