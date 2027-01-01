//! The solving, checking, optimizing and comparing tutorials: one guided lesson for each function
//! that solves a design, judges it, improves it or compares it with another.
//!
//! - `solve`: Solve, auto-solve, reading the solver status (and Cancel), the overall verdict
//!   and its Fix buttons, the Preform tab's proportions, and the yield and carat weight.
//! - `optimize`: Deep Solve, the Optimize tab, Retarget for a new material (Shift and Optimize)
//!   and the angle sweep.
//! - `compare`: the History panel and jumping, variants, Baseline and Compare, and Edit as Text
//!   with its comparison.
//! - `tuning`: the two-tier sweep, Keep as Trial and the Trials view, and Tune by hand.
//! - `paths`: Design Paths, from "Look at This Design" to applying a path.
//!
//! Every lesson starts from a design it can rely on (a teaching template with fixed tier names,
//! or the open design), judges each step from the design as it is now (a tier, the material, the
//! preform, the girdle size, the inspector tab, the solve verdict), and waits for a UI event only
//! for what leaves no trace in the design (the Solve button, a result list, a Baseline set). The
//! guide panel stays on screen beside an open dialog, and only a window that is too narrow for
//! both keeps it under the dialog. So a step that sends the learner into one says what the dialog
//! needs and waits for its outcome in the design (a retarget applied, a sweep angle used, text
//! applied) or for one event; the next step is read once the dialog closes.
//!
//! Template designs start without a material, so a lesson whose figures need one begins with a
//! "choose the material" step. Lessons that must not be hurried along by auto-solve switch it off
//! first, and a reading step at the end puts it back.
//!
//! The tests in `solving_tests` play every lesson in a real `EditorSession`: each step's goal is
//! false before the learner's action and true after it, and the premises a lesson states about
//! the design (a girdle with no anchor does not solve, a Fix can be planned) are asserted too.

mod compare;
mod optimize;
mod paths;
mod solve;
mod tuning;

use super::solving_events as events;
use crate::guide::{Goal, GoalContext, Group, Guide, tier_position};
use pleochroma_cut_core::{ConstraintTier, Design};

/// Template index of the Standard Round Brilliant (card 1 of the New Design dialog): eight
/// tiers, a table, star and break rings, mains and a culet.
const STANDARD: usize = 1;

/// Template index of the Rich Teaching Design (card 5): a table, a crown main ring, a girdle
/// and a pavilion main ring, every depth pinned.
const RICH: usize = 5;

/// The crown main angle of the Rich Teaching Design.
const RICH_CROWN: f64 = 34.5;

/// The pavilion main angle of the Rich Teaching Design.
const RICH_PAVILION: f64 = -40.0;

/// How close an angle must be to a wanted one to count (the tier goals' own tolerance).
const ANGLE_TOLERANCE: f64 = 0.05;

/// Solve, the auto-solve list and Undo: a lesson step that only presses Solve or reads.
const SOLVE: &[Group] = &[Group::Solve, Group::History];

/// The tier form, the tier table and Undo: a step that edits tiers.
const EDIT: &[Group] = &[Group::TierForm, Group::TierTable, Group::History];

/// [`EDIT`] with Solve and its auto-solve list: a step that edits a tier and then solves.
const EDIT_SOLVE: &[Group] = &[
    Group::TierForm,
    Group::TierTable,
    Group::Solve,
    Group::History,
];

/// [`EDIT`] with the Advanced controls, which the Simple interface hides (the Meets kinds).
const EDIT_ADVANCED: &[Group] = &[
    Group::TierForm,
    Group::TierTable,
    Group::Advanced,
    Group::History,
];

/// [`EDIT_ADVANCED`] with Solve: a step that edits the Meets setting and then solves.
const EDIT_ADVANCED_SOLVE: &[Group] = &[
    Group::TierForm,
    Group::TierTable,
    Group::Advanced,
    Group::Solve,
    Group::History,
];

/// The tier table, Solve and Undo: the verdict's Fix buttons need the tier table unlocked.
const FIX: &[Group] = &[Group::TierTable, Group::Solve, Group::History];

/// The Stone tab (the material; the `DesignSettings` group gates it), Solve and Undo.
const SETTINGS: &[Group] = &[Group::DesignSettings, Group::Solve, Group::History];

/// The Preform tab, Solve and Undo.
const PREFORM: &[Group] = &[Group::PreformTab, Group::Solve, Group::History];

/// [`PREFORM`] with the Advanced controls: the Eff. RI line, SG, Specific Gravity Used and
/// Girdle offset.
const PREFORM_ADVANCED: &[Group] = &[
    Group::PreformTab,
    Group::Advanced,
    Group::Solve,
    Group::History,
];

/// The advanced tools (Deep Solve, Optimize, Retarget, Baseline, Compare, Edit as Text, Angle
/// Sweep), Solve and Undo.
const TOOLS: &[Group] = &[Group::Advanced, Group::Solve, Group::History];

/// Open a design or type its printed proportions, then Adopt a tier: the file commands, the
/// library, the Design sheet, the tier table's menus and the Advanced controls.
const DEEP_SOLVE_SETUP: &[Group] = &[
    Group::FileOps,
    Group::ViewTabs,
    Group::DesignSettings,
    Group::TierTable,
    Group::Advanced,
    Group::Solve,
    Group::History,
];

/// [`TOOLS`] with the tier form, for a step that changes a tier between two tool uses.
const TOOLS_EDIT: &[Group] = &[
    Group::Advanced,
    Group::TierForm,
    Group::TierTable,
    Group::Solve,
    Group::History,
];

/// Only Undo, Redo and the History tab: a step that goes through the history.
const HISTORY: &[Group] = &[Group::History];

/// [`HISTORY`] with the Advanced controls: the Steps / Trials / Variants buttons of the History
/// tab.
const HISTORY_ADVANCED: &[Group] = &[Group::Advanced, Group::History];

/// [`HISTORY`] with the tier form: a step that edits a tier and then looks at the history.
const HISTORY_EDIT: &[Group] = &[Group::TierForm, Group::TierTable, Group::History];

/// Every solving tutorial, in the order the browser lists them.
#[must_use]
pub fn guides() -> Vec<Guide> {
    let mut guides = Vec::new();
    guides.extend(solve::guides());
    guides.extend(optimize::guides());
    guides.extend(compare::guides());
    guides.extend(tuning::guides());
    guides.extend(paths::guides());
    guides
}

/// A goal that waits for the UI event `name`.
fn event(name: &str) -> Goal {
    Goal::Event(name.to_owned())
}

/// A goal met by pressing Solve (the event) when the stone then closes (the verdict).
fn solved_by_button() -> Goal {
    Goal::All(vec![event(events::SOLVE_REQUESTED), Goal::SolvedClosed])
}

/// A goal that holds when `test` does. `label` says in a few words what it looks for.
const fn check(label: &'static str, test: fn(&GoalContext<'_>) -> bool) -> Goal {
    Goal::Check { label, test }
}

/// The tier called `name` (case and surrounding spaces do not matter).
fn tier_called<'a>(design: &'a Design, name: &str) -> Option<&'a ConstraintTier> {
    tier_position(design, name).and_then(|at| design.tiers.get(at))
}

/// Whether the tier called `name` is at `wanted` degrees.
fn tier_at(design: &Design, name: &str, wanted: f64) -> bool {
    tier_called(design, name).is_some_and(|tier| (tier.angle_deg - wanted).abs() <= ANGLE_TOLERANCE)
}

/// Whether the Rich Teaching Design's crown and pavilion mains are as the template made them.
fn rich_at_start(ctx: &GoalContext<'_>) -> bool {
    tier_at(ctx.design, "Crown Main", RICH_CROWN)
        && tier_at(ctx.design, "Pavilion Main", RICH_PAVILION)
}
