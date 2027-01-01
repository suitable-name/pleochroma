//! Which blocks only the Advanced interface draws.
//!
//! A block is gated when it or a block around it stands under `if`, or has a `visible`, whose
//! value is a chain of `&&` with the Advanced switch as one operand. A component is gated when
//! every place that uses it is gated.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_rules::{SlintTree, SourceText};

use super::roles::declarations;

/// The largest number of passes over the components.
const ROUNDS: usize = 32;

/// The gates of all read files.
pub(super) struct Gates<'a> {
    trees: &'a [SlintTree],
    /// The gate properties of each file.
    properties: Vec<BTreeSet<String>>,
    components: BTreeSet<String>,
}

impl<'a> Gates<'a> {
    pub(super) fn new(trees: &'a [SlintTree]) -> Self {
        let mut gates = Self {
            trees,
            properties: trees.iter().map(gate_properties).collect(),
            components: BTreeSet::new(),
        };
        gates.follow_components();
        gates
    }

    /// Whether the block is drawn only in the Advanced interface.
    pub(super) fn is_gated(&self, file: usize, id: usize) -> bool {
        self.under_gate(file, id) || self.in_gated_component(file, id)
    }

    /// Whether a condition or `visible` of the block or of one around it is a gate chain.
    fn under_gate(&self, file: usize, id: usize) -> bool {
        let tree = &self.trees[file];
        let properties = &self.properties[file];
        std::iter::once(id).chain(tree.ancestors(id)).any(|block| {
            tree.condition(block)
                .is_some_and(|condition| is_gate_chain(&condition, properties))
                || tree.bindings(block).iter().any(|binding| {
                    binding.name == "visible" && is_gate_chain(&binding.value, properties)
                })
        })
    }

    fn in_gated_component(&self, file: usize, id: usize) -> bool {
        let tree = &self.trees[file];
        std::iter::once(id).chain(tree.ancestors(id)).any(|block| {
            tree.blocks()[block]
                .component
                .as_ref()
                .is_some_and(|name| self.components.contains(name))
        })
    }

    fn follow_components(&mut self) {
        let trees = self.trees;
        let declared: BTreeSet<&str> = trees
            .iter()
            .flat_map(SlintTree::blocks)
            .filter_map(|block| block.component.as_deref())
            .collect();
        let mut uses: BTreeMap<&str, Vec<(usize, usize)>> = BTreeMap::new();
        for (file, tree) in trees.iter().enumerate() {
            for (id, block) in tree.blocks().iter().enumerate() {
                if declared.contains(block.kind.as_str()) {
                    uses.entry(block.kind.as_str()).or_default().push((file, id));
                }
            }
        }
        for _ in 0..ROUNDS {
            let found: Vec<String> = uses
                .iter()
                .filter(|&(&name, places)| {
                    !self.components.contains(name)
                        && places.iter().all(|&(file, id)| self.is_gated(file, id))
                })
                .map(|(&name, _)| name.to_owned())
                .collect();
            if found.is_empty() {
                break;
            }
            self.components.extend(found);
        }
    }
}

/// The `property <bool>` names of a file whose value is itself a gate chain.
fn gate_properties(tree: &SlintTree) -> BTreeSet<String> {
    let mut values = Vec::new();
    for id in 0..tree.blocks().len() {
        let bindings = tree.bindings(id);
        if bindings.is_empty() {
            continue;
        }
        for (ty, name) in declarations(tree.text(id)) {
            if ty != "bool" {
                continue;
            }
            if let Some(binding) = bindings.iter().find(|binding| binding.name == name) {
                values.push((name, binding.value.clone()));
            }
        }
    }
    let mut gates = BTreeSet::new();
    loop {
        let found: Vec<String> = values
            .iter()
            .filter(|(name, value)| !gates.contains(name) && is_gate_chain(value, &gates))
            .map(|(name, _)| name.clone())
            .collect();
        if found.is_empty() {
            return gates;
        }
        gates.extend(found);
    }
}

/// Whether an expression holds only in the Advanced interface.
fn is_gate_chain(expression: &str, properties: &BTreeSet<String>) -> bool {
    let Some(source) = SourceText::new("value.slint", expression) else {
        return false;
    };
    let code = source.code();
    let whole = unbracketed(&code);
    split_outside_brackets(whole, "||").len() == 1
        && split_outside_brackets(whole, "?").len() == 1
        && split_outside_brackets(whole, "&&")
            .iter()
            .any(|operand| is_gate(unbracketed(operand), properties))
}

fn is_gate(operand: &str, properties: &BTreeSet<String>) -> bool {
    let compact: String = operand.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact == "GuideModel.shows-advanced()"
        || ["root.", "self.", "menu."].iter().any(|prefix| {
            compact
                .strip_prefix(prefix)
                .is_some_and(|name| name == "advanced" || properties.contains(name))
        })
}

/// The text without the brackets that enclose all of it.
fn unbracketed(text: &str) -> &str {
    let mut text = text.trim();
    while let Some(inner) = text.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
        let mut depth = 0_isize;
        let encloses = inner.chars().all(|ch| {
            depth += match ch {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            depth >= 0
        });
        if !encloses {
            break;
        }
        text = inner.trim();
    }
    text
}

fn split_outside_brackets<'t>(text: &'t str, separator: &str) -> Vec<&'t str> {
    let mut parts = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (at, ch) in text.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 && at >= start && text[at..].starts_with(separator) => {
                parts.push(&text[start..at]);
                start = at + separator.len();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}
