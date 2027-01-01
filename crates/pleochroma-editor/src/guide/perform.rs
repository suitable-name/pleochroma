//! What the Next button does on a step the learner has not done yet: it does the step for them.
//!
//! A [`Perform`] is plain data (no UI types) that names what the learner would do, in the
//! editor's own words: fill in the New Design form and press Create, type this into the Tier
//! form and press Add This Tier (or Enter on an existing tier), pick this material in the Stone tab, press
//! Solve, run this palette command. A UI carries it out through the very callbacks those
//! actions call, so the edit is one undo step like the learner's own, a bad entry is refused by
//! the same parser with the same message, and the step then completes the usual way (the goal
//! is judged from STATE, never from "Next was pressed"). A perform that does not satisfy its
//! step's goal therefore stays visible as an unfinished step instead of being skipped silently.
//!
//! Where a step's recipe comes from:
//!
//! - [`default_perform`] derives it from the step's [`Goal`](super::Goal) when the goal fully
//!   says what the result is (a material, a view mode, an inspector tab, an Optimize or History
//!   view, a solved stone, a tier at an angle);
//! - a few steps need data the goal does not carry (a Meets value, a Check goal's meaning):
//!   `perform_table` lists those by guide id and step title, and a "Build this design" lesson
//!   fills its steps in from the recipes it already generates;
//! - every other step has no recipe and keeps its Skip step button.
//!
//! [`attach_performs`] puts the final recipe on every step of a guide, so a UI only has to look
//! at [`GuideStep::perform`].

use super::{
    HistoryView, InspectorTab, OptimizeView,
    model::Guide,
    perform_table::{self, Action},
    valid_girdle_width, valid_view_mode,
};
use pleochroma_cut_core::{
    FreshDesignSpec,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

mod default;
mod resolve;
mod tier_action;

pub use default::default_perform;
pub use resolve::{concave_position, resolve_concave, resolve_tier, tier_is_called, tier_position};
pub use tier_action::{FacetAction, TierAction, TierEffect, TierGesture};

/// Puts the final recipe on every action step of `guides`: the one `perform_table` lists for it,
/// else the one its goal implies. A step that already carries a recipe (a generated lesson's)
/// keeps it, and a reading step never gets one.
pub(super) fn attach_performs(guides: &mut [Guide]) {
    let table = perform_table::entries();
    for guide in guides.iter_mut() {
        for step in &mut guide.steps {
            if step.perform.is_some() || step.is_manual() {
                continue;
            }
            let listed = table
                .iter()
                .find(|entry| entry.guide == guide.id && entry.step == step.title);
            step.perform = match listed {
                Some(entry) => match &entry.action {
                    Action::Do(perform) => Some(perform.clone()),
                    Action::SkipOnly => None,
                },
                None => default_perform(&step.goal),
            };
        }
    }
}

/// The palette command that presses Solve.
pub const CMD_SOLVE: &str = "solve.run";
/// The palette command that presses Undo.
pub const CMD_UNDO: &str = "edit.undo";
/// The palette command that duplicates the selected tier.
pub const CMD_DUPLICATE: &str = "tiers.duplicate";
/// The palette command that removes the selected tier.
pub const CMD_DELETE: &str = "tiers.delete";
/// The palette command that moves the selected tier one place earlier.
pub const CMD_MOVE_UP: &str = "tiers.move_up";
/// The palette command that moves the selected tier one place later.
pub const CMD_MOVE_DOWN: &str = "tiers.move_down";
/// The palette command behind the tier table's Adopt all.
pub const CMD_ADOPT_ALL: &str = "tiers.adopt_all";
/// The palette command that compares the design with its snapshot.
pub const CMD_COMPARE: &str = "solve.compare";
/// The palette command that sets the design as the new Baseline.
pub const CMD_SNAPSHOT: &str = "solve.snapshot";

/// The palette commands a [`Perform::Command`] may run (the ids of the desktop's command
/// table, `gui::commands::table`; a desktop test checks every one of them exists there).
pub const COMMANDS: &[&str] = &[
    CMD_SOLVE,
    CMD_UNDO,
    CMD_DUPLICATE,
    CMD_DELETE,
    CMD_MOVE_UP,
    CMD_MOVE_DOWN,
    CMD_ADOPT_ALL,
    CMD_SNAPSHOT,
    CMD_COMPARE,
    "view.snap",
    "view.slice",
    "help.shortcuts",
    "help.manual",
    "help.context",
];

/// Whether palette command `id` edits the design itself: every tier command, and solving,
/// comparing, taking a baseline or undoing. The stage rules that show the Tiers view for a
/// recipe follow this list through the command constants rather than their id prefixes.
#[must_use]
pub(super) fn command_edits_design(id: &str) -> bool {
    matches!(
        id,
        CMD_SOLVE
            | CMD_SNAPSHOT
            | CMD_COMPARE
            | CMD_UNDO
            | CMD_DUPLICATE
            | CMD_DELETE
            | CMD_MOVE_UP
            | CMD_MOVE_DOWN
            | CMD_ADOPT_ALL
    )
}

/// What the learner types into the Tier form. A blank part of an edit stays as the picked row
/// has it, exactly as the form shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TierEntry {
    /// The row to pick first (any of the tier's names; case and surrounding spaces do not
    /// matter), so the form edits that row (the desktop applies on Enter). `None` is "+ Add
    /// Tier": a new tier at the end.
    pub edit: Option<String>,
    /// The Angle field. A new tier needs one; an edit keeps the row's angle when `None`.
    pub angle: Option<String>,
    /// The Name field.
    pub name: Option<String>,
    /// The Indices field, in the form's own shorthand (`0:12:96`, `12 x8`).
    pub indices: Option<String>,
    /// The Meets segment bar and its text: 0 Unspecified Vertex, 1 Named Facet(s), 2 Exact
    /// Scale Value, 3 Cut to Depth (mm), 4 Girdle Thickness, 5 Table Width, 6 Center Point (no
    /// text). A new tier without one is Unspecified Vertex.
    pub meets: Option<(i32, String)>,
}

impl TierEntry {
    /// A new tier with every field typed in.
    #[must_use]
    pub fn add(angle: &str, meets_kind: i32, meets_text: &str, name: &str, indices: &str) -> Self {
        Self {
            edit: None,
            angle: Some(angle.to_owned()),
            name: Some(name.to_owned()),
            indices: Some(indices.to_owned()),
            meets: Some((meets_kind, meets_text.to_owned())),
        }
    }

    /// An edit of the row called `name`; chain the fields to change.
    #[must_use]
    pub fn of(name: &str) -> Self {
        Self {
            edit: Some(name.to_owned()),
            ..Self::default()
        }
    }

    /// Changes the Angle field.
    #[must_use]
    pub fn angle(mut self, text: &str) -> Self {
        self.angle = Some(text.to_owned());
        self
    }

    /// Changes the Name field.
    #[must_use]
    pub fn rename(mut self, name: &str) -> Self {
        self.name = Some(name.to_owned());
        self
    }

    /// Changes the Indices field.
    #[must_use]
    pub fn indices(mut self, text: &str) -> Self {
        self.indices = Some(text.to_owned());
        self
    }

    /// Changes the Meets segment bar and its text.
    #[must_use]
    pub fn meets(mut self, kind: i32, text: &str) -> Self {
        self.meets = Some((kind, text.to_owned()));
        self
    }
}

/// Changes to a picked concave row. Omitted fields keep their values from the live form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConcaveEntry {
    /// Facet name.
    pub name: Option<String>,
    /// Signed facet angle in degrees.
    pub angle: Option<String>,
    /// Positions in the Indices field's shorthand.
    pub indices: Option<String>,
    /// Tool shape.
    pub tool: Option<ConcaveTool>,
    /// Included angle for a disc or cone.
    pub tool_angle: Option<String>,
    /// Tool diameter over girdle width.
    pub diameter_ratio: Option<String>,
    /// Stroke selection.
    pub motion: Option<ToolMotion>,
}

impl ConcaveEntry {
    /// Changes the Name field.
    #[must_use]
    pub fn rename(mut self, value: &str) -> Self {
        self.name = Some(value.to_owned());
        self
    }

    /// Changes the Angle field.
    #[must_use]
    pub fn angle(mut self, value: &str) -> Self {
        self.angle = Some(value.to_owned());
        self
    }

    /// Changes the Indices field.
    #[must_use]
    pub fn indices(mut self, value: &str) -> Self {
        self.indices = Some(value.to_owned());
        self
    }

    /// Changes the Tool field.
    #[must_use]
    pub const fn tool(mut self, value: ConcaveTool) -> Self {
        self.tool = Some(value);
        self
    }

    /// Changes the Tool Angle field.
    #[must_use]
    pub fn tool_angle(mut self, value: &str) -> Self {
        self.tool_angle = Some(value.to_owned());
        self
    }

    /// Changes the D/W field.
    #[must_use]
    pub fn diameter_ratio(mut self, value: &str) -> Self {
        self.diameter_ratio = Some(value.to_owned());
        self
    }

    /// Changes the Stroke field.
    #[must_use]
    pub const fn motion(mut self, value: ToolMotion) -> Self {
        self.motion = Some(value);
        self
    }
}

/// The six values the Tier form hands to its Save action, worked out from a [`TierEntry`] and
/// the design as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierSave {
    /// The row being saved, or `-1` for a new tier.
    pub index: i32,
    /// The Angle field.
    pub angle: String,
    /// The Meets segment bar: the kinds [`TierEntry::meets`] lists.
    pub constraint_kind: i32,
    /// The Meets text.
    pub constraint_text: String,
    /// The Name field.
    pub name: String,
    /// The Indices field.
    pub indices: String,
}

/// The Steps panel's Generate form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepSeries {
    /// The name prefix (`Step` makes Step1, Step2 and so on).
    pub name: String,
    /// The first rung's angle.
    pub start: String,
    /// The angle between rungs.
    pub step: String,
    /// How many rungs.
    pub count: i32,
    /// The Indices every rung shares.
    pub indices: String,
    /// The Anchor field: an exact scale value the first rung is pinned to; blank leaves the
    /// first rung on an unspecified vertex (`parse_step_series_form`).
    pub anchor: String,
    /// Whether "Keep linked" is ticked.
    pub linked: bool,
}

/// One thing the Next button can do for the learner. See the module docs.
#[derive(Clone, Debug, PartialEq)]
pub enum Perform {
    /// The New Design dialog's Empty form, filled in from `spec`, and Create. The unsaved
    /// changes question still applies; the dialog closes by itself when the design is made.
    NewDesign {
        /// The dialog's "Start From" card (`0` is Empty).
        template_index: i32,
        /// The design the form describes.
        spec: Box<FreshDesignSpec>,
    },
    /// The Tier form's Add This Tier, or an edit of a picked row (Enter on the desktop).
    Tier(TierEntry),
    /// A Facets control, row menu item or multi-selection operation.
    TierAction(TierAction),
    /// Add Concave Tier, with a complete new tier typed into the form.
    AddConcaveTier(Box<ConcaveTier>),
    /// Save Concave Tier after changing fields on the picked row.
    EditConcaveTier {
        /// The concave row to pick first.
        tier: String,
        /// Only the fields the lesson changes.
        change: ConcaveEntry,
    },
    /// Picks the row called this in the tier table.
    SelectTier(String),
    /// The Steps panel's Generate.
    Steps(StepSeries),
    /// The Steps panel's "Mirror to other block" on the tier called `tier`.
    MirrorTier {
        /// The tier to mirror.
        tier: String,
        /// The name suffix typed beside the button.
        suffix: String,
    },
    /// The Tier form's "Remove relation" on the tier called this.
    ClearRelation(String),
    /// The Tier form's Note field: the text, applied when the field is left or Enter is pressed.
    /// Blank clears it (as the field's Clear button does).
    TierNote {
        /// The tier the note belongs to.
        tier: String,
        /// The note; blank clears it.
        text: String,
    },
    /// The Tier form's Cheater Offset (deg) field, applied when the field is left or Enter is
    /// pressed. Blank clears it (as its Clear button does).
    CheaterOffset {
        /// The tier the offset belongs to.
        tier: String,
        /// The offset in degrees (a number or a sum); blank clears it.
        text: String,
    },
    /// The Stone tab: pick this material (it applies at once).
    Material(String),
    /// Design Settings' Index offset field: type this number of teeth and press Enter.
    GearIndexOffset(String),
    /// The Preform tab: type this Girdle Width and press Enter (the yield inputs apply on Enter
    /// or when the field is left).
    Yield {
        /// The girdle width in millimeters.
        girdle_diameter_mm: f64,
    },
    /// The Solid viewport's view mode pill (0 Solid, 1 Path, 2 Solid+Path, 3 Diagram, 4 Ray,
    /// 5 Solid+Ray).
    ViewMode(i32),
    /// Opens the inspector tab.
    InspectorTab(InspectorTab),
    /// Picks a view at the top of the Optimize tab (Search, Tune or Paths), opening the tab
    /// when needed. The desktop and the browser both carry it out.
    OptimizeView(OptimizeView),
    /// Picks a view at the top of the History tab (Steps, Trials or Variants), opening the tab
    /// when needed. The desktop and the browser both carry it out.
    HistoryView(HistoryView),
    /// Pick mode of the Solid viewport on the tier called this: Pick in View is pressed and the
    /// first ringed corner of the stone is clicked, which cuts the tier to that corner. Needs a
    /// solved stone in the Solid view; the desktop and the browser both carry it out.
    PickMeetCorner(String),
    /// A command of the command palette, by its id (one of [`COMMANDS`]).
    Command(String),
    /// Several, one after the other.
    Sequence(Vec<Self>),
}

impl Perform {
    /// Opens the inspector tab at this UI model index.
    ///
    /// # Errors
    ///
    /// The index does not identify an inspector tab.
    pub fn inspector_tab(index: i32) -> Result<Self, String> {
        InspectorTab::try_from(index).map(Self::InspectorTab)
    }

    /// The palette command with this id.
    #[must_use]
    pub fn command(id: &str) -> Self {
        Self::Command(id.to_owned())
    }

    /// Presses Solve.
    #[must_use]
    pub fn solve() -> Self {
        Self::command(CMD_SOLVE)
    }

    /// Presses Undo.
    #[must_use]
    pub fn undo() -> Self {
        Self::command(CMD_UNDO)
    }

    /// Picks the row called `name`.
    #[must_use]
    pub fn select(name: &str) -> Self {
        Self::SelectTier(name.to_owned())
    }

    /// Adds a tier typed with every field.
    #[must_use]
    pub fn add_tier(
        angle: &str,
        meets_kind: i32,
        meets_text: &str,
        name: &str,
        indices: &str,
    ) -> Self {
        Self::Tier(TierEntry::add(angle, meets_kind, meets_text, name, indices))
    }

    /// Picks the row called `name` and moves it `times` places earlier (more than it can go
    /// leaves it first).
    #[must_use]
    pub fn move_up(name: &str, times: usize) -> Self {
        let mut parts = vec![Self::select(name)];
        parts.extend((0..times).map(|_| Self::command(CMD_MOVE_UP)));
        Self::Sequence(parts)
    }

    /// Picks the row called `name` and removes it, as Delete does.
    #[must_use]
    pub fn delete(name: &str) -> Self {
        Self::select(name).then(Self::command(CMD_DELETE))
    }

    /// This, then `next`.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        let mut parts = match self {
            Self::Sequence(parts) => parts,
            other => vec![other],
        };
        parts.push(next);
        Self::Sequence(parts)
    }

    /// The first thing wrong with the recipe, or `None` when a UI can carry it out.
    ///
    /// Checked for every step that has one when a guide is added to the catalogue, so a typo
    /// in a command id or a view mode fails loudly instead of leaving a Next button that does
    /// nothing.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        match self {
            Self::NewDesign { spec, .. } => (spec.gear_teeth == 0 || spec.symmetry_order == 0)
                .then(|| "a new design needs a gear and a symmetry order".to_owned()),
            Self::Tier(entry) => entry_problem(entry),
            Self::TierAction(action) => action.problem(),
            Self::AddConcaveTier(tier) => tier
                .name
                .trim()
                .is_empty()
                .then(|| "a concave tier needs a name".to_owned()),
            Self::EditConcaveTier { tier, change } => {
                if tier.trim().is_empty() {
                    Some("a concave edit needs the name of the row".to_owned())
                } else {
                    (change == &ConcaveEntry::default())
                        .then(|| "a concave edit needs a field to change".to_owned())
                }
            }
            Self::SelectTier(name)
            | Self::ClearRelation(name)
            | Self::MirrorTier { tier: name, .. }
            | Self::TierNote { tier: name, .. }
            | Self::CheaterOffset { tier: name, .. }
            | Self::PickMeetCorner(name)
            | Self::Material(name) => name
                .trim()
                .is_empty()
                .then(|| "a perform needs a non-empty name".to_owned()),
            Self::GearIndexOffset(text) => text
                .trim()
                .is_empty()
                .then(|| "an index offset needs a number of teeth".to_owned()),
            Self::Steps(series) => (series.count < 1 || series.name.trim().is_empty())
                .then(|| "a step series needs a name and at least one rung".to_owned()),
            Self::Yield { girdle_diameter_mm } => (!valid_girdle_width(*girdle_diameter_mm))
                .then(|| "a girdle width must be a positive number".to_owned()),
            Self::ViewMode(mode) => {
                (!valid_view_mode(*mode)).then(|| format!("view mode {mode} does not exist"))
            }
            Self::InspectorTab(_) | Self::OptimizeView(_) | Self::HistoryView(_) => None,
            Self::Command(id) => (!COMMANDS.contains(&id.as_str()))
                .then(|| format!("{id:?} is not a command a perform may run")),
            Self::Sequence(parts) => {
                if parts.is_empty() {
                    Some("an empty sequence does nothing".to_owned())
                } else {
                    parts.iter().find_map(Self::problem)
                }
            }
        }
    }
}

/// The first thing wrong with a tier entry.
fn entry_problem(entry: &TierEntry) -> Option<String> {
    match entry.edit.as_deref() {
        None => {
            if entry
                .angle
                .as_deref()
                .is_none_or(|angle| angle.trim().is_empty())
            {
                Some("a new tier needs an angle".to_owned())
            } else {
                None
            }
        }
        Some(name) if name.trim().is_empty() => {
            Some("an edit needs the name of the row".to_owned())
        }
        Some(_) => None,
    }
}
