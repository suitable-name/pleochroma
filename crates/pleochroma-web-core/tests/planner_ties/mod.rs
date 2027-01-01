//! Source rules of the browser planner's saves, its plan list, its stone rows and its turns:
//! the parts that must stay tied to the shared functions.

use crate::{
    body,
    common::{sources, web_app},
    place, slint, source,
};
use pleochroma_rules::{SlintTree, SourceText, squeezed};
use std::path::Path;

/// The code of every file with `extension` under `folder`, without white space, by path.
fn code_of(app: &Path, folder: &str, extension: &str) -> Vec<(String, String)> {
    sources(app, folder, extension)
        .into_iter()
        .map(|(path, text)| {
            let file = SourceText::new(&path, &text).expect("a Rust or Slint file");
            let code = squeezed(&file.without_test_items(&[]).code());
            (path, code)
        })
        .collect()
}

/// The arguments of every call of `name` in the squeezed `code`, the definition left out.
fn calls<'code>(code: &'code str, name: &str) -> Vec<&'code str> {
    let head = format!("{name}(");
    code.match_indices(&head)
        .filter(|&(at, _)| {
            let before = &code[..at];
            !before.ends_with("fn")
                && !before.ends_with(|c: char| c.is_alphanumeric() || c == '_')
        })
        .map(|(at, _)| {
            let rest = &code[at + head.len()..];
            let mut open = 1_u32;
            let end = rest.find(|c| {
                match c {
                    '(' => open += 1,
                    ')' => open -= 1,
                    _ => {}
                }
                open == 0
            });
            &rest[..end.unwrap_or(rest.len())]
        })
        .collect()
}

#[test]
fn the_browser_builds_the_question_with_the_shared_function() {
    let Some(app) = web_app() else {
        return;
    };
    let save = source(&app, "src/planner/results/save.rs");
    let replace = source(&app, "src/planner/results/save/replace.rs");
    let both = squeezed(&format!("{}{}", save.code(), replace.code()));
    for call in ["replace_question(", "replaced_by("] {
        place(&both, call, "the save");
    }
    let all = code_of(&app, "src", "rs");
    let writes: usize = all
        .iter()
        .map(|(_, code)| code.matches("rough_plans::save_plan(").count())
        .sum();
    assert_eq!(writes, 1);
    place(&body(&replace, "store"), "rough_plans::save_plan(", "store");
    for (path, code) in &all {
        assert!(!code.contains("put_plan"), "{path}");
    }
    place(&body(&save, "confirm_overwrite"), "store(", "confirm_overwrite");

    for (path, function) in [
        ("src/planner/run.rs", "begin"),
        ("src/planner/mod.rs", "reset_model"),
        ("src/planner/results.rs", "show_plan"),
        ("src/planner/results/save.rs", "begin_save"),
    ] {
        place(&body(&source(&app, path), function), "drop_pending(", function);
    }

    let row = slint(&app, "ui/planner/save_name_row.slint")
        .block_after("component ConfirmOverwriteRow inherits Rectangle")
        .expect("the question row");
    assert!(!row.contains("A saved plan called"), "{row}");
    place(&row, "RoughPlanModel.confirm-overwrite-detail", "the row");

    let storage = source(&app, "src/storage/rough_plans.rs");
    let write = body(&storage, "save_plan");
    assert!(place(&write, "NamesChanged", "save_plan") < place(&write, ".put(", "save_plan"));

    for (path, code) in code_of(&app, "src/planner", "rs") {
        for name in ["format_unix_date", "banner_text", "default_plan_name"] {
            for arguments in calls(&code, name) {
                assert!(arguments.contains("wall_seconds("), "{path}: {name}");
            }
        }
    }
}

#[test]
fn only_one_function_reads_a_text_for_the_list() {
    let Some(app) = web_app() else {
        return;
    };
    let storage = source(&app, "src/storage/rough_plans.rs");
    let code = squeezed(&storage.code());
    assert!(!code.contains("plan_summary("));
    assert_eq!(code.matches("get_all(None)").count(), 1);
    place(&body(&storage, "heads_in"), "heads.get_all(None)", "heads_in");
    let readers: usize = ["fill_head", "rename_plan"]
        .iter()
        .map(|name| body(&storage, name).matches("PlanFacts::of_text(").count())
        .sum();
    assert_eq!(readers, 2);
    assert_eq!(code.matches("PlanFacts::of_text(").count(), readers);
    for name in ["list_plans", "listing", "delete_plan"] {
        assert!(!body(&storage, name).contains("read_plan_record("), "{name}");
    }
    let writes: Vec<&str> = calls_of_methods(&code, ".transaction(")
        .into_iter()
        // `mode` is a transaction that may be one that writes.
        .filter(|arguments| arguments.contains("Mode::Write") || arguments.ends_with(",mode"))
        .collect();
    assert!(writes.len() >= 5, "{writes:?}");
    for arguments in writes {
        for store in ["STORE_ROUGH_PLANS", "STORE_PLAN_HEADS"] {
            assert!(arguments.contains(store), "{arguments}");
        }
    }
}

/// The arguments of every method call `head` (`.name(`) in the squeezed `code`.
fn calls_of_methods<'code>(code: &'code str, head: &str) -> Vec<&'code str> {
    code.match_indices(head)
        .map(|(at, _)| {
            let rest = &code[at + head.len()..];
            rest.split_once(")?").map_or(rest, |(arguments, _)| arguments)
        })
        .collect()
}

#[test]
fn every_answer_about_a_stone_goes_to_its_row() {
    let Some(app) = web_app() else {
        return;
    };
    let stones = squeezed(&source(&app, "src/planner/axis/stones.rs").code());
    assert!(!stones.contains("axis.note"));
    for call in [
        "tell(ctx,ui,key,NO_JOB_NOTE,3)",
        "stone_notes.start(key,FITTING_AGAIN_NOTE)",
        "stone_notes.start(key,GETTING_READY_NOTE)",
        "tell(ctx,ui,key,TURN_NOTE,0)",
        // The answer of a re-fit that found nothing is told by the shared landing.
        "Err(NO_FIT_NOTE.to_string())",
        "land_refit(",
    ] {
        place(&stones, call, "stones.rs");
    }

    let after = body(&source(&app, "src/planner/mod.rs"), "after_history");
    place(&after, "take_effect(", "after_history");
    let taken: usize = code_of(&app, "src/planner", "rs")
        .iter()
        .map(|(_, code)| code.matches("take_effect(").count())
        .sum();
    assert_eq!(taken, 1);

    let rows = slint(&app, "ui/planner/stone_rows.slint");
    let tree = SlintTree::new(&rows);
    let of_kind = |kind: &str| -> Vec<Vec<(String, String)>> {
        (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == kind)
            .map(|id| {
                tree.bindings(id)
                    .into_iter()
                    .map(|binding| (binding.name, squeezed(&binding.value)))
                    .collect()
            })
            .collect()
    };
    let has = |block: &[(String, String)], name: &str, part: &str| {
        block
            .iter()
            .any(|(bound, value)| bound == name && value.contains(part))
    };
    assert!(of_kind("NoteText").iter().any(|note| {
        has(note, "text", "root.entry.note") && has(note, "level", "root.entry.note-level")
    }));
    let segments = of_kind("KitSegment");
    let buttons = of_kind("KitButton");
    assert_eq!((segments.len(), buttons.len()), (4, 3));
    for block in segments.iter().chain(&buttons) {
        assert!(has(block, "enabled", "working"), "{block:?}");
        assert!(has(block, "reason", "working"), "{block:?}");
    }
    for field in of_kind("PlanField") {
        assert!(!field.iter().any(|(_, value)| value.contains("working")));
    }

    let by_level = "level==3?Theme.danger";
    for file in ["ui/planner/axis_card.slint", "ui/planner/stone_rows.slint"] {
        let code = squeezed(&slint(&app, file).code());
        assert!(!code.contains(by_level), "{file}");
    }
    let fields = squeezed(&slint(&app, "ui/planner/fields.slint").code());
    assert_eq!(fields.matches(by_level).count(), 1);
}

#[test]
fn the_planner_page_asks_no_rough_model_for_its_measure() {
    let Some(app) = web_app() else {
        return;
    };
    for (path, code) in code_of(&app, "src/planner", "rs") {
        assert!(!code.contains("model.measure()"), "{path}");
        assert!(
            path.ends_with("rough/scan.rs") || !code.contains(".to_halfspaces("),
            "{path}"
        );
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let handle = source(here, "src/solve/rough/handle.rs");
    for name in ["handle", "handle_ref"] {
        let calls = body(&handle, name).matches("refit_and_measure(").count();
        assert_eq!(calls, 1, "{name}");
    }
}

#[test]
fn both_apps_write_a_turn_through_the_shared_step() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = app.join("../pleochroma-cut");
    let mut apps = vec![(app, "src/planner", "src/planner/axis/stones.rs")];
    if desktop.join("src").is_dir() {
        apps.push((
            desktop,
            "src/gui/rough_plan",
            "src/gui/rough_plan/axis/stone.rs",
        ));
    }
    for (root, folder, turns) in apps {
        for (path, code) in code_of(&root, folder, "rs") {
            for gone in ["finish_pending_turn", "turned_since_commit"] {
                assert!(!code.contains(gone), "{path}: {gone}");
            }
            // Test files build the choices they look for.
            assert!(
                path.contains("tests") || !code.contains("free_pose:Some("),
                "{path}"
            );
        }
        let finish = body(&source(&root, turns), "finish_turn");
        place(&finish, "commit_turn(", turns);
        assert!(!finish.contains("edit_stones("), "{turns}");
    }
}
