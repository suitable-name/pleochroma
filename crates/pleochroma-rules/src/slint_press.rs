//! The press rule of the Slint sources: no `FocusScope` may take the first click from the
//! `TouchArea` it lies over.
//!
//! In Slint a `FocusScope` that has a size and does not have the focus accepts a press to take
//! the focus, unless it sets `focus-on-click: false`. A scope drawn over a `TouchArea` then
//! makes that area need two clicks. A scope is drawn over the areas of its earlier siblings
//! (and of their children), and it gets the press before a `TouchArea` that contains it.
//!
//! The rule reads source text, so it knows no geometry: it takes the children of a layout as
//! lying side by side, counts only a `TouchArea` with a press handler (an empty one is there to
//! swallow clicks), and leaves what else is harmless to the caller's list of exceptions.

use std::path::Path;

use crate::{Scan, SlintTree, SourceText, check::extension, slint_heirs};

#[cfg(test)]
mod tests;

/// The handlers that make a `TouchArea` something a person presses.
const PRESS_HANDLERS: [&str; 4] = ["clicked", "double-clicked", "pointer-event", "moved"];

/// A scope that takes the first press from a `TouchArea`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PressThief {
    /// The path of the source, as it was given.
    pub file: String,
    /// The line of the scope's opening brace, from 1.
    pub line: usize,
    /// The name before `:=`; empty for an anonymous scope.
    pub name: String,
}

/// A scope the rule reports that is harmless for a reason the source does not show.
#[derive(Clone, Copy, Debug)]
pub struct PressException {
    /// The end of the source's path.
    pub file: &'static str,
    /// The scope's name; empty for an anonymous scope.
    pub name: &'static str,
    /// Why no click is lost there.
    pub reason: &'static str,
}

/// What [`press_thieves`] found.
#[derive(Debug, Default)]
pub struct PressReport {
    /// The number of focus scopes read.
    pub scopes: usize,
    /// The scopes that take a press from a `TouchArea`.
    pub thieves: Vec<PressThief>,
}

fn handles_press(tree: &SlintTree, id: usize) -> bool {
    let blocks = tree.blocks();
    blocks[id].kind == "TouchArea"
        && (tree.descendants(id).into_iter().any(|child| {
            let block = &blocks[child];
            block.parent == Some(id) && block.handler && PRESS_HANDLERS.contains(&block.name.as_str())
        }) || tree.bindings(id).iter().any(|binding| {
            binding.two_way && PRESS_HANDLERS.contains(&binding.name.as_str())
        }))
}

/// Whether the scope accepts a press: it has not opted out, is not disabled for good and has a
/// size.
fn takes_press(tree: &SlintTree, id: usize) -> bool {
    !tree.bindings(id).iter().any(|binding| {
        match binding.name.as_str() {
            "focus-on-click" | "enabled" => binding.value == "false",
            "width" | "height" => binding.value == "0px",
            _ => false,
        }
    })
}

/// Whether a press on the scope `id` is one a `TouchArea` should have had.
fn lies_over_an_area(tree: &SlintTree, id: usize) -> bool {
    let blocks = tree.blocks();
    let Some(parent) = blocks[id].parent else {
        return false;
    };
    if tree.ancestors(id).into_iter().any(|at| handles_press(tree, at)) {
        return true;
    }
    if blocks[parent].kind.ends_with("Layout") {
        return false;
    }
    // A popup is drawn outside the area occupied by its parent.
    (parent + 1..id).any(|area| {
        handles_press(tree, area)
            && tree.ancestors(area).into_iter()
                .take_while(|&at| at != parent)
                .all(|at| blocks[at].kind != "PopupWindow")
    })
}

/// The scopes of the `.slint` sources, given as `(path, text)`, that take a press from a
/// `TouchArea`. A component that inherits a scope is known when its source is among them.
#[must_use]
pub fn press_thieves(sources: &[(String, String)]) -> PressReport {
    let (paths, trees): (Vec<_>, Vec<_>) = sources.iter()
        .filter(|(path, _)| extension(path) == "slint")
        .filter_map(|(path, text)| {
            let source = SourceText::new(path, text)?;
            Some((path, SlintTree::new(&source)))
        })
        .unzip();
    let kinds = slint_heirs(&trees, "FocusScope");
    let mut report = PressReport::default();
    for (path, tree) in paths.into_iter().zip(&trees) {
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_some() || !kinds.contains(&block.kind) {
                continue;
            }
            report.scopes += 1;
            if takes_press(tree, id) && lies_over_an_area(tree, id) {
                report.thieves.push(PressThief {
                    file: path.to_owned(),
                    line: block.line,
                    name: block.name.clone(),
                });
            }
        }
    }
    report
}

/// Fails when a scope in the `.slint` trees `dirs` (relative to `base`) takes a press from a
/// `TouchArea` and is not among `exceptions`.
///
/// # Panics
///
/// When a tree cannot be read, fewer than `fewest_scopes` scopes were read (the scan has lost
/// sight of the sources), a scope takes a press, or an exception matches nothing.
pub fn assert_no_press_thief(
    base: &Path,
    dirs: &[&str],
    fewest_scopes: usize,
    exceptions: &[PressException],
) {
    let mut sources = Vec::new();
    for dir in dirs {
        let files = Scan::new(base).dir(dir).walk()
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", base.join(dir).display()));
        sources.extend(files.into_iter().filter(|file| extension(&file.path) == "slint").map(|file| {
            let text = file.text().unwrap_or_else(|| panic!("{} is not UTF-8", file.path)).to_owned();
            (file.path, text)
        }));
    }
    let report = press_thieves(&sources);
    assert!(
        report.scopes >= fewest_scopes,
        "only {} focus scopes were read",
        report.scopes
    );
    let listed = |thief: &PressThief, exception: &PressException| {
        thief.file.ends_with(exception.file) && thief.name == exception.name
    };
    let unused: Vec<&PressException> = exceptions
        .iter()
        .filter(|exception| !report.thieves.iter().any(|t| listed(t, exception)))
        .collect();
    assert!(
        unused.is_empty(),
        "exceptions that match nothing: {unused:?}"
    );
    let found: Vec<String> = report
        .thieves
        .iter()
        .filter(|thief| !exceptions.iter().any(|e| listed(thief, e)))
        .map(|thief| format!("{}:{} {}", thief.file, thief.line, thief.name))
        .collect();
    assert!(
        found.is_empty(),
        "these focus scopes take the first click from a TouchArea (set `focus-on-click: false` \
         and let its click give the focus):\n{}",
        found.join("\n")
    );
}
