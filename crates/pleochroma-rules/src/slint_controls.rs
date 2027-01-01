//! The keyboard rule of the Slint sources: a place that a mouse can press is reachable with
//! the keys.
//!
//! It asks per control and not per component: a dialog has a focus scope of its own, which
//! would hide the cross inside it.

use crate::SlintTree;

#[cfg(test)]
mod tests;

/// A place that a mouse can press and the keyboard cannot reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseOnly {
    /// The component that declares the place.
    pub component: String,
    /// The line of the `TouchArea`'s opening brace, from 1.
    pub line: usize,
}

/// Every `TouchArea` with a `clicked` handler whose control has neither a `KitPress` nor a
/// `FocusScope`.
///
/// The control is the nearest block around the area with an `accessible-role`, else the
/// component. A block that is itself a `FocusScope`, and an area inside a `Shield`, are no hit.
#[must_use]
pub fn mouse_only(tree: &SlintTree) -> Vec<MouseOnly> {
    (0..tree.blocks().len())
        .filter(|&id| is_clicked_area(tree, id))
        .filter_map(|id| hit(tree, id))
        .collect()
}

fn is_clicked_area(tree: &SlintTree, id: usize) -> bool {
    let blocks = tree.blocks();
    blocks[id].kind == "TouchArea"
        && blocks[id].component.is_none()
        && tree.descendants(id).into_iter().any(|child| {
            let block = &blocks[child];
            block.parent == Some(id) && block.handler && block.name == "clicked"
        })
}

/// The breach of the area `id`, unless its control takes the keys or it stands in a `Shield`.
fn hit(tree: &SlintTree, id: usize) -> Option<MouseOnly> {
    let blocks = tree.blocks();
    let around = tree.ancestors(id);
    if around.iter().any(|&at| blocks[at].kind == "Shield") {
        return None;
    }
    let outermost = *around.last()?;
    let control = around
        .iter()
        .copied()
        .find(|&at| has_role(tree, at))
        .unwrap_or(outermost);
    if takes_keys(tree, control) {
        return None;
    }
    let component = blocks[outermost].component.clone()?;
    Some(MouseOnly {
        component,
        line: blocks[id].line,
    })
}

/// Whether the block says which control it is.
fn has_role(tree: &SlintTree, id: usize) -> bool {
    tree.bindings(id).iter().any(|binding| {
        binding.name == "accessible-role" && binding.value.rsplit('.').next() != Some("none")
    })
}

fn takes_keys(tree: &SlintTree, control: usize) -> bool {
    std::iter::once(control)
        .chain(tree.descendants(control))
        .any(|at| matches!(tree.blocks()[at].kind.as_str(), "KitPress" | "FocusScope"))
}
