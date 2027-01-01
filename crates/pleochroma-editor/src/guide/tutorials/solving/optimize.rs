//! Deep Solve, the Optimize tab, Retarget for a new material (Shift and Optimize) and the angle
//! sweep.

use super::{
    DEEP_SOLVE_SETUP, RICH, RICH_PAVILION, SETTINGS, TOOLS, check, event, events, tier_at,
    tier_called,
};
use crate::{
    guide::{
        Goal, GoalContext, Guide, GuideCategory, GuideStep, InspectorTab, OptimizeView,
        StartingState, UiFact,
    },
    templates::template_spec,
};

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![
        deep_solve(),
        optimize(),
        retarget_shift(),
        retarget_optimize(),
        sweep(),
    ]
}

/// Whether the Rich Teaching Design's pavilion mains have moved from where the template put them.
fn pavilion_has_moved(ctx: &GoalContext<'_>) -> bool {
    tier_called(ctx.design, "Pavilion Main")
        .is_some_and(|tier| (tier.angle_deg - RICH_PAVILION).abs() > 0.05)
}

/// Whether the Rich Teaching Design's tiers have an angle the template did not give them.
fn angles_differ_from_template(ctx: &GoalContext<'_>) -> bool {
    let Some(spec) = template_spec(i32::try_from(RICH).unwrap_or(5)) else {
        return false;
    };
    let original = spec.tiers();
    original.len() == ctx.design.tiers.len()
        && original
            .iter()
            .zip(&ctx.design.tiers)
            .any(|(was, now)| (was.angle_deg - now.angle_deg).abs() > 0.01)
}

/// Whether the Rich Teaching Design is back as the retarget lessons found it: Sapphire, and the
/// pavilion mains where the template put them.
fn retarget_is_undone(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .material
        .name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("Sapphire"))
        && tier_at(ctx.design, "Pavilion Main", RICH_PAVILION)
}

/// Whether the Rich Teaching Design's pavilion mains are where the template put them.
fn pavilion_is_back(ctx: &GoalContext<'_>) -> bool {
    tier_at(ctx.design, "Pavilion Main", RICH_PAVILION)
}

fn deep_solve() -> Guide {
    Guide::new(
        "optimizing-deep-solve",
        "Deep Solve",
        "Check a design's solved stone against the proportions printed for it, and read the verdict.",
        GuideCategory::Optimizing,
    )
    .starting(StartingState::RequiresOpenDesign)
    .with_steps([
        deep_solve_checks(),
        deep_solve_make_usable(),
        deep_solve_run(),
        deep_solve_wait(),
        deep_solve_verdict(),
    ])
}

fn deep_solve_checks() -> GuideStep {
    GuideStep::new(
        "What Deep Solve checks",
        "Deep Solve is a slow, separate check: does this design's geometry reproduce the proportions printed in the library?",
    )
    .actions([
        "It compares the solved stone with the design's own printed Vol/W^3, L/W, C/W, P/W and [[H/W]].",
        "It never changes the design. It reports, and suggests, and nothing is written back unless you Pin a tier it names.",
    ])
    .highlight("deep_solve_button")
    .allow(TOOLS)
}

fn deep_solve_make_usable() -> GuideStep {
    GuideStep::new(
        "Make Deep Solve usable",
        "Deep Solve needs figures printed for the design, and a tier it may move.",
    )
    .actions([
        "Open a library design: the Library shows the printed figures (Vol/W^3, L/W, C/W, P/W, H/W) of every design that has them. Click a card in the library list. If the list is empty, run the tutorial Import Designs into the Library first.",
        "Or keep your own design and type the figures of its published diagram in the Design sheet: click [[Edit...]] in the Design row of the side panel's Tiers tab, then type each figure in the [[Proportions]] row and press Enter.",
        "A design from a file pins every tier. Open the [[Actions for Tier]] menu at the end of one tier row and click [[Adopt]]: Deep Solve repairs only tiers that follow a meet.",
    ])
    .check("the Deep Solve button is no longer dim; its hover note says what is still missing.")
    .why("A row offers Adopt only while another tier of its block is still pinned: every block keeps one fixed depth as its anchor. Type figures from a published source only: figures measured from this stone would make the check prove nothing. This step shows the Advanced controls (the Proportions row).")
    .goal(Goal::Ui(UiFact::DeepSolveAvailable(true)), "Deep Solve usable")
    .highlight("deep_solve_button")
    .allow(DEEP_SOLVE_SETUP)
}

fn deep_solve_run() -> GuideStep {
    GuideStep::new("Run Deep Solve", "Start the check.")
        .actions([
            "Click [[Deep Solve]] on the command bar, next to Solve.",
            "The button turns into Cancel Deep Solve, and the status strip shows that Deep Solve is running.",
        ])
        .check("the button reads Cancel Deep Solve.")
        .why("It runs off the main thread, so you can keep working. On the program's own reference designs it tried about 68 solves on average, which can mean minutes on a large design. Cancel stops the search at its next step and discards its result. A cancelled run gives no verdict.")
        .goal(event(events::DEEP_SOLVE_STARTED), "a Deep Solve run started")
        .highlight("deep_solve_button")
        .allow(TOOLS)
}

fn deep_solve_wait() -> GuideStep {
    GuideStep::new("Wait for the verdict", "Let it finish.")
        .actions([
            "Wait until the button reads Deep Solve again.",
            "Keep working elsewhere meanwhile if you like, but do not edit the design: a result for an edited design is out of date.",
            "If you cancelled the run, or the messages say Deep Solve could not run, click [[Deep Solve]] again: this step goes on when a run finishes with a verdict.",
        ])
        .check("the full list of messages shows Deep Solve's verdict.")
        .goal(event(events::DEEP_SOLVE_FINISHED), "the Deep Solve run to finish")
        .allow(TOOLS)
}

fn deep_solve_verdict() -> GuideStep {
    GuideStep::new(
        "Read the verdict",
        "The verdict says whether the stone matches the printed figures, and what the search had to change.",
    )
    .actions([
        "ACCEPTED means the stone reproduces the printed figures to verification accuracy: a strong outside signal, not a proof. Not accepted means it still deviates.",
        "The report lists the initial score, the score after calibration, the final score, whether it was accepted, how many overrides and anchor moves it applied, and how many full solves it tried.",
        "Click [[Details]] at the right end of the status strip to open the full list of messages. A tier whose mast Deep Solve adjusted has its own Pin button: it makes that tier an exact scale value at the verified mast, as one undo step.",
    ])
    .why("If the design was edited since it was loaded, the log adds that the printed figures may no longer describe the design you are holding. A Pin on a run that is out of date does nothing but tell you to run Deep Solve again.")
    .allow(TOOLS)
}

fn optimize() -> Guide {
    Guide::new(
        "optimizing-optimize",
        "Optimize",
        "Search for better angles: choose an objective, look at the ranges, run a short search, pick a candidate and apply it.",
        GuideCategory::Optimizing,
    )
    // Rich, not Standard: Optimize keeps every meet of the starting stone, and the Standard's
    // break-facet network leaves a search this small (budget 100) no state that is both
    // meet-exact and better. The Rich design's three-facet corners leave a wide family of
    // reachable states; `the_lesson_design_gives_the_short_search_a_candidate` checks this.
    .starting(StartingState::Template(RICH))
    .with_steps([
        choose_material(),
        open_optimize(),
        choose_objective(),
        inspect_ranges(),
        run_short_search(),
        pick_candidate(),
        apply_candidate(),
        check_result(),
    ])
}

fn choose_material() -> GuideStep {
    GuideStep::new(
        "Choose the material",
        "Optimize scores the stone in its own material, so name one first.",
    )
    .actions([
        "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1).",
        "Set Material to Quartz. It applies at once.",
    ])
    .check("the Stone tab shows Quartz, with its RI and critical angle (Critical) chips beside it.")
    .goal(Goal::Material("Quartz".to_owned()), "the material set to Quartz")
    .highlight("stone_tab")
    .allow(SETTINGS)
}

fn open_optimize() -> GuideStep {
    GuideStep::new(
        "Open the Optimize tab",
        "Everything about a search is on the inspector's Optimize tab: what to favor, what may change, the run and the results.",
    )
    .actions([
        "Click [[Optimize]] in the inspector below the tier table.",
        "The tab opens on [[Search]], where a search is set up; [[Tune]] and [[Paths]] are the other views.",
    ])
    .check("the tab shows AIM FOR, WHAT MAY CHANGE, Run and the Optimize button.")
    .why("The tab is the one home of Optimize: it has the Optimize button that starts a run and the Cancel button that stops it. The [[Advanced]] interface shows Tune and Paths beside Search; Simple shows Search alone.")
    .goal(
        Goal::All(vec![
            Goal::InspectorTab(InspectorTab::Optimize),
            Goal::Ui(UiFact::OptimizeView(OptimizeView::Search)),
        ]),
        "the Optimize tab open on Search",
    )
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn choose_objective() -> GuideStep {
    GuideStep::new(
        "Choose what to favor",
        "The tiles under AIM FOR set four weights. The choices only differ in which weight counts most.",
    )
    .actions([
        "Under AIM FOR, click [[Low Windowing]].",
        "Read the line under the tiles: it says what the choice favors.",
    ])
    .check("the Low Windowing tile is lit.")
    .why("Balanced weighs windowing, extinction and tilt brilliance equally. Brilliance, Low Extinction and Keep Weight lean the other ways; Keep Weight also counts how much of the rough is wasted. Lighten Dark Rough and Intensify Pale Rough pull the face-up color lighter or stronger. Custom shows the weight boxes so you can set them yourself.")
    .goal(
        event(events::OPTIMIZE_PRESET_CHOSEN),
        "an AIM FOR tile chosen",
    )
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn inspect_ranges() -> GuideStep {
    GuideStep::new(
        "Look at what may change",
        "Say which tiers the search may move, and by how much.",
    )
    .actions([
        "Under WHAT MAY CHANGE, see that Vary Anchored Tiers is ticked. It starts ticked on a design where every tier is pinned, like this one: the search then turns each tier about the edge where it meets the girdle, so the girdle outline stays.",
        "Click [[Edit...]], at the right of the line that says how many tiers can change. Each tier the search may move can change by 5 degrees either way, never past 0.5 or 89.5 degrees. Type your own [[MIN]] and [[MAX]] to narrow or widen a range, or press [[Reset Ranges]].",
        "Keep the Design's Look (Angles Only), the first tick, stays off here, so the search may reshape the stone; in the Simple interface it is on.",
    ])
    .check("a table of the tiers with MIN and MAX boxes.")
    .why("Advanced shows the angle ranges under WHAT MAY CHANGE. MIN and MAX set each tier's limits. Reset Ranges restores the defaults. The table and the culet are never turned. With Vary Anchored Tiers on, their depth can follow the meets. The girdle stays. A tier marked 'follows a relation' moves with the tier it reads. Keep the Girdle (at Least Half Its Thickness) drops a candidate whose girdle gets thinner than half of what it was.")
    .goal(
        event(events::OPTIMIZE_RANGES_OPENED),
        "the angle ranges opened",
    )
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn run_short_search() -> GuideStep {
    GuideStep::new(
        "Run a short search",
        "A small budget keeps this run short.",
    )
    .actions([
        "Click the [[Run]] line to open it, then set [[Budget]] to 100 and [[Candidates]] to 2.",
        "Read the Estimated time line under the Optimize button, then click [[Optimize]]. A bar shows how far the search has got, and a Cancel button stops it and keeps the best result so far.",
        "If the list shows only Start, nothing better was found and this step waits: raise Budget or change Seed under Run, and click [[Optimize]] again.",
    ])
    .check("RESULTS under the Optimize button: the starting stone and the candidates.")
    .why("Advanced shows Budget and Candidates in the Run section. Budget limits how many trial stones the search scores. The same Seed gives the same result on the same design. Each candidate adds one full-quality scoring pass at the end.")
    .goal(event(events::OPTIMIZE_FINISHED), "an Optimize run to finish")
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn pick_candidate() -> GuideStep {
    GuideStep::new(
        "Read and pick a candidate",
        "The list shows what the search found next to the stone you started with.",
    )
    .actions([
        "The first row, Start, is the stone as it is now. The rows under it are the candidates, numbered from 1, best first.",
        "[[Score]], [[Wind.]], [[Bril.]], [[Ext.]] and [[Yield]] compare each with Start: a figure is green when it beats Start and red when it is worse.",
        "Click a candidate row (Up and Down move through the list too). Under the list you see its before and after figures and the tiers it would change, with [[FROM]] and [[TO]] angles.",
        "Picking a row turns Preview on: the viewport shows the candidate before you apply it.",
    ])
    .check("the picked row is highlighted and the tiers it would change are listed under the list.")
    .why("Each candidate differs from the others by at least half a degree on some tier, so a later row is not just the first with a tier nudged. If nothing could be improved the list shows only Start.")
    .goal(
        event(events::OPTIMIZE_CANDIDATE_PICKED),
        "a candidate row clicked",
    )
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn apply_candidate() -> GuideStep {
    GuideStep::new(
        "Apply a candidate",
        "A result is only a report until you apply it.",
    )
    .actions(["Click [[Apply This Candidate]]."])
    .check("the tier table shows the new angles.")
    .why("Apply is one undo step: the new angles, each turned tier's mast and every relation worked out again. It is only offered while the design has not been edited since the run.")
    .goal(
        check("a tier with a new angle", angles_differ_from_template),
        "a candidate applied",
    )
    .highlight("optimize_tab")
    .allow(TOOLS)
}

fn check_result() -> GuideStep {
    GuideStep::new(
        "Check the result",
        "Treat the design like after any other edit.",
    )
    .actions([
        "Click the [[Solve]] button and look at the verdict badge and the manufacturability warnings.",
        "Press Ctrl+Z to put the whole design back in one step.",
    ])
    .why("Applying clears the candidate list, because it described the design as it was before. Run Optimize again for a fresh search. Before Apply, Compare... shows the picked candidate beside the reference in the main viewport. Preview uses the main renderer without applying anything.")
    .allow(TOOLS)
}

fn retarget_shift() -> Guide {
    Guide::new(
        "optimizing-retarget-shift",
        "Retarget for a New Material (Shift)",
        "Move a design from sapphire to quartz with Retarget's Shift mode: read the proposal and its verdict, apply, and undo.",
        GuideCategory::Optimizing,
    )
    .starting(StartingState::Template(RICH))
    .step(
        GuideStep::new(
            "Choose the material",
            "Retarget moves a design from the material it is in to another one, so start by naming one.",
        )
        .actions([
            "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1).",
            "Set Material to Sapphire. It applies at once.",
        ])
        .check("the Stone tab shows Sapphire, with its RI and critical angle (Critical) chips beside it.")
        .goal(Goal::Material("Sapphire".to_owned()), "the material set to Sapphire")
        .highlight("stone_tab")
        .allow(SETTINGS),
    )
    .step(
        GuideStep::new(
            "How Shift works",
            "Shift is a formula: it makes the pavilion just steep enough to stay safe in the new material, and the crown follows.",
        )
        .actions([
            "A pavilion facet is safe while it is steeper than the material's critical angle. What it has over that angle is its margin. Quartz has a lower refractive index than sapphire and so a larger critical angle: at 40 degrees the pavilion main is more than 5 degrees over sapphire's critical angle, and a little under quartz's.",
            "Shift makes every pavilion angle steeper by the same amount, just enough that each facet has 2 degrees of margin again, or the margin it had before if that was less. It goes no further: more margin than that is a question of brilliance, and that is Optimize's work.",
            "The crown follows the pavilion's stretch: every crown angle is scaled so the stone keeps its silhouette and its table size. Crown Handling, in the Advanced interface, offers two other rules: a fraction of the shift, or scaling by the critical-angle ratio.",
            "The other way round, into a material with a higher index, the critical angle gets smaller and every margin grows. Shift then moves no angle, and [[Apply]] changes the material only.",
            "The table and culet keep their angles, and the girdle is not touched at all.",
        ])
        .why("Shift is instant and always gives the same answer. Its limit is that it looks after safety only: it does not look for the angles that suit the new material best, and for a large change of material its result can be Not valid. The next lesson covers Optimize.")
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Retarget to quartz",
            "Review the proposal, read its verdict, and apply it.",
        )
        .actions([
            "Click [[Retarget...]] on the command bar.",
            "Set Target Material to Quartz. A card under it shows its n_D and critical angle. Stay on 1. Shift.",
            "Read the table: Block, Tier, Old, New, Margin and [[Risk]] (Safe, Marginal, Windows) for each crown and pavilion tier. The pavilion main gets a little over 2 degrees steeper and ends 2 degrees over quartz's critical angle, which reads Safe. The crown main follows it. The table and culet are grayed out and read Not changed.",
            "Wait until the line under the table no longer says Checking..., and read it: Valid, with the girdle and table figures and the stone's depth (for example depth 61 % (was 58 %)), or the verdict Not valid, with the reasons. Under it, Optical Comparison (Table Up) gives windowing, brilliance and extinction for the current stone, the current stone in Quartz, and the retargeted stone.",
            "Read the notes at the end: one says how far the pavilion moves, and why no further.",
            "Click [[Apply]]. This lesson goes on when the design has changed, and the dialog closes itself.",
        ])
        .check("the tier table shows new pavilion angles and the Stone tab shows Quartz.")
        .why("A change is judged before you can apply it. Apply stays disabled while it is Checking... or Not valid. Apply commits the new angles, the adjusted facet heights and the material as ONE undo step. Cancel closes the dialog and changes nothing. Shift looks after the pavilion margin, not the figures. Table up in Quartz, the sapphire angles read high Extinction and hardly any Windowing: about half of the light that enters through the table facet leaves through the back, and most of the rest goes back toward your head. The steeper pavilion keeps the light at the table in, so Extinction falls and Brilliance rises, but Windowing rises too, in the crown facets around the table.")
        .goal(
            Goal::All(vec![
                Goal::Material("Quartz".to_owned()),
                check("pavilion mains moved", pavilion_has_moved),
            ]),
            "the design retargeted to Quartz",
        )
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Undo the retarget",
            "One undo takes everything back.",
        )
        .actions(["Press Ctrl+Z, or click [[Undo]] on the command bar."])
        .check("the pavilion main is back at its angle and the material is Sapphire again.")
        .why("The history entry reads Retarget for Quartz. The angles, the heights and the material change together, so they are undone together. A Shift that has no angle to move changes the material only, and its entry reads Set material.")
        .goal(
            check("the retarget undone", retarget_is_undone),
            "the retarget undone",
        )
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "When a change is Not valid",
            "A retarget can be refused before it changes anything.",
        )
        .actions([
            "The verdict says Not valid when the stone would stop being a sound design: the facets no longer close, the girdle disappears or gets less than half as thick, the table sits below the top of the girdle, a tier loses facets, facets become too small to cut, or a tier that follows a relation cannot follow it any more.",
            "The inline comparison shows the shifted geometry and verdict where it can be drawn, so you can see what goes wrong.",
            "A row held at a limit shows (held) after its new angle: an angle never crosses the horizontal and is kept between 1 and 89.5 degrees.",
        ])
        .why("When Shift alone is not valid, the dialog adds: Shift alone is not valid here. Use Optimize. That is the next lesson.")
        .allow(TOOLS),
    )
}

fn retarget_optimize() -> Guide {
    Guide::new(
        "optimizing-retarget-optimize",
        "Retarget: Optimize Mode",
        "Let Retarget search for the best crown and pavilion angles in the new material, pick a candidate and apply it.",
        GuideCategory::Optimizing,
    )
    .starting(StartingState::Template(RICH))
    .step(
        GuideStep::new(
            "Choose the material",
            "Start the design in sapphire.",
        )
        .actions([
            "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1).",
            "Set Material to Sapphire. It applies at once.",
        ])
        .check("the Stone tab shows Sapphire, with its RI and critical angle (Critical) chips beside it.")
        .goal(Goal::Material("Sapphire".to_owned()), "the material set to Sapphire")
        .highlight("stone_tab")
        .allow(SETTINGS),
    )
    .step(
        GuideStep::new(
            "Shift or Optimize",
            "Shift is a formula. Optimize starts from it and then searches.",
        )
        .actions([
            "Shift makes the pavilion just steep enough to stay safe in the new material. Optimize starts from the Shift result and moves every crown and pavilion angle on its own, inside a range you choose, looking for the best score in the new material.",
            "It can find a valid stone when the formula's result is not valid, and a more brilliant one than the formula gives, because it looks at what the angles do to the light. No pavilion facet ends with less than the margin Shift guards: 2 degrees, or what the facet had before if that was less.",
            "It never tilts the table or culet, moves the girdle or a tier whose angle follows a relation; it keeps at least half the girdle thickness and every original meet. The depths of the table and culet can follow the meets. With Keep the Design's Look (on by default) every facet row also keeps its share of the crown or pavilion within a fifth, and the rows keep their order.",
        ])
        .why("The search is seeded, not random: the same design, settings and target give the same candidates every time. It runs only when you press Search, in the background.")
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Search and apply",
            "Search for candidates in quartz, pick one and apply it.",
        )
        .actions([
            "Click [[Retarget...]] on the command bar.",
            "Set Target Material to Quartz, inspect [[1. Shift]], then select [[2. Optimize]]. The shifted stone stays on the left; the right waits for a candidate.",
            "Leave [[Objective]] on Balanced and [[Range]] on 6 degrees either side, and set [[Effort]] to Quick (100 steps). These three show in the Advanced interface; the lesson shows them for now.",
            "Click [[Search for Better Angles]]. A line names the stage and how far it has got; [[Cancel]] stops the search without closing the dialog.",
            "Under [[Results (Click One to See It)]] up to three candidates are listed, the ones that keep the design's look first, each group best score first; one that changes the look is marked Look changed. Click one: the table, the verdict and the comparison switch to it. Only valid candidates are listed.",
            "Click [[Apply]]. It stays dim until a candidate is picked. This lesson goes on when the design has changed, and the dialog closes itself.",
        ])
        .check("the tier table shows the candidate's angles and the Stone tab shows Quartz.")
        .why("Searching and picking change nothing. Apply commits the candidate's angles, heights and the material as one undo step.")
        .goal(
            Goal::All(vec![
                Goal::Material("Quartz".to_owned()),
                check("pavilion mains moved", pavilion_has_moved),
            ]),
            "the design retargeted to Quartz",
        )
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Undo the retarget",
            "One undo takes everything back, however the angles were found.",
        )
        .actions(["Press Ctrl+Z, or click [[Undo]] on the command bar."])
        .check("the pavilion main is back at its angle and the material is Sapphire again.")
        .goal(
            check("the retarget undone", retarget_is_undone),
            "the retarget undone",
        )
        .highlight("retarget_button")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Reading the results",
            "Each candidate shows the figures that decided its place.",
        )
        .actions([
            "Each candidate shows its score (higher is better), windowing, brilliance, extinction, the share of the rough the finished stone gives up (yield loss) and the word Valid.",
            "A note under the summary says how many results were dropped by the validity check, and why. If the search found nothing better than where it started, the note says what to try: a wider range, another objective, more steps.",
            "Before you press [[Search for Better Angles]] the dialog times one step and tells you how long the search will take.",
        ])
        .allow(TOOLS),
    )
}

fn sweep() -> Guide {
    Guide::new(
        "optimizing-sweep",
        "Angle Sweep",
        "Try one tier's angle over a range, read the table of figures for every angle and use the best one.",
        GuideCategory::Optimizing,
    )
    .starting(StartingState::Template(RICH))
    .step(
        GuideStep::new(
            "What a sweep tells you",
            "A sweep answers: what does 40.5 degrees do to this pavilion compared with 41.5?",
        )
        .actions([
            "It tries one tier's angle over a range, one angle after another, on a private copy of the design.",
            "You get a table with a row for every angle, a chart of the figures against the angle, and the same rows as CSV text.",
            "Your design does not change while the sweep runs. Only the Use button changes it.",
        ])
        .why("The table, the culet and a girdle tier cannot be swept, and neither can a tier whose angle follows a relation. A sweep tries at most 200 angles.")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Run a sweep and use an angle",
            "Sweep the pavilion mains, then make the best angle the real one.",
        )
        .actions([
            "Choose [[Edit]] > [[Angle Sweep...]] You can also press Ctrl+K and type sweep.",
            "Set Tier to the Pavilion Main entry. Set From to 38, To to 42 and the step to 1. The line under the form says how many angles it tries and about how long it takes.",
            "Click [[Run Sweep]]. A bar shows how many angles are done. Cancel keeps the rows already finished.",
            "Read the table. The best figure in each column is bold and green. The row marked Current is your design as it is.",
            "Click a row that is not Current. The button at the bottom then names it, for example Use 42.00\u{b0}. Click it.",
            "This lesson goes on when the tier has its new angle. Then press [[Close]] (or Esc) to leave the dialog.",
        ])
        .check("the Pavilion Main row of the tier table shows a new angle.")
        .why("Brilliance, windowing and extinction are scored looking straight down on the table, under the grading tray. Higher brilliance is better; lower windowing and extinction are better. An angle that gives no stone has a Not valid row with the reason under Notes. Esc closes the dialog, and stops a running sweep first.")
        .goal(
            check("pavilion mains moved", pavilion_has_moved),
            "a sweep angle used on the Pavilion Main",
        )
        .highlight("tier_table")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "Undo it",
            "Using a sweep angle is one undo step.",
        )
        .actions(["Press Ctrl+Z, or click [[Undo]] on the command bar."])
        .check("the pavilion main is back at its first angle.")
        .goal(
            check("the pavilion main back", pavilion_is_back),
            "the pavilion main back at its first angle",
        )
        .highlight("tier_table")
        .allow(TOOLS),
    )
    .step(
        GuideStep::new(
            "The chart, the tilt option and the CSV",
            "The same run gives you more than the table.",
        )
        .actions([
            "The chart draws one line per figure over the angles. Each line is scaled to its own lowest and highest value, so compare their shapes, not their heights. The legend under it gives the real numbers. The buttons above the chart switch a line on and off, and a click on the chart selects the nearest angle.",
            "Also Average the Tilt Performance (Slower) adds the tilt brilliance, windowing and extinction of the Tilt Performance graph to every angle, which takes noticeably longer for every angle.",
            "[[Copy CSV]] puts the table on the clipboard and [[Save CSV...]] writes it to a file for a spreadsheet.",
        ])
        .why("The rows are not saved with the design and are gone when the dialog closes. The figures are measured table up under the Grading tray; confirm a choice with the Tilt Performance graph.")
        .allow(TOOLS),
    )
}
