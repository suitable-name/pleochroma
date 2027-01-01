//! Source rules of the browser's Rough Planner: every action applies the typed texts first, the
//! fields carry the names Rust marks them by, and the rules both planners share have one owner.
//!
//! The page is wasm32-only, so its sources are read as text. The checks skip when the apps are
//! not next to this crate.

mod common;
mod planner_ties;
mod planner_waits;

use common::{sources, web_app};
use pleochroma_rules::{SlintTree, SourceText, squeezed};
use std::{collections::BTreeSet, fs, path::Path};

/// The source at `path` under `root`.
fn source(root: &Path, path: &str) -> SourceText {
    let text = fs::read_to_string(root.join(path))
        .unwrap_or_else(|error| panic!("cannot read {path}: {error}"));
    SourceText::new(path, &text).expect("a Rust or Slint file")
}

/// The Slint source at `path` under `root`, its names written with hyphens.
fn slint(root: &Path, path: &str) -> SourceText {
    let folded = source(root, path).folded();
    SourceText::new(path, &folded).expect("a Slint file")
}

/// The body of the only function `name` of `file`, without white space; a function with
/// generic parameters is found too.
fn body(file: &SourceText, name: &str) -> String {
    let head = format!("fn {name}(");
    file.block_after(&head)
        .or_else(|| file.block_after(&format!("fn {name}<")))
        .map_or_else(
            || panic!("{} has no single `{head}`", file.path()),
            |block| squeezed(&block),
        )
}

/// Where `needle` first stands in `text`.
fn place(text: &str, needle: &str, what: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{what} does not hold `{needle}`"))
}

/// One function that must settle the typed texts before it reads anything.
struct Settles {
    file: &'static str,
    function: &'static str,
    call: &'static str,
}

/// The actions of the planner and the call each of them makes.
fn settling_actions() -> Vec<Settles> {
    let row = |file, function, call| Settles {
        file,
        function,
        call,
    };
    let inputs = "settle_inputs(";
    let say = "settle_or_say(";
    vec![
        row("run.rs", "plan_with", inputs),
        row("results/save.rs", "begin_save", inputs),
        row("results/save.rs", "confirm_save", inputs),
        row("rough/carat.rs", "fit_to_weight", inputs),
        row("rough.rs", "set_base", say),
        row("rough.rs", "undo_shape", say),
        row("rough.rs", "redo_shape", say),
        row("rough/cuts.rs", "add_cut", say),
        row("rough/cuts.rs", "cut_faces_changed", say),
        row("rough/cuts.rs", "remove_cut", "settle_leaving("),
        row("rough/scan.rs", "import_obj", say),
        row("rough/scan.rs", "rescan_units", say),
        row("rough/inclusions.rs", "add_inclusion", say),
        row("rough/inclusions.rs", "remove_inclusion", say),
        row("mod.rs", "new_model", say),
        row("mod.rs", "hide", "settle_typed("),
        row("axis.rs", "make_set", say),
        row("axis.rs", "pick_start", say),
        row("axis.rs", "fit_length", say),
        row("axis/rules.rs", "rule_edit", say),
        row("axis/stones.rs", "stone_action", say),
        row("view/click.rs", "perform_add", say),
        row("saved.rs", "open_saved", say),
        row("saved/transfer.rs", "import_saved", say),
        row("hand_off.rs", "open_in_editor", say),
    ]
}

/// The callbacks of `RoughPlanModel` whose action settles (a row above, or a handler checked
/// below).
const SETTLING_CALLBACKS: [&str; 30] = [
    "plan",
    "plan-more-time",
    "replan-loaded",
    "begin-save",
    "confirm-save",
    "fit-to-weight",
    "set-base",
    "undo-shape",
    "redo-shape",
    "add-cut",
    "cut-faces-changed",
    "remove-cut",
    "import-obj",
    "rescan-units",
    "add-inclusion",
    "remove-inclusion",
    "new-model",
    "close-planner",
    "axis-make-set",
    "axis-unknown",
    "axis-pick-start",
    "axis-fit-length",
    "rule-edit",
    "stone-action",
    "select-result",
    "select-group",
    "legend-picked",
    "open-saved",
    "import-saved",
    "open-in-editor",
];

/// The callbacks that need no settling.
const FREE_CALLBACKS: [&str; 38] = [
    // Views, hovering and the camera: they change no text and no model.
    "view-resized",
    "view-orbit",
    "view-zoom",
    "view-drag-begin",
    "view-drag-end",
    "view-hover",
    "view-click",
    "view-double-click",
    "view-preset",
    "view-pointer",
    "view-toggles-changed",
    "finding-show",
    "cut-selected",
    "cut-plan-toggled",
    // The field callbacks themselves, which apply their own text.
    "base-field-committed",
    "cut-field-edited",
    "cut-field-committed",
    "axis-edit",
    "stone-reason-edited",
    "settle-fields",
    "settings-changed",
    // They leave the fields and the model alone.
    "open-planner",
    "cancel",
    "open-help",
    "dismiss-scan-refusal",
    "select-design",
    "show-result-in-library",
    "show-all-in-library",
    "show-saved-plans",
    "toggle-keep",
    "toggle-exclude",
    "restore-excluded",
    "restore-all-excluded",
    // Answers to a question the settling action asked.
    "confirm-replace",
    "confirm-overwrite",
    // The saved plans' own rows; opening one settles in `open_saved`.
    "rename-saved",
    "delete-saved",
    "export-saved",
];

#[test]
fn every_action_of_the_browser_planner_applies_the_typed_texts_first() {
    let Some(app) = web_app() else {
        return;
    };
    let planner = app.join("src/planner");
    for Settles {
        file,
        function,
        call,
    } in settling_actions()
    {
        let text = body(&source(&planner, file), function);
        let at = place(&text, call, function);
        for later in ["history.", "picker::", "guard_unsaved_results("] {
            assert!(
                text.find(later).is_none_or(|other| at < other),
                "{function}: `{call}` comes after `{later}`"
            );
        }
    }

    let click = body(&source(&planner, "view/click.rs"), "click_at");
    for (arm, change) in [
        ("ClickAction::SelectStone", "select_stone("),
        ("ClickAction::ClearGroup", "set_selected_group("),
    ] {
        let rest = &click[place(&click, arm, "click_at")..];
        assert!(
            place(rest, "settle_or_say(", arm) < place(rest, change, arm),
            "{arm}"
        );
    }

    let view = body(&source(&planner, "view.rs"), "wire");
    for handler in [
        "on_select_result(move|index|{ifsettle_or_say(&c)",
        "on_select_group(move|result,group|{ifsettle_or_say(&c)",
        "on_legend_picked(move|group|{ifsettle_or_say(&c)",
    ] {
        place(&view, handler, "the view's wire");
    }
    let axis = body(&source(&planner, "axis.rs"), "wire");
    place(
        &axis,
        "on_axis_unknown(move||{ifsettle::settle_or_say(&c)",
        "the axis card's wire",
    );

    let model = slint(&app, "ui/models/rough_plan_model.slint");
    let tree = SlintTree::new(&model);
    let declared: BTreeSet<String> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.as_deref() == Some("RoughPlanModel"))
        .flat_map(|id| tree.callbacks(id))
        .map(|callback| callback.name)
        .collect();
    let listed: BTreeSet<String> = SETTLING_CALLBACKS
        .iter()
        .chain(&FREE_CALLBACKS)
        .map(|&name| name.to_owned())
        .collect();
    assert_eq!(declared, listed);
}

#[test]
fn the_planner_fields_of_the_browser_have_the_names_rust_marks() {
    let Some(app) = web_app() else {
        return;
    };
    let mut bound = Vec::new();
    for file in ["axis_card", "rule_editor", "stone_rows", "parts"] {
        let text = slint(&app, &format!("ui/planner/{file}.slint"));
        let tree = SlintTree::new(&text);
        for id in 0..tree.blocks().len() {
            if tree.blocks()[id].kind != "PlanField" {
                continue;
            }
            for binding in tree.bindings(id) {
                assert!(binding.name != "invalid", "{file} binds `invalid`");
                if binding.name != "field" {
                    continue;
                }
                let value = binding.value;
                if let Some(end) = value.strip_prefix("root.id-prefix + \"") {
                    for prefix in ["plan", "design"] {
                        bound.push(format!("{prefix}{}", end.trim_end_matches('"')));
                    }
                } else {
                    bound.push(value.trim_matches('"').to_owned());
                }
            }
        }
    }
    bound.sort();

    let shared = source(
        &app.join("../../crates/pleochroma-editor/src/rough_planner"),
        "typed_fields.rs",
    );
    let mut ids: Vec<String> = shared
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| {
            ["axis-", "plan-", "design-"]
                .iter()
                .any(|start| text.starts_with(start))
        })
        .collect();
    ids.sort();
    assert_eq!(ids.len(), 11);
    assert_eq!(bound, ids);

    let parts = squeezed(slint(&app, "ui/planner/parts.slint").text());
    for needle in [
        "ifroot.problem!=\"\":Rectangle",
        "accessible-description:root.problem!=\"\"?root.problem:root.hint",
        "TooltipText{text:@markdown(\"\\{root.problem",
    ] {
        place(&parts, needle, "parts.slint");
    }
    assert!(!parts.contains("bool>invalid"));
}

#[test]
fn the_browser_brings_every_typed_reason_to_rust() {
    let Some(app) = web_app() else {
        return;
    };
    let parts = squeezed(slint(&app, "ui/planner/parts.slint").text());
    place(&parts, "root.edited(t);", "parts.slint");
    let rows = squeezed(slint(&app, "ui/planner/stone_rows.slint").text());
    for needle in [
        "edited(t)=>{RoughPlanModel.stone-reason-edited(root.entry.stone,t);}",
        "property<string>stored:root.entry.reason;",
        "changedstored=>{root.reason-text=self.stored;}",
    ] {
        place(&rows, needle, "stone_rows.slint");
    }
    let planner = app.join("src/planner");
    let push = body(&source(&planner, "axis.rs"), "push_rows");
    place(&push, "sync_rows(", "push_rows");
    let echo = body(&source(&planner, "axis/stones.rs"), "reason_edited");
    place(&echo, "set_row_data(", "reason_edited");
}

#[test]
fn every_change_of_the_cut_list_settles_its_fields_first() {
    let Some(app) = web_app() else {
        return;
    };
    let planner = app.join("src/planner");
    let cuts = source(&planner, "rough/cuts.rs");
    let calls = ["settle_cut_fields(", "settle_or_say(", "settle_leaving("];
    let settled_at = |text: &str, what: &str| {
        calls
            .iter()
            .filter_map(|call| text.find(call))
            .min()
            .unwrap_or_else(|| panic!("{what} does not settle"))
    };
    for function in ["add_cut", "remove_cut", "cut_faces_changed"] {
        let text = body(&cuts, function);
        assert!(
            settled_at(&text, function) < place(&text, "edit_model(", function),
            "{function}"
        );
    }
    let add = body(&source(&planner, "view/click.rs"), "perform_add");
    let at = settled_at(&add, "perform_add");
    for later in [
        "set_face_from_view_armed(",
        "add_committed_cut(",
        "ROUGH_CUT_FROM_VIEW",
    ] {
        assert!(at < place(&add, later, "perform_add"), "{later}");
    }
    for (path, text) in sources(&app, "src/planner", "rs") {
        let allowed = ["src/planner/rough.rs", "src/planner/rough/cuts.rs"];
        if allowed.contains(&path.as_str()) || path == "src/planner/view/click.rs" {
            continue;
        }
        let code = SourceText::new(&path, &text).expect("a Rust file").code();
        assert!(!code.contains("add_committed_cut"), "{path}");
    }
    let mut owners = vec![body(&cuts, "settle_cut_fields")];
    let desktop = app.join("../pleochroma-cut/src/gui/rough_plan");
    if desktop.is_dir() {
        owners.push(body(&source(&desktop, "editing.rs"), "settle_cut_fields"));
    }
    for text in owners {
        place(&text, "bad_cut_row(", "settle_cut_fields");
        place(&text, "cut_refusal(", "settle_cut_fields");
    }
    let code = squeezed(&cuts.code());
    for direct in ["history.model.cuts.push", "history.model.cuts.remove("] {
        assert!(!code.contains(direct), "{direct}");
    }
}

#[test]
fn every_cut_field_of_the_browser_follows_the_revision_of_its_row() {
    let Some(app) = web_app() else {
        return;
    };
    let list = slint(&app, "ui/planner/cut_list.slint");
    let tree = SlintTree::new(&list);
    let mut uses = 0;
    for id in 0..tree.blocks().len() {
        if tree.blocks()[id].kind != "CutNum" {
            continue;
        }
        uses += 1;
        assert!(
            tree.bindings(id)
                .iter()
                .any(|binding| binding.name == "revision" && binding.value.ends_with(".revision")),
            "the CutNum at line {} has no revision",
            tree.blocks()[id].line
        );
    }
    assert!(uses >= 8, "{uses} uses of CutNum");

    let number = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("CutNum"))
        .expect("the component CutNum");
    let handler = |name: &str| {
        tree.descendants(number)
            .into_iter()
            .find(|&id| tree.blocks()[id].name == name)
            .map_or_else(
                || panic!("CutNum has no `{name}`"),
                |id| squeezed(tree.text(id)),
            )
    };
    let taken = handler("changed revision");
    place(&taken, "field.text=root.text;", "changed revision");
    place(&taken, "root.dirty=false;", "changed revision");
    let _ = handler("changed text");

    let model = slint(&app, "ui/models/rough_plan_model.slint");
    let row = model
        .block_after("export struct RoughCutRow")
        .expect("the struct RoughCutRow");
    assert!(squeezed(&row).contains("revision:int"));
}

#[test]
fn the_browser_takes_a_bad_cut_text_back_without_a_timer() {
    let Some(app) = web_app() else {
        return;
    };
    let cuts = source(&app.join("src/planner"), "rough/cuts.rs");
    let code = cuts.code();
    assert!(!code.contains("Timer"));
    assert!(!code.contains("REVERT_DELAY"));
    let show = body(&cuts, "show_model_row");
    assert_eq!(show.matches("revision+=1").count(), 1);
    for field in [
        "CutField::A,",
        "CutField::B,",
        "CutField::C,",
        "CutField::Azimuth,",
        "CutField::Elevation,",
        "CutField::Depth",
        "set_slint_field(",
    ] {
        place(&show, field, "show_model_row");
    }
    place(
        &body(&cuts, "cut_field_committed"),
        "show_model_row(",
        "cut_field_committed",
    );
}

#[test]
fn both_planners_take_the_axis_rules_from_the_shared_crate() {
    let Some(app) = web_app() else {
        return;
    };
    let copies = [
        "fn edited_orientation",
        "fn fit_note",
        "fn changed_since_planning",
        "fn has_crystal_axis",
        "fn is_biaxial",
        "fn number(value",
        "fn angle(text",
    ];
    let mut files = sources(&app, "src/planner", "rs");
    let desktop = app.join("../pleochroma-cut");
    if desktop.join("src/gui/rough_plan").is_dir() {
        files.extend(sources(&desktop, "src/gui/rough_plan", "rs"));
    }
    for (path, text) in files {
        let code = SourceText::new(&path, &text).expect("a Rust file").code();
        for copy in copies {
            assert!(!code.contains(copy), "{path} defines `{copy}`");
        }
    }
    let rules = source(
        &app.join("../../crates/pleochroma-editor/src/rough_planner"),
        "axis/rules.rs",
    )
    .code();
    for copy in ["fn number(value", "fn angle(text"] {
        assert!(!rules.contains(copy), "axis/rules.rs defines `{copy}`");
    }
    let axis = source(&app.join("src/planner"), "axis.rs").code();
    assert!(squeezed(&axis).contains("panel::{changed_since_planning"));
}

/// The Slint files of the planner screen, names written with hyphens, without white space.
fn planner_screen(app: &Path) -> Vec<(String, SourceText)> {
    sources(app, "ui/planner", "slint")
        .into_iter()
        .map(|(path, _)| {
            let text = slint(app, &path);
            (path, text)
        })
        .collect()
}

/// The places of the elements of the kind `kind`.
fn of_kind(tree: &SlintTree, kind: &str) -> Vec<usize> {
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == kind)
        .collect()
}

#[test]
fn the_browser_changes_its_layout_cards_in_place() {
    let Some(app) = web_app() else {
        return;
    };
    let planner = app.join("src/planner");
    let results = source(&planner, "results.rs");
    let push = body(&results, "push_results");
    place(&push, "refresh_rows(", "push_results");
    for whole in ["set_results(", "VecModel::from("] {
        assert!(!push.contains(whole), "push_results holds `{whole}`");
    }

    let rows = source(&planner, "results/rows.rs");
    let refresh = body(&rows, "refresh_rows");
    assert_eq!(refresh.matches("VecModel::from(").count(), 1);
    assert!(
        place(&refresh, "ifanother_list", "refresh_rows")
            < place(&refresh, "VecModel::from(", "refresh_rows")
    );
    place(&refresh, "carried(", "refresh_rows");
    place(&refresh, "sync_rows(", "refresh_rows");

    let carried = body(&rows, "carried");
    for needle in ["push_rows(", "sync_rows(", "cut_plan:old.cut_plan"] {
        place(&carried, needle, "carried");
    }

    place(
        &body(&results, "clear_outputs"),
        "rows_epoch=None",
        "clear_outputs",
    );
    place(
        &body(&source(&planner, "mod.rs"), "reset_model"),
        "rows_epoch=None",
        "reset_model",
    );
}

/// What a menu entry does before it closes its menu: the first statement that is no copy.
fn first_action(handler: &str) -> &str {
    handler
        .split(';')
        .find(|statement| !statement.starts_with("let"))
        .unwrap_or_default()
}

#[test]
fn no_menu_of_the_browser_planner_is_drawn_as_a_layer() {
    let Some(app) = web_app() else {
        return;
    };
    assert!(!app.join("ui/planner/menus.slint").exists());
    let mut titles = BTreeSet::new();
    let mut design_handlers = String::new();
    for (path, file) in planner_screen(&app) {
        let flat = squeezed(file.text());
        for gone in ["menu-kind", "menus-escaped", "menus-closed", "RoughMenus"] {
            assert!(!flat.contains(gone), "{path} holds `{gone}`");
        }
        let tree = SlintTree::new(&file);
        for popup in of_kind(&tree, "PopupWindow") {
            let bound = |name: &str| {
                tree.bindings(popup)
                    .into_iter()
                    .find(|binding| binding.name == name)
                    .map_or_else(String::new, |binding| squeezed(&binding.value))
            };
            assert_eq!(bound("close-policy"), "close-on-click-outside", "{path}");
            assert!(bound("y").contains("PopupPlace.offset-y("), "{path}");
            assert!(bound("height").contains("PopupPlace.fit-height("), "{path}");
            let menus = tree
                .descendants(popup)
                .into_iter()
                .filter(|&id| tree.blocks()[id].kind == "KitMenu")
                .count();
            assert_eq!(menus, 1, "{path}");
        }
        for menu in of_kind(&tree, "KitMenu") {
            titles.extend(
                tree.bindings(menu)
                    .into_iter()
                    .filter(|binding| binding.name == "title")
                    .map(|binding| binding.value.trim_matches('"').to_owned()),
            );
        }
        for entry in of_kind(&tree, "KitMenuItem") {
            let text = squeezed(tree.text(entry));
            let at = place(&text, "activated=>{", &path);
            let handler = &text[at + "activated=>{".len()..];
            assert!(
                first_action(handler).ends_with(".close()"),
                "{path}: {handler:.80}"
            );
            if path.ends_with("result_card.slint") {
                assert!(!handler.contains("root.group"), "{path}: {handler:.80}");
                design_handlers.push_str(handler);
            }
        }
    }
    for title in ["Find the Axis", "Saved Plan Menu", "Design Menu"] {
        assert!(titles.contains(title), "no menu is called {title}: {titles:?}");
    }
    assert!(design_handlers.contains("PlannerUi.menu-"));
}

#[test]
fn the_window_height_reaches_the_menus_in_both_apps() {
    let Some(app) = web_app() else {
        return;
    };
    let window = squeezed(slint(&app, "ui/app.slint").text());
    for needle in [
        "init=>{PopupPlace.window-height=root.height;}",
        "PopupPlace.window-height=root.win-height;",
        "import{PopupPlace}from\"@pleochroma-kit/",
        "export{KeyboardHolder,KeyboardModel}",
    ] {
        place(&window, needle, "ui/app.slint");
    }
    let watch = body(&source(&app.join("src/app"), "keyboard_home.rs"), "watch");
    for once in [".on_holder(", ".on_step("] {
        assert_eq!(watch.matches(once).count(), 1, "{once}");
    }
    place(&watch, "focus_next_item()", "watch");
    place(&watch, "focus_previous_item()", "watch");
    let mut calls = 0;
    for (path, text) in sources(&app, "src", "rs") {
        let code = SourceText::new(&path, &text).expect("a Rust file").code();
        let code = squeezed(&code);
        if path != "src/app/keyboard_home.rs" {
            assert!(!code.contains(".on_holder("), "{path}");
            assert!(!code.contains(".on_step("), "{path}");
        }
        calls += code.matches("keyboard_home::watch(").count();
    }
    assert_eq!(calls, 1);
    let desktop = app.join("../pleochroma-cut");
    if desktop.join("ui/models/popup_place.slint").is_file() {
        let place_file = source(&desktop, "ui/models/popup_place.slint").code();
        assert!(!place_file.contains("global"));
    }
}

#[test]
fn the_saved_plan_actions_carry_the_plans_number() {
    let Some(app) = web_app() else {
        return;
    };
    let mut files = planner_screen(&app);
    let model = "ui/models/rough_plan_model.slint";
    files.push((model.to_owned(), slint(&app, model)));
    let mut called = BTreeSet::new();
    for (path, file) in files {
        let flat = squeezed(file.text());
        assert!(!flat.contains("saved-menu"), "{path}");
        for name in ["open-saved", "export-saved", "delete-saved", "rename-saved"] {
            let call = format!("RoughPlanModel.{name}(");
            for rest in flat.split(&call).skip(1) {
                let first = rest.split([',', ')']).next().unwrap_or_default();
                assert!(
                    ["root.plan.id", "PlannerUi.menu-id"].contains(&first),
                    "{path}: {name}({first}"
                );
                called.insert(name);
            }
        }
    }
    assert_eq!(called.len(), 4, "{called:?}");
    let saved = source(&app.join("src/planner"), "saved.rs");
    assert!(!saved.code().contains("SavedAction"));
    let wire = body(&saved, "wire");
    let at = place(&wire, "on_delete_saved(", "wire");
    place(&wire[at..], "delete_now(", "on_delete_saved");
}

#[test]
fn the_browser_names_a_saved_plan_by_its_number() {
    let Some(app) = web_app() else {
        return;
    };
    for (path, file) in planner_screen(&app) {
        let flat = squeezed(file.text());
        for place_of_a_plan in ["rename-row", "delete-row", "menu-row", "changedplans"] {
            assert!(
                !flat.contains(place_of_a_plan),
                "{path}: {place_of_a_plan}"
            );
        }
    }
    let list = squeezed(slint(&app, "ui/planner/saved_list.slint").text());
    for needle in [
        "renaming:PlannerUi.rename-id==root.plan.id;",
        "confirming-delete:PlannerUi.delete-id==root.plan.id;",
    ] {
        place(&list, needle, "saved_list.slint");
    }
    assert!(!list.contains("property<int>index"));
    let window = squeezed(slint(&app, "ui/app.slint").text());
    place(&window, "export{PlannerUi}", "ui/app.slint");

    let saved = source(&app.join("src/planner"), "saved.rs");
    let show = body(&saved, "show_list");
    assert_eq!(show.matches("sync_rows(").count(), 1);
    assert_eq!(show.matches("kept_id(").count(), 3);
    place(&body(&saved, "refresh_list"), "list_seq!=seq", "refresh_list");
    for (path, text) in sources(&app, "src", "rs") {
        let code = SourceText::new(&path, &text).expect("a Rust file").code();
        for copy in ["fn sync_rows", "fn kept_id"] {
            assert!(!code.contains(copy), "{path} defines `{copy}`");
        }
    }
}

#[test]
fn the_browser_bar_gives_the_switches_their_width_first() {
    let Some(app) = web_app() else {
        return;
    };
    let view = slint(&app, "ui/planner/fit_view.slint");
    let flat = squeezed(view.text());
    for needle in [
        "legend-room:bottom-bar.width-layers.preferred-width-34px;",
        "legend-shown:OverflowRow.shown(",
        "legend-width:OverflowRow.each(",
        "width:Math.min(entry-lay.preferred-width,root.most);",
        "overflow:elide;",
    ] {
        place(&flat, needle, "fit_view.slint");
    }
    let tree = SlintTree::new(&view);
    let layers = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].name == "layers")
        .expect("the element `layers`");
    let switches = tree
        .descendants(layers)
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == "LayerToggle")
        .count();
    assert_eq!(switches, 6);

    let entries = of_kind(&tree, "LegendEntry");
    assert_eq!(entries.len(), 1);
    let condition = tree.condition(entries[0]).unwrap_or_default();
    assert!(condition.contains("legend-shown"), "{condition}");
    assert!(
        tree.bindings(entries[0])
            .iter()
            .any(|binding| binding.name == "most")
    );

    let menu = of_kind(&tree, "KitMenu");
    assert_eq!(menu.len(), 1);
    let menu = squeezed(tree.text(menu[0]));
    for needle in [
        "title:\"DesignsofThisLayout\";",
        "RoughPlanModel.results[RoughPlanModel.selected-result].groups",
        "RoughPlanModel.legend-picked(",
    ] {
        place(&menu, needle, "the legend's menu");
    }
}
