//! The rows a command palette lists, and the toast sentence for a command that cannot run.
//!
//! A front end ranks its command table (with [`super::search::Ranker`]), checks which
//! commands belong on its current page, and hands the remaining order to [`rows_for`] with
//! its own availability check. [`entries`] is the search view of the same table.

use super::{registry::Command, rules::Reason, search::Entry};

/// One palette row as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteRow {
    /// The command's title.
    pub title: &'static str,
    /// The category label.
    pub category: &'static str,
    /// The key combination, or an empty string.
    pub shortcut: &'static str,
    /// Why the command cannot run right now, or an empty string when it can.
    pub reason: String,
}

/// The search view of every command in `commands`.
#[must_use]
pub fn entries<R>(commands: &[Command<R>]) -> Vec<Entry<'_>> {
    commands
        .iter()
        .map(|command| Entry {
            id: command.id,
            title: command.title,
            keywords: command.keywords,
            category: command.category.label(),
        })
        .collect()
}

/// The rows to show for `order` (indices into `commands`), with each command's availability
/// worked out by `available`. An index outside the table is skipped.
#[must_use]
pub fn rows_for<R>(
    order: &[usize],
    commands: &[Command<R>],
    available: impl Fn(&Command<R>) -> Result<(), Reason>,
) -> Vec<PaletteRow> {
    order
        .iter()
        .filter_map(|&index| commands.get(index))
        .map(|command| PaletteRow {
            title: command.title,
            category: command.category.label(),
            shortcut: command.shortcut.unwrap_or(""),
            reason: available(command)
                .err()
                .map_or_else(String::new, Reason::into_owned),
        })
        .collect()
}

/// The toast shown when the user picks a command that cannot run.
#[must_use]
pub fn blocked_message(title: &str, reason: &str) -> String {
    let reason = reason.strip_suffix('.').unwrap_or(reason);
    format!("{title} is not available right now. {reason}.")
}

#[cfg(test)]
mod tests;
