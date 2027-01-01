//! The shape of one palette command.
//!
//! The commands themselves are each front end's single table; adding a command later is
//! one entry there. This file only defines what an entry holds.

use super::{
    rules::{Check, Reason, first_failure},
    state::CommandState,
};

/// The group a command is listed under in the palette.
///
/// The variants are in menu order; an empty palette query lists by this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// Opening, saving and exporting.
    File,
    /// Undo, redo and preferences.
    Edit,
    /// Tabs, view modes, inspector tabs and viewport tools.
    View,
    /// Adding, moving and removing tiers.
    Tiers,
    /// Solving, optimizing and comparing.
    Solve,
    /// The library, the Rough Planner and the render tools.
    Tools,
    /// The manual, shortcuts and the guide.
    Help,
}

impl Category {
    /// The word shown beside a command, and searched like a keyword.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Tiers => "Tiers",
            Self::Solve => "Solve",
            Self::Tools => "Tools",
            Self::Help => "Help",
        }
    }
}

/// One palette command: what it is called, when it is available, and what it does.
///
/// `R` is the front end's run value: a callback into its window, or an action its
/// controller runs.
pub struct Command<R> {
    /// A stable dotted name such as `file.save`. Unique; used to remember recent commands.
    pub id: &'static str,
    /// The name shown in the palette: plain English, and the menu or button name where there
    /// is one, so the user finds the command under the name they already know.
    pub title: &'static str,
    /// The group it is listed under.
    pub category: Category,
    /// Extra words the search also matches, such as `quit close` for an exit command.
    pub keywords: &'static str,
    /// The key combination shown beside the command, when it has one, as the front end's
    /// shortcut table spells it.
    pub shortcut: Option<&'static str>,
    /// What must hold for the command to run, checked in order.
    pub requires: &'static [Check],
    /// Runs the command with the front end's own action, such as a callback that invokes the
    /// same control its menu item and button use.
    pub run: R,
}

impl<R> Command<R> {
    /// Whether the command's own requirements hold in `state`; the error is the plain-English
    /// reason of the first one that fails.
    ///
    /// A front end may add its own rule after this check, such as which page a command
    /// belongs to.
    ///
    /// # Errors
    ///
    /// Returns the reason of the first requirement in `requires` that fails.
    pub fn requirements_hold(&self, state: &CommandState) -> Result<(), Reason> {
        first_failure(self.requires, state)
    }
}

/// Builds one table entry. A `const fn` so the whole table can be a `static`.
#[must_use]
pub const fn command<R>(
    id: &'static str,
    title: &'static str,
    category: Category,
    keywords: &'static str,
    shortcut: Option<&'static str>,
    requires: &'static [Check],
    run: R,
) -> Command<R> {
    Command {
        id,
        title,
        category,
        keywords,
        shortcut,
        requires,
        run,
    }
}
