//! The label check: an element with a named `accessible-role` names itself.

use pleochroma_rules::{SlintTree, SourceText};

/// The `accessible-role` values that need a label.
const NAMED_ROLES: &[&str] = &[
    "button",
    "checkbox",
    "switch",
    "combobox",
    "slider",
    "spinbox",
    "tab",
    "text-input",
    "radio-button",
    "list-item",
];

/// The other values of Slint's `AccessibleRole`. A value in neither list fails.
const OTHER_ROLES: &[&str] = &[
    "none",
    "text",
    "image",
    "groupbox",
    "list",
    "tab-list",
    "tab-panel",
    "table",
    "tree",
    "progress-indicator",
    "radio-group",
    "window-title-bar",
    "banner",
    "complementary",
    "content-info",
    "form",
    "main",
    "navigation",
    "region",
    "search",
];

/// The number of named roles in `source`, and what is wrong with the roles of its elements.
pub fn label_findings(source: &SourceText) -> (usize, Vec<String>) {
    let tree = SlintTree::new(source);
    let path = source.path();
    let mut checked = 0;
    let mut findings = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind.is_empty() && block.component.is_none() {
            continue;
        }
        let bindings = tree.bindings(id);
        let Some(role) = bindings
            .iter()
            .find(|binding| binding.name == "accessible-role")
        else {
            continue;
        };
        let value = role
            .value
            .strip_prefix("AccessibleRole.")
            .unwrap_or(&role.value);
        let line = role.line;
        if OTHER_ROLES.contains(&value) {
            continue;
        }
        if !NAMED_ROLES.contains(&value) {
            findings.push(format!(
                "{path}:{line}: the role `{value}` cannot be read; write one role"
            ));
            continue;
        }
        checked += 1;
        match bindings
            .iter()
            .find(|binding| binding.name == "accessible-label")
        {
            None => findings.push(format!(
                "{path}:{line}: element with accessible-role `{value}` has no `accessible-label` in its block"
            )),
            Some(label) if !label.two_way && label.value == "\"\"" => findings.push(format!(
                "{path}:{line}: the `accessible-label` of a `{value}` is empty"
            )),
            Some(_) => {}
        }
    }
    (checked, findings)
}
