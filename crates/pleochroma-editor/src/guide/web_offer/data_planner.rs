//! Web wording for the Rough Planner lessons: the planner is a screen of the page, the library
//! opens over it, plans are kept in this browser and leave it as downloads, the model lesson
//! calls a window a screen and names the top of the screen, the saved-plans lesson describes
//! the browser's download in place of the Save dialog, the open-in-editor lesson names the
//! editor and the library's Open Design button instead of Load Selected and the remote library,
//! and the orientation lesson leaves out From Color Zones and says the editor shows the design.
//!
//! Every `from` text and `find` fragment below is word for word from the catalogue's lesson; a
//! test applies the overlay to the catalogue and fails when one no longer matches.

use super::overlay::{GuideOverlay, StepOverlay};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        rough_planner(),
        model_rough(),
        results(),
        saved_plans(),
        open_in_editor(),
        override_orientation(),
    ]
}

/// The Rough Planner lesson on the browser: the planner is a screen of the page, the design
/// library opens over it, and Close hides the planner until the tab is reloaded or closed.
fn rough_planner() -> GuideOverlay {
    GuideOverlay::new("library-rough-planner").step(
        StepOverlay::of("Open the Rough Planner")
            .line(
                "The planner is a window of its own, so you can keep working in the library beside it.",
                "The planner is a screen of its own: the library opens over it, and closing it brings the planner back.",
            )
            .sub("A window opens with", "The Rough Planner screen opens with")
            .line(
                "Closing the window only hides it: the model and the layouts stay until you quit. Its inputs are not remembered between launches, so save a plan you want to keep.",
                "[[Close]] only hides the planner: the model and the layouts stay until this tab is reloaded or closed. Its inputs are not remembered after that, so save a plan you want to keep.",
            ),
    )
}

/// The model lesson on the browser: the Rough Planner is a screen of the page, not a window,
/// and its New Rough button sits at the top of the screen.
fn model_rough() -> GuideOverlay {
    GuideOverlay::new("library-planner-model-rough")
        .step(
            StepOverlay::of("Open the Planner")
                .sub("is a window of its own", "is a screen of its own")
                .sub("A window opens with", "The Rough Planner screen opens with"),
        )
        .step(StepOverlay::of("Take the Cut Back").sub("in the header", "at the top of the screen"))
}

/// The results lesson on the browser: every control it names is the browser's own under the
/// same name, so it keeps the desktop's wording and only its offer row waits for the library.
fn results() -> GuideOverlay {
    GuideOverlay::new("library-planner-results")
}

/// The saved-plans lesson on the browser: the Saved Plans tab lists the plans saved in this
/// browser, and exporting a plan downloads it as a `.psrd` file instead of opening a save
/// dialog.
fn saved_plans() -> GuideOverlay {
    GuideOverlay::new("library-planner-saved-plans")
        .step(
            StepOverlay::of("Open It Again").sub(
                "lists the plans in your library database",
                "lists the plans saved in this browser",
            ),
        )
        .step(
            StepOverlay::of("Share a Plan as a File")
                .sub("leave the program as a file", "leave the browser as a file")
                .line(
                    "Choose a folder in the Save dialog, keep the suggested name, which ends in .psrd, and click Save.",
                    "The browser downloads the plan as a file whose name ends in .psrd.",
                )
                .sub(
                    "in this program or in another copy of it",
                    "in this browser, in another browser or in the desktop program",
                ),
        )
}

/// The open-in-editor lesson on the browser: the editor shows the design, the design opens as
/// the library's Open Design button opens it, and Open in Editor is dimmed while a plan runs.
fn open_in_editor() -> GuideOverlay {
    GuideOverlay::new("library-planner-open-in-editor").step(
        StepOverlay::of("Open a Stone in the Editor")
            .sub(
                "The main window shows the design",
                "The editor shows the design",
            )
            .sub(
                "as Load Selected opens it",
                "as [[Open Design]] in the library opens it",
            )
            .sub(" and while a remote library is selected", ""),
    )
}

/// The override-orientation lesson on the browser: the direction step keeps only the one undo
/// step and the drag on the axis line, since the Find the Axis menu has no From Color Zones
/// entry, and Open in Editor shows the design in the editor.
fn override_orientation() -> GuideOverlay {
    GuideOverlay::new("planning-override-orientation")
        .step(
            StepOverlay::of("Find the direction").line(
                "Each way is one undo step. [[From Color Zones]], the last entry of the menu, lines the axis up with the rough's accepted color zones, and a drag on the axis line in the 3D view turns the axis too.",
                "Each way is one undo step, and a drag on the axis line in the 3D view turns the axis too.",
            ),
        )
        .step(
            StepOverlay::of("Open it in the editor").sub(
                "The main window shows the design",
                "The editor shows the design",
            ),
        )
}
