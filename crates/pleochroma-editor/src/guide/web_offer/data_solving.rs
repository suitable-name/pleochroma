//! Web overlays for the solving, improving and history sections of the learning path.
//!
//! Every `from` text below is a line of the catalogue's lesson, word for word; a test applies each
//! overlay to the catalogue and fails when one no longer matches. The material steps keep the
//! catalogue's wording: the browser's Stone tab sets the material at once, and the platform rule
//! moves the Stone tab's place to the inspector.

use super::overlay::{GuideOverlay, StepOverlay, TextEdit, toast_is_message};
use crate::guide::{Goal, UiFact};
use pleochroma_cut_core::ObjectivePreset;

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        solve(),
        status(),
        verdict(),
        verdict_fixes(),
        preform(),
        yield_and_carat(),
        optimize(),
        retarget_shift(),
        retarget_optimize(),
        trials(),
        history(),
        variants(),
        snapshot_compare(),
        raw_text(),
    ]
}

/// The web's name for the auto-solve list: a combo labelled `Auto:`.
fn auto_list() -> TextEdit {
    TextEdit::sub("Auto-Solve list", "[[Auto:]] list")
}

/// The line that sends the learner to the strip's list of messages.
const STRIP_LINK: &str =
    "Click Details at the right end of the strip to see every current message in full.";

/// What the web has instead: the fold-out of manufacturability warnings in the status block.
const STRIP_LINK_WEB: &str = "Open the fold-out of manufacturability warnings in the status block to see every current warning in full.";

fn solve() -> GuideOverlay {
    GuideOverlay::new("solving-solve")
        .edit(auto_list())
        .step(
            StepOverlay::of("Press Solve")
                .line(
                    "A solve that can take longer than a moment runs in the background: the solve button reads Solving... with a Cancel beside it, the strip's activity chip counts the seconds, and you can keep editing meanwhile. An edit that lands before it finishes discards its result.",
                    "Above a few dozen planes Solve runs in the background: the button reads Solving... and you can keep editing meanwhile. An edit that lands before it finishes discards its result.",
                )
                .sub("beside a green check", "beside a green dot"),
        )
        .step(
            StepOverlay::of("Read the result")
                // The browser's strip has room for the whole line, and no list to open.
                .line(
                    "The mark beside the line is a green check, and the line reads Closed solid. Hover the line, or click Details, for the volume in the app's model units cubed.",
                    "The dot beside the line is green, and the line reads Closed solid with the volume in the app's model units cubed.",
                )
                .sub("Stale, Solving or Failed", "Stale, Solving or Cannot be solved")
                .line(STRIP_LINK, STRIP_LINK_WEB),
        )
}

fn status() -> GuideOverlay {
    GuideOverlay::new("solving-status")
        .summary("Read the status strip after a good solve and a failed one, and fix a missing anchor.")
        .step(
            StepOverlay::of("Read the status strip")
                .line(
                    "The strip is a mark, one line and Details, the full list of messages, and the solver's own state always leads.",
                    "The strip is one dot and one line, with the full list of warnings one click away, and the solver's own state always leads.",
                )
                .sub("Stale, Solving or Failed", "Stale, Solving or Cannot be solved")
                .line(STRIP_LINK, STRIP_LINK_WEB),
        )
        .step(
            StepOverlay::of("Solve the broken design")
                .sub("the state word says Failed", "the state word says Cannot be solved")
                .sub("the mark is a red warning sign", "the dot is red"),
        )
        .step(
            StepOverlay::of("Cancel, chips and warnings")
                .retitle("Warnings")
                .line(
                    "Three more things the strip tells you.",
                    "One more thing the strip tells you.",
                )
                .drop_line("A solve that can take longer than a moment runs in the background. The solve button then reads Solving... and offers Cancel; Cancel Solve in the chevron's menu does the same. Either stops waiting and ignores the result; the strip goes back to Stale.")
                .drop_line("Every task longer than about a fifth of a second (Deep Solve, Optimize, a sweep) shows as a small chip with its running time, and a cancel button where it can really be stopped."),
        )
}

fn verdict() -> GuideOverlay {
    GuideOverlay::new("solving-verdict")
        .step(
            StepOverlay::of("Find the verdict badge")
                .line(
                    "Look at the left end of the status strip, beside the solver state.",
                    "Look at the top of the window, to the left of the Material list: the badge sits in the header.",
                )
                .line(
                    "Good means the stone closes and the checks that ran found nothing to flag. Check calls for a closer look. Problem means the stone fails to solve or close, or a measured optical figure has passed its more severe limit.",
                    "The browser verdict checks whether the stone solves and closes, and flags things such as manufacturability warnings and pavilion facets below the critical angle.",
                ),
        )
        .step(StepOverlay::of("Open the reasons").line(
            "Click the badge, or Tab to it and press Enter.",
            "Click the badge.",
        ))
        .step(
            StepOverlay::of("Look again")
                .line(
                    "the badge says Problem. The reasons include measured windowing, extinction and low brilliance, alongside the culet warning and pavilion-tier reasons.",
                    "the badge still says Check. The culet warning remains, and Pavilion Main and Lower Girdle are below Opal's critical angle.",
                )
                .line(
                    "The optical reasons describe the whole stone. The separate reasons for Pavilion Main and Lower Girdle name the tiers below Opal's critical angle. Steepen is offered where a tier can be fixed.",
                    "The browser verdict uses the solve and design checks. Use the figures card in Solid to compare measured appearance.",
                ),
        )
        .step(web_verdict_limits())
}

fn web_verdict_limits() -> StepOverlay {
    StepOverlay::of("Where the limits come from")
        .line(
            "The optical limits were calibrated using measurements from the design library.",
            "The browser verdict uses the solve and design checks.",
        )
        .line(
            "Windowing, the part of the face that is see-through: Check above the lower limit, Problem above the upper one.",
            "The solved tier angles and the material's critical angle tell you which pavilion tiers can let light through.",
        )
        .drop_line("Extinction, the part of the face that reads dark: Check above the lower limit, Problem above the upper one.")
        .drop_line("Brilliance, light back through the stone to the eye with the table up: Check below the upper limit, Problem below the lower one.")
        .drop_line("To measure these figures, the stone must close and have a usable material. The verdict measures it table up under Grading Tray lighting.")
        .drop_line("A reading exactly at a limit stays in the less severe category for that figure.")
        .line(
            "Use the verdict to spot figures that deserve attention. To choose among good designs, compare the measured figures. Press Ctrl+Z to put the material back.",
            "Use the badge to find what needs attention. In Solid, use the figures card to compare measured appearance. Press Ctrl+Z to put the material back.",
        )
}

fn verdict_fixes() -> GuideOverlay {
    GuideOverlay::new("solving-verdict-fixes")
        .step(StepOverlay::of("Take the table away").line(
            "Open the Actions for Tier menu at the end of the Table row and click Delete (or press Delete).",
            "Click the x button at the end of the Table row (or press [[Delete]]).",
        ))
        // The Fix buttons are named by the editor's verdict text, which the web UI sources do
        // not draw as literals, so the web lines point at the button instead of naming it.
        .step(StepOverlay::of("Add a table with a Fix").sub(
            "click Add a Table beside it.",
            "click its Fix button beside it.",
        ))
        .step(StepOverlay::of("Snap it to the teeth").line(
            "Click Snap to Teeth beside it.",
            "Click its Fix button beside it.",
        ))
}

fn preform() -> GuideOverlay {
    GuideOverlay::new("solving-preform")
        .step(
            StepOverlay::of("Read the proportions")
                .line(
                    "Table %, Crown Angle, Pavilion Angle, Total Depth %, Girdle %: each carries a chip saying whether the value is within, near or outside a reference window.",
                    "Crown Angle, as well as Pavilion Angle, is estimated from the cutting instructions (the main facet of each block).",
                )
                .line(
                    "The windows depend on the design's shape and material. They are guidance, not a grade: a chip reading Outside is a prompt to look closer, not a verdict on the design's worth.",
                    "These figures are guidance, not a grade: use them to look closer, not as a verdict on the design's worth.",
                ),
        )
        .step(
            StepOverlay::of("Make the rough wider")
                .line(
                    "In the PREFORM group, change Half-Width from 1.5 to 1.8. The slider under it works too.",
                    "In the Preform group, change Half-Width from 1.5 to 1.8.",
                )
                .sub(
                    "A slider only fills its field in: nothing changes in the design until you click Apply Preform.",
                    "Nothing changes in the design until you click Apply Preform.",
                ),
        )
        // The desktop's step, with the words on the browser's fields.
        .step(
            StepOverlay::of("Block, Cylinder and the Simple interface")
                .line(
                    "The Simple interface keeps the shape, Half-Width, Length / Width, Depth, the proportions and [[Girdle width]]. [[Girdle offset]] and [[SG]] show only in the [[Advanced]] interface, which this step shows; hidden, they keep their values.",
                    "The Simple interface keeps the shape, Half-Width, Length / Width, Depth, the proportions and Girdle Width (mm). Girdle Y-Offset and [[SG (carat estimate only)]] show only in the [[Advanced]] interface, which this step shows; hidden, they keep their values.",
                )
                .line(
                    "The YIELD group has its own lesson. The [[Advanced]] interface shows Girdle offset and SG; Simple hides them.",
                    "The Yield group has its own lesson. The [[Advanced]] interface shows Girdle Y-Offset and SG (carat estimate only); Simple hides them.",
                ),
        )
}

fn yield_and_carat() -> GuideOverlay {
    GuideOverlay::new("solving-yield-carat")
        .step(
            StepOverlay::of("Where yield is used")
                .line(
                    "The Optimize tab's Keep Weight objective favors angles that waste less of the rough.",
                    "The Optimize tab's Yield Weight favors angles that waste less of the rough.",
                )
                .drop_line("The angle sweep table has a Yield % column.")
                .drop_line("The Rough Planner uses the carat estimate to fit stones into a rough."),
        )
}

fn optimize() -> GuideOverlay {
    GuideOverlay::new("optimizing-optimize")
        .step(optimize_open_tab())
        .step(optimize_weights())
        .step(optimize_ranges())
        .step(optimize_run())
        .step(optimize_result())
        .step(optimize_apply())
        .step(optimize_check())
}

fn optimize_open_tab() -> StepOverlay {
    StepOverlay::of("Open the Optimize tab")
        .line(
            "Everything about a search is on the inspector's Optimize tab: what to favor, what may change, the run and the results.",
            "Everything about a search is on the inspector's Optimize tab: the weights, the budget, the run and the result.",
        )
        .line(
            "Click [[Optimize]] in the inspector below the tier table.",
            "Click [[Optimize]] in the inspector below the tier table, or choose [[Design]] > [[Optimize Angles...]] in the menu bar.",
        )
        .line(
            "the tab shows AIM FOR, WHAT MAY CHANGE, Run and the Optimize button.",
            "the tab shows the weight boxes, Evaluation Budget / Seed, the ticks and the Optimize button.",
        )
        .line(
            "The tab is the one home of Optimize: it has the Optimize button that starts a run and the Cancel button that stops it. The [[Advanced]] interface shows Tune and Paths beside Search; Simple shows Search alone.",
            "The tab is the one home of Optimize: it has the Optimize button that starts a run and the Cancel button that stops it.",
        )
}

fn optimize_weights() -> StepOverlay {
    StepOverlay::of("Choose what to favor")
        .line(
            "The tiles under AIM FOR set four weights. The choices only differ in which weight counts most.",
            "The three boxes under Weights: Windowing / Extinction / Tilt Brilliance say how much each part counts. Only their proportions matter.",
        )
        .line(
            "Under AIM FOR, click [[Low Windowing]].",
            "Type 4 in the first box, the windowing weight, and keep 1.0 in the other two.",
        )
        .line(
            "Read the line under the tiles: it says what the choice favors.",
            "Leave the Yield Weight slider at 0%. Windowing now counts four times as much as each of the others.",
        )
        .line(
            "the Low Windowing tile is lit.",
            "the boxes read 4, 1.0 and 1.0.",
        )
        .line(
            "Balanced weighs windowing, extinction and tilt brilliance equally. Brilliance, Low Extinction and Keep Weight lean the other ways; Keep Weight also counts how much of the rough is wasted. Lighten Dark Rough and Intensify Pale Rough pull the face-up color lighter or stronger. Custom shows the weight boxes so you can set them yourself.",
            "Equal weights treat windowing, extinction and tilt brilliance alike; a higher number makes that part count more. Yield Weight also counts how much of the rough the stone keeps.",
        )
        .goal(
            Goal::Ui(UiFact::OptimizeAim(ObjectivePreset::LowWindowing)),
            "windowing weighted 4 to 1 to 1",
        )
}

fn optimize_ranges() -> StepOverlay {
    StepOverlay::of("Look at what may change")
        .line(
            "Say which tiers the search may move, and by how much.",
            "Say which tiers the search may move.",
        )
        .line(
            "Under WHAT MAY CHANGE, see that Vary Anchored Tiers is ticked. It starts ticked on a design where every tier is pinned, like this one: the search then turns each tier about the edge where it meets the girdle, so the girdle outline stays.",
            "See that [[Vary Anchored Tiers]] is ticked. It starts ticked on a design where every tier is pinned, like this one: the search then turns each tier about the edge where it meets the girdle, so the girdle outline stays.",
        )
        .line(
            "Click [[Edit...]], at the right of the line that says how many tiers can change. Each tier the search may move can change by 5 degrees either way, never past 0.5 or 89.5 degrees. Type your own [[MIN]] and [[MAX]] to narrow or widen a range, or press [[Reset Ranges]].",
            "[[Only Selected Tiers]] stays off, so the search may turn every tier that can move.",
        )
        .line(
            "Keep the Design's Look (Angles Only), the first tick, stays off here, so the search may reshape the stone; in the Simple interface it is on.",
            "[[Keep the Design's Look]] is off for this lesson, so the search may reshape the stone; ticked, it fine-tunes the angles only.",
        )
        .line(
            "a table of the tiers with MIN and MAX boxes.",
            "[[Vary Anchored Tiers]] is ticked, and [[Keep the Design's Look]] and [[Only Selected Tiers]] are off.",
        )
        .line(
            "Advanced shows the angle ranges under WHAT MAY CHANGE. MIN and MAX set each tier's limits. Reset Ranges restores the defaults. The table and the culet are never turned. With Vary Anchored Tiers on, their depth can follow the meets. The girdle stays. A tier marked 'follows a relation' moves with the tier it reads. Keep the Girdle (at Least Half Its Thickness) drops a candidate whose girdle gets thinner than half of what it was.",
            "Advanced shows Vary Anchored Tiers and Only Selected Tiers. The table and the culet are never turned. With Vary Anchored Tiers on, their depth can follow the meets. The girdle stays, and a tier whose angle follows a relation goes along with the tier it reads.",
        )
        .goal(Goal::Manual, "")
}

fn optimize_run() -> StepOverlay {
    StepOverlay::of("Run a short search")
        .line(
            "Click the [[Run]] line to open it, then set [[Budget]] to 100 and [[Candidates]] to 2.",
            "Type 100 in the budget box under Evaluation Budget / Seed, and keep the seed at 0.",
        )
        .line(
            "Read the Estimated time line under the Optimize button, then click [[Optimize]]. A bar shows how far the search has got, and a Cancel button stops it and keeps the best result so far.",
            "Click [[Optimize]] under the ticks. The status line under the button follows the search, and [[Cancel]] stops it and keeps the best result so far.",
        )
        .line(
            "If the list shows only Start, nothing better was found and this step waits: raise Budget or change Seed under Run, and click [[Optimize]] again.",
            "If the result lists no tier it would change, this step waits: raise the budget or change the seed in the boxes under Evaluation Budget / Seed, and click [[Optimize]] again.",
        )
        .line(
            "RESULTS under the Optimize button: the starting stone and the candidates.",
            "a result under the button: each score before -> after, and Tiers This Would Change with the new angles.",
        )
        .line(
            "Advanced shows Budget and Candidates in the Run section. Budget limits how many trial stones the search scores. The same Seed gives the same result on the same design. Each candidate adds one full-quality scoring pass at the end.",
            "Advanced shows Evaluation Budget / Seed and Polish. The budget limits how many trial stones the search scores. The same seed gives the same result on the same design. [[Polish]], ticked by default, adds a finer search around the best stone at the end.",
        )
}

fn optimize_result() -> StepOverlay {
    StepOverlay::of("Read and pick a candidate")
        .retitle("Read the result")
        .line(
            "The list shows what the search found next to the stone you started with.",
            "The result compares the stone the search found with the one you started from.",
        )
        .line(
            "The first row, Start, is the stone as it is now. The rows under it are the candidates, numbered from 1, best first.",
            "Each row names a score, then its value before -> after: green where the new stone is better, red where it is worse.",
        )
        .line(
            "[[Score]], [[Wind.]], [[Bril.]], [[Ext.]] and [[Yield]] compare each with Start: a figure is green when it beats Start and red when it is worse.",
            "Tiers This Would Change lists each tier the result turns, by # and NAME, with its FROM and TO angles.",
        )
        .drop_line("Click a candidate row (Up and Down move through the list too). Under the list you see its before and after figures and the tiers it would change, with [[FROM]] and [[TO]] angles.")
        .drop_line("Picking a row turns Preview on: the viewport shows the candidate before you apply it.")
        .line(
            "the picked row is highlighted and the tiers it would change are listed under the list.",
            "the rows before -> after and the table of the tiers it would change.",
        )
        .line(
            "Each candidate differs from the others by at least half a degree on some tier, so a later row is not just the first with a tier nudged. If nothing could be improved the list shows only Start.",
            "A result describes the design as it was when the search ran: after any edit it is marked stale and can no longer be applied.",
        )
        .goal(Goal::Manual, "")
}

fn optimize_apply() -> StepOverlay {
    StepOverlay::of("Apply a candidate")
        .retitle("Apply the result")
        .line(
            "Click [[Apply This Candidate]].",
            "Click [[Apply Optimize Result]].",
        )
        .line("a candidate applied", "the result applied")
}

fn optimize_check() -> StepOverlay {
    StepOverlay::of("Check the result")
        .line(
            "Click the [[Solve]] button and look at the verdict badge and the manufacturability warnings.",
            "Click [[Solve]] and look at the verdict badge in the header and at Manufacturability in the status block.",
        )
        .line(
            "Applying clears the candidate list, because it described the design as it was before. Run Optimize again for a fresh search. Before Apply, Compare... shows the picked candidate beside the reference in the main viewport. Preview uses the main renderer without applying anything.",
            "After Apply the status line starts with Applied: and the rows stay for reference. Run Optimize again for a fresh search from the new angles.",
        )
}

fn retarget_shift() -> GuideOverlay {
    GuideOverlay::new("optimizing-retarget-shift")
        .step(
            StepOverlay::of("How Shift works")
                .line(
                    "The crown follows the pavilion's stretch: every crown angle is scaled so the stone keeps its silhouette and its table size. Crown Handling, in the Advanced interface, offers two other rules: a fraction of the shift, or scaling by the critical-angle ratio.",
                    "With Crown Follows the Pavilion ticked (the default) every crown angle is scaled so the stone keeps its silhouette and its table size. Untick it to move the crown by the share the Crown follows the pavilion shift slider sets, or tick Scale Crown by Ratio to scale it by the critical-angle ratio.",
                ),
        )
        .step(
            StepOverlay::of("Retarget to quartz")
                .line(
                    "Click Retarget... on the command bar.",
                    "Choose [[Design]] > [[Retarget for Material...]] in the menu bar.",
                )
                .line(
                    "Set Target Material to Quartz. A card under it shows its n_D and critical angle. Stay on 1. Shift.",
                    "Set Target Material to Quartz. Keep Mode on Shift.",
                )
                .sub(
                    "Block, Tier, Old, New, Margin and Risk",
                    "Block, Name, Old, New, Margin and Risk",
                )
                .line(
                    "Wait until the line under the table no longer says Checking..., and read it: Valid, with the girdle and table figures and the stone's depth (for example depth 61 % (was 58 %)), or the verdict Not valid, with the reasons. Under it, Optical Comparison (Table Up) gives windowing, brilliance and extinction for the current stone, the current stone in Quartz, and the retargeted stone.",
                    "Wait until the amber progress line above the table is gone, then read the first note above the table, the verdict: Valid, with the girdle and table figures and the stone's depth (for example depth 61 % (was 58 %)), or Not valid, with the reasons.",
                )
                .line(
                    "Read the notes at the end: one says how far the pavilion moves, and why no further.",
                    "Read the other notes above the table: one says how far the pavilion moves, and why no further.",
                )
                .sub(
                    "Apply stays disabled while it is Checking... or Not valid.",
                    "Apply stays disabled while the check runs or the verdict is Not valid.",
                )
                .sub(
                    "Cancel closes the dialog and changes nothing.",
                    "Close closes the dialog and changes nothing.",
                )
                .sub("Click Apply.", "Click [[Apply]]."),
        )
        .step(
            StepOverlay::of("When a change is Not valid").drop_line(
                "The inline comparison shows the shifted geometry and verdict where it can be drawn, so you can see what goes wrong.",
            ),
        )
}

fn retarget_optimize() -> GuideOverlay {
    GuideOverlay::new("optimizing-retarget-optimize")
        .step(
            StepOverlay::of("Shift or Optimize")
                .sub(
                    " It runs only when you press Search, in the background.",
                    " It runs in the background when you pick Optimize.",
                )
                .sub(
                    "inside a range you choose",
                    "within 6 degrees either side",
                )
                .sub(
                    "With Keep the Design's Look (on by default)",
                    "With Keep the Design's Look in the Optimize tab ticked (the default in the Simple interface)",
                ),
        )
        .step(
            StepOverlay::of("Search and apply")
                .line(
                    "Click Retarget... on the command bar.",
                    "Choose [[Design]] > [[Retarget for Material...]] in the menu bar.",
                )
                .line(
                    "Set Target Material to Quartz, inspect 1. Shift, then select 2. Optimize. The shifted stone stays on the left; the right waits for a candidate.",
                    "Set Target Material to Quartz, look at the Shift proposal, then set Mode to Optimize.",
                )
                .drop_line("Leave Objective on Balanced and Range on 6 degrees either side, and set Effort to Quick (100 steps). These three show in the Advanced interface; the lesson shows them for now.")
                .line(
                    "Click Search for Better Angles. A line names the stage and how far it has got; Cancel stops the search without closing the dialog.",
                    "Wait for the search to finish: a line names the stage and how far it has got, and [[Cancel Search]] stops it without closing the dialog. The search takes the AIM FOR weights, Keep the Design's Look, the budget and the seed from the Optimize tab.",
                )
                .line(
                    "Under Results (Click One to See It) up to three candidates are listed, the ones that keep the design's look first, each group best score first; one that changes the look is marked Look changed. Click one: the table, the verdict and the comparison switch to it. Only valid candidates are listed.",
                    "Read the verdict, the first note, and the table: the search proposes its best set of angles for the new material.",
                )
                .line(
                    "Click Apply. It stays dim until a candidate is picked. This lesson goes on when the design has changed, and the dialog closes itself.",
                    "Click [[Apply]]. This lesson goes on when the design has changed, and the dialog closes itself.",
                )
                .line(
                    "Searching and picking change nothing. Apply commits the candidate's angles, heights and the material as one undo step.",
                    "Searching changes nothing. Apply commits the proposal's angles, heights and the material as one undo step.",
                ),
        )
        .omit("Reading the results")
}

/// The Keep Trials lesson runs without the library: the trials live in the session. A toast
/// is a message, and Save as Variant keeps a trial's design as a variant rather than in the
/// library.
fn trials() -> GuideOverlay {
    GuideOverlay::new("solving-trials")
        .edit(toast_is_message())
        .edit(TextEdit::sub(
            " keeps a trial's design in the library,",
            " keeps a trial's design as a variant,",
        ))
}

fn history() -> GuideOverlay {
    GuideOverlay::new("solving-history")
        .step(
            StepOverlay::of("Open the History tab")
                .sub("Click History,", "Go to the history tab,")
                .sub(", with a small picture of the design at that step", "")
                .sub(" You can also press Ctrl+K and type history.", "")
                .sub(
                    " The Advanced interface shows Steps, Trials and Variants; Simple shows Steps alone.",
                    "",
                )
                .line(
                    "The tab opens on [[Steps]], the list of every edit; [[Trials]] and [[Variants]] are the other views.",
                    "The tab shows [[Steps]], the list of every edit.",
                ),
        )
        .step(StepOverlay::of("Change the crown").sub(
            " with a picture and a line saying what the step did",
            " with a line saying what the step did",
        ))
        .step(StepOverlay::of("Change the pavilion").sub("the Angle cell", "the [[ANGLE]] cell"))
        .step(StepOverlay::of("Go back one step").sub(
            " The top row is now dimmed and reads undone.",
            " The top row is now dimmed.",
        ))
        .step(StepOverlay::of("Go back to Start").drop_line("The whole list is one Tab stop. Up and Down move an outline between rows, Enter or Space goes to the outlined row, Home moves to the newest step and End to Start. Moving the outline only looks; nothing changes until you press Enter."))
        .step(StepOverlay::of("A new change drops the undone steps").sub(
            "Creating a new design, opening a file or loading a library design starts a new history",
            "Creating a new design or opening a file starts a new history",
        ))
}

/// The Variants lesson keeps the desktop's wording except its last explanation: the browser
/// saves a design with File > Save Design (.psdd) and has no Save As.
fn variants() -> GuideOverlay {
    GuideOverlay::new("solving-variants").step(
        StepOverlay::of("Tidy up").line(
            "A variant cannot be edited in place: open it, change the design and save a new one. To keep a variant as a file, open it and use Save As.",
            "A variant cannot be edited in place: open it, change the design and save a new one. To keep a variant as a file, open it and use File > Save Design (.psdd).",
        ),
    )
}

/// The Baseline lesson keeps the desktop's wording. The browser's Compare to Baseline table has
/// no optical-difference line under its title, so the line that reads it is dropped; the
/// compare window opens over the editor rather than as a separate window, which the "See both
/// stones" action says in the browser's words.
fn snapshot_compare() -> GuideOverlay {
    GuideOverlay::new("solving-snapshot-compare")
        .step(
            StepOverlay::of("Compare to the Baseline").drop_line(
                "Read the line under the title. Its second line says in words how the stone differs optically, or No clear optical difference.",
            ),
        )
        .step(StepOverlay::of("See both stones").line(
            "The compare window opens: a separate window you can move and resize.",
            "The compare window opens over the editor.",
        ))
}

/// The browser has the Edit as Text dialog and the command palette: the text is saved with
/// File > Save .asc, the lesson panel docks in a column or floats where the learner drags it
/// (and is parked at the window's top right only while the dialog is open over the docked
/// column), and the palette clause "You can also press Ctrl+K and type text" holds.
fn raw_text() -> GuideOverlay {
    GuideOverlay::new("solving-raw-text").step(
        StepOverlay::of("Edit the instructions as text")
            .sub(
                "the same text Export Edited .asc writes",
                "the same text [[File]] > [[Save .asc]] writes",
            )
            .sub(" at the top right of the window", ""),
    )
}
