//! Rules for keyboard recovery and the overlays that cover the main window.

use std::collections::{BTreeMap, BTreeSet};

use crate::hits;
use pleochroma_cut_test_support::app_source::{folded_tree, production_sources, source, sources};
use pleochroma_rules::{SlintBinding, SlintTree, SourceText, flat, slint_heirs};

mod backdrops;
mod claims;
mod overlay_tables;
mod question_mount;
mod question_state;
mod second_scopes;
mod tab_keys;

fn users_of_hidden_api(sources: &[SourceText]) -> Vec<&str> {
    sources
        .iter()
        .filter(|source| source.code().contains("private_unstable_api"))
        .map(SourceText::path)
        .collect()
}

#[test]
fn the_keyboard_home_reads_the_runtime_in_one_place() {
    assert_eq!(users_of_hidden_api(&production_sources()), ["src/gui/keyboard_home.rs"]);

    let import = SourceText::new("one.rs", "use slint::private_unstable_api::re_exports::WindowInner;")
        .expect("Rust sample");
    let comment = SourceText::new("two.rs", "// private_unstable_api").expect("Rust sample");
    assert_eq!(users_of_hidden_api(&[import]), ["one.rs"]);
    assert_eq!(users_of_hidden_api(&[comment]), [] as [&str; 0]);
}

const KEPT_WINDOW_FILES: &[&str] = &[
    "src/gui/color_pattern/actions.rs",
    "src/gui/color_pattern/session.rs",
    "src/gui/color_pattern/wiring.rs",
    "src/gui/editor/compare/host.rs",
    "src/gui/editor/compare/wiring.rs",
    "src/gui/editor/explore/mod.rs",
    "src/gui/help/viewer.rs",
    "src/gui/material_reference/mod.rs",
    "src/gui/rough_colour/wizard/actions/fit_export.rs",
    "src/gui/rough_colour/wizard/host.rs",
    "src/gui/rough_plan/host.rs",
    "src/gui/rough_plan/locate/rig_window.rs",
    "src/gui/rough_plan/locate/window.rs",
];

const DROPPED: &[(&str, &str, &str)] = &[
    ("src/gui/color_pattern/session.rs", "drop", "The host is being dropped."),
    ("src/gui/editor/explore/mod.rs", "close_popout_for_app", "The app releases the Paths window."),
    ("src/gui/material_reference/mod.rs", "close_window", "Window release clears the reference host."),
    ("src/gui/rough_colour/wizard/host.rs", "close", "The closing planner takes the wizard host."),
    ("src/gui/rough_plan/host.rs", "close_planner_window", "App shutdown takes the planner host."),
    ("src/gui/rough_plan/locate/rig_window.rs", "close", "The closing planner takes the rig host."),
    ("src/gui/rough_plan/locate/window.rs", "close", "The closing planner takes the locate host."),
];

fn delimited(text: &str, open: char, close: char) -> Option<&str> {
    let start = text.find(open)?;
    let mut depth = 1;
    let body = &text[start + open.len_utf8()..];
    for (offset, ch) in body.char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(&body[..offset]);
            }
        }
    }
    None
}

pub fn function_bodies(code: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut offset = 0;
    code.split_inclusive('\n').filter_map(move |line| {
        let start = offset;
        offset += line.len();
        let (prefix, rest) = line.trim_start().split_once("fn ")?;
        if !prefix.is_empty() && !prefix.starts_with("pub") && prefix.trim() != "async" {
            return None;
        }
        let name = rest.split(['(', '<']).next()?.trim();
        if name.is_empty() || !name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
            return None;
        }
        let signature = &code[start..];
        let head = signature.split_once('{')?.0;
        if head.contains(';') {
            return None;
        }
        Some((name, delimited(signature, '{', '}')?))
    })
}

fn compact(code: &str) -> String {
    code.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn constructors(code: &str) -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for (_, body) in function_bodies(code) {
        for (start, tail) in body.match_indices("Window::new()") {
            let prefix = &body[..start];
            let name_start = prefix.rfind(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .map_or(0, |at| at + 1);
            let name = format!("{}Window", &prefix[name_start..]);
            let has_watch = body[start + tail.len()..]
                .split("Window::new()")
                .next()
                .is_some_and(|rest| compact(rest).contains("keyboard_home::watch("));
            found.push((name, has_watch));
        }
    }
    found
}

fn hide_problems(path: &str, code: &str, dropped: &mut BTreeSet<(String, String)>) -> Vec<String> {
    let mut problems = Vec::new();
    for (function, body) in function_bodies(code) {
        let body = compact(body);
        if body.contains(".hide()") && !body.contains("keyboard_home::hidden(") {
            if DROPPED.iter().any(|&(file, name, _)| file == path && name == function) {
                dropped.insert((path.into(), function.into()));
            } else {
                problems.push(format!("{path}: {function} hides a window without reporting it"));
            }
        }
        for tail in body.match_indices(".on_close_requested(").map(|(at, _)| &body[at..]) {
            if let Some(handler) = delimited(tail, '(', ')')
                && handler.contains("CloseRequestResponse::HideWindow")
                && !handler.contains("keyboard_home::hidden(")
            {
                problems.push(format!("{path}: {function} has a close request that does not report hiding"));
            }
        }
    }
    problems
}

#[test]
fn every_kept_window_reports_that_it_was_hidden() {
    let files = production_sources();
    let found: Vec<_> = files.iter().flat_map(|file| constructors(&file.code())).collect();
    let types: BTreeSet<_> = found.iter().map(|(window, _)| window.as_str()).collect();
    assert_eq!(found.len(), 10, "{found:?}");
    assert_eq!(types, BTreeSet::from([
        "ColorPatternWindow", "CompareWindow", "HelpWindow", "LocateWindow", "MainWindow",
        "MaterialReferenceWindow", "PathsWindow", "RigWindow", "RoughColourWindow", "RoughPlannerWindow",
    ]));
    assert!(found.iter().all(|(_, watches)| *watches), "{found:?}");

    let mut dropped = BTreeSet::new();
    let mut problems = Vec::new();
    for file in &files {
        if KEPT_WINDOW_FILES.contains(&file.path()) {
            problems.extend(hide_problems(file.path(), &file.code(), &mut dropped));
        }
    }
    assert!(problems.is_empty(), "{problems:?}");
    for &(file, function, reason) in DROPPED {
        assert!(dropped.contains(&(file.into(), function.into())), "{file}: {function} ({reason})");
    }

    let hidden_source = source("src/gui/keyboard_home.rs");
    let hidden_code = hidden_source.code();
    let (_, hidden) = function_bodies(&hidden_code)
        .find(|(name, _)| *name == "hidden")
        .expect("the keyboard home marks hidden windows");
    let hidden = compact(hidden);
    assert!(hidden.contains("set_shown(false)") && hidden.contains("close_all_popups("));

    let sample = "fn open() { PathsWindow::new(); }\nfn other() { keyboard_home::watch(&window); }";
    assert_eq!(constructors(sample), [(String::from("PathsWindow"), false)]);
    let sample = "fn open() { let window = PathsWindow::new()?; keyboard_home::watch(&window); }";
    assert_eq!(constructors(sample), [(String::from("PathsWindow"), true)]);
    let sample = "fn close() { window.hide(); }\nfn request() { window.on_close_requested(|| CloseRequestResponse::HideWindow); }";
    assert_eq!(hide_problems("sample.rs", sample, &mut BTreeSet::new()), [
        "sample.rs: close hides a window without reporting it",
        "sample.rs: request has a close request that does not report hiding",
    ]);
}

fn expression_parts<'a>(expression: &'a str, separators: &[&str]) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut escaped = false;
    for (offset, ch) in expression.char_indices() {
        if offset < start {
            continue;
        }
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        if depth == 0
            && let Some(separator) = separators.iter().find(|token| expression[offset..].starts_with(**token))
        {
            parts.push(&expression[start..offset]);
            start = offset + separator.len();
            continue;
        }
        match ch {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    parts.push(&expression[start..]);
    parts
}

fn bare(expression: &str) -> &str {
    let mut value = expression.trim();
    while let Some(inner) = value.strip_prefix('(').and_then(|tail| tail.strip_suffix(')')) {
        if expression_parts(inner, &[")"]).len() != 1 {
            break;
        }
        value = inner.trim();
    }
    value
}

fn terms(expression: &str) -> Vec<String> {
    expression_parts(bare(expression), &["||"])
        .into_iter()
        .map(|term| flat(bare(term)))
        .collect()
}

fn state_binding(tree: &SlintTree, name: &str) -> Option<String> {
    let root = tree.blocks().iter().position(|block| block.component.as_deref() == Some("WindowState"))?;
    tree.bindings(root).into_iter().find(|binding| binding.name == name).map(|binding| binding.value)
}

fn mount_condition(term: String, bindings: &[SlintBinding]) -> String {
    let Some(name) = term.strip_prefix("root.") else {
        return term;
    };
    let Some(binding) = bindings.iter().find(|binding| binding.name == name) else {
        return term;
    };
    let value = flat(bare(&binding.value));
    value.strip_prefix("win-state.").map_or_else(|| value.clone(), |name| format!("root.{name}"))
}

fn uncounted(
    mounts: &SlintTree,
    state: &SlintTree,
    needs_arm: bool,
    window_bindings: &[SlintBinding],
) -> Vec<String> {
    let arms = state_binding(state, "open-dialog").map_or_else(Vec::new, |value| {
        expression_parts(&value, &["?", ":"])
            .into_iter()
            .rev()
            .skip(1)
            .rev()
            .step_by(2)
            .map(|arm| flat(bare(arm)))
            .collect()
    });
    let terms_in_state: Vec<_> = ["dialog-open", "overlay-open"]
        .into_iter()
        .filter_map(|name| state_binding(state, name))
        .flat_map(|value| terms(&value))
        .collect();
    let root = mounts.blocks().iter().position(|block| block.component.is_some());
    mounts.blocks().iter().enumerate()
        .filter(|(_, block)| root.is_some() && block.parent == root)
        .filter_map(|(id, _)| mounts.condition(id))
        .flat_map(|condition| terms(&condition))
        .map(|term| mount_condition(term, window_bindings))
        .filter(|term| {
            let palette = needs_arm && term == "CommandPaletteModel.open";
            !palette && !arms.contains(term) && (needs_arm || !terms_in_state.contains(term))
        })
        .collect()
}

fn tree(text: &str) -> SlintTree {
    folded_tree(&SourceText::new("sample.slint", text).expect("Slint sample"))
}

#[test]
fn every_mounted_overlay_counts_as_open() {
    let state = folded_tree(&source("ui/components/app/window_state.slint"));
    let window = folded_tree(&source("ui/app.slint"));
    for (file, component, needs_arm) in [
        ("global_dialogs.slint", "GlobalDialogsOverlay", true),
        ("window_dialogs.slint", "WindowQuestionDialogs", false),
    ] {
        let mounts = folded_tree(&source(&format!("ui/components/app/{file}")));
        let id = window.blocks().iter().position(|block| block.kind == component)
            .unwrap_or_else(|| panic!("The main window does not mount {component}."));
        let missing = uncounted(&mounts, &state, needs_arm, &window.bindings(id));
        assert!(missing.is_empty(), "{file}: {missing:?}");
    }

    let mounts = tree("component Overlay { if AModel.open: A {} }");
    let two = tree("component Overlay { if AModel.open || AModel.other: A {} }");
    let arm = tree(r#"component WindowState { out property <string> open_dialog: AModel.open ? "A: open?" : ""; }"#);
    let term = tree("component WindowState { out property <bool> dialog_open: (AModel.open); }");
    let absent = tree("component WindowState {}");
    assert_eq!(uncounted(&mounts, &arm, true, &[]), [] as [String; 0]);
    assert_eq!(uncounted(&mounts, &term, true, &[]), ["AModel.open"]);
    assert_eq!(uncounted(&mounts, &term, false, &[]), [] as [String; 0]);
    assert_eq!(uncounted(&mounts, &absent, false, &[]), ["AModel.open"]);
    assert_eq!(uncounted(&two, &arm, true, &[]), ["AModel.other"]);

    let mounts = tree("component Overlay { if root.alias: A {} }");
    let window = tree("component Sample { Overlay { alias <=> win_state.prompt; } }");
    let terms_in_state = tree("component WindowState { out property <bool> dialog_open: root.prompt; }");
    assert_eq!(uncounted(&mounts, &terms_in_state, false, &window.bindings(1)), [] as [String; 0]);
}

#[test]
fn the_question_card_has_no_keys_of_its_own() {
    let file = source("ui/components/confirm_action_dialog.slint");
    assert!(slint_heirs(&[folded_tree(&file)], "ModalScope").contains("ConfirmActionDialog"));
    let code = file.code();
    for gone in ["FocusScope", "Key.", "TouchArea"] {
        assert!(!code.contains(gone), "{gone}");
    }
    assert!(!include_str!("known/work_item_id.tsv").contains("confirm_action_dialog.slint"));
}

/// The first binding of `name` in the block `id`.
fn bound(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| flat(&binding.value))
}

#[test]
fn the_gallery_is_a_modal_scope_with_a_floor() {
    let file = source("ui/components/color_pattern/gallery.slint");
    let gallery = folded_tree(&file);
    assert!(slint_heirs(&[folded_tree(&file)], "ModalScope").contains("PatternGallery"));
    assert!(!file.code().contains("TouchArea"));

    let blocks = gallery.blocks();
    let scope = blocks
        .iter()
        .position(|block| block.component.as_deref() == Some("PatternGallery"))
        .expect("the gallery");
    assert!(
        blocks
            .iter()
            .filter(|block| block.parent == Some(scope) && block.handler)
            .all(|block| block.name != "init" && block.name != "key-pressed"),
        "the scope keeps its own handlers"
    );
    let card = blocks
        .iter()
        .position(|block| block.name == "card")
        .expect("the card");
    let first = blocks
        .iter()
        .find(|block| block.parent == Some(card) && !block.kind.is_empty())
        .expect("the card holds elements");
    assert_eq!(first.kind, "Shield");

    let tiles = blocks
        .iter()
        .filter(|block| {
            block
                .component
                .as_deref()
                .is_some_and(|name| name.starts_with("PatternTile"))
        })
        .count();
    assert_eq!(tiles, 1);

    let cross = blocks
        .iter()
        .position(|block| block.name == "del" && block.kind == "KitPress")
        .expect("the cross has a press area");
    assert_eq!(bound(&gallery, cross, "enabled"), None);
    let frame = blocks[cross].parent.expect("the cross has a frame");
    assert_eq!(
        bound(&gallery, frame, "visible").as_deref(),
        Some("root.deletable")
    );

    let last = (0..blocks.len())
        .find(|&id| {
            blocks[id].kind == "PatternTileView"
                && bound(&gallery, id, "icon").as_deref() == Some("PatternIcons.plus")
        })
        .expect("the last tile has the icon");
    assert_eq!(
        bound(&gallery, last, "lit").as_deref(),
        Some("ColorPatternModel.preset-naming")
    );

    let window = source("ui/color_pattern_window.slint");
    let code = flat(&window.code());
    assert_eq!(code.matches(": PatternGallery {").count(), 1);
    let (_, keys) = code.split_once("window_keys := KeyboardSurface {").expect("the window keys");
    let (keys, _) = keys.split_once("VerticalLayout {").expect("the layout follows");
    assert!(!keys.contains("gallery_open"), "{keys}");
}

fn dialog_z(tree: &SlintTree, id: usize, property: &str) -> Option<i32> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == property)
        .and_then(|binding| binding.value.parse().ok())
}

/// Every component of the program and of the UI kit.
fn ui_trees() -> Vec<SlintTree> {
    sources("ui", "slint")
        .into_iter()
        .chain(sources("../../crates/pleochroma-ui-kit/ui", "slint"))
        .map(|file| folded_tree(&file))
        .collect()
}

fn mount_problems(mounts: &[SlintTree], surfaces: &BTreeSet<String>) -> Vec<String> {
    let mut layer_users = BTreeMap::new();
    let mut problems = Vec::new();
    for tree in mounts {
        let root = tree.blocks().iter().position(|block| block.component.is_some());
        for (id, block) in tree.blocks().iter().enumerate() {
            if root.is_none() || block.parent != root || tree.condition(id).is_none() {
                continue;
            }
            let wrapped = block.kind == "FocusScope";
            let name = if wrapped {
                tree.blocks()
                    .iter()
                    .find(|child| child.parent == Some(id) && !child.kind.is_empty())
                    .map_or("", |child| child.kind.as_str())
            } else {
                block.kind.as_str()
            };
            let surface = surfaces.contains(name);
            if !surface {
                problems.push(format!("{name}: must inherit KeyboardSurface"));
            }
            if surface && wrapped {
                problems.push(format!("{name}: remove the wrapping FocusScope"));
            }
            let z = dialog_z(tree, id, "z");
            if let Some(z) = z {
                if let Some(previous) = layer_users.insert(z, name) {
                    problems.push(format!("{name}: z {z} already belongs to {previous}"));
                }
            } else {
                problems.push(format!("{name}: needs an explicit z"));
            }
            if surface && (z.is_none() || dialog_z(tree, id, "layer") != z) {
                problems.push(format!("{name}: layer must equal z"));
            }
        }
    }
    problems
}

fn modal_handler_problems(trees: &[SlintTree], modals: &BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    for tree in trees {
        for (id, handler) in tree.blocks().iter().enumerate() {
            let Some(name) = handler.parent.and_then(|parent| tree.blocks()[parent].component.as_deref()) else {
                continue;
            };
            if !handler.handler || name == "ModalScope" || !modals.contains(name) {
                continue;
            }
            match handler.name.as_str() {
                "key-pressed" | "capture-key-pressed" => problems.push(format!("{name}: use the modal callbacks for keys")),
                "init" => {
                    let body = SourceText::new("init.slint", tree.text(id)).expect("Slint handler");
                    if !hits("MODAL_INIT_FOCUS", &body, &["focus(", "focus-input("]).is_empty() {
                        problems.push(format!("{name}: a field may take focus in its own init"));
                    }
                }
                _ => {}
            }
        }
    }
    problems
}

#[test]
fn every_dialog_is_a_modal_scope_on_its_own_layer() {
    let mounts = [
        folded_tree(&source("ui/components/app/global_dialogs.slint")),
        folded_tree(&source("ui/components/app/window_dialogs.slint")),
    ];
    let trees = ui_trees();
    let surfaces = slint_heirs(&trees, "KeyboardSurface");
    let modals = slint_heirs(&trees, "ModalScope");
    let mut problems = mount_problems(&mounts, &surfaces);
    problems.extend(modal_handler_problems(&trees, &modals));
    assert!(problems.is_empty(), "{problems:?}");

    // The gear change dialog has its keys from the scope alone.
    let gear = source("ui/components/editor_gear_remap_dialog.slint").code();
    for gone in ["key_scope", "latched"] {
        assert!(!gear.contains(gone), "{gone}");
    }

    // The shortcut list leaves the role, the name and the clicks to its scope.
    assert!(modals.contains("ShortcutOverlay"));
    let file = source("ui/components/shortcut_overlay.slint");
    let overlay = folded_tree(&file);
    let root = overlay.blocks().iter().position(|block| block.component.is_some());
    let card = overlay
        .blocks()
        .iter()
        .position(|block| block.parent == root && block.kind == "Rectangle")
        .expect("the shortcut list has a card");
    assert!(overlay.bindings(card).iter().all(|binding| binding.name != "accessible-role"));
    let comments: Vec<String> = file.comments().into_iter().map(|comment| comment.text).collect();
    assert!(!comments.join(" ").contains("Isolates clicks"));
}

#[test]
fn modal_rules_find_each_mount_and_handler_fault() {
    let surfaces = BTreeSet::from(["Dialog".into()]);
    for (sample, expected) in [
        ("Dialog { z: 400; layer: 400; }", ""),
        ("PlainDialog { z: 400; }", "PlainDialog: must inherit KeyboardSurface"),
        (
            "FocusScope { z: 400; NewDesignDialog {} }",
            "NewDesignDialog: must inherit KeyboardSurface",
        ),
        ("Dialog { z: 400; }", "Dialog: layer must equal z"),
        ("Dialog { z: 400; layer: 401; }", "Dialog: layer must equal z"),
        ("FocusScope { z: 400; layer: 400; Dialog {} }", "Dialog: remove the wrapping FocusScope"),
    ] {
        let mounts = [tree(&format!("component Overlay {{ if AModel.open: {sample} }}"))];
        let found = mount_problems(&mounts, &surfaces);
        assert_eq!(found, expected.lines().collect::<Vec<_>>(), "{sample}");
    }

    let duplicate = [
        tree("component Overlay { if AModel.open: Dialog { z: 400; layer: 400; } }"),
        tree("component Overlay { if AModel.open: Dialog { z: 400; layer: 400; } }"),
    ];
    assert_eq!(
        mount_problems(&duplicate, &surfaces),
        ["Dialog: z 400 already belongs to Dialog"]
    );

    let sample = [tree("component ModalScope inherits KeyboardSurface { init => { self.focus(); } key-pressed(event) => { accept } } component Child inherits ModalScope { init => { field.focus-input(); } }")];
    let actual_heirs = slint_heirs(&sample, "ModalScope");
    assert_eq!(
        modal_handler_problems(&sample, &actual_heirs),
        ["Child: a field may take focus in its own init"],
    );

    let modals = BTreeSet::from(["Dialog".into()]);
    for (handler, expected) in [
        ("key-pressed(event) => { accept }", "Dialog: use the modal callbacks for keys"),
        ("capture-key-pressed(event) => { reject }", "Dialog: use the modal callbacks for keys"),
        ("init => { self.focus(); }", "Dialog: a field may take focus in its own init"),
        ("init => { field.focus-input(); }", "Dialog: a field may take focus in its own init"),
        ("init => { refresh(); }", ""),
        (r#"init => { debug("focus("); /* field.focus-input(); */ }"#, ""),
        ("field := FocusScope { init => { self.focus(); } }", ""),
    ] {
        let samples = [tree(&format!("component Dialog inherits ModalScope {{ {handler} }}"))];
        assert_eq!(
            modal_handler_problems(&samples, &modals),
            expected.lines().collect::<Vec<_>>(),
            "{handler}",
        );
    }
}

/// The `accepted` handlers of a folded `tree` that do not claim Enter, each named by the id or
/// the kind of the element it stands in.
fn unclaimed_enters(tree: &SlintTree) -> Vec<String> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|&(id, block)| {
            block.handler
                && block.name == "accepted"
                && !tree.text(id).contains("KeyboardModel.take-enter()")
        })
        .filter_map(|(_, block)| {
            let element = &tree.blocks()[block.parent?];
            let name = if element.name.is_empty() {
                &element.kind
            } else {
                &element.name
            };
            Some(name.clone())
        })
        .collect()
}

/// A field inside the Material Editor that uses Enter for something else tells the dialog, so
/// that Enter in it does not save the material too.
#[test]
fn a_field_with_an_enter_of_its_own_claims_it() {
    for (sample, expected) in [
        ("LineEdit { accepted => { root.save(); } }", 1),
        (
            "LineEdit { accepted => { KeyboardModel.take_enter(); root.save(); } }",
            0,
        ),
        (
            "LineEdit { accepted => { KeyboardModel.take-enter(); root.save(); } }",
            0,
        ),
        ("LineEdit { edited(t) => { } }", 0),
    ] {
        let sample = tree(&format!("component Sample {{ {sample} }}"));
        assert_eq!(unclaimed_enters(&sample).len(), expected);
    }

    let mut read = Vec::new();
    for file in sources("ui/components/material_editor", "slint") {
        let tree = folded_tree(&file);
        let unclaimed = unclaimed_enters(&tree);
        assert!(unclaimed.is_empty(), "{}: {unclaimed:?}", file.path());
        if tree
            .blocks()
            .iter()
            .any(|block| block.handler && block.name == "accepted")
        {
            read.push(file.path().to_owned());
        }
    }
    for wanted in ["color_picker.slint", "lch_editor.slint"] {
        assert!(read.iter().any(|path| path.ends_with(wanted)), "{read:?}");
    }
}

/// How often `source` compares a key with one letter, which misses the letter Caps Lock sends.
fn letter_comparisons(source: &SourceText) -> usize {
    source
        .code_and_strings()
        .split("event.text == \"")
        .skip(1)
        .filter(|after| {
            let mut rest = after.chars();
            rest.next().is_some_and(|letter| letter.is_ascii_alphabetic())
                && rest.next() == Some('"')
        })
        .count()
}

#[test]
fn no_key_handler_compares_a_letter_by_case() {
    for file in sources("ui", "slint")
        .into_iter()
        .chain(sources("../../crates/pleochroma-ui-kit/ui", "slint"))
    {
        assert_eq!(letter_comparisons(&file), 0, "{}", file.path());
    }
    for (text, expected) in [
        ("event.text == \"s\"", 1),
        ("event.text == \"S\"", 1),
        ("event.text.to-lowercase() == \"m\"", 0),
        ("event.text == \"1\"", 0),
        ("event.text == Key.F1", 0),
    ] {
        let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
        assert_eq!(letter_comparisons(&sample), expected, "{text}");
    }
}

#[test]
fn nobody_closes_the_panel_past_the_model() {
    let model = flat(&source("ui/models/remote_worker.slint").code());
    assert!(model.contains("out property <bool> dialog_open"), "{model}");
    let body = model
        .split_once("function close_dialog() {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(body, _)| body.trim());
    assert_eq!(
        body,
        Some("root.cancel_pairing(); root.dialog_open = false;")
    );
    let found: Vec<_> = sources("ui", "slint")
        .iter()
        .flat_map(|file| {
            hits(
                "REMOTE_PANEL_OPEN",
                file,
                &["pair_dialog_closed", "open_requests"],
            )
        })
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// The handler of the pattern window moves the selected layer, by its id, only while there is
/// one to move; a card with the keyboard has moved its own and accepted the key before.
#[test]
fn the_window_moves_the_selected_layer_only_when_no_card_has_the_keyboard() {
    let window = SlintTree::new(&source("ui/color_pattern_window.slint"));
    let blocks = window.blocks();
    let handler = (0..blocks.len())
        .find(|&id| {
            blocks[id].handler
                && blocks[id].name.replace('_', "-") == "key-pressed"
                && blocks[id]
                    .parent
                    .is_some_and(|parent| blocks[parent].name.replace('_', "-") == "window-keys")
        })
        .expect("the key handler of the window");
    let text = flat(window.text(handler));
    let call = "ColorPatternModel.move_layer(ColorPatternModel.zone_rows[ColorPatternModel.selected_row].id,";
    for needle in [
        format!("{call} -1)"),
        format!("{call} 1)"),
        "ColorPatternModel.selected_row > 0 && ColorPatternModel.selected_row < ColorPatternModel.zone_rows.length - 1".to_owned(),
        "ColorPatternModel.selected_row >= 0 && ColorPatternModel.selected_row < ColorPatternModel.zone_rows.length - 2".to_owned(),
    ] {
        assert!(text.contains(&needle), "{needle}: {text}");
    }
    assert!(!text.contains("rename_row"), "{text}");
}

