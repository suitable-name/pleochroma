//! What a tool of the view says about the pointer, and the look that answer asks for.

/// What a tool of the view says about the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolHover {
    /// It is not over anything of the tool.
    Free,
    /// A drag of the tool is under way: hint, mark and tooltip stay as they are.
    Dragging,
    /// The pointer is over something of the tool, or the tool waits for a click.
    Hint(&'static str),
}

/// The look a tool's answer asks for.
///
/// `None`: leave everything as it is. `below` is asked only when the pointer is over nothing of a
/// tool; `only_hint` builds a look with the hint alone.
#[must_use]
pub fn look_of<L>(
    tool: &ToolHover,
    only_hint: impl FnOnce(&'static str) -> L,
    below: impl FnOnce() -> L,
) -> Option<L> {
    match *tool {
        ToolHover::Free => Some(below()),
        ToolHover::Dragging => None,
        ToolHover::Hint(hint) => Some(only_hint(hint)),
    }
}

#[cfg(test)]
mod tests;
