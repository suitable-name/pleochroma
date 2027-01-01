//! Checks across all solving lessons: the registration order against the browser's listing, the
//! step titles of every lesson, and the catalogue events the lessons report and wait for.

use super::{all_guides, events};
use crate::guide::{EVENTS, GuideCategory, static_guides};

/// Every solving tutorial, in the order the browser lists them. A new lesson must be added here
/// and given a walk in the submodule of its file.
const IDS: [&str; 20] = [
    "solving-solve",
    "solving-auto-solve",
    "solving-status",
    "solving-verdict",
    "solving-verdict-fixes",
    "solving-preform",
    "solving-yield-carat",
    "optimizing-deep-solve",
    "optimizing-optimize",
    "optimizing-retarget-shift",
    "optimizing-retarget-optimize",
    "optimizing-sweep",
    "solving-history",
    "solving-variants",
    "solving-snapshot-compare",
    "solving-raw-text",
    "optimizing-sweep-two-tiers",
    "solving-trials",
    "optimizing-tune-by-hand",
    "optimizing-explore-paths",
];

/// How many of [`IDS`] are listed under Solving. The later lessons fall under Improving a Design,
/// except those from `HISTORY_START` to `TUNING_START`, which fall under History.
const SOLVING_COUNT: usize = 7;

/// The position in [`IDS`] where the History, variants and comparing lessons start.
const HISTORY_START: usize = 12;

/// The position in [`IDS`] where the lessons under Improving a Design again start: the two-tier
/// sweep, trials, tuning and Design Paths, registered after the comparing lessons.
const TUNING_START: usize = 16;

#[test]
fn the_solving_tutorials_are_registered_in_order() {
    let guides = all_guides();
    let ids: Vec<&str> = guides.iter().map(|guide| guide.id.as_str()).collect();
    assert_eq!(ids, IDS, "the lessons, in browser order");
    for (position, guide) in guides.iter().enumerate() {
        let wanted = if position < SOLVING_COUNT {
            GuideCategory::Solving
        } else if (HISTORY_START..TUNING_START).contains(&position) {
            GuideCategory::History
        } else {
            GuideCategory::Optimizing
        };
        assert_eq!(
            guide.category, wanted,
            "{} is listed under the wrong heading",
            guide.id
        );
        assert_eq!(guide.problem(), None, "{}", guide.id);
        assert!(!guide.steps.is_empty(), "{} has no steps", guide.id);
    }
    let catalogue = static_guides();
    for id in IDS {
        assert_eq!(
            catalogue.iter().filter(|guide| guide.id == id).count(),
            1,
            "{id} is in the catalog exactly once"
        );
    }
}

/// Each solving lesson with its step titles in order, as the browser lists them.
const STEP_TITLES: [(&str, &[&str]); 20] = [
    (
        "solving-solve",
        &[
            "What Solve does",
            "Turn auto-solve off",
            "Edit the design",
            "Press Solve",
            "Read the result",
            "Put auto-solve back",
        ],
    ),
    (
        "solving-auto-solve",
        &[
            "What auto-solve does",
            "Choose Off",
            "Edit while it is off",
            "Choose 300 ms",
            "Edit and watch it solve itself",
            "When auto-solve gives up",
        ],
    ),
    (
        "solving-status",
        &[
            "Solve a sound design",
            "Read the status strip",
            "Take away the girdle's anchor",
            "Solve the broken design",
            "Fix it and solve again",
            "Cancel, chips and warnings",
        ],
    ),
    (
        "solving-verdict",
        &[
            "Solve the design",
            "Find the verdict badge",
            "Open the reasons",
            "Read the reasons",
            "Make the verdict worse",
            "Look again",
            "Where the limits come from",
        ],
    ),
    (
        "solving-verdict-fixes",
        &[
            "Solve the design",
            "Take the table away",
            "Solve again",
            "Add a table with a Fix",
            "Type an index between two teeth",
            "Snap it to the teeth",
            "The other three Fix buttons",
        ],
    ),
    (
        "solving-preform",
        &[
            "Open the Preform tab",
            "Read the proportions",
            "Make the rough wider",
            "Solve and read again",
            "Block, Cylinder and the Simple interface",
        ],
    ),
    (
        "solving-yield-carat",
        &[
            "Choose the material",
            "Open the Preform tab",
            "Give the stone a size",
            "Solve and read the yield",
            "Where yield is used",
        ],
    ),
    (
        "optimizing-deep-solve",
        &[
            "What Deep Solve checks",
            "Make Deep Solve usable",
            "Run Deep Solve",
            "Wait for the verdict",
            "Read the verdict",
        ],
    ),
    (
        "optimizing-optimize",
        &[
            "Choose the material",
            "Open the Optimize tab",
            "Choose what to favor",
            "Look at what may change",
            "Run a short search",
            "Read and pick a candidate",
            "Apply a candidate",
            "Check the result",
        ],
    ),
    (
        "optimizing-retarget-shift",
        &[
            "Choose the material",
            "How Shift works",
            "Retarget to quartz",
            "Undo the retarget",
            "When a change is Not valid",
        ],
    ),
    (
        "optimizing-retarget-optimize",
        &[
            "Choose the material",
            "Shift or Optimize",
            "Search and apply",
            "Undo the retarget",
            "Reading the results",
        ],
    ),
    (
        "optimizing-sweep",
        &[
            "What a sweep tells you",
            "Run a sweep and use an angle",
            "Undo it",
            "The chart, the tilt option and the CSV",
        ],
    ),
    (
        "solving-history",
        &[
            "Open the History tab",
            "Change the crown",
            "Change the pavilion",
            "Go back one step",
            "Go back to Start",
            "Go forward again",
            "Undo from where you stand",
            "A new change drops the undone steps",
        ],
    ),
    (
        "solving-variants",
        &[
            "Open the Variants view",
            "Save the first variant",
            "Change the crown",
            "Save a second variant",
            "Go back to the first variant",
            "Undo the open",
            "Compare two designs",
            "Tidy up",
        ],
    ),
    (
        "solving-snapshot-compare",
        &[
            "Set a Baseline",
            "Change the crown",
            "Compare to the Baseline",
            "See both stones",
            "Read the compare window",
        ],
    ),
    (
        "solving-raw-text",
        &[
            "Set a Baseline",
            "Edit the instructions as text",
            "Undo the text edit",
            "The saved file and what the text leaves out",
        ],
    ),
    (
        "optimizing-sweep-two-tiers",
        &[
            "Why two tiers",
            "Run a two-tier sweep and use a pair",
            "Undo it",
            "The map, the plateau and the CSV",
        ],
    ),
    (
        "solving-trials",
        &[
            "Keep a trial",
            "Change the crown",
            "Keep a second trial",
            "Open the Trials view",
            "Restore the first trial",
            "Make a trial the Baseline",
            "Where else trials come from",
        ],
    ),
    (
        "optimizing-tune-by-hand",
        &[
            "Open the Tune view",
            "Nudge the pavilion",
            "Accept the pavilion",
            "Go on to the crown",
            "Accept the crown",
            "What else Tune shows",
        ],
    ),
    (
        "optimizing-explore-paths",
        &[
            "A stone with a flat center",
            "Let the app say what it sees",
            "Let the app look for other ways forward",
            "Look at a path on the stone",
            "Read what it costs",
            "Apply it, or leave it",
        ],
    ),
];

/// Every solving lesson keeps its steps, and each step its title, in order.
#[test]
fn the_solving_lessons_keep_their_steps() {
    let guides = all_guides();
    assert_eq!(
        guides.len(),
        STEP_TITLES.len(),
        "one entry for each solving lesson"
    );
    for (guide, (id, titles)) in guides.iter().zip(STEP_TITLES.iter()) {
        assert_eq!(guide.id, *id);
        let actual: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(actual.as_slice(), *titles, "{}", guide.id);
    }
}

#[test]
fn the_catalogue_knows_every_event_the_lessons_report_and_wait_for() {
    for name in events::ALL {
        assert!(
            EVENTS.contains(name),
            "{name} is missing from catalog::EVENTS"
        );
    }
    let waited_for: Vec<String> = all_guides()
        .iter()
        .flat_map(|guide| guide.steps.iter())
        .flat_map(|step| step.goal.events().into_iter().map(str::to_owned))
        .collect();
    for name in &waited_for {
        assert!(
            events::ALL.contains(&name.as_str()),
            "a lesson waits for {name}, which solving_events does not list"
        );
    }
    for name in events::ALL {
        assert!(
            waited_for.iter().any(|waited| waited == name),
            "no lesson waits for {name}: drop it or use it"
        );
    }
}
