//! The condition of a "Some advanced settings are in use" note holds no number, no text and no
//! `!=`: what counts as hidden and in use is a Rust rule with a test.
//!
//! The Preform tab's draft: the typed girdle offset ends with the draft, and every writer of the
//! offset uses the shared text.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText};
use std::collections::BTreeSet;

use super::known::assert_known;

pub const ADVANCED_NOTE: &str = "advanced_note";

/// `condition` with every `root.name` replaced by the value `name` is bound to, once.
fn resolved(condition: &str, values: &[(String, String)]) -> String {
    let mut parts = condition.split("root.");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
            .unwrap_or(part.len());
        let (name, rest) = part.split_at(end);
        let key = name.replace('_', "-");
        if let Some((_, value)) = values.iter().find(|(bound, _)| *bound == key) {
            out.push_str(value);
        } else {
            out.push_str("root.");
            out.push_str(name);
        }
        out.push_str(rest);
    }
    out
}

fn compares_literals(text: &str) -> bool {
    text.contains("!=")
        || text.contains('"')
        || text
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.')))
            .any(|word| word.starts_with(|ch: char| ch.is_ascii_digit()))
}

fn note_faults(source: &SourceText) -> Vec<Breach> {
    let tree = SlintTree::new(source);
    let values: Vec<(String, String)> = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .map(|binding| (binding.name, binding.value))
        .collect();
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "AdvancedNote")
        .filter_map(|(id, block)| {
            let condition = tree.condition(id)?;
            compares_literals(&resolved(&condition, &values)).then(|| Breach {
                path: source.path().to_owned(),
                line: block.line,
                rule: ADVANCED_NOTE,
                text: condition,
                words: Vec::new(),
            })
        })
        .collect()
}

#[test]
fn an_advanced_note_is_judged_in_rust() {
    let sample = |body: &str| {
        let text = format!("component A {{ {body} }}");
        let source = SourceText::new("a.slint", &text).unwrap_or_else(|| panic!("read sample"));
        note_faults(&source).len()
    };
    assert_eq!(sample("if root.size != 160: AdvancedNote {}"), 1);
    assert_eq!(
        sample("property <bool> note: XModel.in_use(root.v); if root.note: AdvancedNote {}"),
        0
    );
    assert_eq!(sample("if root.kind == \"a\": AdvancedNote {}"), 1);

    let faults: Vec<Breach> = sources("ui", "slint").iter().flat_map(note_faults).collect();
    assert_known(ADVANCED_NOTE, &faults);
}

const PREFORM_FORMS: &str = "src/gui/editor/callbacks/tier_actions/preform_forms.rs";
const PREFORM_PUSH: &str = "src/gui/editor/view/preform_push.rs";

/// The text of the innermost `{ ... }` of `code` that holds the byte `at`.
fn enclosing_block(code: &str, at: usize) -> &str {
    let mut depth = 0_usize;
    let start = code[..at]
        .char_indices()
        .rev()
        .find(|&(_, ch)| match ch {
            '}' => {
                depth += 1;
                false
            }
            '{' if depth == 0 => true,
            '{' => {
                depth -= 1;
                false
            }
            _ => false,
        })
        .map_or(0, |(start, _)| start);
    let mut depth = 0_usize;
    let end = code[at..]
        .char_indices()
        .find(|&(_, ch)| match ch {
            '{' => {
                depth += 1;
                false
            }
            '}' if depth == 0 => true,
            '}' => {
                depth -= 1;
                false
            }
            _ => false,
        })
        .map_or(code.len(), |(end, _)| at + end);
    &code[start..end]
}

#[test]
fn apply_ends_the_typed_offset() {
    let mut lowered = Vec::new();
    for file in production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/"))
    {
        let code = file.code();
        for (at, _) in code.match_indices("set_preform_edit_pending(false)") {
            assert!(
                enclosing_block(&code, at).contains("set_preform_y_typed(false)"),
                "{}: the draft flag goes down alone",
                file.path()
            );
            lowered.push(file.path().to_owned());
        }
    }
    lowered.sort();
    assert_eq!(lowered, [PREFORM_FORMS, PREFORM_FORMS, PREFORM_PUSH]);

    // The refresh pushes the offset without a scale, which would blank what stands before it.
    let commit = crate::settle::body(&source(PREFORM_FORMS), "fn commit(")
        .expect("preform_forms.rs has fn commit");
    let refresh = commit
        .find("refresh_after_size_edit(")
        .expect("commit refreshes the panel");
    for setter in ["set_applied_preform_y(", "set_preform_y_offset_mm("] {
        let at = commit.find(setter).unwrap_or_else(|| panic!("commit lacks {setter}"));
        assert!(at > refresh, "{setter} stands before the refresh");
    }
}

#[test]
fn no_offset_is_written_with_all_its_digits() {
    let files = production_sources();
    for path in [PREFORM_FORMS, PREFORM_PUSH] {
        let code = files
            .iter()
            .find(|file| file.path() == path)
            .unwrap_or_else(|| panic!("{path} is gone"))
            .code();
        assert!(!code.contains("mm.to_string()"), "{path}");
        for setter in ["set_applied_preform_y(", "set_preform_y_offset_mm("] {
            let calls: Vec<usize> = code.match_indices(setter).map(|(at, _)| at).collect();
            assert!(!calls.is_empty(), "{path}: no {setter}");
            for at in calls {
                assert!(code[at + setter.len()..].starts_with("text"), "{path}: {setter}");
                let bound = code[..at]
                    .rfind("let text")
                    .and_then(|start| code[start..at].split(';').next());
                assert!(
                    bound.is_some_and(|bound| bound.contains("preform_y_offset_mm_text(")),
                    "{path}: {setter} is not given the shared text"
                );
            }
        }
    }
}

/// The `EditorModel` members `code` reads, in order.
fn editor_members(code: &str) -> impl Iterator<Item = &str> {
    code.split("EditorModel.").skip(1).map(|rest| {
        let end = rest
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
            .unwrap_or(rest.len());
        &rest[..end]
    })
}

/// What the Design sheet's question holds that no control of the sheet does: every string
/// literal in it, and every `EditorModel` member that `sheet` and `fields` name nowhere else.
fn unknown_values(sheet: &SourceText, fields: &SourceText) -> Vec<String> {
    let text = sheet.code_and_strings();
    let (_, rest) = text
        .split_once("DesignSettingsModel.advanced_in_use(")
        .unwrap_or_else(|| panic!("{}: the question is gone", sheet.path()));
    let mut depth = 0_usize;
    let (end, _) = rest
        .char_indices()
        .find(|&(_, ch)| match ch {
            '(' => {
                depth += 1;
                false
            }
            ')' if depth == 0 => true,
            ')' => {
                depth -= 1;
                false
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("{}: the question does not end", sheet.path()));
    let call = SourceText::new("call.slint", &rest[..end]).unwrap_or_else(|| panic!("read call"));
    let named = [sheet.code(), fields.code()];
    let asked = call.code();
    let unbound = editor_members(&asked)
        .filter(|name| {
            named
                .iter()
                .flat_map(|code| editor_members(code))
                .filter(|other| other == name)
                .count()
                == 1
        })
        .map(str::to_owned);
    call.literals()
        .into_iter()
        .map(|literal| literal.text)
        .chain(unbound)
        .collect()
}

#[test]
fn the_rule_names_only_controls_of_the_sheet() {
    let sample = |value: &str| {
        let text =
            format!("component A {{ note: DesignSettingsModel.advanced_in_use({value}); }}");
        let sheet = SourceText::new("a.slint", &text).unwrap_or_else(|| panic!("read sample"));
        let fields = SourceText::new("b.slint", "").unwrap_or_else(|| panic!("read sample"));
        unknown_values(&sheet, &fields)
    };
    assert_eq!(sample("\"\""), [""]);
    assert_eq!(sample("EditorModel.gone"), ["gone"]);

    let sheet = source("ui/components/editor_design_sheet.slint");
    let fields = source("ui/components/editor_design_settings_fields.slint");
    assert_eq!(unknown_values(&sheet, &fields), Vec::<String>::new());
}

#[test]
fn the_note_names_what_it_judges() {
    let tab = source("ui/components/parameters_panel/render_output_tab.slint");
    let tooltips: Vec<String> = tab
        .literals()
        .into_iter()
        .map(|literal| literal.text.replace('\n', " "))
        .filter(|text| text.contains("hides some render settings"))
        .collect();
    let [tooltip] = tooltips.as_slice() else {
        panic!("one tooltip says what is hidden: {tooltips:?}");
    };
    for named in [
        "preview renderer and backdrop",
        "Ray-Traced smoothing and Fire",
    ] {
        assert!(tooltip.contains(named), "{named} is not named: {tooltip}");
    }
}

/// The names before the `:` of the comma-separated entries between `open` and the next `close`,
/// with `_` for every `-`.
fn entry_names(code: &str, open: &str, close: &str) -> BTreeSet<String> {
    let (body, _) = code
        .split_once(open)
        .and_then(|(_, rest)| rest.split_once(close))
        .unwrap_or_else(|| panic!("no `{open}` block"));
    body.split(',')
        .filter_map(|entry| entry.split_once(':'))
        .map(|(name, _)| name.trim().replace('-', "_"))
        .collect()
}

/// A field the struct literal of the call leaves out is 0 or `false` there and still compiles,
/// so it would be judged as if the setting held that value.
#[test]
fn the_render_tab_hands_every_hidden_value_to_the_rule() {
    let model = source("ui/models/settings.slint");
    let tab = source("ui/components/parameters_panel/render_output_tab.slint");
    let tab_code = tab.code();
    let declared = entry_names(&model.code(), "struct HiddenRenderValues {", "}");
    let handed = entry_names(&tab_code, "SettingsModel.advanced_in_use({", "})");

    assert_eq!(handed, declared);
    assert_eq!(declared.len(), 12, "{declared:?}");
    for name in [
        "ray_taps",
        "ray_fire",
        "thumbnail_renderer_index",
        "thumbnail_backdrop_index",
        "quality_preset_index",
    ] {
        assert!(declared.contains(name), "{name} is not judged");
    }
    assert_eq!(tab_code.matches("advanced_in_use(").count(), 1);
}
