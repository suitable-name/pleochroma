//! The contract of every popup of the app: it closes on a press outside, holds one menu or
//! popover of the kit, takes its place from the shared rule, closes before an entry acts, watches
//! nothing from inside and lets no entry reach its component through a closed menu. And the layer
//! of the floating panels blocks nothing by itself.

mod exports;
mod window_height;

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText, flat, slint_heirs};

const RULE: &str = "menu_contract";

/// Popups that are components of their own: the host places them, with the reason.
const PLACED_BY_HOST: &[(&str, &str)] = &[
    ("FilterPanel", "The header opens it under its Filters button and caps its height."),
    ("VerdictPopover", "The verdict badge opens it above the status strip."),
    ("EditorLogPopup", "The status strip opens it above itself."),
];

/// Popups named in a file that their component places itself: `(file, element, reason)`.
const PLACED_IN_FILE: &[(&str, &str, &str)] = &[(
    "ui/components/parameters_panel/parameters_panel.slint",
    "rig_popup",
    "It covers the tab it belongs to.",
)];

const CLOSES: &str = "point 1: a popup states `close-policy: close-on-click-outside`";
const ROOT: &str = "point 2: a popup holds exactly one `KitMenu` or `KitPopover` as its root child";
const PLACED: &str = "point 3: a popup's `y` calls `PopupPlace.offset_y`";
const ENTRY: &str = "point 4: an entry closes the menu before it acts, or says `stays_open: true`";
const WATCHES: &str = "point 5: no `changed` handler stands inside a popup";
const REACHES: &str =
    "point 6: an entry in an `if` or a `for` uses nothing of its component after the close";

fn binding(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| binding.value)
}

/// The statements of a handler's body: split at the semicolons outside brackets and strings.
fn statements(body: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut start = 0;
    for (at, ch) in body.char_indices() {
        if quoted {
            quoted = escaped || ch != '"';
            escaped = !escaped && ch == '\\';
            continue;
        }
        match ch {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => {
                found.push(body[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    found.push(body[start..].trim());
    found.retain(|statement| !statement.is_empty());
    found
}

/// Whether nothing but `let` lines and notes of the choice in a property of the component stands
/// before the handler's call of `.close()`.
fn closes_first(body: &str) -> bool {
    let prepares = |statement: &str| {
        statement.starts_with("let ")
            || (statement.starts_with("root.") && statement.contains(" = "))
    };
    statements(body)
        .into_iter()
        .find(|statement| !prepares(statement))
        .is_some_and(|statement| statement.ends_with(".close()"))
}

/// Whether the handler uses its component, or opens another popup, after its call of
/// `.close()`. Inside an `if` or a `for` the closed menu is the only way there, so nothing
/// happens.
fn reaches_past_the_close(body: &str) -> bool {
    statements(body)
        .into_iter()
        .skip_while(|statement| !statement.ends_with(".close()"))
        .skip(1)
        .any(|statement| statement.contains("root.") || statement.contains(".show()"))
}

/// Whether the element `id` is made by an `if` or a `for` inside its popup.
fn made_on_demand(tree: &SlintTree, lines: &[&str], id: usize) -> bool {
    std::iter::once(id)
        .chain(tree.ancestors(id))
        .take_while(|&id| tree.blocks()[id].kind != "PopupWindow")
        .any(|id| {
            tree.condition(id).is_some()
                || lines
                    .get(tree.blocks()[id].line.saturating_sub(1))
                    .is_some_and(|line| line.contains("for ") && line.contains(" in "))
        })
}

/// The elements that may be the root of a popup: the kit's menu and popover, and every
/// component that inherits one of them.
fn menu_kinds(files: &[SourceText]) -> BTreeSet<String> {
    let trees: Vec<_> = files.iter().map(SlintTree::new).collect();
    let mut kinds = slint_heirs(&trees, "KitMenu");
    kinds.append(&mut slint_heirs(&trees, "KitPopover"));
    kinds
}

fn popup_faults(tree: &SlintTree, id: usize, menus: &BTreeSet<String>) -> Vec<&'static str> {
    let block = &tree.blocks()[id];
    let mut found = Vec::new();
    if !binding(tree, id, "close-policy").is_some_and(|v| v.ends_with("close-on-click-outside")) {
        found.push(CLOSES);
    }
    let children: Vec<_> = tree
        .blocks()
        .iter()
        .filter(|child| child.parent == Some(id) && !child.handler && !child.kind.is_empty())
        .map(|child| child.kind.as_str())
        .collect();
    if !matches!(children.as_slice(), [only] if menus.contains(*only)) {
        found.push(ROOT);
    }
    let by_host = block.component.as_deref().is_some_and(|name| {
        PLACED_BY_HOST.iter().any(|&(component, _)| component == name)
    });
    let placed = binding(tree, id, "y").is_some_and(|v| v.contains("PopupPlace.offset_y("));
    if !by_host && !placed {
        found.push(PLACED);
    }
    found
}

/// The breaches of one file; the caller writes the path.
fn faults(tree: &SlintTree, lines: &[&str], menus: &BTreeSet<String>) -> Vec<Breach> {
    let mut found = Vec::new();
    let mut add = |line: usize, text: &str| {
        found.push(Breach {
            path: String::new(),
            line,
            rule: RULE,
            text: text.to_owned(),
            words: Vec::new(),
        });
    };
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind == "PopupWindow" {
            for fault in popup_faults(tree, id, menus) {
                add(block.line, fault);
            }
        }
        if block.handler
            && block.name.starts_with("changed ")
            && tree.ancestors(id).iter().any(|&outer| tree.blocks()[outer].kind == "PopupWindow")
        {
            add(block.line, WATCHES);
        }
        if block.handler
            && block.name == "activated"
            && let Some(entry) = block.parent
            && tree.blocks()[entry].kind == "KitMenuItem"
            && binding(tree, entry, "stays-open").as_deref() != Some("true")
        {
            if !closes_first(tree.text(id)) {
                add(block.line, ENTRY);
            }
            if made_on_demand(tree, lines, entry) && reaches_past_the_close(tree.text(id)) {
                add(block.line, REACHES);
            }
        }
    }
    found
}

fn faults_of(source: &SourceText, menus: &BTreeSet<String>) -> Vec<Breach> {
    let code = source.code();
    let lines: Vec<&str> = code.lines().collect();
    let tree = SlintTree::new(source);
    let mut found = faults(&tree, &lines, menus);
    found.retain(|breach| {
        breach.text != PLACED
            || !tree.blocks().iter().any(|block| {
                block.kind == "PopupWindow"
                    && block.line == breach.line
                    && PLACED_IN_FILE.iter().any(|&(path, element, _)| {
                        path == source.path()
                            && element.replace('_', "-") == block.name.replace('_', "-")
                    })
            })
    });
    for breach in &mut found {
        source.path().clone_into(&mut breach.path);
    }
    found
}

/// A menu that keeps the whole contract.
const GOOD: &str = r#"component Sample {
    menu := PopupWindow {
        x: anchor.width - self.width;
        y: PopupPlace.offset_y(anchor.absolute-position.y, anchor.height, self.height, 4px);
        width: 210px;
        height: PopupPlace.fit_height(anchor.absolute-position.y, anchor.height, list.wanted_height, 4px);
        close-policy: close-on-click-outside;
        list := KitMenu { title: "Job Actions"; close => { menu.close(); }
            KitMenuItem { text: "Run Next"; hint: "..."; icon: KitIcons.play; activated => { menu.close(); Model.run_next(Model.menu_job.id); } }
        }
    }
}"#;

/// The menus of the pattern window are popups of the kit: the file that drew them is gone.
#[test]
fn the_pattern_window_draws_no_menu_of_its_own() {
    let drawn: Vec<_> = sources("ui", "slint")
        .iter()
        .map(|file| file.path().to_owned())
        .filter(|path| path.ends_with("color_pattern/menus.slint"))
        .collect();
    assert_eq!(drawn, Vec::<String>::new());
}

/// The planner's menus are popups of the kit: no file names the layer that once drew them or
/// the number that said which of its menus was open.
#[test]
fn no_part_of_the_old_menu_layer_is_left() {
    let holding: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| {
            let folded = file.folded();
            folded.contains("RoughMenus") || folded.contains("menu-kind")
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(holding, Vec::<String>::new());
}

#[test]
fn every_popup_follows_the_menu_contract() {
    let files = sources("ui", "slint");
    let menus = menu_kinds(&files);
    for own in ["ShowMenu", "ViewMenu", "ExportMenu"] {
        assert!(menus.contains(own), "{own} is no menu of the kit");
    }
    let breaches: Vec<_> = files.iter().flat_map(|file| faults_of(file, &menus)).collect();
    assert_eq!(breaches, [] as [Breach; 0]);

    // The window of the tier builder is mounted once, in the floating panels.
    let mounts: Vec<_> = files
        .iter()
        .flat_map(|file| {
            std::iter::repeat_n(file.path(), file.code().matches("TierBuilderPanel {").count())
        })
        .collect();
    assert_eq!(mounts, ["ui/components/app/floating_panels.slint"]);

    let read = |text: &str| {
        let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
        faults_of(&sample, &menus)
            .into_iter()
            .map(|hit| hit.text)
            .collect::<Vec<_>>()
    };
    let none: Vec<String> = Vec::new();
    assert_eq!(read(GOOD), none);

    let policy = "close-policy: close-on-click-outside;";
    assert_eq!(read(&GOOD.replace(policy, "")), [CLOSES]);
    assert_eq!(read(&GOOD.replace(policy, "close-policy: no-auto-close;")), [CLOSES]);

    let popup = |body: &str| {
        format!(
            "component Sample {{ PopupWindow {{ {policy} y: PopupPlace.offset_y(a, b, c, d); \
             {body} }} }}"
        )
    };
    assert_eq!(read(&popup("Rectangle { }")), [ROOT]);
    assert_eq!(read(&popup("KitMenu { } KitMenu { }")), [ROOT]);
    assert_eq!(read(&popup("KitPopover { }")), none);
    assert_eq!(read(&popup("ShowMenu { }")), none);
    assert_eq!(read(&popup("ShowItem { }")), [ROOT]);

    let fixed = |component: &str| {
        format!("component {component} inherits PopupWindow {{ {policy} y: 30px; KitPopover {{ }} }}")
    };
    assert_eq!(read(&fixed("Sample")), [PLACED]);
    for &(component, _) in PLACED_BY_HOST {
        assert_eq!(read(&fixed(component)), none, "{component}");
    }

    let placed_at = |lines: &str| {
        format!("component Sample {{ PopupWindow {{ {policy}\n{lines}\nKitMenu {{ }} }} }}")
    };
    for (lines, expected) in [
        ("y: parent.height;", &[PLACED][..]),
        ("y: root.height + 4px;", &[PLACED]),
        ("// y: PopupPlace.offset_y(a, b, c, 4px);\ny: root.height;", &[PLACED]),
        ("y: PopupPlace.offset_y(a, b, c, 4px);", &[]),
    ] {
        assert_eq!(read(&placed_at(lines)), expected, "{lines}");
    }

    for (entry, expected) in [
        ("KitMenuItem { activated => { Model.run(); menu.close(); } }", &[ENTRY][..]),
        ("KitMenuItem { activated => { let id = row.id; menu.close(); Model.run(id); } }", &[]),
        ("KitMenuItem { stays_open: true; activated => { Model.toggle(); } }", &[]),
        ("KitMenuItem { activated => { Model.toggle(); } }", &[ENTRY]),
        (r#"KitMenuItem { activated => { Model.say("a;b.close()"); } }"#, &[ENTRY]),
        ("KitMenuItem { activated => { root.picked = 1; menu.close(); } }", &[]),
        ("KitMenuItem { activated => { root.run(); menu.close(); } }", &[ENTRY]),
        ("KitMenuItem { activated => { menu.close(); root.run(); } }", &[]),
        ("if root.a: KitMenuItem { activated => { menu.close(); root.run(); } }", &[REACHES]),
        ("if root.a: KitMenuItem { activated => { menu.close(); other.show(); } }", &[REACHES]),
        ("if root.a: KitMenuItem { activated => { menu.close(); Model.run(); } }", &[]),
        ("for row in root.rows: KitMenuItem { activated => { menu.close(); root.run(); } }", &[REACHES]),
        ("if root.a: KitMenuItem { activated => { root.picked = 1; menu.close(); } }", &[]),
    ] {
        assert_eq!(read(&popup(&format!("KitMenu {{ {entry} }}"))), expected, "{entry}");
    }

    assert_eq!(read(&popup("KitPopover { changed text => { } }")), [WATCHES]);
    let outside = popup("KitMenu { }").replacen("PopupWindow", "changed text => { } PopupWindow", 1);
    assert_eq!(read(&outside), none);
}

/// The rig gallery is the content of one popover, placed by the panel, and no overlay of its own
/// is left in the look tabs.
#[test]
fn the_popups_are_placed_by_the_shared_rule() {
    let panel = source("ui/components/parameters_panel/parameters_panel.slint");
    let tree = SlintTree::new(&panel);
    let popup = (0..tree.blocks().len())
        .find(|&id| {
            tree.blocks()[id].kind == "PopupWindow"
                && tree.blocks()[id].name.replace('_', "-") == "rig-popup"
        })
        .expect("the rig popup");
    let popovers = tree
        .blocks()
        .iter()
        .filter(|block| block.parent == Some(popup) && block.kind == "KitPopover")
        .count();
    assert_eq!(popovers, 1);
    assert_eq!(faults_of(&panel, &menu_kinds(&sources("ui", "slint"))).len(), 0);

    let gallery = SlintTree::new(&source(
        "ui/components/parameters_panel/rig_gallery.slint",
    ));
    for (id, block) in gallery.blocks().iter().enumerate() {
        assert_ne!(block.kind, "FocusScope", "line {}", block.line);
        assert!(!(block.handler && block.name == "init"), "line {}", block.line);
        assert_eq!(binding(&gallery, id, "drop-shadow-blur"), None, "line {}", block.line);
    }
    for file in sources("ui/components/parameters_panel", "slint") {
        let code = file.code();
        for gone in ["rig_gallery_open", "gallery_open"] {
            assert!(!code.contains(gone), "{}: {gone}", file.path());
        }
    }
}

/// The library list has one menu, a popup of the list itself and not of a card.
#[test]
fn there_is_one_card_menu() {
    let list = source("ui/components/diagram_list.slint");
    let code = list.code();
    assert!(!code.contains("ContextMenuArea"));
    for call in [
        "LibraryModel.generate_previews_for_entry(",
        "LibraryModel.compute_tilt_curves_for_entry(",
        "LibraryModel.toggle_ignored(",
        "LibraryModel.toggle_planner_excluded(",
        "BuildDesignModel.start(",
        "LibraryModel.tag_entry_id = LibraryModel.menu_entry.id",
        "LibraryModel.delete_entry(",
    ] {
        assert_eq!(code.matches(call).count(), 1, "{call}");
    }

    let tree = SlintTree::new(&list);
    let blocks = tree.blocks();
    let popup = blocks
        .iter()
        .position(|block| block.kind == "PopupWindow")
        .expect("the card menu");
    let parent = blocks[popup].parent.expect("the popup stands in the list");
    assert_eq!(blocks[parent].component.as_deref(), Some("DiagramListView"));

    let files = sources("ui/components", "slint");
    assert!(!files.iter().any(|file| file.path().ends_with("diagram_kebab_menu.slint")));
    for path in ["tests/theme_tokens.rs", "tests/ui_harness/coverage_allow.rs"] {
        assert!(!source(path).text().contains("diagram_kebab_menu"), "{path}");
    }
}

/// The empty picture names two menu items by the titles of their commands.
#[test]
fn the_empty_picture_names_commands_that_exist() {
    let said: Vec<String> = source("ui/components/solid_viewport/layers.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| text.starts_with("Nothing to show yet"))
        .collect();
    let wanted = "Nothing to show yet. Open a design from the library, or choose \
                  New Design... or Open... in the File menu.";
    assert_eq!(said, [wanted]);
    let titles = source("src/gui/commands/table.rs").literals();
    for title in ["New Design...", "Open..."] {
        assert!(titles.iter().any(|literal| literal.text == title), "{title}");
    }
}

#[test]
fn no_click_away_rectangle_is_left_in_the_bar() {
    let bar = source("ui/components/editor_command_bar.slint");
    for file in sources("ui/components/editor_command_bar", "slint").iter().chain([&bar]) {
        assert!(!file.code().contains("-2000px"), "{}", file.path());
    }
    for name in ["edit_groups", "analysis_groups"] {
        let path = format!("ui/components/editor_command_bar/{name}.slint");
        assert!(!source(&path).code().contains("menu_open"), "{path}");
    }
    let tree = SlintTree::new(&bar);
    let mut groups = 0;
    for (id, block) in tree.blocks().iter().enumerate() {
        if ["lead", "tools", "trail"].contains(&block.name.as_str()) {
            groups += 1;
            assert_eq!(binding(&tree, id, "z"), None, "{}", block.name);
        }
    }
    assert_eq!(groups, 3);
}

/// Every menu of the command bar is built from the kit: the bar declares no row, panel, caption
/// or rule of its own.
#[test]
fn the_command_bar_draws_no_menu_row_of_its_own() {
    const COPIES: [&str; 5] = [
        "FileMenuItem",
        "BarMenuItem",
        "BarMenuPanel",
        "BarMenuCaption",
        "BarMenuRule",
    ];
    let declared = |file: &SourceText| {
        SlintTree::new(file)
            .blocks()
            .iter()
            .filter_map(|block| block.component.clone())
            .filter(|name| COPIES.contains(&name.as_str()))
            .collect::<Vec<_>>()
    };
    for file in sources("ui", "slint") {
        assert_eq!(declared(&file), Vec::<String>::new(), "{}", file.path());
    }
    let sample = SourceText::new("sample.slint", "component BarMenuItem inherits Rectangle {}")
        .expect("a Slint sample");
    assert_eq!(declared(&sample), ["BarMenuItem"]);

    let bar = sources("ui/components/editor_command_bar", "slint");
    assert_eq!(bar.len(), 4);
    for file in &bar {
        assert!(!file.code().contains("GuideLockTip"), "{}", file.path());
    }
    let menu = source("ui/components/editor_command_bar/file_menu.slint");
    assert!(!menu.code().contains("menu_open"));
}

/// The entries of the menu bar that are no commands wait while a question is open.
#[test]
fn the_other_menu_entries_wait_too() {
    let window = folded_tree(&source("ui/app.slint"));
    let entries: Vec<usize> = (0..window.blocks().len())
        .filter(|&id| ["Menu", "MenuItem"].contains(&window.blocks()[id].kind.as_str()))
        .collect();
    for (title, expected) in [
        (
            "Open Recent",
            "EditorModel.enabled && root.recent-native-files.length > 0 && \
             GuideModel.allows-file-ops() && !win-state.question-open",
        ),
        (
            "Selected Design",
            "LibraryModel.selected-entry-id >= 0 && !win-state.question-open",
        ),
        ("Command Palette... (Ctrl+K)", "!win-state.question-open"),
    ] {
        let quoted = format!("\"{title}\"");
        let found: Vec<String> = entries
            .iter()
            .filter(|&&id| binding(&window, id, "title").is_some_and(|v| v.contains(&quoted)))
            .map(|&id| flat(&binding(&window, id, "enabled").unwrap_or_default()))
            .collect();
        assert_eq!(found, [expected], "{title}");
    }
    for id in 0..window.blocks().len() {
        let Some(enabled) = binding(&window, id, "enabled") else {
            continue;
        };
        for gone in [
            "unsaved-dialog-open",
            "write-confirm-open",
            "startup-restore-path",
        ] {
            assert!(!enabled.contains(gone), "{gone}: {enabled}");
        }
    }
}

/// Whether `title` names a property outside the condition of a `?:` that chooses between two
/// literals.
fn names_a_property(title: &SourceText) -> bool {
    let code = title.code();
    if let Some((_, results)) = code.split_once('?')
        && results
            .chars()
            .filter(|&ch| !ch.is_whitespace() && ch != '"')
            .eq([':'])
    {
        return false;
    }
    code.chars().any(char::is_alphabetic)
}

/// The number of titles that go through `MenuText.title`, and the titles that would lose an `&`
/// in a native menu bar.
fn unescaped(tree: &SlintTree) -> (usize, Vec<String>) {
    let mut wrapped = 0;
    let mut breaches = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if !["Menu", "MenuItem"].contains(&block.kind.as_str()) {
            continue;
        }
        let Some(title) = binding(tree, id, "title") else {
            continue;
        };
        let wraps = title.trim_start().starts_with("MenuText.title(");
        wrapped += usize::from(wraps);
        let value = SourceText::new("title.slint", &title).expect("a title");
        let literals: Vec<String> = value
            .literals()
            .into_iter()
            .map(|literal| literal.text)
            .collect();
        let doubled = literals.iter().any(|text| text.contains("&&"));
        let marked = literals.iter().any(|text| text.contains('&'));
        if doubled || (!wraps && (marked || names_a_property(&value))) {
            breaches.push(title);
        }
    }
    (wrapped, breaches)
}

#[test]
fn every_menu_title_that_can_hold_an_ampersand_is_escaped() {
    let (wrapped, breaches) = unescaped(&SlintTree::new(&source("ui/app.slint")));
    assert!(wrapped >= 5, "{wrapped} wrapped titles");
    assert_eq!(breaches, [] as [String; 0]);

    for (title, reported) in [
        ("\"A & B\"", true),
        ("path", true),
        ("MenuText.title(\"A && B\")", true),
        ("M.open ? \"Fold\" : \"Show\"", false),
        ("MenuText.title(path)", false),
        ("\"Save\"", false),
    ] {
        let text = format!("component A {{ MenuItem {{ title: {title}; }} }}");
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        let (_, found) = unescaped(&SlintTree::new(&sample));
        assert_eq!(found.len(), usize::from(reported), "{title}");
    }
}

/// The names of the elements directly under a file's component that would take input.
fn blocking(tree: &SlintTree) -> Vec<String> {
    let root = tree.blocks().iter().position(|block| block.component.is_some());
    tree.blocks()
        .iter()
        .filter(|block| root.is_some() && block.parent == root)
        .filter(|block| ["TouchArea", "Shield", "FocusScope"].contains(&block.kind.as_str()))
        .map(|block| block.kind.clone())
        .collect()
}

#[test]
fn a_floating_panel_leaves_the_window_usable() {
    let panels = SlintTree::new(&source("ui/components/app/floating_panels.slint"));
    assert_ne!(panels.blocks().len(), 0);
    assert_eq!(blocking(&panels), Vec::<String>::new());

    let window = SlintTree::new(&source("ui/app.slint"));
    let mounted = |kind: &str| {
        window
            .blocks()
            .iter()
            .position(|block| block.kind == kind)
            .unwrap_or_else(|| panic!("The main window does not mount {kind}."))
    };
    let order = [
        mounted("GuideOverlayLayer"),
        mounted("FloatingPanels"),
        mounted("GlobalDialogsOverlay"),
    ];
    assert!(order.is_sorted(), "{order:?}");

    let sample = SourceText::new("sample.slint", "component A { TouchArea { } Shield { } Rectangle { TouchArea { } } }")
        .expect("a Slint sample");
    assert_eq!(blocking(&SlintTree::new(&sample)), ["TouchArea", "Shield"]);
}
