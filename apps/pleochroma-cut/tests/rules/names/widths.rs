//! The one name of the finished stone's width on the fields that ask for it.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat, forbidden_names};

use super::NAMES;

/// The `label`, `alabel` and `hint` of each element of `file` of the kind `kind` whose `value`
/// is bound to `value`.
fn field_words(file: &SourceText, kind: &str, value: &str) -> Vec<Vec<String>> {
    let tree = SlintTree::new(file);
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == kind)
        .map(|id| tree.bindings(id))
        .filter(|bindings| {
            bindings
                .iter()
                .any(|binding| binding.name == "value" && binding.value == value)
        })
        .map(|bindings| {
            bindings
                .into_iter()
                .filter(|binding| ["label", "alabel", "hint"].contains(&binding.name.as_str()))
                .map(|binding| binding.value)
                .collect()
        })
        .collect()
}

#[test]
fn the_width_fields_of_the_planner_and_the_color_window_say_girdle_width() {
    let planner = [
        "\"Min Girdle Width\"",
        "\"Min Girdle Width (mm)\"",
        "\"The narrowest stone the planner may place, measured across its shorter side, in millimeters.\"",
    ];
    for (path, value) in [
        (
            "ui/components/rough_planner/plan_form.slint",
            "RoughPlanModel.min_width_mm",
        ),
        (
            "../../apps/pleochroma-web/ui/planner/plan_form.slint",
            "RoughPlanModel.min-width-mm",
        ),
    ] {
        let file = source(path);
        assert_eq!(field_words(&file, "PlanField", value), [planner], "{path}");
        assert_no_old_name(&file);
    }

    let file = source(concat!("ui/rough_col", "our_window/fit.slint"));
    let window = [
        "\"Planned Girdle Width (mm)\"",
        "\"The girdle width of the cut stone, for the predicted color next to the 7 mm reference.\"",
    ];
    assert_eq!(
        field_words(&file, "RoughField", "root.planned_text"),
        [window]
    );
    assert_no_old_name(&source(concat!("ui/rough_col", "our_window.slint")));
    for file in sources(concat!("ui/rough_col", "our_window"), "slint") {
        assert_no_old_name(&file);
    }
}

/// The hints of a target in millimeters name the width the program converts with.
#[test]
fn the_tier_form_hints_say_girdle_width() {
    let literals: Vec<String> = sources("ui/components/editor_inspector", "slint")
        .iter()
        .flat_map(SourceText::literals)
        .map(|literal| flat(&literal.text))
        .collect();
    for (start, hint) in [
        (
            "Girdle thickness: this tier's own mast",
            "Girdle thickness: this tier's own mast is searched (bisected) until the girdle is \
             this many mm thick at its girdle line, at the thinnest point there. Millimeters are \
             converted with the girdle width, as for Depth. The search costs several solves \
             rather than one.",
        ),
        (
            "Table width: this tier's own mast",
            "Table width: this tier's own mast is searched (bisected) until the table facet's \
             measured width matches this value in mm. Millimeters are converted with the girdle \
             width, as for Depth. The search costs several solves rather than one.",
        ),
    ] {
        let found: Vec<&str> = literals
            .iter()
            .map(String::as_str)
            .filter(|text| text.starts_with(start))
            .collect();
        assert_eq!(found, [hint]);
    }
}

/// Fails when a string of `file` still holds the old name of the width.
fn assert_no_old_name(file: &SourceText) {
    const OLD: &str = concat!("Stone ", "Width");
    let left: Vec<String> = file
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| text.contains(OLD))
        .collect();
    assert_eq!(left, [] as [String; 0], "{}", file.path());
}

#[test]
fn the_old_names_of_the_width_fields_count_in_comments_labels_and_documents() {
    for (old, say) in [
        (concat!("min stone ", "width"), "min girdle width"),
        (concat!("planned stone ", "width"), "planned girdle width"),
    ] {
        for (path, text) in [
            ("sample.rs", format!("/// The {old}, mm.\nfn a() {{}}")),
            ("sample.slint", format!("label: \"{old}\";")),
            ("docs/a.md", format!("The {old}.")),
        ] {
            let found = forbidden_names(path, &text, NAMES);
            assert_eq!(found.len(), 1, "{path}: {found:?}");
            assert!(
                found[0].text.ends_with(&format!("(say: {say})")),
                "{path}: {found:?}"
            );
        }
    }
}
