//! What the base of the shown level is to the cutter: its names, where the rows of "What the app
//! sees" come from, and whether the level was made for the design that is open now.

use super::{
    cards::{RockLayer, WeaknessRowView},
    session::Level,
    text::BASE_TILE_TITLE,
};
use crate::HistoryDesignId;

/// What the base of the shown level is to the cutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseKind {
    /// The open design.
    Open,
    /// The design as it was when the run started; it has changed since.
    AtTheRun,
    /// The path a further level was explored from.
    PathBefore,
}

impl BaseKind {
    /// The kind of the base of the shown (last) level. `open` is the identity of the open design.
    /// Without a level or without `open`, the answer is that of a current level.
    #[must_use]
    pub fn of<R>(levels: &[Level<R>], open: Option<&HistoryDesignId>) -> Self {
        if levels.len() > 1 {
            Self::PathBefore
        } else if is_stale(levels, open) {
            Self::AtTheRun
        } else {
            Self::Open
        }
    }

    /// The name of the base on its own: the map caption and the rocked label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Open => "Your design",
            Self::AtTheRun => "Your design at the run",
            Self::PathBefore => "The path before",
        }
    }

    /// The name of the base inside a sentence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Open => "your design",
            Self::AtTheRun => "your design at the run",
            Self::PathBefore => "the path before",
        }
    }

    /// The head of the base's column of figures.
    #[must_use]
    pub const fn column(self) -> &'static str {
        match self {
            Self::Open => "YOUR DESIGN",
            Self::AtTheRun => "AT THE RUN",
            Self::PathBefore => "PATH BEFORE",
        }
    }

    /// The title of the first tile; `from` is the path the level was explored from.
    #[must_use]
    pub fn tile_title(self, from: &str) -> String {
        match self {
            Self::Open => BASE_TILE_TITLE.to_owned(),
            Self::AtTheRun => self.label().to_owned(),
            Self::PathBefore => format!("{}: {from}", self.label()),
        }
    }

    /// The label on the rocked picture while it shows the base.
    #[must_use]
    pub fn hover_label(self) -> String {
        format!("{}, rocked 10\u{b0}", self.label())
    }

    /// Where the weakness rows come from; `has_look` says whether a look at the open design as it
    /// is now is held.
    #[must_use]
    pub const fn rows(self, has_look: bool) -> BaseRows {
        match self {
            Self::Open => BaseRows::OfLevel,
            Self::PathBefore => BaseRows::OfLevelWithoutLinks,
            Self::AtTheRun if has_look => BaseRows::OfLook,
            Self::AtTheRun => BaseRows::Missing,
        }
    }
}

/// Where the rows of "What the app sees" come from for a base of some kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseRows {
    /// The rows of the level.
    OfLevel,
    /// The rows of the level without their links: the picture shows another stone.
    OfLevelWithoutLinks,
    /// The rows of the look at the design as it is now.
    OfLook,
    /// There is nothing to show: the level describes a design that is gone.
    Missing,
}

/// The same rows without their link: for a base that is not the stone in the picture.
#[must_use]
pub fn without_links(rows: &[WeaknessRowView]) -> Vec<WeaknessRowView> {
    rows.iter()
        .map(|row| WeaknessRowView {
            link: String::new(),
            layer: RockLayer::None,
            ..row.clone()
        })
        .collect()
}

/// Whether the shown level was made for another design than the open one. Nothing is called
/// stale without a level or without the open design's identity.
#[must_use]
pub fn is_stale<R>(levels: &[Level<R>], open: Option<&HistoryDesignId>) -> bool {
    matches!((levels.last(), open), (Some(level), Some(open)) if level.origin.design != *open)
}
