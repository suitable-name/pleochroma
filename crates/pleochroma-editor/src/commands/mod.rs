//! The command palette's shared core: what a command is, when it can run, how it is found.
//!
//! Every front end offers a keyboard palette over its own table of commands. This module
//! holds the parts that depend on no UI toolkit, so the desktop and browser palettes rank,
//! check and describe commands identically:
//!
//! - [`registry`]: the shape of one command ([`registry::Command`]), its category and the
//!   plain-words check of its requirements.
//! - [`rules`] and [`state`]: when a command can run, as pure checks over a plain snapshot
//!   of the window ([`state::CommandState`]). The first failing requirement is the reason
//!   the palette shows under the command, and a command the worked-example guide has locked
//!   says "Locked by the guide".
//! - [`search`] and [`recents`]: the forgiving fuzzy ranking and the session's recent
//!   commands.
//! - [`rows`]: the rows a palette lists ([`rows::PaletteRow`]), built from a ranked order,
//!   the command table and each command's availability, and the toast sentence for a
//!   command that cannot run.
//!
//! Each front end keeps its own command table, its own run value for [`registry::Command`],
//! the rule of which commands belong on the page on screen, and the wiring to its controls.

pub mod recents;
pub mod registry;
pub mod rows;
pub mod rules;
pub mod search;
pub mod state;
