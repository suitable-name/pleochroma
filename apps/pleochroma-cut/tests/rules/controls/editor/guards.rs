//! A control is called what is drawn on it, and a greyed-out control ignores a screen reader.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{Allow, Breach, SlintTree, SourceText, uncovered};

use super::super::{
    ACTION_WITHOUT_GUARD, NAME_NOT_AS_DRAWN, at_line, binding, breach, children, name_character,
    uses,
};
use crate::known::assert_known;

type Rule = fn(&SlintTree, &SourceText) -> Vec<Breach>;

const TIME_ALONE: &str = "a time alone names nothing";

/// The rows of the Auto-Solve menu draw a time only.
const ALLOWED_NAMES: &[Allow] = &[
    auto_solve_row("Off"),
    auto_solve_row("150 ms"),
    auto_solve_row("300 ms"),
    auto_solve_row("1 s"),
    auto_solve_row("3 s"),
];

const fn auto_solve_row(text: &'static str) -> Allow {
    Allow {
        path: "ui/components/editor_command_bar/edit_groups.slint",
        rule: NAME_NOT_AS_DRAWN,
        text,
        reason: TIME_ALONE,
    }
}

/// The text of a value that is one string literal.
fn literal(value: &str) -> Option<&str> {
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('"') && !inner.contains("\\{")).then_some(inner)
}

/// A name without the dots and spaces behind it.
fn bare(name: &str) -> &str {
    let mut name = name.trim_end();
    while let Some(rest) = ["...", "\u{2026}", "\\u{2026}"]
        .iter()
        .find_map(|tail| name.strip_suffix(tail))
    {
        name = rest.trim_end();
    }
    name
}

fn name_not_as_drawn(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    uses(tree, &["BarButton", "KitMenuItem"])
        .filter_map(|id| {
            let drawn = binding(tree, id, "text")?;
            let spoken = binding(tree, id, "label")?;
            let (drawn, spoken) = (literal(&drawn)?, literal(&spoken)?);
            let line = tree.blocks()[id].line;
            (!bare(spoken).starts_with(bare(drawn)))
                .then(|| breach(source, NAME_NOT_AS_DRAWN, line, drawn.to_owned()))
        })
        .collect()
}

/// Whether `body` calls the function `name`.
fn calls(body: &str, name: &str) -> bool {
    let body = body.replace('_', "-");
    body.match_indices(&format!("{name}("))
        .any(|(at, _)| !body[..at].ends_with(name_character))
}

fn starts_with_if(body: &str) -> bool {
    body.trim_start()
        .strip_prefix("if")
        .is_some_and(|rest| !rest.starts_with(name_character))
}

/// Whether the action of the element `id` tests a condition, itself or in a function of its
/// component that begins with the test.
fn guarded(tree: &SlintTree, id: usize, body: &str) -> bool {
    if body.split(|ch| !name_character(ch)).any(|word| word == "if") {
        return true;
    }
    let component = std::iter::once(id)
        .chain(tree.ancestors(id))
        .find(|&at| tree.blocks()[at].component.is_some());
    component.is_some_and(|component| {
        tree.descendants(component).into_iter().any(|at| {
            let block = &tree.blocks()[at];
            block.kind.is_empty()
                && !block.handler
                && !block.name.is_empty()
                && calls(body, &block.name)
                && starts_with_if(tree.text(at))
        })
    })
}

fn action_without_guard(tree: &SlintTree, source: &SourceText) -> Vec<Breach> {
    (0..tree.blocks().len())
        .filter(|&id| binding(tree, id, "accessible-enabled").is_some_and(|value| value != "true"))
        .filter(|&id| {
            children(tree, id).any(|child| {
                let block = &tree.blocks()[child];
                block.handler
                    && block.name == "accessible-action-default"
                    && !guarded(tree, id, tree.text(child))
            })
        })
        .map(|id| at_line(source, ACTION_WITHOUT_GUARD, tree.blocks()[id].line))
        .collect()
}

/// How often `rule` is broken by a component that holds `body`.
fn breaches_in_sample(rule: Rule, body: &str) -> usize {
    let text = format!("component Sample inherits Rectangle {{\n{body}\n}}\n");
    let source = SourceText::new("sample.slint", &text).expect("a Slint sample");
    rule(&SlintTree::new(&source), &source).len()
}

fn app_breaches(rule: Rule) -> Vec<Breach> {
    sources("ui", "slint")
        .iter()
        .flat_map(|source| rule(&SlintTree::new(source), source))
        .collect()
}

#[test]
fn a_spoken_name_starts_with_the_drawn_text() {
    for (body, breaches) in [
        ("BarButton { text: \"Tilt Chart\"; label: \"Tilt Curve\"; }", 1),
        ("BarButton { text: \"Tilt Batch\u{2026}\"; label: \"Tilt Batch...\"; }", 0),
        ("KitMenuItem { text: \"Compare\u{2026}\"; label: \"Compare to Baseline\"; }", 0),
        ("KitMenuItem { text: \"150 ms\"; label: \"Auto-Solve 150 ms\"; }", 1),
        ("BarButton { text: \"Tilt Chart\"; }", 0),
        ("BarButton { text: \"Stop\"; label: root.on ? \"Halt\" : \"Stop\"; }", 0),
    ] {
        assert_eq!(breaches_in_sample(name_not_as_drawn, body), breaches, "{body}");
    }

    let (open, problems) = uncovered(&app_breaches(name_not_as_drawn), ALLOWED_NAMES, &[]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_known(NAME_NOT_AS_DRAWN, &open);
}

#[test]
fn every_switched_off_control_guards_its_default_action() {
    const PLAIN: &str = "Rectangle { accessible-enabled: root.on; \
        accessible-action-default => { root.clicked(); } }";
    const INLINE: &str = "Rectangle { accessible-enabled: root.on; \
        accessible-action-default => { if root.on { root.clicked(); } } }";
    const BY_FUNCTION: &str = "function open_menu() { if (root.on) { menu.show(); } }\n\
        Rectangle { accessible-enabled: root.on; \
        accessible-action-default => { root.open_menu(); } }";
    const OPEN_FUNCTION: &str = "function open_menu() { menu.show(); }\n\
        Rectangle { accessible-enabled: root.on; \
        accessible-action-default => { root.open_menu(); } }";
    const ALWAYS_ON: &str = "Rectangle { accessible-enabled: true; \
        accessible-action-default => { root.clicked(); } }";
    const NO_STATE: &str = "Rectangle { accessible-action-default => { root.clicked(); } }";
    const COMMENT: &str = "// Rectangle { accessible-enabled: root.on; \
        accessible-action-default => { root.clicked(); } }";

    for (body, breaches) in [
        (PLAIN, 1),
        (INLINE, 0),
        (BY_FUNCTION, 0),
        (OPEN_FUNCTION, 1),
        (ALWAYS_ON, 0),
        (NO_STATE, 0),
        (COMMENT, 0),
    ] {
        assert_eq!(breaches_in_sample(action_without_guard, body), breaches, "{body}");
    }

    assert_known(ACTION_WITHOUT_GUARD, &app_breaches(action_without_guard));
}
