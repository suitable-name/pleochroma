//! The typed registry of the tutorial lessons the test harnesses know by identity.
//!
//! It holds the guide id, the step index and the step title each scripted step was written for.
//!
//! Plain data with no window, compiled for tests and for the harness only: the tutorial video
//! harness (`tutorial_videos`, its `pure_tables` and `script_table`) and the UI harness
//! (`ui_harness`, its tutorial scenarios) are separate test targets, and both import this one
//! module instead of each keeping a copy.

/// The video harness' own data tables and the checks that tie them to the guide catalogue.
pub mod pure_tables;
#[cfg(test)]
mod pure_tables_tests;

/// Where the cursor of a tutorial video goes for each outlined control.
pub mod targets;
#[cfg(test)]
mod targets_tests;

/// The commands the video harness films, each with the way it is run.
pub mod film_command;

/// The angles a lesson starts with, read from its template.
pub mod start_angle;

pub mod reading;

/// What a step waits for, and whether a table of routes fits the lessons.
pub mod waits;
#[cfg(test)]
mod waits_tests;

#[cfg(test)]
mod tests;

use pleochroma_editor::guide::{SOLVE_STEP_TITLE, WORKED_EXAMPLE_ID, is_build_guide_id};

/// Whether the step tells the learner that it can finish by itself (auto-solve was faster).
#[must_use]
pub fn may_finish_by_itself(guide_id: &str, step_title: &str) -> bool {
    step_title == SOLVE_STEP_TITLE
        && (guide_id == WORKED_EXAMPLE_ID || is_build_guide_id(guide_id))
}

/// Every explicit script of the video harness.
///
/// Each entry is the guide id, the step index (0-based) and the step title the script was
/// written for. The video harness compares the title with the catalogue and the
/// keys with its dispatch table, so a renamed or reordered step stops the video; the UI harness
/// compares the title with the step the open guide shows before it acts on the step.
pub const SCRIPTED: &[(&str, usize, &str)] = &[
    ("welcome-tour", 1, "The library"),
    ("welcome-tour", 3, "The tier table"),
    ("welcome-tour", 5, "The picture"),
    ("welcome-tour", 7, "Help and the command palette"),
    ("tiers-edit-a-tier", 4, "Edit, Add and Undo"),
    ("tiers-tier-notes", 2, "Notes stay with their tier"),
    ("tiers-index-shorthands", 0, "Typing eight numbers is slow"),
    ("tiers-step-series", 0, "A ladder of tiers"),
    ("tiers-step-series", 3, "One Undo for the ladder"),
    ("tiers-inline-angle", 3, "Undo a run of nudges"),
    ("tiers-duplicate", 2, "Take a copy back"),
    ("tiers-mirror-to-other-block", 2, "Where the copies go"),
    ("tiers-concave-cylinder-cone", 3, "Edit what you cut"),
    ("tiers-concave-sphere-disc", 4, "What the tool line says"),
    ("library-rough-planner", 1, "Model the rough"),
    ("library-filters", 3, "Put everything back"),
    (
        "app-command-palette",
        0,
        "A search box for the page's actions",
    ),
    ("optimizing-deep-solve", 1, "Make Deep Solve usable"),
    ("optimizing-deep-solve", 4, "Read the verdict"),
    ("solving-solve", 4, "Read the result"),
    ("solving-solve", 5, "Put auto-solve back"),
    ("viewing-diagram", 5, "Back to all three"),
    (
        "viewing-live-render",
        1,
        "Turn the stone and move the light",
    ),
    ("app-command-palette", 1, "Run a command"),
    ("app-command-palette", 2, "Dim rows explain themselves"),
    ("app-help-viewer", 1, "Open the manual"),
    ("app-help-viewer", 3, "Search the manual"),
    ("app-help-viewer", 2, "Help for this screen"),
    ("output-cutting-mode", 2, "Index ticks and changed steps"),
    ("app-keyboard-shortcuts", 1, "Switch the view with a key"),
    ("app-keyboard-shortcuts", 2, "And back"),
    ("app-keyboard-shortcuts", 3, "Fold the side panel"),
    ("app-keyboard-shortcuts", 4, "Every key in one list"),
    (
        "new-design-walkthrough",
        8,
        "Yield and carat weight (optional)",
    ),
    ("optimizing-optimize", 2, "Choose what to favor"),
    ("optimizing-optimize", 3, "Look at what may change"),
    ("optimizing-optimize", 4, "Run a short search"),
    ("optimizing-optimize", 5, "Read and pick a candidate"),
    ("optimizing-optimize", 6, "Apply a candidate"),
    ("optimizing-optimize", 7, "Check the result"),
    ("optimizing-retarget-optimize", 1, "Shift or Optimize"),
    ("optimizing-retarget-optimize", 2, "Search and apply"),
    ("optimizing-retarget-optimize", 3, "Undo the retarget"),
    ("optimizing-retarget-optimize", 4, "Reading the results"),
    ("optimizing-retarget-shift", 1, "How Shift works"),
    ("optimizing-retarget-shift", 2, "Retarget to quartz"),
    ("optimizing-retarget-shift", 3, "Undo the retarget"),
    ("optimizing-retarget-shift", 4, "When a change is Not valid"),
    ("optimizing-sweep", 0, "What a sweep tells you"),
    ("optimizing-sweep", 1, "Run a sweep and use an angle"),
    ("optimizing-sweep", 2, "Undo it"),
    (
        "optimizing-sweep",
        3,
        "The chart, the tilt option and the CSV",
    ),
    ("output-open", 1, "Open it"),
    ("solving-history", 1, "Change the crown"),
    ("solving-history", 2, "Change the pavilion"),
    ("solving-history", 3, "Go back one step"),
    ("solving-history", 4, "Go back to Start"),
    ("solving-history", 5, "Go forward again"),
    ("solving-history", 6, "Undo from where you stand"),
    ("solving-history", 7, "A new change drops the undone steps"),
    ("solving-preform", 2, "Make the rough wider"),
    ("solving-status", 1, "Read the status strip"),
    ("solving-raw-text", 0, "Set a Baseline"),
    ("solving-raw-text", 1, "Edit the instructions as text"),
    ("solving-raw-text", 2, "Undo the text edit"),
    (
        "solving-raw-text",
        3,
        "The saved file and what the text leaves out",
    ),
    ("solving-snapshot-compare", 1, "Change the crown"),
    ("solving-snapshot-compare", 4, "Read the compare window"),
    ("viewing-color-pattern", 1, "Make a material with a color"),
    ("viewing-color-pattern", 2, "Add the Watermelon pattern"),
    (
        "optimizing-sweep-two-tiers",
        1,
        "Run a two-tier sweep and use a pair",
    ),
    ("optimizing-sweep-two-tiers", 2, "Undo it"),
    ("solving-trials", 0, "Keep a trial"),
    ("solving-trials", 1, "Change the crown"),
    ("solving-trials", 2, "Keep a second trial"),
    ("solving-trials", 3, "Open the Trials view"),
    ("solving-trials", 4, "Restore the first trial"),
    ("solving-trials", 5, "Make a trial the Baseline"),
    ("optimizing-tune-by-hand", 0, "Open the Tune view"),
    ("optimizing-tune-by-hand", 1, "Nudge the pavilion"),
    ("optimizing-tune-by-hand", 2, "Accept the pavilion"),
    ("optimizing-tune-by-hand", 3, "Go on to the crown"),
    ("optimizing-tune-by-hand", 4, "Accept the crown"),
    ("optimizing-tune-by-hand", 5, "What else Tune shows"),
    ("solving-variants", 0, "Open the Variants view"),
    ("solving-variants", 1, "Save the first variant"),
    ("solving-variants", 2, "Change the crown"),
    ("solving-variants", 3, "Save a second variant"),
    ("solving-variants", 4, "Go back to the first variant"),
    ("solving-variants", 5, "Undo the open"),
    ("solving-variants", 6, "Compare two designs"),
    ("solving-variants", 7, "Tidy up"),
    ("solving-verdict-fixes", 3, "Add a table with a Fix"),
    (
        "solving-verdict-fixes",
        4,
        "Type an index between two teeth",
    ),
    ("solving-verdict-fixes", 5, "Snap it to the teeth"),
    ("solving-verdict-fixes", 6, "The other three Fix buttons"),
    ("solving-yield-carat", 2, "Give the stone a size"),
    ("tiers-adopt-imported-meets", 0, "Open an imported design"),
    ("tiers-adopt-imported-meets", 1, "Adopt one tier"),
    ("tiers-adopt-imported-meets", 2, "Adopt the rest at once"),
    ("tiers-add-a-tier", 1, "Add the girdle"),
    ("tiers-index-shorthands", 1, "Count with start:step:stop"),
    ("tiers-arithmetic", 1, "Calculate a scale value"),
    ("tiers-arithmetic", 2, "Calculate a facet position"),
    ("tiers-arithmetic", 3, "Where arithmetic works"),
    ("tiers-duplicate", 1, "Change the copy"),
    ("tiers-facet-chips", 0, "Add a facet"),
    ("tiers-facet-chips", 1, "Remove a facet"),
    ("tiers-facet-chips", 2, "Detach one facet"),
    ("tiers-facet-chips", 3, "Remove only that facet"),
    ("tiers-facet-chips", 4, "Rotate the tier"),
    ("tiers-facet-chips", 5, "Mirror the tier"),
    ("tiers-inline-angle", 0, "Edit an angle in the table"),
    ("tiers-inline-angle", 1, "Nudge with the keys"),
    ("tiers-inline-angle", 2, "Nudge with the mouse wheel"),
    ("tiers-move", 2, "Why the order matters"),
    ("tiers-linked-series", 1, "Move the first rung"),
    ("tiers-linked-series", 3, "Relations you write yourself"),
    ("tiers-multi-select", 1, "Offset them together"),
    ("tiers-multi-select", 2, "Delete them together"),
    ("tiers-pin-to-mast", 1, "Pin the solved depth"),
    ("tiers-pin-to-mast", 2, "Pin and Adopt"),
    ("tiers-quick-add", 0, "Quick add a girdle"),
    ("tiers-quick-add", 1, "Quick add a table"),
    ("tiers-quick-add", 2, "Quick add a culet"),
    ("tiers-quick-add", 3, "Make them yours"),
    ("tiers-relations", 2, "Move the driver"),
    ("tiers-step-series", 2, "Edit one rung"),
    ("viewing-diagram", 3, "Drag a handle on the diagram"),
    ("viewing-drag-handles", 0, "Select a tier"),
    ("viewing-drag-handles", 1, "Drag the angle handle"),
    ("viewing-drag-handles", 2, "One drag, one undo"),
    ("viewing-drag-handles", 3, "Drag the depth handle"),
    (
        "viewing-drag-handles",
        4,
        "Turn the tier with the index handle",
    ),
    ("viewing-drag-handles", 5, "Switch snapping off"),
    ("viewing-drag-handles", 6, "Switch snapping back on"),
    ("viewing-drag-handles", 7, "Cancel a drag"),
    ("viewing-slice", 0, "Switch Slice on"),
    ("viewing-slice", 1, "Draw a line"),
    ("viewing-slice", 2, "Cut it in"),
    ("viewing-slice", 3, "Flip the side"),
    ("viewing-slice", 4, "Symmetric or single"),
    ("viewing-slice", 5, "Keep the facet"),
    ("viewing-slice", 6, "Undo the new tier"),
    ("viewing-slice", 7, "Done"),
    ("viewing-solid-picking", 1, "Hover over a facet"),
    ("viewing-solid-picking", 4, "Click a different tier"),
    ("viewing-solid-picking", 5, "Pick from the list instead"),
    ("viewing-live-render", 5, "Back to the Tiers tab"),
    ("viewing-custom-material", 2, "Use it on the design"),
    ("output-cutting-sheet", 2, "Open and print"),
    ("output-render-jobs", 1, "Open the export dialog"),
    ("output-render-jobs", 2, "Add it to the queue"),
    ("output-render-jobs", 3, "Open the Render Jobs window"),
    ("output-render-jobs-queue", 0, "Queue a picture"),
    ("output-render-jobs-queue", 1, "Open the Render Jobs window"),
    ("output-render-jobs-queue", 2, "Start the queue"),
    ("output-render-jobs-queue", 3, "Pause the queue"),
    ("output-render-jobs-queue", 4, "Resume the job"),
    ("output-render-jobs-queue", 6, "Export a script"),
];

/// Guides whose every step is routed by one script module instead of the dispatch table.
///
/// Each entry is the guide id and the title of each step, in order. A step is known by its index AND its title,
/// so a step that was added, removed, reordered or retitled fails the video
/// harness's `check_guide` even when the count of steps is unchanged.
pub const MODULE_SCRIPTED: &[(&str, &[&str])] = &[
    (
        "viewing-optical-diagnostics",
        &[
            "Look at it in Path-Traced",
            "Switch the diagnostics on",
            "Choose what it shows",
            "Turn the stone and look again",
            "Export with the legend",
        ],
    ),
    // The Explore Paths lesson (`paths_routes.rs`).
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
    // The Rough Planner in-depth lessons (`planner_routes.rs`).
    (
        "library-planner-model-rough",
        &[
            "Open the Planner",
            "Choose a Shape",
            "Look from Every Side",
            "Cut in the Picture",
            "Take the Cut Back",
            "Roughs from a Scan",
        ],
    ),
    (
        "library-planner-results",
        &[
            "Plan a Layout",
            "Pick a Layout",
            "Pick a Design",
            "Open the Cut Plan",
            "Read the Numbers",
            "Find the Designs in the Library",
        ],
    ),
    (
        "library-planner-saved-plans",
        &[
            "Plan a Layout",
            "Star and Save",
            "Open It Again",
            "Share a Plan as a File",
            "Read the Status Chips",
        ],
    ),
    (
        "library-planner-open-in-editor",
        &[
            "Plan a Layout",
            "Open a Stone in the Editor",
            "Find the Planned Piece",
            "What Arrived",
        ],
    ),
    // The Crystal Axis lessons (`crystal_axis_routes.rs`).
    (
        "materials-orient-sapphire",
        &[
            "One special direction",
            "Choose Sapphire",
            "Look at it in Path-Traced",
            "Show the Crystal Axis",
            "Set the axis for this stone",
            "Look through the table",
            "Read the Doubling",
        ],
    ),
    (
        "materials-tourmaline-axis-in-table",
        &[
            "Where the axis lies decides the color",
            "Choose Tourmaline",
            "Look at it in Path-Traced",
            "Lay the axis in the table plane",
            "Set Azimuth to 90 degrees",
            "Turn it along the width",
            "Compare the two",
        ],
    ),
    (
        "materials-best-blue-tanzanite",
        &[
            "Three directions, three colors",
            "Choose Tanzanite",
            "Look at it in Path-Traced",
            "Set the Second Axis",
            "Choose Best Blue Face-Up",
            "Choose Violet Face-Up",
            "Why the Second Axis matters",
        ],
    ),
    (
        "materials-set-crystal-axis",
        &[
            "Turn the axis with your hand",
            "Choose Sapphire",
            "Show the Crystal Axis",
            "Drag the handle",
            "Escape puts it back",
            "Undo the turn",
            "Back to the material's axis",
        ],
    ),
    (
        "planning-override-orientation",
        &[
            "Orient stones to the crystal axis",
            "Give the rough an axis",
            "Find the direction",
            "Read the rule line",
            "Plan the rough",
            "Override one stone",
            "Lock the stone and plan again",
            "Open it in the editor",
        ],
    ),
    // The render-effects lessons (`render_effect_routes.rs`).
    (
        "materials-polish-quality",
        &[
            "Two kinds of softness",
            "Look at it in Path-Traced",
            "Polish the crown",
            "Make it rougher",
            "Add haze inside",
            "Back to a perfect polish",
        ],
    ),
    (
        "materials-scratch-direction",
        &[
            "Scratches have a direction",
            "Look at it in Path-Traced",
            "Polish the pavilion",
            "Show Surface Finish",
            "Set the Faceting Machine",
            "Fix one direction",
            "Ground facets have no direction",
        ],
    ),
    (
        "materials-silk-sapphire",
        &[
            "Silk is a set of needles",
            "Choose Sapphire",
            "Look at it in Path-Traced",
            "Set the axis for this stone",
            "Choose a silk preset",
            "Turn the silk",
            "A Cat's-Eye needs a Second Axis",
            "Facets and cabochons",
        ],
    ),
    (
        "materials-opal-play-of-color",
        &[
            "Patches of flashing color",
            "Choose Precious Opal (White)",
            "Look at it in Path-Traced",
            "The flashes are on",
            "Choose Pinfire",
            "Move the color range",
            "Draw the patches again",
            "Try a black opal",
        ],
    ),
    (
        "materials-labradorite-schiller",
        &[
            "A flash from one direction",
            "Choose Labradorite",
            "Look at it in Path-Traced",
            "The Schiller is on",
            "Change the coverage",
            "Turn the stone",
        ],
    ),
    (
        "materials-axis-curves",
        &[
            "Two rays, two curves",
            "Give the extraordinary ray a curve",
            "Use it on the design",
            "More in the Material Editor",
        ],
    ),
    // The color variant lessons (`color_variant_routes.rs`).
    (
        "materials-color-variants",
        &[
            "What a color variant is",
            "Choose Sapphire",
            "Pick a built-in variant",
            "Look at it in Path-Traced",
            "Set the Along color yourself",
            "Save it as a variant",
            "Find it in Color Variants",
        ],
    ),
    (
        "materials-zone-colors-from-variants",
        &[
            "A zone color from a variant",
            "Choose Tourmaline",
            "Open the Color Pattern window",
            "Start from the Watermelon template",
            "Take the zone colors from variants",
            "Look at it in Path-Traced",
            "Color tiles, From variant and typical zoning",
        ],
    ),
];

/// The title the registry holds for step `index` of guide `id`, whether the step is scripted
/// singly ([`SCRIPTED`]) or through its guide's script module ([`MODULE_SCRIPTED`]).
#[must_use]
pub fn registered_step_title(id: &str, index: usize) -> Option<&'static str> {
    SCRIPTED
        .iter()
        .find(|(guide, at, _)| *guide == id && *at == index)
        .map(|(_, _, title)| *title)
        .or_else(|| {
            MODULE_SCRIPTED
                .iter()
                .find(|(guide, _)| *guide == id)
                .and_then(|(_, titles)| titles.get(index).copied())
        })
}

/// Every guide id the registry names, each once, in order of first appearance.
#[must_use]
pub fn registered_lesson_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = Vec::new();
    let all = SCRIPTED
        .iter()
        .map(|(id, _, _)| *id)
        .chain(MODULE_SCRIPTED.iter().map(|(id, _)| *id));
    for id in all {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}
