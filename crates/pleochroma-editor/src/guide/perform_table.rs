//! The recipes `perform` cannot derive from a step's goal, listed by guide id and step title.
//!
//! A goal like "Material is Diamond" says all there is to do; a goal like "tier G1 meets an exact
//! scale value" does not say which value, and a `Check` goal is only a test. Those steps name
//! their recipe here, written from the step's action text: the values the learner is told to
//! type. A step listed as [`Action::SkipOnly`] cannot be done for the learner (a drag, a tick
//! box, an operating-system dialog), so it keeps its Skip step button even where its goal
//! implies a recipe. An unlisted step gets the recipe its goal implies, if any.
//!
//! A test fails when an entry names a step that does not exist, so a renamed step cannot
//! silently lose its recipe.

mod tiers;

#[cfg(test)]
pub(super) use tiers::groove;

use super::{Perform, TierEntry, WORKED_EXAMPLE_ID, lesson_start_spec};

/// The eight main ring positions on a 96-tooth, 8-fold gear, as the Indices field shows them.
pub const MAIN_RING: &str = "0, 12, 24, 36, 48, 60, 72, 84";

/// What a listed step does.
#[derive(Clone, Debug)]
pub(super) enum Action {
    /// Next performs this.
    Do(Perform),
    /// The step has no automatic action.
    SkipOnly,
}

/// One listed step.
#[derive(Clone, Debug)]
pub(super) struct TableEntry {
    /// The guide's id.
    pub guide: &'static str,
    /// The step's title.
    pub step: &'static str,
    /// What Next does there.
    pub action: Action,
}

/// A step Next performs.
pub(super) const fn recipe(
    guide: &'static str,
    step: &'static str,
    perform: Perform,
) -> TableEntry {
    TableEntry {
        guide,
        step,
        action: Action::Do(perform),
    }
}

/// A step Next cannot perform.
pub(super) const fn skip(guide: &'static str, step: &'static str) -> TableEntry {
    TableEntry {
        guide,
        step,
        action: Action::SkipOnly,
    }
}

/// Every listed step: the worked example's, then the solving lessons', then the tiers tutorials'.
pub(super) fn entries() -> Vec<TableEntry> {
    let mut entries = worked_example();
    entries.extend(solving());
    entries.extend(viewing());
    entries.extend(tiers::entries());
    entries
}

/// Recipes for the solving lessons' steps whose goal is a `Check`, which states no values.
fn solving() -> Vec<TableEntry> {
    vec![
        recipe(
            "solving-status",
            "Fix it and solve again",
            Perform::Tier(TierEntry::of("Girdle").meets(2, "1")).then(Perform::solve()),
        ),
        recipe(
            "solving-verdict-fixes",
            "Take the table away",
            Perform::delete("Table"),
        ),
        recipe(
            "solving-yield-carat",
            "Give the stone a size",
            Perform::Yield {
                girdle_diameter_mm: 8.0,
            },
        ),
        recipe(
            "solving-history",
            "Change the pavilion",
            Perform::Tier(TierEntry::of("Pavilion Main").angle("41")),
        ),
        recipe("solving-history", "Go back one step", Perform::undo()),
        recipe("solving-history", "Go back to Start", Perform::undo()),
        recipe(
            "solving-history",
            "Undo from where you stand",
            Perform::undo(),
        ),
        recipe("solving-raw-text", "Undo the text edit", Perform::undo()),
        // The recipe the event implies sets the design on screen, not the trial.
        skip("solving-trials", "Make a trial the Baseline"),
        recipe(
            "optimizing-retarget-shift",
            "Undo the retarget",
            Perform::undo(),
        ),
        recipe(
            "optimizing-retarget-optimize",
            "Undo the retarget",
            Perform::undo(),
        ),
        recipe("optimizing-sweep", "Undo it", Perform::undo()),
        recipe("optimizing-sweep-two-tiers", "Undo it", Perform::undo()),
    ]
}

/// The viewing lessons' steps whose goal is a `Check`.
fn viewing() -> Vec<TableEntry> {
    vec![
        recipe(
            "viewing-drag-handles",
            "One drag, one undo",
            Perform::undo(),
        ),
        recipe("viewing-slice", "Undo the new tier", Perform::undo()),
    ]
}

/// The worked example: the values its steps tell the learner to type.
fn worked_example() -> Vec<TableEntry> {
    let id = WORKED_EXAMPLE_ID;
    vec![
        recipe(
            id,
            "Start a new design",
            Perform::NewDesign {
                template_index: 0,
                spec: Box::new(lesson_start_spec(0)),
            },
        ),
        recipe(
            id,
            "Add the girdle first",
            Perform::add_tier("90.0", 2, "1.0", "G1", MAIN_RING),
        ),
        recipe(
            id,
            "Add the pavilion main facets",
            Perform::add_tier("40.0", 2, "0.56", "P1", MAIN_RING),
        ),
        recipe(
            id,
            "Add the crown main facets",
            Perform::add_tier("34.5", 2, "0.70", "C1", MAIN_RING),
        ),
        recipe(
            id,
            "Add the table",
            Perform::add_tier("0.0", 2, "0.46", "T", ""),
        ),
        // The learner chooses the girdle width for their own stone.
        skip(id, "Yield and carat weight (optional)"),
    ]
}
