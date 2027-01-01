//! Something that can be pressed is known to a screen reader.

use pleochroma_cut_test_support::app_source::{folded_tree, sources};
use pleochroma_rules::{Allow, Breach, SlintTree, SourceText, uncovered};

use super::breach;
use crate::known::assert_known;

pub const PRESS_WITHOUT_ROLE: &str = "PRESS_WITHOUT_ROLE";

/// The standard widgets, which bring their role with them.
const WITH_A_ROLE: &[&str] = &[
    "LineEdit", "TextEdit", "Button", "ComboBox", "SpinBox", "Slider", "CheckBox", "Switch",
];

const PICTURE: &str = "a place in a picture has no name; the keys do the same";

/// Press areas that are right without a role.
const ALLOWED: &[Allow] = &[
    allow("ui/components/sweep_dialog/sweep_chart.slint", "SweepChart", PICTURE),
    allow("ui/components/sweep_dialog/sweep_heatmap.slint", "SweepHeatmap", PICTURE),
    allow("ui/components/locate/photo_canvas.slint", "PhotoView", PICTURE),
    allow(
        concat!("ui/components/rough_", "col", "our", "/parts.slint"),
        "ComparePanes",
        PICTURE,
    ),
    allow("ui/components/rough_planner/fit_view.slint", "FitView", PICTURE),
    allow(
        "ui/components/editor_inspector/trials_view.slint",
        "TrialFigure",
        "the press belongs to the trial's row, which has the role and the name",
    ),
    allow(
        "ui/components/editor_tier_table/tier_angle_cell.slint",
        "TierAngleCell",
        "the press belongs to the tier row, which has the role and the name",
    ),
];

const fn allow(path: &'static str, component: &'static str, reason: &'static str) -> Allow {
    Allow {
        path,
        rule: PRESS_WITHOUT_ROLE,
        text: component,
        reason,
    }
}

/// Whether `element` or an element around it in the same component has a role.
fn has_role(tree: &SlintTree, element: usize) -> bool {
    let mut at = Some(element);
    while let Some(id) = at {
        if tree
            .bindings(id)
            .iter()
            .any(|binding| binding.name == "accessible-role")
        {
            return true;
        }
        let block = &tree.blocks()[id];
        at = block.parent.filter(|_| block.component.is_none());
    }
    false
}

/// The name of the component that `element` stands in.
fn component_of(tree: &SlintTree, element: usize) -> String {
    std::iter::once(element)
        .chain(tree.ancestors(element))
        .find_map(|id| tree.blocks()[id].component.clone())
        .unwrap_or_default()
}

/// The elements of `source` that can be pressed and have no role on or around them: an element
/// with an accessibility action, or a `TouchArea` or `KitPress` that does something on a press.
/// The text of a breach is the name of its component.
fn unnamed_press_areas(source: &SourceText) -> Vec<Breach> {
    let tree = folded_tree(source);
    let blocks = tree.blocks();
    let mut found = Vec::new();
    for (id, handler) in blocks.iter().enumerate() {
        let Some(element) = handler.parent.filter(|_| handler.handler) else {
            continue;
        };
        let kind = blocks[element].kind.as_str();
        let pressed = match handler.name.as_str() {
            "accessible-action-default" => true,
            "clicked" | "pressed" => {
                matches!(kind, "TouchArea" | "KitPress") && !tree.text(id).trim().is_empty()
            }
            _ => false,
        };
        if pressed && !WITH_A_ROLE.contains(&kind) && !has_role(&tree, element) {
            found.push(breach(
                source,
                PRESS_WITHOUT_ROLE,
                handler.line,
                component_of(&tree, element),
            ));
        }
    }
    found
}

#[test]
fn every_press_area_has_a_role() {
    for (body, breaches) in [
        ("Rectangle { accessible-action-default => { x(); } }", 1),
        ("TouchArea { clicked => { x(); } }", 1),
        (
            "Rectangle { accessible-role: button; Rectangle { TouchArea { clicked => { x(); } } } }",
            0,
        ),
        ("KitPress { pressed => { x(); } }", 1),
        ("TouchArea { clicked => { } }", 0),
        ("TouchArea { moved => { x(); } }", 0),
        ("LineEdit { accessible-action-default => { x(); } }", 0),
        ("// TouchArea { clicked => { x(); } }", 0),
    ] {
        let text = format!("component A inherits Rectangle {{\n{body}\n}}\n");
        let source = SourceText::new("sample.slint", &text)
            .unwrap_or_else(|| panic!("read sample"));
        assert_eq!(unnamed_press_areas(&source).len(), breaches, "{body}");
    }

    let found: Vec<Breach> = sources("ui", "slint")
        .iter()
        .flat_map(unnamed_press_areas)
        .collect();
    let (open, problems) = uncovered(&found, ALLOWED, &[]);
    assert_eq!(problems, [] as [String; 0]);
    assert_known(PRESS_WITHOUT_ROLE, &open);

    let stale = [allow("ui/gone.slint", "Gone", "a file without a breach")];
    let (_, problems) = uncovered(&found, &stale, &[]);
    assert_eq!(
        problems,
        ["allow-list entry matches no breach: ui/gone.slint: PRESS_WITHOUT_ROLE: Gone"]
    );
}
