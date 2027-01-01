//! The Gem Material Editor's shared ranges, grades and captions.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::SlintTree;

use super::super::binding;
use super::packed;

#[test]
fn the_material_editor_types_no_limit_of_the_shared_card() {
    let tree = SlintTree::new(&source(
        "ui/components/material_editor/structure_params.slint",
    ));
    let mut sliders = 0;
    let mut typed = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.component.is_some() || block.kind != "Slider" {
            continue;
        }
        sliders += 1;
        for end in ["minimum", "maximum"] {
            let value = binding(&tree, id, end);
            if !value
                .as_deref()
                .is_some_and(|value| value.starts_with("StructureParamsModel.ranges."))
            {
                typed.push(format!("line {}: {end} {value:?}", block.line));
            }
        }
    }
    assert_eq!(sliders, 5);
    assert_eq!(typed, Vec::<String>::new());

    let gem_data = source("ui/components/material_editor/gem_data_section.slint");
    let grades = [
        "Very poor",
        "Poor",
        "Fair",
        "Good",
        "Excellent",
        "Exceptional",
    ];
    let words: Vec<String> = gem_data
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| grades.contains(&text.as_str()))
        .collect();
    assert_eq!(words, Vec::<String>::new());
    let lists = packed(&gem_data.code());
    assert_eq!(
        lists
            .matches("model:MaterialRulesModel.toughness_words;")
            .count(),
        2
    );
}

#[test]
fn the_material_editor_writes_its_dots_one_way() {
    let texts = |name: &str| -> Vec<String> {
        source(&format!("ui/components/material_editor/{name}.slint"))
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect()
    };
    for (name, wanted) in [
        ("chromophore_picker/pick_section", "Pick Color..."),
        ("color_section", "Pick..."),
        ("color_pattern_section", "Add Pattern..."),
        ("color_pattern_section", "Edit Pattern..."),
        ("gem_data_section", "Specific Gravity"),
        ("template_selector", "Enter a name"),
    ] {
        assert!(
            texts(name).iter().any(|text| text == wanted),
            "{name}: {wanted}"
        );
    }
    for (name, gone) in [
        ("gem_data_section", "Specific gravity"),
        ("template_selector", "Enter gem name..."),
    ] {
        assert!(texts(name).iter().all(|text| text != gone), "{name}: {gone}");
    }
}
