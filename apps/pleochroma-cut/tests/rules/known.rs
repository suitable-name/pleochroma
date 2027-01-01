//! Exact counts for rule breaches with work planned to remove them.

use std::path::Path;

use pleochroma_rules::{
    Allow, BRITISH_FORM, Breach, DOC_WORDING, ENCODING, FILE_LENGTH, FORBIDDEN_NAME, HISTORY,
    KnownBreaches, MAX_FILE_LINES, SPELLING, WORDING, WORK_ITEM_ID, assert_only_known, uncovered,
};

use super::{
    advanced_notes::ADVANCED_NOTE,
    app, breaches_of,
    components::BUTTON_LABEL,
    controls::{
        ACTION_WITHOUT_GUARD, CHECKED_WITHOUT_CHECKABLE, CONTROL_WITHOUT_HINT, MOUSE_ONLY,
        NAME_NOT_AS_DRAWN, NO_RING, PRESS_WITHOUT_ROLE, RING_COLOR, WIDGET_WITHOUT_HINT,
        WIDGET_WITHOUT_NAME,
    },
    manual::RETIRED_NAME,
    materials::{CATALOG_COPY, MATERIAL_TABLE},
    row_models::{ROW_CALLBACK, ROW_STATE_BY_POSITION, WATCHED_LIST},
    spelling::open_spelling,
    vault_access::RULE as VAULT_ACCESS,
    wording::open_wording,
};

pub struct KnownList {
    pub rule: &'static str,
    pub rows: &'static str,
    pub ceiling: usize,
}

pub const LISTS: &[KnownList] = &[
    KnownList {
        rule: WORK_ITEM_ID,
        rows: include_str!("known/work_item_id.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: HISTORY,
        rows: include_str!("known/history.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: FORBIDDEN_NAME,
        rows: include_str!("known/forbidden_name.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: DOC_WORDING,
        rows: include_str!("known/doc_wording.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: WORDING,
        rows: include_str!("known/wording.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: BRITISH_FORM,
        rows: include_str!("known/british_form.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: SPELLING,
        rows: include_str!("known/spelling.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: MATERIAL_TABLE,
        rows: include_str!("known/material_table.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: CATALOG_COPY,
        rows: include_str!("known/catalog_copy.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: WATCHED_LIST,
        rows: include_str!("known/watched_list.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: ROW_STATE_BY_POSITION,
        rows: include_str!("known/row_state_by_position.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: ROW_CALLBACK,
        rows: include_str!("known/row_callback.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_designs",
        rows: include_str!("known/harness_designs.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_discarded-wait",
        rows: include_str!("known/harness_discarded-wait.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_credit",
        rows: include_str!("known/harness_credit.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_reached",
        rows: include_str!("known/harness_reached.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_keys",
        rows: include_str!("known/harness_keys.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_spaces",
        rows: include_str!("known/harness_spaces.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_dialogs",
        rows: include_str!("known/harness_dialogs.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_dropped-step",
        rows: include_str!("known/harness_dropped-step.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "harness_printed-error",
        rows: include_str!("known/harness_printed-error.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "own_file_writer",
        rows: include_str!("known/own_file_writer.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "message_window",
        rows: include_str!("known/message_window.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: ADVANCED_NOTE,
        rows: include_str!("known/advanced_note.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: CHECKED_WITHOUT_CHECKABLE,
        rows: include_str!("known/checked_without_checkable.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: CONTROL_WITHOUT_HINT,
        rows: include_str!("known/control_without_hint.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: WIDGET_WITHOUT_HINT,
        rows: include_str!("known/widget_without_hint.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: WIDGET_WITHOUT_NAME,
        rows: include_str!("known/widget_without_name.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: MOUSE_ONLY,
        rows: include_str!("known/mouse_only.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: NO_RING,
        rows: include_str!("known/no_ring.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: RING_COLOR,
        rows: include_str!("known/ring_color.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "unread_property",
        rows: include_str!("known/unread_property.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "unread_row_field",
        rows: include_str!("known/unread_row_field.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "uncalled_callback",
        rows: include_str!("known/uncalled_callback.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "needless_in_out",
        rows: include_str!("known/needless_in_out.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "one_way_binding",
        rows: include_str!("known/one_way_binding.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: "unused_import",
        rows: include_str!("known/unused_import.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: VAULT_ACCESS,
        rows: include_str!("known/vault_on_window_thread.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: RETIRED_NAME,
        rows: include_str!("known/retired_name.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: BUTTON_LABEL,
        rows: include_str!("known/button_label.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: NAME_NOT_AS_DRAWN,
        rows: include_str!("known/name_not_as_drawn.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: PRESS_WITHOUT_ROLE,
        rows: include_str!("known/press_without_role.tsv"),
        ceiling: 0,
    },
    KnownList {
        rule: ACTION_WITHOUT_GUARD,
        rows: include_str!("known/action_without_guard.tsv"),
        ceiling: 0,
    },
];

/// A listed surface whose text is intentional, with the reason it is kept.
pub const STAYS: &[Allow] = &[
    Allow {
        path: "src/bridge/preview_render.rs",
        rule: BRITISH_FORM,
        text: "Backdrop::Grey => \"grey\",",
        reason: "The stored key for the preview backdrop.",
    },
    Allow {
        path: "src/bridge/optical_overlay/snapshot.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(!text.to_lowercase().contains(\"",
            "col",
            "our",
            "\"), \"{text}\");"
        ),
        reason: "The term is input to a test that asserts this spelling is absent.",
    },
    Allow {
        path: "src/bridge/optical_overlay/snapshot.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(!refusal.to_lowercase().contains(\"",
            "col",
            "our",
            "\"), \"{refusal}\");"
        ),
        reason: "The term is input to a test that asserts this spelling is absent.",
    },
    Allow {
        path: "src/gui/optics/color_variants_section/tests.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(!row.tip.contains(\"",
            "col",
            "our",
            "\"), \"{}\", row.variant.label);"
        ),
        reason: "The term is input to a test that asserts this spelling is absent.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/sections.rs",
        rule: BRITISH_FORM,
        text: concat!("edited.remove(\"", "col", "our", "\");"),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/sections.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "for key in [\"",
            "col",
            "our",
            "\", \"pose_choices\", \"wizard_pose_choices\", \"wizard_best_color\"] {"
        ),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/tests_sections.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "text.contains(\"[",
            "col",
            "our",
            "]\\nversion = 1\\nzoned_json = \"),"
        ),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/tests_sections.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(!stored.payload.contains(\"[",
            "col",
            "our",
            "]\"), \"{}\", stored.payload);"
        ),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/tests_sections.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(text.contains(\"[",
            "col",
            "our",
            "]\\n\"), \"{text}\");"
        ),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/rough_plan/saved/tests_sections.rs",
        rule: BRITISH_FORM,
        text: concat!(
            "assert!(!text.contains(\"[",
            "col",
            "our",
            "]\"), \"{text}\");"
        ),
        reason: "Stored settings key for a saved rough plan.",
    },
    Allow {
        path: "src/gui/editor/native_io/export/tests.rs",
        rule: BRITISH_FORM,
        text: "catalogue_id: Some(\"catalogue-a\".to_owned()),",
        reason: "A fixture identity for a library attachment.",
    },
    Allow {
        path: "src/gui/editor/native_io/export/tests.rs",
        rule: BRITISH_FORM,
        text: "catalogue_id: Some(\"catalogue-b\".to_owned()),",
        reason: "A fixture identity for a catalogue attachment.",
    },
];

fn list(rule: &'static str) -> (&'static KnownList, KnownBreaches) {
    let list = LISTS
        .iter()
        .find(|list| list.rule == rule)
        .unwrap_or_else(|| panic!("no known list for {rule}"));
    let known = KnownBreaches::parse(rule, list.rows)
        .unwrap_or_else(|error| panic!("the known list for {rule} is malformed: {error}"));
    (list, known)
}

fn known_problems(rule: &'static str, breaches: &[Breach]) -> Vec<String> {
    let (list, known) = list(rule);
    known.problems(breaches, list.ceiling)
}

pub fn assert_known(rule: &'static str, breaches: &[Breach]) {
    let (list, known) = list(rule);
    assert_only_known(breaches, &known, list.ceiling);
}

#[test]
fn known_breaches_only_shrink() {
    let text_rules = [WORK_ITEM_ID, HISTORY, FORBIDDEN_NAME, BRITISH_FORM];
    let breaches: Vec<_> = app()
        .breaches
        .iter()
        .filter(|hit| text_rules.contains(&hit.rule))
        .cloned()
        .collect();
    let (open, problems) = uncovered(&breaches, STAYS, &[]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    for rule in text_rules {
        assert_known(rule, &open);
    }
    let wording = open_wording();
    assert_known(WORDING, &wording);
    assert_known(DOC_WORDING, &wording);
    assert_known(SPELLING, &open_spelling());
}

fn closed_list(list: &KnownList) -> Result<(), &'static str> {
    if list.ceiling != 0 {
        return Err("the ceiling must be zero");
    }
    if list
        .rows
        .lines()
        .map(str::trim)
        .any(|line| !line.is_empty() && !line.starts_with('#'))
    {
        return Err("the list contains an entry");
    }
    Ok(())
}

#[test]
fn all_known_lists_have_no_entries_and_zero_ceilings() {
    for list in LISTS {
        assert_eq!(closed_list(list), Ok(()), "{}", list.rule);
    }
}

#[test]
fn a_new_known_row_or_raised_ceiling_is_rejected() {
    for (rows, ceiling, expected) in [
        ("# path\\tcount\n\n  # another comment\n", 0, Ok(())),
        (
            "# path\\tcount\nsrc/window.rs\t1\n",
            0,
            Err("the list contains an entry"),
        ),
        ("# path\\tcount\n", 1, Err("the ceiling must be zero")),
    ] {
        let list = KnownList {
            rule: "sample",
            rows,
            ceiling,
        };
        assert_eq!(closed_list(&list), expected, "{rows:?}, ceiling {ceiling}");
    }
}

#[test]
fn the_test_support_crate_has_no_known_breach_of_ids_or_history() {
    for rule in [WORK_ITEM_ID, HISTORY] {
        let (list, _) = list(rule);
        let rows: Vec<&str> = list
            .rows
            .lines()
            .filter(|row| row.starts_with("test-support/"))
            .collect();
        assert_eq!(rows, [] as [&str; 0], "{rule}");
    }
}

#[test]
fn every_list_is_used_by_a_rule() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let entries = root
        .join("tests/rules/known")
        .read_dir()
        .unwrap_or_else(|error| panic!("cannot read the rules lists: {error}"));
    let mut files: Vec<_> = entries
        .map(|entry| {
            let path = entry
                .unwrap_or_else(|error| panic!("cannot read a rules list: {error}"))
                .path();
            assert_eq!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("tsv"),
                "{path:?}"
            );
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_else(|| panic!("invalid list file name: {path:?}"))
                .to_owned()
        })
        .collect();
    files.sort();
    let mut rules: Vec<_> = LISTS
        .iter()
        .map(|list| list.rule.to_ascii_lowercase())
        .collect();
    rules.sort();
    assert_eq!(files, rules);
    for list in LISTS {
        for row in list.rows.lines() {
            if row.is_empty() || row.starts_with('#') {
                continue;
            }
            let (path, _) = row
                .split_once('\t')
                .unwrap_or_else(|| panic!("malformed row: {row}"));
            assert!(root.join(path).is_file(), "{path} is listed but missing");
        }
    }
    let missing = std::panic::catch_unwind(|| assert_known("NO_SUCH_RULE", &[]));
    assert!(
        missing
            .err()
            .and_then(|error| error.downcast::<String>().ok())
            .is_some_and(|message| message.contains("NO_SUCH_RULE"))
    );
    let missing = std::panic::catch_unwind(|| known_problems("NO_SUCH_RULE", &[]));
    assert!(missing.is_err());
}

#[test]
fn a_file_of_801_lines_is_a_breach_whatever_its_kind() {
    // Each path with the breaches its file has one line over the limit.
    let cases = [
        ("src/a.rs", 1),
        ("ui/a.slint", 1),
        ("docs/manual/a.md", 1),
        ("scripts/a.ps1", 1),
        ("scripts/a.py", 1),
        ("Cargo.toml", 0),
    ];
    for (path, over) in cases {
        let too_long = |lines: usize| -> Vec<Breach> {
            breaches_of(path, "x\n".repeat(lines).as_bytes())
                .into_iter()
                .filter(|hit| hit.rule == FILE_LENGTH)
                .collect()
        };
        assert_eq!(too_long(MAX_FILE_LINES), [] as [Breach; 0], "{path}");
        let found = too_long(MAX_FILE_LINES + 1);
        assert_eq!(found.len(), over, "{path}: {found:?}");
        for hit in found {
            assert_eq!(hit.line, 801, "{path}");
            assert_eq!(hit.text, "801 lines (limit 800)", "{path}");
        }
    }
}

/// One input of the folder table and the rules it breaks.
struct FolderCase {
    path: &'static str,
    bytes: Vec<u8>,
    rules: &'static [&'static str],
}

#[test]
fn the_folder_of_a_file_decides_which_rules_read_it() {
    const WORD: &str = concat!("col", "our");
    const KIT_PAGE: &str = "../../crates/pleochroma-ui-kit/ui/a.slint";
    let shown = format!("Text {{ text: \"the {WORD}\"; }}");
    let page = format!("The {WORD}.");
    let comment = concat!("// before ", "the fix");
    let constant = format!("const A: &str = \"the {WORD}\";");
    let case = |path, text: &str, rules| FolderCase {
        path,
        bytes: text.as_bytes().to_vec(),
        rules,
    };
    let cases = [
        case("ui/a.slint", &shown, &[SPELLING, BRITISH_FORM][..]),
        case("docs/a.md", &page, &[BRITISH_FORM][..]),
        case("README.md", &page, &[BRITISH_FORM][..]),
        case(KIT_PAGE, &shown, &[BRITISH_FORM][..]),
        case("src/a.rs", comment, &[HISTORY][..]),
        case(KIT_PAGE, comment, &[][..]),
        case("tests/a.rs", &constant, &[SPELLING][..]),
        FolderCase {
            path: "src/a.rs",
            bytes: vec![0xff],
            rules: &[ENCODING],
        },
    ];
    for FolderCase { path, bytes, rules } in cases {
        let mut found: Vec<_> = breaches_of(path, &bytes)
            .iter()
            .map(|hit| hit.rule)
            .collect();
        found.sort_unstable();
        let mut expected = rules.to_vec();
        expected.sort_unstable();
        assert_eq!(
            found,
            expected,
            "{path}: {}",
            String::from_utf8_lossy(&bytes)
        );
    }
}
