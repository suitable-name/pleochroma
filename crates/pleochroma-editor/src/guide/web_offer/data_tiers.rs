//! Web overlays for the first four sections of the learning path: getting started, adding and
//! editing tiers, arranging tiers, and meets and concave tiers.
//!
//! Lessons of class `A` have no entry here; their control wording is in `data_desktop_ui`. Every
//! `from` text below is a line of the catalogue's lesson, word for word; a test applies each
//! overlay to the catalogue and fails when one no longer matches.
//!
//! `tiers-meets-pick-corner` (Meets: Pick the Corner) is reworded below: the browser's Meets is
//! a list saved with Save Tier, its table has a Meets column and its tab is called Tier.
//!
//! `tiers-step-series` (Generate Steps) is class `A`: the browser's Steps / Mirror panel with its
//! Keep Linked tick runs the lesson as written, so it has no overlay here. Its two neighbours,
//! `tiers-linked-series` (Keep Linked) and `tiers-relations` (Tier Relations), carry the overlays
//! below: the browser's tier table shows a relation as an `= relation` note beside the angle
//! where the desktop draws a link icon, its tier form is on the Tier tab and saves with Save Tier
//! instead of Enter.

use super::overlay::{GuideOverlay, StepOverlay, TextEdit};
use crate::guide::Group;

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        welcome_tour(),
        walkthrough(),
        quick_add(),
        facet_chips(),
        tier_notes(),
        duplicate(),
        delete(),
        multi_select(),
        linked_series(),
        tier_relations(),
        meets_pick_corner(),
        adopt_imported_meets(),
        arithmetic(),
        cheater_offset(),
        concave_cylinder_cone(),
        concave_sphere_disc(),
    ]
}

fn welcome_tour() -> GuideOverlay {
    GuideOverlay::new("welcome-tour")
        .summary("A two-minute look at the editor, the picture and the help.")
        .step(
            StepOverlay::of("Welcome to Pleochroma Cut")
                .retitle("Welcome to Pleochroma Web")
                .line(
                    "You can run this tour again from Edit > Preferences..., with [[Show the Welcome Tour Again]] under Tutorials.",
                    "You can run this tour again from the tutorial list.",
                ),
        )
        .omit("The library")
        .step(
            StepOverlay::of("The command bar")
                .line(
                    "The row of buttons above the picture holds the actions you use most.",
                    "The command bar above the tier table holds the actions you use most.",
                )
                .line(
                    "The File menu at the right holds New Design..., Open..., Load Selected, Save and the exports.",
                    "The [[File]] menu at the top of the window holds [[New Design...]], [[Open...]], [[Save Design (.psdd)]] and the exports.",
                ),
        )
        .step(
            StepOverlay::of("The inspector")
                .line(
                    "The panel beside the table edits the tier you selected.",
                    "The inspector below the tier table edits the tier you selected.",
                )
                .line(
                    "The inspector's [[Tier]] tab changes one tier's angle, indices and name.",
                    "The tier form changes one tier's angle, indices and name.",
                )
                .line(
                    "The other tabs hold the rough ([[Preform]]), [[Optimize]] and the [[History]] of your edits.",
                    "The other tabs hold the rough ([[Preform]]), [[Optimize]] and the [[History]] of your edits.",
                )
                .line(
                    "The cutting order is on the Cutting Instructions tab of the design header.",
                    "The [[Cutting Instructions]] tab holds the cutting sheet.",
                ),
        )
        .step(StepOverlay::of("The tier table").line(
            "Use + Add Tier above the table to add a tier, and the \u{2026} menu on a row to move, copy or delete it.",
            "Use [[+ Add Tier]] above the table to add a tier, and the buttons on a row to move, copy or delete it.",
        ))
        .step(
            StepOverlay::of("The picture")
                .line(
                    "The buttons choose Solid, Path-Traced, Ray-Traced or Diagram. Keep Solid selected with either tracer to see facet edges over the picture.",
                    "The [[Render]], [[Solid]] and [[Diagram]] tabs above the picture switch the view. In the [[Render]] tab, Render Settings chooses [[Path-Traced]] or [[Ray-Traced]].",
                )
                .line(
                    "Press 1 to 5 to switch the view from the keyboard: Solid, Path-Traced, Solid and Path-Traced, Diagram and Ray-Traced.",
                    "Press Alt+1, Alt+2 or Alt+3 to switch to the [[Render]], [[Solid]] or [[Diagram]] tab.",
                )
                .drop_line("The side panel beside the picture has four tabs: Tiers for the design, and Stone, Lighting and Render for how the picture looks."),
        )
        .omit("Simple and Advanced")
        .step(
            StepOverlay::of("Help and the command palette")
                .retitle("Help and shortcuts")
                .line(
                    "Help > Tutorials... lists short guided lessons, one for each tool.",
                    "[[Help]] > [[Tutorials...]] lists short guided lessons, one for each tool, and [[Help]] > [[Guided Walkthrough]] builds a first stone step by step.",
                )
                .line(
                    "Help > User Manual opens the full manual inside the app.",
                    "[[Help]] > [[User Guide]] opens a short guide inside the app.",
                )
                .line(
                    "Press Ctrl+K to search the commands of the page on screen by name and run one.",
                    "Press ? to list every keyboard shortcut.",
                ),
        )
}

/// The walkthrough's web wording: the browser's Meets list always offers Exact Scale Value,
/// so the sentences saying the Simple interface leaves it out are dropped.
fn walkthrough() -> GuideOverlay {
    GuideOverlay::new("new-design-walkthrough")
        .step(StepOverlay::of("Start a new design").line(
            "Choose File > New Design... in the command bar (or in the File menu at the top of the window).",
            "Click [[New Design...]] on the start page (or [[File]] > [[New Design...]], or Alt+N).",
        ))
        .step(StepOverlay::of("Solve and check").line(
            "Read the status strip at the bottom of the Tiers tab.",
            "Read the status strip at the bottom of the window.",
        ))
        .step(
            StepOverlay::of("Yield and carat weight (optional)").line(
                "Specific Gravity Override: leave it blank to use Diamond's.",
                "[[SG (carat estimate only)]]: leave it blank to use Diamond's.",
            ),
        )
        .step(
            StepOverlay::of("You have a working design")
                .line(
                    "Click Path-Traced above the picture to see the stone rendered in Diamond.",
                    "Switch to the [[Render]] tab to see the stone rendered in Diamond. Render Settings offers Path-Traced or the faster, deterministic Ray-Traced view.",
                )
                .line(
                    "The verdict measures extinction with the table up under Grading Tray lighting. Extinction is the part of the face that reads dark and can include the viewer's shadow. The verdict can flag it even when the solve produces a closed stone. Try refining the angles or adding tiers, then solve again and compare the figures.",
                    "The browser verdict reports whether the stone closes and flags design warnings. In Solid, the figures card measures extinction table up under Grading Tray lighting. Extinction is the part of the face that reads dark and can include the viewer's shadow. Try refining the angles or adding tiers, then solve again and compare the figures.",
                )
                .line(
                    "Save it with Save (Ctrl+S), or keep editing.",
                    "Save it with [[File]] > [[Save Design (.psdd)]] (Ctrl+S), or keep editing.",
                )
                .line(
                    "Continue with Chapter 8 of the manual: Deep Solve, Optimize, Adopt, and Apply.",
                    "Try [[Design]] > [[Optimize Angles...]] and [[Design]] > [[Retarget for Material...]], or press ? for the keyboard shortcuts.",
                )
                .line(
                    "Every control is unlocked again. Reopen this guide any time from Help > Guide: New Design Walkthrough.",
                    "Every control is unlocked again. Reopen this guide any time from Help > Guided Walkthrough.",
                ),
        )
        .edit(TextEdit::sub(
            "the Simple interface hides Specific Gravity Override",
            "the Simple interface hides SG (carat estimate only)",
        ))
        // The longer sentence ends step 2's explanation, the shorter one ends steps 3 to 5.
        .edit(TextEdit::sub(
            " This step shows the Advanced controls because the Simple interface leaves Exact Scale Value out of the Meets list, so you can pick it there even if you type the angle by hand.",
            "",
        ))
        .edit(TextEdit::sub(
            " This step shows the Advanced controls because the Simple interface leaves Exact Scale Value out of the Meets list.",
            "",
        ))
}

fn quick_add() -> GuideOverlay {
    GuideOverlay::new("tiers-quick-add")
        .step(
            StepOverlay::of("Quick add a girdle")
                .line(
                    "The QUICK ADD part of the Add Tier menu (the arrow beside + Add Tier, above the tier table) adds a common first tier with one click.",
                    "The Quick Add panel, opened from the command bar, adds a common first tier with one click.",
                )
                .line(
                    "Open the Add Tier menu, then click Girdle under QUICK ADD.",
                    "Open [[Quick Add]] if it is not already open, then click [[Girdle]].",
                ),
        )
        .step(StepOverlay::of("Quick add a table").line(
            "Open the Add Tier menu, then click Table under QUICK ADD.",
            "Open [[Quick Add]] if it is not already open, then click [[Table]].",
        ))
        .step(StepOverlay::of("Quick add a culet").line(
            "Open the Add Tier menu, then click Culet under QUICK ADD.",
            "Open [[Quick Add]] if it is not already open, then click [[Culet]].",
        ))
}

fn facet_chips() -> GuideOverlay {
    GuideOverlay::new("tiers-facet-chips")
        .step(
            StepOverlay::of("Detach one facet")
                .line(
                    "On the chip for position 84, click the Detach icon.",
                    "On the chip for position 84, click the \u{2192} arrow, which detaches the facet from its orbit.",
                )
                .sub(" The Advanced interface shows the Detach icon; Simple hides it.", ""),
        )
        .step(
            StepOverlay::of("Rotate the tier")
                .line(
                    "Click Rotate Up, the button that moves facets up to higher index numbers.",
                    "Click [[Rotate >]], the button that moves facets up to higher index numbers.",
                )
                .sub(" The Advanced interface shows Rotate Up; Simple hides it.", ""),
        )
        .step(StepOverlay::of("Mirror the tier").allow_add(&[Group::Advanced]))
}

fn tier_notes() -> GuideOverlay {
    GuideOverlay::new("tiers-tier-notes")
        .step(StepOverlay::of("Add a note").line(
            "In the Tier tab, find Note under the facet chips.",
            "In the Tier tab, find Note for This Tier under the facet chips.",
        ))
        .step(StepOverlay::of("Clear the note").line(
            "Click Clear next to the field.",
            "Delete the text in the field, then click [[Set]].",
        ))
}

fn duplicate() -> GuideOverlay {
    GuideOverlay::new("tiers-duplicate").step(StepOverlay::of("Duplicate a tier").line(
        "Open the Actions for Tier menu (the \u{2026} button) at the end of the Crown Main row and click Duplicate, or pick the row and press Ctrl+D.",
        "Click the plus icon at the end of the Crown Main row (it duplicates the tier), or pick the row and press Ctrl+D.",
    ))
}

fn delete() -> GuideOverlay {
    GuideOverlay::new("tiers-delete").step(
        StepOverlay::of("Remove a tier")
            .line(
                "Open the Actions for Tier menu (the \u{2026} button) at the end of the Table row and click Delete, or pick the row and press Delete.",
                "Click the x icon at the end of the Table row, or pick the row and press [[Delete]].",
            )
            .line(
                "the Table row is gone, and a note says Removed Table (1 facet), Undo.",
                "the Table row is gone, and a message offers Undo.",
            ),
    )
}

fn multi_select() -> GuideOverlay {
    GuideOverlay::new("tiers-multi-select")
        // The web tier table has no Space handler for the tick boxes.
        .step(
            StepOverlay::of("Pick two tiers")
                .sub(" Space on a row ticks it from the keyboard.", ""),
        )
        .step(StepOverlay::of("More on groups").sub("Adopt Sel. (Advanced)", "Adopt Sel."))
}

// The browser's tier table shows a driven tier's relation as an `= relation` note beside its
// angle (`tier_table_angle_cell.slint`), its tier form sits on the Tier tab, and the form saves
// with Save Tier instead of Enter. The quoted relation lines match `Design::relation_text`.
fn linked_series() -> GuideOverlay {
    GuideOverlay::new("tiers-linked-series")
        .step(StepOverlay::of("Generate a linked ladder").line(
            "Step2 and Step3 show a link icon beside their angles.",
            "Step2 shows = Step1 + 4 and Step3 shows = Step1 + 8 beside their angles.",
        ))
        .step(StepOverlay::of("Move the first rung").line(
            "A rung with a link icon follows its relation, so one edit moves the whole ladder, in one Undo step.",
            "A rung with an = note beside its angle follows its relation, so one edit moves the whole ladder, in one Undo step.",
        ))
        .step(
            StepOverlay::of("Free a rung")
                .line(
                    "In the Tier tab, click [[Remove Relation]].",
                    "In the [[Tier]] tab, click [[Remove Relation]].",
                )
                .line(
                    "Step3 loses its link icon and keeps 40.00.",
                    "Step3 loses its = note and keeps 40.00.",
                ),
        )
}

// The browser's Tier form saves with Save Tier instead of Enter and sits on the Tier tab, and
// the tier table shows a driven tier's relation as an `= relation` note beside its angle. The
// quoted relation line matches `Design::relation_text`.
fn tier_relations() -> GuideOverlay {
    GuideOverlay::new("tiers-relations")
        .step(
            StepOverlay::of("Make Pavilion Main follow Crown Main")
                .line(
                    "In the Tier tab, set Angle (deg) to =[Crown Main]+6.5 and press Enter.",
                    "In the [[Tier]] tab, set Angle (deg) to =[Crown Main]+6.5 and click [[Save Tier]].",
                )
                .line(
                    "Pavilion Main shows a link icon beside its angle and reads 41.00.",
                    "Pavilion Main shows = [Crown Main] + 6.5 beside its angle and reads 41.00.",
                ),
        )
        .step(
            StepOverlay::of("Stop following")
                .line(
                    "In the Tier tab, click [[Remove Relation]].",
                    "In the [[Tier]] tab, click [[Remove Relation]].",
                )
                .line(
                    "the link icon is gone and the angle stays 42.50.",
                    "the = note beside the angle is gone and the angle stays 42.50.",
                ),
        )
}

/// The browser's Meets is a list saved with Save Tier, its table has a Meets column and its
/// tab is called Tier.
fn meets_pick_corner() -> GuideOverlay {
    GuideOverlay::new("tiers-meets-pick-corner").step(
        StepOverlay::of("Leave the table to the solver")
            .line(
                "Set Meets to Unspecified Vertex (Vertex segment); it applies at once.",
                "Set Meets to Unspecified Vertex, then click [[Save Tier]].",
            )
            .line(
                "the Table row's detail line reads meet point, and the Tier tab shows a Meet Point row.",
                "the Table row's MEETS column reads meet, and the [[Tier]] tab shows a Meet Point row.",
            ),
    )
}

fn adopt_imported_meets() -> GuideOverlay {
    GuideOverlay::new("tiers-adopt-imported-meets").step(
        StepOverlay::of("Open an imported design").line(
            "Open a .asc file with File > Open, or load an imported design from the library.",
            "Open a .asc file with [[File]] > [[Open...]] (Ctrl+O).",
        ),
    )
}

fn arithmetic() -> GuideOverlay {
    GuideOverlay::new("tiers-arithmetic").step(
        StepOverlay::of("Where arithmetic works")
            .drop_line("The concave tier form's number fields."),
    )
}

fn cheater_offset() -> GuideOverlay {
    GuideOverlay::new("tiers-cheater-offset").step(StepOverlay::of("Clear it").line(
        "Click Clear next to the field.",
        "Delete the number in the field, then click [[Set]].",
    ))
}

// The web's "+ Add Concave Tier" sits in the command bar above the tier table, not in the
// desktop's Add Tier menu (`tier_table_commands.slint`).
fn concave_cylinder_cone() -> GuideOverlay {
    GuideOverlay::new("tiers-concave-cylinder-cone")
        .edit(TextEdit::sub(
            "Concave Tier in the Add Tier menu above the tier table opens it blank",
            "+ Add Concave Tier in the command bar above the tier table opens it blank",
        ))
        .edit(TextEdit::sub(
            "Open the Add Tier menu above the tier table and click Concave Tier.",
            "Click [[+ Add Concave Tier]] in the command bar above the tier table.",
        ))
        .step(
            StepOverlay::of("A tier cut with a tool")
                .sub(" in the Simple and the Advanced interface alike", ""),
        )
}

fn concave_sphere_disc() -> GuideOverlay {
    GuideOverlay::new("tiers-concave-sphere-disc")
        .edit(TextEdit::sub(
            "Open the Add Tier menu above the tier table and click Concave Tier.",
            "Click [[+ Add Concave Tier]] in the command bar above the tier table.",
        ))
        .step(StepOverlay::of("What the tool line says").line(
            "Open Cut Mode to see the same two lines while you cut.",
            "Open [[Cut Mode]] (the Cut Mode button in the header) to see the same two lines while you cut.",
        ))
}
