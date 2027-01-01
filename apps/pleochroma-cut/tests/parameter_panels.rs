//! Guards the promises of the Design place's side panel (the look tabs of the Parameters panel)
//! that no unit test sees, because they are properties of the whole source tree:
//!
//! - the four-tab row (Tiers, Stone, Lighting, Render) lives in `design_panel.slint` and opens
//!   its tabs through `ParametersModel.show_panel`; the embedded form holds no tab row of its own;
//!
//! - only the explicit "Preview as..." handler sets the viewport material to "not linked to the
//!   design" (a silent unlink would show a picture that is not the design);
//! - the Stone tab and the Preform tab edit one stone width (one draft, `draft_id: "stone-width"`),
//!   and the width of the stone on the picture lives in the render context alone: no property of
//!   the UI models holds it a second time;
//! - no Slint file carries the "Linked to design" toggle.
//!
//! It only reads the sources as text, like `tests/rules/guide_hooks.rs` and `theme_tokens.rs`.

use pleochroma_cut_test_support::app_source::{
    parts, parts_text, production_sources, source, sources,
};
use pleochroma_rules::SourceText;

/// The file whose preview handler may unlink the viewport material.
const MATERIAL: &str = "src/gui/render/material.rs";
/// The link flag, as Slint reads its name.
const LINK: &str = "viewport-material-linked";
/// A dashed property name with its global, for the check of the name folding.
const WIDTH: &str = "SettingsModel.stone-width-mm";

/// What every call of the link's setter in the code of `source` passes, white space removed.
fn link_arguments(source: &SourceText) -> Vec<String> {
    const CALL: &str = "set_viewport_material_linked(";
    let code = source.code();
    code.match_indices(CALL)
        .map(|(at, _)| {
            let mut depth = 0_usize;
            code[at + CALL.len()..]
                .chars()
                .take_while(|&ch| {
                    match ch {
                        '(' => depth += 1,
                        ')' if depth == 0 => return false,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    true
                })
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>()
        })
        .collect()
}

/// Whether an argument of the link's setter is the literal `true`.
fn is_plain_true(argument: &str) -> bool {
    matches!(argument, "true" | "true,")
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

/// Where `name` stands in `folded` as a whole word.
fn places<'a>(folded: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    folded
        .match_indices(name)
        .map(|(at, _)| at)
        .filter(move |&at| {
            !folded[..at].ends_with(name_character)
                && !folded[at + name.len()..].starts_with(name_character)
        })
}

/// The lines of the code and strings of the file at `path` and of its parts, one after the other.
fn component_lines(path: &str) -> Vec<String> {
    parts(path)
        .iter()
        .flat_map(|part| {
            part.code_and_strings()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The line of `text` that the byte `at` stands on, trimmed.
fn line_at(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    text[start..].lines().next().unwrap_or_default().trim().to_owned()
}

/// Whether what stands before and after a name writes the property.
fn writes(before: &str, after: &str) -> bool {
    let after = after.trim_start();
    let assigns = ["<=>", "+=", "-=", "*=", "/="]
        .iter()
        .any(|operator| after.starts_with(operator))
        || after
            .strip_prefix('=')
            .is_some_and(|rest| !rest.starts_with(['=', '>']));
    assigns
        || before
            .trim_end_matches(|ch: char| name_character(ch) || ch == '.')
            .trim_end()
            .ends_with("<=>")
}

/// The lines of a folded Slint text that write the property `name`.
fn slint_writes(folded: &str, name: &str) -> Vec<String> {
    places(folded, name)
        .filter(|&at| writes(&folded[..at], &folded[at + name.len()..]))
        .map(|at| line_at(folded, at))
        .collect()
}

/// The lines of a folded Slint text that name `name` at all.
fn slint_names(folded: &str, name: &str) -> Vec<String> {
    places(folded, name).map(|at| line_at(folded, at)).collect()
}

/// A binding that only a trailing or block comment mentions is not code, so it cannot satisfy the
/// stone-width, tab-row or `changed` checks.
#[test]
fn a_trailing_or_block_comment_is_not_a_panel_binding() {
    let masked = SourceText::new("sample.slint", "Row { /* draft_id: \"stone-width\" */ }\nx: 1; // draft_id: \"stone-width\"")
        .unwrap_or_else(|| panic!("read sample"))
        .code_and_strings();
    assert!(
        !masked.lines().any(|line| line.contains("draft_id: \"stone-width\"")),
        "{masked}"
    );
}

#[test]
fn a_link_that_is_not_the_literal_true_is_found() {
    let cases: [(&str, &[&str], bool); 6] = [
        ("m.set_viewport_material_linked(linked);", &["linked"], false),
        ("m.set_viewport_material_linked(false);", &["false"], false),
        ("m.set_viewport_material_linked(\n    !preview,\n);", &["!preview,"], false),
        ("m.set_viewport_material_linked(true);", &["true"], true),
        ("m.set_viewport_material_linked(\n    true,\n);", &["true,"], true),
        ("// m.set_viewport_material_linked(false);", &[], true),
    ];
    for (text, arguments, allowed) in cases {
        let sample = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        let found = link_arguments(&sample);
        assert_eq!(found, arguments, "{text}");
        assert_eq!(
            found.iter().all(|argument| is_plain_true(argument)),
            allowed,
            "{text}"
        );
    }
}

#[test]
fn only_the_preview_handler_unlinks_the_viewport_material() {
    let mut unlinking = Vec::new();
    let mut linking = Vec::new();
    for file in production_sources() {
        for argument in link_arguments(&file) {
            if file.path() == MATERIAL {
                unlinking.push(argument);
            } else {
                assert!(
                    is_plain_true(&argument),
                    "{} passes `{argument}`: only `on_preview_material_chosen` may set the viewport \
                     material to not linked",
                    file.path()
                );
                linking.push(file.path().to_owned());
            }
        }
    }
    assert_eq!(unlinking, ["false"], "{MATERIAL}");
    for expected in [
        "src/gui/editor/callbacks/tier_actions/materials_symmetry.rs",
        "src/gui/editor/callbacks/tier_actions/viewport_material.rs",
    ] {
        assert!(
            linking.iter().any(|path| path == expected),
            "{expected} was not read: {linking:?}"
        );
    }
}

#[test]
fn a_slint_name_with_dashes_is_the_same_name() {
    let folded = |text: &str| {
        SourceText::new("a.slint", text)
            .unwrap_or_else(|| panic!("read sample"))
            .folded()
    };
    for written in [
        "ViewportModel.viewport-material-linked = false;",
        "ViewportModel.viewport_material_linked = false;",
        "ViewportModel.viewport-material-linked += 1;",
        "viewport_material_linked <=> root.x;",
        "checked <=> ViewportModel.viewport-material-linked;",
    ] {
        assert_eq!(slint_writes(&folded(written), LINK).len(), 1, "{written}");
    }
    for read in [
        "changed viewport_material_linked => { }",
        "if ViewportModel.viewport_material_linked == true: X { }",
        "in-out property <bool> viewport_material_linked: true;",
        "viewport_material_linked_too = 1;",
        "// viewport_material_linked = false;",
    ] {
        assert_eq!(
            slint_writes(&folded(read), LINK),
            [] as [String; 0],
            "{read}"
        );
    }
    for named in [
        "x: SettingsModel.stone-width-mm;",
        "x: SettingsModel.stone_width_mm;",
    ] {
        assert_eq!(slint_names(&folded(named), WIDTH).len(), 1, "{named}");
    }
}

#[test]
fn no_slint_file_unlinks_the_material_or_keeps_the_old_toggle() {
    for file in sources("ui", "slint") {
        let folded = file.folded();
        assert_eq!(
            slint_writes(&folded, LINK),
            [] as [String; 0],
            "{} writes {LINK}",
            file.path()
        );
        assert!(
            !folded.contains("LinkedToggle") && !folded.contains("Linked to design"),
            "{} still carries the Linked toggle",
            file.path()
        );
    }
    // The render pipeline relies on this read handler.
    let viewport = source("ui/models/viewport.slint").folded();
    assert!(
        viewport.contains("changed viewport-material-linked =>"),
        "ui/models/viewport.slint must keep `changed viewport_material_linked =>`"
    );
}

#[test]
fn the_stone_tab_and_the_preform_tab_share_one_stone_width() {
    for path in [
        "ui/components/parameters_panel/stone_tab.slint",
        "ui/components/editor_inspector/preform_tab.slint",
    ] {
        let text = parts_text(path);
        assert!(
            text.contains("draft_id: \"stone-width\""),
            "{path} must edit the draft of the girdle width"
        );
    }
}

/// The stone size is the design's axis-aligned width (`measure_model_width`), so the Stone tab's
/// Girdle Width hint states the axis rule next to the control.
#[test]
fn the_stone_tab_girdle_width_hint_states_the_axis_rule() {
    let text = parts_text("ui/components/parameters_panel/stone_tab.slint");
    let flat = text.replace("\\n", " ");
    assert!(
        flat.contains("measured along the design's own axes")
            && flat.contains("turned about its vertical axis reports its axis-aligned extent"),
        "the Girdle Width hint must state that the width is the axis-aligned extent"
    );
}

/// The library card's dispersion chip waits for the data of the very material on show, like the
/// RI and critical-angle chips (`lib_facts_shown`). The color group still offers the clearing
/// "Default" tile for an unlocked physics conflict.
#[test]
fn the_library_dispersion_chip_waits_for_the_material_on_show() {
    let lines = component_lines("ui/components/parameters_panel/stone_tab.slint");
    let chip = lines
        .iter()
        .find(|line| line.contains("EditorModel.gem_dispersion != \"\""))
        .expect("the library card has a dispersion chip");
    assert!(
        chip.contains("root.lib_facts_shown"),
        "the dispersion chip must be gated on lib_facts_shown: {chip}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("root.unlocked && EditorModel.physics_override_conflict")),
        "an unlocked physics conflict keeps the clearing Default tile enabled"
    );
}

#[test]
fn the_design_panel_owns_the_tab_row_and_the_form_holds_none() {
    let panel = source("ui/components/design_panel.slint").code_and_strings();
    assert!(
        panel
            .lines()
            .any(|line| line.contains("labels: [\"Tiers\", \"Stone\", \"Lighting\", \"Render\"]")),
        "design_panel.slint must carry the four-tab row"
    );
    assert!(
        panel
            .lines()
            .any(|line| line.contains("selected(i) => { ParametersModel.show_panel(i); }")),
        "the tab row must open its tab through ParametersModel.show_panel"
    );
    let form = source("ui/components/parameters_panel/parameters_panel.slint").code_and_strings();
    for line in form.lines() {
        assert!(
            !line.contains("KitFillSegments") && !line.contains("floating"),
            "parameters_panel.slint holds the embedded form only, no tab row or floating mode: {line}"
        );
    }
}

/// The render context is the one home of the width of the stone on the picture.
#[test]
fn the_stones_width_lives_in_the_render_context_only() {
    for file in sources("ui", "slint") {
        assert_eq!(
            slint_names(&file.folded(), "stone-width-mm"),
            [] as [String; 0],
            "{} holds the width of the stone a second time",
            file.path()
        );
    }
    let second_home: Vec<String> = production_sources()
        .iter()
        .filter(|file| {
            let code = file.code();
            code.contains("set_stone_width_mm(") || code.contains("get_stone_width_mm(")
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(second_home, [] as [String; 0]);
}

#[test]
fn the_library_card_shows_the_sentence_rust_wrote() {
    let tab = component_lines("ui/components/parameters_panel/stone_tab.slint");
    assert_eq!(
        tab.iter()
            .filter(|line| line.contains("SettingsModel.library_width_note"))
            .count(),
        1,
        "the library card shows the sentence Rust wrote"
    );
    for file in sources("ui", "slint") {
        assert!(
            !file.code_and_strings().contains("7 mm, the default"),
            "{} names the width in a fixed text",
            file.path()
        );
    }
}
