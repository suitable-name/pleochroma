//! The in-app help: the user manual in a window of its own, a glossary dialog, and the
//! topic ids a panel's "?" button opens.
//!
//! The manual is compiled into the program ([`manual`]) and shown by the help window
//! ([`open_topic`]), which has a chapter list, search, Back and Forward, and scrolls to any
//! section. It is not handed to the operating system: that often opens a text editor, and an
//! installed build may not have the plain files at all.
//!
//! # Pointing at the manual from a panel
//!
//! A topic id is `"<chapter file name>#<section anchor>"` ([`topics`]). The named topics
//! (`TIER_FORM`, `SOLID_VIEW`, ...) are in [`topics::TOPICS`] and repeated for Slint in
//! `HelpTopics` (`ui/models/help.slint`). A panel adds
//!
//! ```text
//! HelpButton { topic: HelpTopics.tier-form; }
//! ```
//!
//! (`ui/components/help_button.slint`); Rust code calls [`open_topic`] with the id. A test
//! resolves every named topic against the embedded manual, so renaming a heading the
//! program points at fails the tests.
//!
//! # Pieces
//!
//! - [`manual`]: the embedded chapters and the chapter list, read with the shared block parser
//!   (`pleochroma_editor::help::markdown`);
//! - [`topics`]: topic ids, the registry and link resolution;
//! - [`context`]: F1, "Help for this screen" -- the topic that fits what is on screen;
//! - [`search`]: search over the whole manual;
//! - [`glossary`]: the embedded Appendix A as terms
//!   (`pleochroma_editor::help::glossary` reads, looks up and filters them);
//! - [`history`]: the Back and Forward trail;
//! - the viewer (`viewer.rs`): the Slint wiring of the help window;
//! - the glossary dialog (`glossary_dialog.rs`): its rows, filter and callbacks;
//! - the build (`warmup.rs`): the one worker of a main window that both ask.

mod build_once;
pub mod context;
mod figure_jobs;
mod figures;
pub mod glossary;
mod glossary_dialog;
pub mod history;
pub mod manual;
pub mod search;
pub mod topics;
mod viewer;
mod warmup;

#[cfg(any(test, feature = "ui-harness"))]
pub(crate) use viewer::harness_window;
pub use viewer::{close_help_window, open_topic, setup_help_callbacks};
pub(in crate::gui) use viewer::wire_help_buttons;
