//! Structure rules of the shared UI kit's keyboard focus: every control that acts
//! on a click is reachable with Tab through a `KitPress` or a `FocusScope` of its own, draws
//! the kit's focus ring while it has the focus, activates on Space and Return (a slider, which
//! has nothing to activate, steps with the Left and Right arrows), and leaves the Tab order
//! while it is disabled.
//!
//! The kit is compiled into every app (Pleochroma Cut, the coordinator, the Android app), so
//! the rules read the blocks of the kit's `.slint` files under `crates/pleochroma-ui-kit/ui`,
//! one component at a time. The window itself is driven by
//! `tests/ui_harness/scenarios/kit_keyboard.rs`.

use pleochroma_cut_test_support::app_source::{folded_tree, holds_tokens, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The kit's `ui` folder, seen from the app.
const KIT: &str = "../../crates/pleochroma-ui-kit/ui";

/// The compact controls of the app are built on the shared press area alone, which holds the
/// pointer while a control is greyed.
#[test]
fn the_compact_controls_have_no_touch_area_of_their_own() {
    let tree = folded_tree(&source("ui/components/compact_controls.slint"));
    for name in ["CompactButton", "CompactIcon"] {
        let root = tree
            .blocks()
            .iter()
            .position(|block| block.component.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name} is missing"));
        let inside = tree.descendants(root);
        let presses: Vec<usize> = inside
            .iter()
            .copied()
            .filter(|&id| tree.blocks()[id].kind == "KitPress")
            .collect();
        assert_eq!(presses.len(), 1, "{name}");
        let bindings = tree.bindings(presses[0]);
        for (property, value) in [("enabled", "root.enabled"), ("reachable", "root.reachable")] {
            assert!(
                bindings
                    .iter()
                    .any(|binding| binding.name == property && binding.value == value),
                "{name}: {property}"
            );
        }
        for id in inside {
            let kind = tree.blocks()[id].kind.as_str();
            assert!(!matches!(kind, "TouchArea" | "FocusScope"), "{name}: {kind}");
        }
    }
}

/// The window checks know the backdrop of a dialog by its element kind: a plain area without a
/// role. Fails when the dialogs' backdrop is a component of another name, so that the controls
/// behind an open dialog count as pressable.
#[test]
fn the_backdrop_of_a_dialog_is_a_plain_area() {
    let tree = folded_tree(&source(&format!("{KIT}/components/kit/modal.slint")));
    let blocks = tree.blocks();
    let dialog = blocks
        .iter()
        .position(|block| block.component.as_deref() == Some("ModalScope"))
        .expect("the dialog scope");
    let backdrop = blocks
        .iter()
        .position(|block| block.parent == Some(dialog) && block.kind == "TouchArea")
        .expect("the backdrop");
    assert!(
        blocks
            .iter()
            .any(|block| block.parent == Some(backdrop) && block.kind == "Shield"),
        "the backdrop keeps clicks and the wheel"
    );
}

// These scopes belong to surfaces and to the shared press area. Focus rings belong to controls.
const STRUCTURE: [&str; 6] =
    ["KeyboardSurface", "ModalScope", "KitMenu", "KitPopover", "Shield", "KitPress"];

/// Click areas that have no scope of their own, and why.
const CLICKS_WITHOUT_SCOPE: &[(&str, usize, &str)] = &[
    ("KitTableRow", 1, "its table owns the keyboard and draws the ring through `ringed`"),
    ("PleoLightBudget", 1, "the click is the figures card's own, `clickable: root.copyable`"),
];

/// One check of one component: the file, its tree and the component's block.
type Check = fn(&str, &SlintTree, usize) -> Vec<String>;

/// Every component of `tree`, as the id of its block and its name.
fn components(tree: &SlintTree) -> impl Iterator<Item = (usize, &str)> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter_map(|(id, block)| block.component.as_deref().map(|name| (id, name)))
}

/// The components of `tree` that are controls: the structure of surfaces is left out.
fn controls(tree: &SlintTree) -> impl Iterator<Item = (usize, &str)> {
    components(tree).filter(|(_, name)| !STRUCTURE.contains(name))
}

/// The blocks inside `root` whose element kind is `kind`.
fn of_kind(tree: &SlintTree, root: usize, kind: &str) -> Vec<usize> {
    tree.descendants(root)
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == kind)
        .collect()
}

/// Whether the element has a handler of its own.
fn has_handler(tree: &SlintTree, id: usize) -> bool {
    tree.descendants(id).into_iter().any(|child| {
        let block = &tree.blocks()[child];
        block.parent == Some(id) && block.handler
    })
}

/// Whether a touch area acts on the pointer: through a handler of its own, or through a click
/// callback forwarded with `<=>`.
fn takes_clicks(tree: &SlintTree, id: usize) -> bool {
    has_handler(tree, id)
        || tree.bindings(id).iter().any(|binding| {
            binding.two_way && matches!(binding.name.as_str(), "clicked" | "double-clicked")
        })
}

/// The click areas of a component, the component itself included when it inherits `TouchArea`.
/// A `TouchArea` that takes no clicks only catches the pointer.
fn click_areas(tree: &SlintTree, root: usize) -> usize {
    std::iter::once(root)
        .chain(tree.descendants(root))
        .filter(|&id| tree.blocks()[id].kind == "TouchArea" && takes_clicks(tree, id))
        .count()
}

/// Whether a `border-width` binding of the component reads `read`.
fn draws_ring(tree: &SlintTree, root: usize, read: &str) -> bool {
    std::iter::once(root)
        .chain(tree.descendants(root))
        .flat_map(|id| tree.bindings(id))
        .any(|binding| binding.name == "border-width" && holds_tokens(&binding.value, read))
}

/// Whether the component is spoken as a slider.
fn is_slider(tree: &SlintTree, root: usize) -> bool {
    tree.bindings(root).iter().any(|binding| {
        binding.name == "accessible-role" && holds_tokens(&binding.value, "AccessibleRole.slider")
    })
}

/// Whether the scope's own `key-pressed` handler names both `keys`.
fn handles_keys(tree: &SlintTree, scope: usize, keys: [&str; 2]) -> bool {
    tree.descendants(scope).into_iter().any(|id| {
        let block = &tree.blocks()[id];
        block.parent == Some(scope)
            && block.handler
            && block.name == "key-pressed"
            && keys.iter().all(|key| holds_tokens(tree.text(id), key))
    })
}

/// The problems of one component's focus: every `FocusScope` is named, no two share a name, the
/// component draws the kit's focus ring from it and it handles Space and Return (the Left and
/// Right arrows in a slider); every `KitPress` is named and ringed; and every click area has a scope or a row of `CLICKS_WITHOUT_SCOPE`.
fn check_component(file: &str, tree: &SlintTree, root: usize) -> Vec<String> {
    let component = tree.blocks()[root].component.as_deref().unwrap_or_default();
    let at = format!("{file}: {component}:");
    let mut problems = Vec::new();
    let scopes = of_kind(tree, root, "FocusScope");
    let (keys, keys_said) = if is_slider(tree, root) {
        (["Key.LeftArrow", "Key.RightArrow"], "the Left and Right arrows")
    } else {
        (["Key.Space", "Key.Return"], "Space and Return")
    };
    let mut names: Vec<&str> = Vec::new();
    for &scope in &scopes {
        let name = tree.blocks()[scope].name.as_str();
        if name.is_empty() {
            problems.push(format!("{at} name its FocusScope"));
            continue;
        }
        if names.contains(&name) {
            problems.push(format!("{at} two FocusScopes named `{name}`"));
            continue;
        }
        names.push(name);
        if !draws_ring(tree, root, &format!("{name}.has-focus")) {
            problems.push(format!("{at} `{name}` draws no ring"));
        }
        if !handles_keys(tree, scope, keys) {
            problems.push(format!("{at} `{name}` does not handle {keys_said}"));
        }
    }
    for press in of_kind(tree, root, "KitPress") {
        let name = tree.blocks()[press].name.as_str();
        if name.is_empty() {
            problems.push(format!("{at} name its KitPress"));
        } else if !draws_ring(tree, root, &format!("{name}.held")) {
            problems.push(format!("{at} `{name}` draws no ring"));
        }
    }
    let areas = click_areas(tree, root);
    let excepted = CLICKS_WITHOUT_SCOPE
        .iter()
        .find(|row| row.0 == component)
        .map_or_default(|row| row.1);
    if areas != scopes.len() + excepted {
        problems.push(format!(
            "{at} {areas} click areas and {} scopes",
            scopes.len()
        ));
    }
    problems
}

/// The problems of a component that declares `enabled`: every scope, press area and click area
/// gates on it, and so does its spoken action.
fn check_enabled(file: &str, tree: &SlintTree, root: usize) -> Vec<String> {
    if !holds_tokens(tree.text(root), "property <bool> enabled") {
        return Vec::new();
    }
    let component = tree.blocks()[root].component.as_deref().unwrap_or_default();
    let at = format!("{file}: {component}:");
    let mut problems = Vec::new();
    for id in tree.descendants(root) {
        let block = &tree.blocks()[id];
        let gated = matches!(block.kind.as_str(), "FocusScope" | "KitPress")
            || (block.kind == "TouchArea" && takes_clicks(tree, id));
        if gated
            && !tree.bindings(id).iter().any(|binding| {
                binding.name == "enabled" && holds_tokens(&binding.value, "root.enabled")
            })
        {
            problems.push(format!("{at} `{}` ignores `enabled`", block.kind));
        }
        if block.parent == Some(root)
            && block.handler
            && block.name == "accessible-action-default"
            && !holds_tokens(tree.text(id), "if root.enabled")
        {
            problems.push(format!("{at} its spoken action ignores `enabled`"));
        }
    }
    problems
}

/// The kit component called `name`: the tree of its file and its block.
fn kit_component(files: &[SourceText], name: &str) -> (SlintTree, usize) {
    files
        .iter()
        .find_map(|file| {
            let tree = folded_tree(file);
            let root = components(&tree)
                .find(|(_, found)| *found == name)
                .map(|(id, _)| id);
            root.map(|id| (tree, id))
        })
        .unwrap_or_else(|| panic!("the kit has no component {name}"))
}

/// The values `tree` binds to `property` in the block `id`.
fn bound(tree: &SlintTree, id: usize, property: &str) -> Vec<String> {
    tree.bindings(id)
        .into_iter()
        .filter(|binding| binding.name == property)
        .map(|binding| binding.value)
        .collect()
}

/// Every clickable control of the shared kit takes the keyboard focus through a `KitPress` or a
/// `FocusScope` of its own, and a disabled one leaves the Tab order. The two exceptions of
/// `CLICKS_WITHOUT_SCOPE` keep what makes them exceptions.
#[test]
fn every_clickable_kit_control_takes_focus_with_a_visible_ring() {
    let files = sources(KIT, "slint");
    let mut problems = Vec::new();
    for file in &files {
        let tree = folded_tree(file);
        for (root, _) in controls(&tree) {
            problems.extend(check_component(file.path(), &tree, root));
            problems.extend(check_enabled(file.path(), &tree, root));
        }
    }
    assert_eq!(problems, [] as [String; 0]);

    let (figures, card) = kit_component(&files, "PleoFigures");
    let budgets = of_kind(&figures, card, "PleoLightBudget");
    assert_eq!(budgets.len(), 1, "the card holds one light block");
    assert_eq!(
        bound(&figures, budgets[0], "clickable"),
        ["root.copyable"],
        "a click on the distances is the card's own"
    );
    let (table, row) = kit_component(&files, "KitTableRow");
    assert_eq!(
        bound(&table, row, "border-width"),
        ["root.ringed ? 2px : 0px"],
        "the table row draws its ring while its table owns the keyboard"
    );

    for expected in [
        "shared/figures.slint",
        "components/kit/parts.slint",
        "components/kit/panel.slint",
        "components/kit/table.slint",
        "components/kit/press.slint",
        "components/kit/menu.slint",
    ] {
        let path = format!("{KIT}/{expected}");
        assert!(
            files.iter().any(|file| file.path() == path),
            "{path} was not read"
        );
    }
    for &(name, _, _) in CLICKS_WITHOUT_SCOPE {
        let (tree, root) = kit_component(&files, name);
        assert!(
            click_areas(&tree, root) > of_kind(&tree, root, "FocusScope").len(),
            "the row of {name} is stale"
        );
    }
}

/// The tree of a sample text.
fn sample(text: &str) -> SlintTree {
    folded_tree(&SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample")))
}

/// The problems `check` finds in the controls of a sample text.
fn found(text: &str, check: Check) -> Vec<String> {
    let tree = sample(text);
    controls(&tree)
        .flat_map(|(root, _)| check("a.slint", &tree, root))
        .collect()
}

#[test]
fn a_mouse_only_control_is_found_beside_one_with_a_spare_scope() {
    let two = r"component Mouse inherits Rectangle { TouchArea { clicked => { } } }
component Spare inherits Rectangle { fs := FocusScope { key-pressed(event) => { if event.text == Key.Space || event.text == Key.Return { accept } else { reject } } } border-width: fs.has-focus ? 2px : 0px; }";
    assert_eq!(
        found(two, check_component),
        [
            "a.slint: Mouse: 1 click areas and 0 scopes",
            "a.slint: Spare: 0 click areas and 1 scopes",
        ]
    );
    let quiet = "component Quiet inherits Rectangle { /* TouchArea { clicked => { } } */ TouchArea {} TouchArea { } TouchArea { enabled: false; } }";
    assert_eq!(found(quiet, check_component), [] as [String; 0]);
    let excepted = "component KitTableRow inherits Rectangle { TouchArea { clicked => { } } }";
    assert_eq!(found(excepted, check_component), [] as [String; 0]);
    let forwarded =
        "component Alias inherits Rectangle { callback go(); TouchArea { clicked <=> root.go; } }";
    assert_eq!(
        found(forwarded, check_component),
        ["a.slint: Alias: 1 click areas and 0 scopes"]
    );
    let inherited = "component Bare inherits TouchArea { clicked => { } }";
    assert_eq!(
        found(inherited, check_component),
        ["a.slint: Bare: 1 click areas and 0 scopes"]
    );
}

#[test]
fn a_control_that_ignores_enabled_is_found() {
    let switched = "in property <bool> enabled: true;";
    let kind = |name: &str| Some(format!("`{name}` ignores `enabled`"));
    let spoken = Some("its spoken action ignores `enabled`".to_owned());
    let cases: [(&str, &str, Option<String>); 8] = [
        (switched, "fs := FocusScope { }", kind("FocusScope")),
        (switched, "fs := FocusScope { enabled: root.enabled_too; }", kind("FocusScope")),
        (switched, "press := KitPress { }", kind("KitPress")),
        (switched, "TouchArea { clicked => { } }", kind("TouchArea")),
        (switched, "accessible-action-default => { root.clicked(); }", spoken),
        (
            switched,
            "fs := FocusScope { enabled: root.enabled && root.reachable; } TouchArea { enabled: root.enabled; clicked => { } } if !root.enabled: TouchArea { } accessible-action-default => { if root.enabled { root.clicked(); } }",
            None,
        ),
        (switched, "ComboBox { enabled: root.enabled; }", None),
        ("", "fs := FocusScope { }", None),
    ];
    for (property, body, named) in cases {
        let text = format!("component C inherits Rectangle {{ {property} {body} }}");
        let expected: Vec<String> = named
            .into_iter()
            .map(|what| format!("a.slint: C: {what}"))
            .collect();
        assert_eq!(found(&text, check_enabled), expected, "{body}");
    }
}

#[test]
fn a_scope_without_name_ring_or_keys_is_found() {
    let keys = "key-pressed(event) => { if event.text == Key.Space || event.text == Key.Return { accept } else { reject } }";
    let space = "key-pressed(event) => { if event.text == Key.Space { accept } else { reject } }";
    let click = "TouchArea { clicked => { } }";
    let ring = "border-width: fs.has-focus ? 2px : 0px;";
    let good = format!("fs := FocusScope {{ {keys} }} {click}");
    let cases: [(String, Option<&str>); 11] = [
        (format!("{good} {ring}"), None),
        (
            format!("FocusScope {{ {keys} }} {click} {ring}"),
            Some("name its FocusScope"),
        ),
        (
            format!("{good} {good} {ring}"),
            Some("two FocusScopes named `fs`"),
        ),
        (good.clone(), Some("`fs` draws no ring")),
        (
            format!("{good} border-width: other.has-focus ? 2px : 0px;"),
            Some("`fs` draws no ring"),
        ),
        (
            format!("fs := FocusScope {{ {space} }} {click} {ring}"),
            Some("`fs` does not handle Space and Return"),
        ),
        (
            format!("fs := FocusScope {{ }} {click} {ring}"),
            Some("`fs` does not handle Space and Return"),
        ),
        (
            format!(
                "sw_fs := FocusScope {{ {keys} }} {click} border-width: sw-fs.has-focus ? 2px : 0px;"
            ),
            None,
        ),
        (
            "press := KitPress { } border-width: press.held ? 2px : 0px;".to_owned(),
            None,
        ),
        ("press := KitPress { }".to_owned(), Some("`press` draws no ring")),
        ("KitPress { }".to_owned(), Some("name its KitPress")),
    ];
    for (body, named) in cases {
        let text = format!("component Spare inherits Rectangle {{ {body} }}");
        let expected: Vec<String> = named
            .into_iter()
            .map(|what| format!("a.slint: Spare: {what}"))
            .collect();
        assert_eq!(found(&text, check_component), expected, "{body}");
    }
}

#[test]
fn a_slider_steps_with_the_arrows_in_place_of_space_and_return() {
    let slider = |keys: &str| {
        format!(
            "component Bar inherits Rectangle {{ accessible-role: AccessibleRole.slider; \
             fs := FocusScope {{ key-pressed(event) => {{ if {keys} {{ accept }} else {{ reject }} }} }} \
             TouchArea {{ clicked => {{ }} }} border-width: fs.has-focus ? 2px : 0px; }}"
        )
    };
    let arrows = "event.text == Key.LeftArrow || event.text == Key.RightArrow";
    assert_eq!(found(&slider(arrows), check_component), [] as [String; 0]);
    for keys in [
        "event.text == Key.LeftArrow",
        "event.text == Key.Space || event.text == Key.Return",
    ] {
        assert_eq!(
            found(&slider(keys), check_component),
            ["a.slint: Bar: `fs` does not handle the Left and Right arrows"],
            "{keys}"
        );
    }
}

#[test]
fn the_press_area_has_its_keys_and_its_two_areas() {
    let press = source(&format!("{KIT}/components/kit/press.slint"));
    let text = flat(&press.code_and_strings());
    for part in [
        "enabled: root.enabled && root.reachable;",
        "event.text == Key.Space || event.text == Key.Return",
        "root.opens && event.text == Key.DownArrow",
        "if !root.enabled: TouchArea { }",
        "if root.said != \"\": Tooltip",
    ] {
        assert!(text.contains(part), "press.slint lost `{part}`");
    }
}
