//! Current UI reports for guide goals. Events since the step began live separately
//! in [`super::GoalContext::events()`].

use pleochroma_cut_core::ObjectivePreset;
use std::collections::BTreeSet;

/// The inspector tabs, numbered as in the UI models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum InspectorTab {
    /// Tier settings.
    Tier = 0,
    /// Preform settings.
    Preform = 1,
    /// Optimization tools.
    Optimize = 2,
    /// Design history.
    History = 4,
    /// The stone's material, color, size and render effects (the browser's Stone tab).
    Stone = 5,
}

impl InspectorTab {
    /// The tab number used by the UI.
    #[must_use]
    pub const fn index(self) -> i32 {
        self as i32
    }

    /// The tab's name as its pill reads.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tier => "Tier",
            Self::Preform => "Preform",
            Self::Optimize => "Optimize",
            Self::History => "History",
            Self::Stone => "Stone",
        }
    }

    /// The tab at this model index. 3 has no value here: the desktop has no tab there, and the
    /// browser's Cutting Instructions tab is named by no lesson.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        let mut tabs: &[Self] = &[
            Self::Tier,
            Self::Preform,
            Self::Optimize,
            Self::History,
            Self::Stone,
        ];
        while let [tab, rest @ ..] = tabs {
            if tab.index() == index {
                return Some(*tab);
            }
            tabs = rest;
        }
        None
    }
}

impl TryFrom<i32> for InspectorTab {
    type Error = String;

    fn try_from(tab: i32) -> Result<Self, Self::Error> {
        Self::from_index(tab).ok_or_else(|| format!("inspector tab {tab} does not exist"))
    }
}

/// View modes include Diagram at index 3.
pub(super) const fn valid_view_mode(mode: i32) -> bool {
    matches!(mode, 0..=5)
}

/// The selected view in History.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryView {
    /// Editing steps.
    Steps,
    /// Trials.
    Trials,
    /// Design variants.
    Variants,
}

impl HistoryView {
    /// The view's number in the UI models: 0 Steps, 1 Variants, 2 Trials.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Steps => 0,
            Self::Variants => 1,
            Self::Trials => 2,
        }
    }

    /// The view at this model number, or `None` when the History tab has no view there.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Steps),
            1 => Some(Self::Variants),
            2 => Some(Self::Trials),
            _ => None,
        }
    }
}

/// The selected view in Optimize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptimizeView {
    /// Search.
    Search,
    /// Tune.
    Tune,
    /// Design Paths.
    Paths,
}

/// The interface the learner is using.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    /// Simple controls.
    Simple,
    /// Advanced controls.
    Advanced,
}

/// A snapshot of what the UI can report now. Leave each unknown value as `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuideFacts {
    /// Flat tier rows ticked in the current design. A design snapshot alone cannot report them.
    pub multi_selected: Option<BTreeSet<usize>>,
    /// The Solid viewport's view mode.
    pub view_mode: Option<i32>,
    /// The open inspector tab.
    pub inspector_tab: Option<InspectorTab>,
    /// The selected History view.
    pub history_view: Option<HistoryView>,
    /// The selected Optimize view.
    pub optimize_view: Option<OptimizeView>,
    /// Whether the library results are narrowed.
    pub library_narrowed: Option<bool>,
    /// Whether the rough's axis is known.
    pub rough_axis_known: Option<bool>,
    /// The active interface.
    pub interface: Option<Interface>,
    /// Whether high contrast is on.
    pub high_contrast: Option<bool>,
    /// Whether larger handles are on.
    pub larger_handles: Option<bool>,
    /// Whether the Deep Solve button is usable: the design has printed proportions and a tier
    /// that is not pinned, as `deep_solve::availability` says.
    pub deep_solve_available: Option<bool>,
    /// The Optimize weights equal this AIM FOR choice exactly. The browser reports its weight
    /// boxes and Yield Weight; the desktop leaves it unknown, its lesson waits for the AIM FOR
    /// tile event.
    pub optimize_aim: Option<ObjectivePreset>,
}

impl GuideFacts {
    /// A snapshot with no reports.
    pub const UNKNOWN: Self = Self {
        multi_selected: None,
        view_mode: None,
        inspector_tab: None,
        history_view: None,
        optimize_view: None,
        library_narrowed: None,
        rough_axis_known: None,
        interface: None,
        high_contrast: None,
        larger_handles: None,
        deep_solve_available: None,
        optimize_aim: None,
    };
}

/// A current UI setting required by a [`super::Goal::Ui`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiFact {
    /// The selected History view.
    HistoryView(HistoryView),
    /// The selected Optimize view.
    OptimizeView(OptimizeView),
    /// Whether the library results are narrowed.
    LibraryNarrowed(bool),
    /// Whether the rough's axis is known.
    RoughAxisKnown(bool),
    /// The active interface.
    Interface(Interface),
    /// Whether high contrast is on.
    HighContrast(bool),
    /// Whether larger handles are on.
    LargerHandles(bool),
    /// Whether the Deep Solve button is usable.
    DeepSolveAvailable(bool),
    /// The Optimize weights equal this AIM FOR choice exactly. The browser reports its weight
    /// boxes and Yield Weight; the desktop leaves it unknown, its lesson waits for the AIM FOR
    /// tile event.
    OptimizeAim(ObjectivePreset),
}

impl UiFact {
    /// Whether the UI reports the requested value. Even `false` needs a report.
    #[must_use]
    pub fn holds(self, facts: &GuideFacts) -> bool {
        match self {
            Self::HistoryView(view) => facts.history_view == Some(view),
            Self::OptimizeView(view) => facts.optimize_view == Some(view),
            Self::LibraryNarrowed(value) => facts.library_narrowed == Some(value),
            Self::RoughAxisKnown(value) => facts.rough_axis_known == Some(value),
            Self::Interface(interface) => facts.interface == Some(interface),
            Self::HighContrast(value) => facts.high_contrast == Some(value),
            Self::LargerHandles(value) => facts.larger_handles == Some(value),
            Self::DeepSolveAvailable(value) => facts.deep_solve_available == Some(value),
            Self::OptimizeAim(aim) => facts.optimize_aim == Some(aim),
        }
    }
}
