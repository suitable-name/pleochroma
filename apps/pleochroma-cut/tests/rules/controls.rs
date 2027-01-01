//! The controls of the window have a hint, a name, a keyboard path and a focus ring.

use pleochroma_cut_test_support::app_source::{folded_tree, source, sources};
use pleochroma_rules::{Allow, Breach, SlintTree, SourceText, uncovered};

use super::known::assert_known;

mod buttons;
mod composite_keys;
mod coordinator;
mod editor;
mod layout_changes;
mod parts;
mod picture_place;
mod planner;
mod press;
mod stone;
mod window_fit;

pub use press::PRESS_WITHOUT_ROLE;

pub const CHECKED_WITHOUT_CHECKABLE: &str = "CHECKED_WITHOUT_CHECKABLE";
pub const CONTROL_WITHOUT_HINT: &str = "CONTROL_WITHOUT_HINT";
pub const WIDGET_WITHOUT_HINT: &str = "WIDGET_WITHOUT_HINT";
pub const WIDGET_WITHOUT_NAME: &str = "WIDGET_WITHOUT_NAME";
pub const MOUSE_ONLY: &str = "MOUSE_ONLY";
pub const NO_RING: &str = "NO_RING";
pub const RING_COLOR: &str = "RING_COLOR";
pub const NAME_NOT_AS_DRAWN: &str = "NAME_NOT_AS_DRAWN";
pub const ACTION_WITHOUT_GUARD: &str = "ACTION_WITHOUT_GUARD";

/// The controls the app and the kit build on `KitPress` or on a widget with a tooltip.
const SHARED_CONTROLS: &[&str] = &[
    "PillButton",
    "ModePill",
    "SegmentPill",
    "IconButton",
    "ChipToggle",
    "ActionButton",
    "CompactButton",
    "CompactIcon",
    "TipButton",
    "HelpToolButton",
    "KitButton",
    "KitIconButton",
    "KitSegment",
    "KitMenuItem",
    "TypedField",
    "TypedText",
    "FollowCombo",
    "FollowCheck",
    "FollowSpin",
    "FollowField",
    "R3Tile",
    "R3Wide",
    "R3Link",
    "R3Button",
    "FoldHead",
    "RoughPill",
    "RoughField",
];

/// The standard widgets, which have neither a tooltip nor a name of their own.
const WIDGETS: &[&str] = &["LineEdit", "ComboBox", "SpinBox", "Slider", "CheckBox", "Button"];

const RING_INK: &str = "Theme.accent-cyan-hover";

/// Why the controls of Cutting Mode have no focus scope of their own.
const CUTTING_CYCLE: &str =
    "Cutting Mode has a Tab cycle of its own: `CuttingModeModel.handle_key`";

/// Hits that are right: a scrim, a picture that is clicked, or a screen with its own key cycle.
const ALLOWED: &[Allow] = &[
    allow(
        "ui/components/command_palette.slint",
        "CommandPalette",
        "the scrim that closes the palette; Escape does the same",
    ),
    allow(
        "ui/components/command_palette.slint",
        "PaletteRowView",
        "the palette's field keeps the keyboard and chooses the row",
    ),
    allow("ui/components/cutting_mode/cm_button.slint", "CmButton", CUTTING_CYCLE),
    allow("ui/components/cutting_mode/index_chips.slint", "CmChips", CUTTING_CYCLE),
    allow("ui/components/cutting_mode/step_strip.slint", "CmStripCell", CUTTING_CYCLE),
    allow("ui/components/cutting_mode/step_strip.slint", "CmStepStrip", CUTTING_CYCLE),
    allow(
        "ui/components/editor_inspector/tune_tab.slint",
        "TuneChart",
        "a chart that is pointed at",
    ),
    allow(
        concat!("ui/components/rough_", "col", "our", "/parts.slint"),
        "ComparePanes",
        "a picture on which a point is picked",
    ),
];

const fn allow(path: &'static str, component: &'static str, reason: &'static str) -> Allow {
    Allow { path, rule: MOUSE_ONLY, text: component, reason }
}

type Rule = fn(&SlintTree, &SourceText) -> Vec<Breach>;

const RULES: &[(&str, Rule)] = &[
    (CHECKED_WITHOUT_CHECKABLE, checked_without_checkable),
    (CONTROL_WITHOUT_HINT, control_without_hint),
    (WIDGET_WITHOUT_HINT, widget_without_hint),
    (WIDGET_WITHOUT_NAME, widget_without_name),
    (MOUSE_ONLY, mouse_only),
    (NO_RING, no_ring),
    (RING_COLOR, ring_color),
];

fn breach(source: &SourceText, rule: &'static str, line: usize, text: String) -> Breach {
    Breach { path: source.path().to_owned(), line, rule, text, words: Vec::new() }
}

/// A breach whose text is the line the element opens on.
fn at_line(source: &SourceText, rule: &'static str, line: usize) -> Breach {
    let text = source.text().lines().nth(line.saturating_sub(1)).map_or("", str::trim);
    breach(source, rule, line, text.to_owned())
}

fn binding(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id).into_iter().find(|binding| binding.name == name).map(|binding| binding.value)
}

fn children(tree: &SlintTree, id: usize) -> impl Iterator<Item = usize> + '_ {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(move |(_, block)| block.parent == Some(id))
        .map(|(child, _)| child)
}

/// The elements of a kind that is used here, not declared.
fn uses<'a>(tree: &'a SlintTree, kinds: &'a [&str]) -> impl Iterator<Item = usize> + 'a {
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.component.is_none() && kinds.contains(&block.kind.as_str()))
        .map(|(id, _)| id)
}

fn checked_without_checkable(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    (0..tree.blocks().len())
        .filter(|&id| binding(tree, id, "accessible-checked").is_some())
        .filter(|&id| {
            binding(tree, id, "accessible-checkable").is_none_or(|value| value == "false")
        })
        .map(|id| at_line(source, CHECKED_WITHOUT_CHECKABLE, tree.blocks()[id].line))
        .collect()
}

fn control_without_hint(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    uses(tree, SHARED_CONTROLS)
        .filter(|&id| binding(tree, id, "hint").is_none_or(|value| value == "\"\""))
        .map(|id| at_line(source, CONTROL_WITHOUT_HINT, tree.blocks()[id].line))
        .collect()
}

/// The names under which a file imports standard widgets, each with the widget's own name.
fn standard_widgets(source: &SourceText) -> Vec<(String, &'static str)> {
    let code = source.code_and_strings();
    let mut found = Vec::new();
    for statement in code.split(';') {
        if !statement.contains("\"std-widgets.slint\"") {
            continue;
        }
        let names = statement.split_once('{').and_then(|(_, rest)| rest.split_once('}'));
        let Some((names, _)) = names else {
            continue;
        };
        for name in names.split(',') {
            let words: Vec<_> = name.split_whitespace().collect();
            let (widget, alias) = match words.as_slice() {
                [widget] => (*widget, *widget),
                [widget, "as", alias] => (*widget, *alias),
                _ => continue,
            };
            if let Some(&widget) = WIDGETS.iter().find(|&&known| known == widget) {
                found.push((alias.replace('_', "-"), widget));
            }
        }
    }
    found
}

/// Every standard widget used in the file, with the widget's own name.
fn widgets(tree: &SlintTree, source: &SourceText) -> Vec<(usize, &'static str)> {
    let imported = standard_widgets(source);
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.component.is_none())
        .filter_map(|(id, block)| {
            imported.iter().find(|(name, _)| *name == block.kind).map(|&(_, widget)| (id, widget))
        })
        .collect()
}

fn widget_without_hint(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    let has_tooltip = |outer: usize| {
        tree.blocks()[outer].kind == "TipBox"
            || children(tree, outer).any(|child| tree.blocks()[child].kind == "Tooltip")
    };
    widgets(tree, source)
        .into_iter()
        .filter(|&(id, _)| !tree.ancestors(id).into_iter().any(&has_tooltip))
        .map(|(id, _)| at_line(source, WIDGET_WITHOUT_HINT, tree.blocks()[id].line))
        .collect()
}

fn widget_without_name(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    widgets(tree, source)
        .into_iter()
        .filter(|&(id, widget)| {
            let by_text =
                matches!(widget, "Button" | "CheckBox") && binding(tree, id, "text").is_some();
            !by_text && binding(tree, id, "accessible-label").is_none()
        })
        .map(|(id, _)| at_line(source, WIDGET_WITHOUT_NAME, tree.blocks()[id].line))
        .collect()
}

/// The declared components of a file, each with its block and name.
fn declared(tree: &SlintTree) -> impl Iterator<Item = (usize, &str)> {
    tree.blocks()
        .iter()
        .enumerate()
        .filter_map(|(id, block)| block.component.as_deref().map(|name| (id, name)))
}

/// One breach for each component with a control that the keys do not reach, at its first one.
fn mouse_only(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    let mut found: Vec<Breach> = Vec::new();
    for place in pleochroma_rules::mouse_only(tree) {
        if !composite_keys::forwarded(tree, source.path(), &place.component, place.line)
            && found.iter().all(|seen| seen.text != place.component)
        {
            found.push(breach(source, MOUSE_ONLY, place.line, place.component));
        }
    }
    found
}

/// Whether a block is a focus scope of a control: a `KitPress` the keys can reach, a scope that
/// answers Space, or a bare scope. A scope that holds elements or only routes other keys is part
/// of a surface.
fn is_control_scope(tree: &SlintTree, id: usize) -> bool {
    let block = &tree.blocks()[id];
    if block.component.is_some() {
        return false;
    }
    match block.kind.as_str() {
        // One that is not reachable is no Tab stop, so it has no ring to draw.
        "KitPress" => binding(tree, id, "reachable").is_none_or(|value| value != "false"),
        "FocusScope" => {
            let answers_space = children(tree, id).any(|child| {
                let inner = &tree.blocks()[child];
                inner.handler && inner.name == "key-pressed" && tree.text(child).contains("Key.Space")
            });
            answers_space
                || !children(tree, id).any(|child| {
                    let inner = &tree.blocks()[child];
                    inner.handler || !inner.kind.is_empty()
                })
        }
        _ => false,
    }
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}


/// Whether `text` reads `has-focus` or `held` of the element `name`.
fn reads_focus(text: &str, name: &str) -> bool {
    !name.is_empty()
        && ["has-focus", "held"].iter().any(|member| {
            let read = format!("{name}.{member}");
            text.match_indices(&read).any(|(at, _)| {
                !text[..at].ends_with(name_character)
                    && !text[at + read.len()..].starts_with(name_character)
            })
        })
}

fn no_ring(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    let mut found = Vec::new();
    for (component, component_name) in declared(tree) {
        for id in tree.descendants(component) {
            let block = &tree.blocks()[id];
            if is_control_scope(tree, id)
                && !reads_focus(tree.text(component), &block.name)
                && !reads_focus(tree.text(id), "self")
            {
                let text = format!("{component_name}: {}", block.name);
                found.push(breach(source, NO_RING, block.line, text));
            }
        }
    }
    found
}

/// The value a ternary takes when its condition holds, given what follows the condition.
fn focused_branch(rest: &str) -> Option<&str> {
    let (_, after) = rest.split_once('?')?;
    let trimmed = |end: usize| {
        after[..end].trim().trim_start_matches('(').trim_end_matches(')').trim()
    };
    let mut depth = 0_usize;
    let mut nested = 0_usize;
    for (at, ch) in after.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(trimmed(at)),
            ')' => depth -= 1,
            '?' if depth == 0 => nested += 1,
            ':' if depth == 0 && nested == 0 => return Some(trimmed(at)),
            ':' if depth == 0 => nested -= 1,
            _ => {}
        }
    }
    Some(trimmed(after.len()))
}

/// Whether a border color shows the focus in another color than the ring's.
fn wrong_ring_ink(value: &str) -> bool {
    [".has-focus", ".held"].iter().any(|member| {
        value.match_indices(member).any(|(at, _)| {
            let rest = &value[at + member.len()..];
            !rest.starts_with(name_character) && focused_branch(rest) != Some(RING_INK)
        })
    })
}

fn ring_color(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    (0..tree.blocks().len())
        .filter(|&id| binding(tree, id, "border-color").is_some_and(|value| wrong_ring_ink(&value)))
        .map(|id| at_line(source, RING_COLOR, tree.blocks()[id].line))
        .collect()
}

fn breaches_of(source: &SourceText) -> Vec<Breach> {
    let tree = folded_tree(source);
    RULES.iter().flat_map(|(_, rule)| rule(&tree, source)).collect()
}

#[test]
fn the_controls_of_the_app_follow_the_rules() {
    let breaches: Vec<_> = sources("ui", "slint").iter().flat_map(breaches_of).collect();
    let (open, problems) = uncovered(&breaches, ALLOWED, &[]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    for &(rule, _) in RULES {
        assert_known(rule, &open);
    }
    for file in ["pill_button", "icon_button", "chip_toggle", "compact_controls", "help_button", "tip_box"]
    {
        let path = format!("ui/components/{file}.slint");
        let hits: Vec<_> = open.iter().filter(|hit| hit.path == path).collect();
        assert!(hits.is_empty(), "{hits:?}");
    }
    // The tier table's menus are the kit's: the merge list alone keeps the old row.
    for file in sources("ui/components/editor_tier_table", "slint") {
        let code = file.code_and_strings();
        assert!(!code.contains("tier_menu_parts.slint"), "{}", file.path());
    }
}

/// The rules a sample component breaks. `imports` stands before it.
fn read_sample(imports: &str, body: &str) -> Vec<&'static str> {
    let text = format!("{imports}\ncomponent Sample inherits Rectangle {{\n{body}\n}}\n");
    let source = SourceText::new("sample.slint", &text).expect("a Slint sample");
    breaches_of(&source).into_iter().map(|hit| hit.rule).collect()
}

#[test]
fn each_control_rule_takes_its_sample_and_no_other() {
    const LINE: &str = "import { LineEdit, ComboBox, CheckBox } from \"std-widgets.slint\";";
    let failing: &[(&str, &str, &str)] = &[
        (CHECKED_WITHOUT_CHECKABLE, "", "Rectangle { accessible-checked: root.on; }"),
        (
            CHECKED_WITHOUT_CHECKABLE,
            "",
            "Rectangle { accessible-checkable: false; accessible-checked: root.on; }",
        ),
        (CONTROL_WITHOUT_HINT, "", "PillButton { text: \"Fit\"; }"),
        (CONTROL_WITHOUT_HINT, "", "PillButton { hint: \"\"; }"),
        (WIDGET_WITHOUT_HINT, LINE, "LineEdit { accessible-label: \"Name\"; }"),
        (WIDGET_WITHOUT_NAME, LINE, "TipBox { hint: \"Kind.\"; ComboBox { } }"),
        (MOUSE_ONLY, "", "TouchArea { clicked => { root.go(); } }"),
        (NO_RING, "", "fs := FocusScope { }"),
        (NO_RING, "", "press := KitPress { }"),
        (NO_RING, "", "press := KitPress { reachable: root.on; }"),
        (
            RING_COLOR,
            "",
            "fs := FocusScope { }\nborder-color: fs.has-focus ? Theme.accent-cyan : transparent;",
        ),
    ];
    for &(rule, imports, body) in failing {
        assert_eq!(read_sample(imports, body), [rule], "{body}");
    }

    let passing: &[(&str, &str)] = &[
        ("", "Rectangle { accessible-checkable: true; accessible-checked: root.on; }"),
        ("", "Rectangle { accessible-checkable: root.can; accessible-checked: root.on; }"),
        ("", "PillButton { hint: \"Shows the whole stone.\"; }"),
        ("", "OtherButton { }"),
        (LINE, "TipBox { hint: \"...\"; LineEdit { accessible-label: \"Name\"; } }"),
        (
            LINE,
            "Rectangle { Tooltip { } LineEdit { accessible-label: \"Name\"; } }",
        ),
        (LINE, "TipBox { hint: \"...\"; CheckBox { text: \"Mirror\"; } }"),
        (LINE, "TipBox { hint: \"...\"; ComboBox { accessible-label: \"Kind\"; } }"),
        ("", "TouchArea { clicked => { root.go(); } }\npress := KitPress { }\nborder-width: press.held ? 2px : 0px;"),
        ("", "TouchArea { clicked => { root.go(); } }\nfs := FocusScope { }\nborder-width: fs.has-focus ? 2px : 0px;"),
        ("", "TouchArea { }"),
        ("", "Shield { }"),
        ("", "KitPress { reachable: false; }"),
        ("", "fs := FocusScope { changed has-focus => { root.on = self.has-focus; } }"),
        (
            "",
            "fs := FocusScope { }\nborder-color: fs.has-focus ? Theme.accent-cyan-hover : transparent;",
        ),
        ("", "keys := FocusScope { key-pressed(event) => { accept } }"),
    ];
    for &(imports, body) in passing {
        assert_eq!(read_sample(imports, body), Vec::<&str>::new(), "{body}");
    }
}

/// The controls of Cutting Mode are allowed because of the screen's own cycle, not listed as
/// known breaches.
#[test]
fn cutting_mode_stands_in_the_allowed_lists() {
    let folder = "ui/components/cutting_mode/";
    let entries: Vec<_> = ALLOWED.iter().filter(|entry| entry.path.starts_with(folder)).collect();
    assert!(!entries.is_empty());
    for entry in entries {
        assert!(entry.reason.contains("CuttingModeModel.handle_key"), "{}", entry.path);
        assert!(!source(entry.path).code().is_empty(), "{}", entry.path);
    }
    for rows in [include_str!("known/mouse_only.tsv"), include_str!("known/no_ring.tsv")] {
        assert!(!rows.contains(folder), "{rows}");
    }
}

/// The header button has no property that nobody sets, and the list no generated element id.
#[test]
fn the_header_button_has_no_unused_property() {
    let actions = source("ui/components/detail_header_actions.slint").code();
    let (_, button) = actions
        .split_once("component HeaderAction")
        .expect("the header button");
    let (button, _) = button
        .split_once("component DetailActions")
        .expect("the actions follow the button");
    let declared: Vec<_> = button
        .lines()
        .filter(|line| line.contains("property <"))
        .filter_map(|line| line.split_once('>'))
        .map(|(_, rest)| {
            rest.trim_start()
                .split(|ch: char| !name_character(ch))
                .next()
                .unwrap_or_default()
        })
        .collect();
    assert!(declared.contains(&"size"), "{declared:?}");
    for dead in ["word", "button_width", "edge"] {
        assert!(!declared.contains(&dead), "{dead}");
    }
    let list = source("ui/components/diagram_list.slint");
    let tree = folded_tree(&list);
    for block in tree.blocks() {
        assert!(!block.name.starts_with("touch-button-l"), "{}", block.name);
    }
}

/// Every number of three digits or more before "px" in a comment of `file` that its code does
/// not hold.
fn stray_widths(file: &SourceText) -> Vec<String> {
    let code = file.code();
    let mut found = Vec::new();
    for comment in file.comments() {
        let text = &comment.text;
        for (at, _) in text.match_indices("px") {
            let before = text[..at].trim_end();
            let digits = before.len() - before.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
            let number = &before[before.len() - digits..];
            let used = code.match_indices(&format!("{number}px")).any(|(start, _)| {
                !code[..start].ends_with(|ch: char| ch.is_ascii_digit())
            });
            if number.len() >= 3 && !used {
                found.push(number.to_owned());
            }
        }
    }
    found
}

#[test]
fn the_header_comments_state_the_widths_of_the_code() {
    let header = source("ui/components/detail_header.slint");
    assert_eq!(stray_widths(&header), Vec::<String>::new());
    for comment in header.comments() {
        let text = &comment.text;
        assert!(!text.contains("Yes, No") && !text.contains("does not drive"), "{text}");
    }
    let text = "// Wraps below about 1300 px.\n// Folds under 2000px.\ncomponent Sample { width: 2000px; }";
    let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
    assert_eq!(stray_widths(&sample), ["1300"]);
}

/// Rust words the question before the app closes; the dialog only draws it.
#[test]
fn no_text_of_the_question_stands_in_slint() {
    let file = source("ui/components/app/window_dialogs.slint");
    let tree = SlintTree::new(&file);
    let dialog = (0..tree.blocks().len())
        .find(|&id| {
            tree.condition(id)
                .is_some_and(|test| test.contains("root.close_confirm_open"))
        })
        .expect("the dialog of the question");
    for (name, field) in [
        ("heading", "heading"),
        ("message", "message"),
        ("primary-label", "save_label"),
        ("primary-hint", "save_hint"),
        ("secondary-label", "close_label"),
        ("secondary-hint", "close_hint"),
    ] {
        let bound = binding(&tree, dialog, name);
        let expected = format!("root.close_question.{field}");
        assert_eq!(bound.as_deref(), Some(expected.as_str()), "{name}");
    }
    let block = tree.text(dialog);
    assert!(!block.contains('"'), "{block}");
}

/// The segments of the places switch are pressed through the kit's press area alone.
#[test]
fn the_places_switch_has_no_press_area_of_its_own() {
    let code = source("ui/components/app/tab_pill_row.slint").code();
    for own in ["FocusScope", "TouchArea", "GuideLockTip"] {
        assert!(!code.contains(own), "{own}");
    }
    assert_eq!(code.matches("KitPress {").count(), 1);
}

/// The two "Tilt Chart" buttons open and close the chart; every other way in only opens it.
#[test]
fn only_the_two_chart_buttons_toggle_the_chart() {
    let mut toggle = Vec::new();
    let mut open = Vec::new();
    for source in sources("ui", "slint") {
        let code = source.code();
        if code.contains("TiltModel.toggle_dialog(") {
            toggle.push(source.path().to_owned());
        }
        if code.contains("TiltModel.open_dialog(") {
            assert!(!code.contains("!TiltModel.dialog_open {"), "{}", source.path());
            open.push(source.path().to_owned());
        }
    }
    toggle.sort_unstable();
    open.sort_unstable();
    assert_eq!(
        toggle,
        [
            "ui/components/editor_command_bar/analysis_groups.slint",
            "ui/components/gem_viewport/toolbar_actions.slint",
        ]
    );
    assert_eq!(
        open,
        [
            "ui/app.slint",
            "ui/components/attachments_view.slint",
            "ui/components/gem_viewport/view_menus.slint",
            "ui/components/parameters_panel/render_output_tab.slint",
        ]
    );
    let tab = source("ui/components/parameters_panel/render_output_tab.slint");
    let code = tab.code_and_strings();
    let row = code.find("label: \"Tilt Video\"").expect("the Tilt Video row");
    assert!(code[row..].contains("if GuideModel.allows_advanced() {"));
}

#[test]
fn the_cursor_ring_needs_the_keyboard() {
    let source = source("ui/components/diagram_list.slint");
    let tree = folded_tree(&source);
    let named = |name: &str| {
        tree.blocks()
            .iter()
            .position(|block| block.name == name)
            .unwrap_or_else(|| panic!("no element {name}"))
    };
    let value = |id: usize, name: &str| {
        binding(&tree, id, name).unwrap_or_else(|| panic!("no binding {name}"))
    };

    let card = named("card");
    let here = value(card, "cursor-here");
    assert!(here.contains("list-keys.has-focus") && here.contains("LibraryModel.cursor-id"), "{here}");
    for name in ["border-width", "border-color"] {
        let bound = value(card, name);
        assert!(bound.contains("self.cursor-here") && !bound.contains("cursor-id"), "{name}: {bound}");
    }

    let frame = children(&tree, named("list-keys")).last().expect("the list holds elements");
    let width = value(frame, "border-width");
    assert!(
        width.contains("list-keys.has-focus") && width.contains("LibraryModel.cursor-id < 0"),
        "{width}"
    );
}

/// What Rust writes of the library's busy states and its size is drawn by a component.
#[test]
fn every_library_property_is_read_by_a_component() {
    let files = sources("ui", "slint");
    let code: Vec<(String, String)> = files
        .iter()
        .map(|file| (file.path().to_owned(), file.code().replace('-', "_")))
        .collect();
    for name in ["source_probe_busy", "searching", "total_count"] {
        let read = format!("LibraryModel.{name}");
        assert!(
            code.iter()
                .any(|(path, text)| path.starts_with("ui/components/") && text.contains(&read)),
            "{read} is read by no component"
        );
    }
    for gone in ["remote_search_busy", "filter_options_busy"] {
        for (path, text) in &code {
            assert!(!text.contains(gone), "{path} holds {gone}");
        }
    }
}

#[test]
fn a_hit_that_is_right_is_allowed_and_a_stale_row_is_a_fault() {
    let text = "component Scrim inherits Rectangle { TouchArea { clicked => { } } }";
    let source = SourceText::new("sample.slint", text).expect("a Slint sample");
    let breaches = breaches_of(&source);
    let kept = allow("sample.slint", "Scrim", "a scrim");
    assert_eq!(uncovered(&breaches, &[kept], &[]), (Vec::new(), Vec::new()));
    let stale = allow("sample.slint", "Gone", "a scrim");
    let (open, problems) = uncovered(&breaches, &[stale], &[]);
    assert_eq!(open.len(), 1);
    assert_eq!(problems.len(), 1, "{problems:?}");
}
