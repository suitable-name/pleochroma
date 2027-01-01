//! Web overlays for the program-wide lessons of the learning path: the Simple | Advanced
//! interface mode, the command palette, the keyboard, the manual, the glossary, and the Interface
//! Scale, High Contrast and Larger Handles preferences.
//!
//! Every `from` text below is a line of the catalogue's lesson, word for word; a test applies
//! each overlay to the catalogue and fails when one no longer matches. On the web the Simple |
//! Advanced switch is the pill in the header and the Interface choices of Preferences, the page
//! starts in Simple, and the "What Simple hides" list names the controls the browser's Simple
//! parks behind `GuideModel.shows-advanced()`. The palette opens with Ctrl+K and Edit > Command
//! Palette..., the view tabs are Render, Solid and Diagram, the manual is the User Guide dialog,
//! and the glossary is the Glossary dialog, which searches the terms as you type and has no
//! hover notes. Preferences (Edit > Preferences..., Ctrl+,) has an Interface Scale combo whose
//! Automatic follows the browser's zoom and the system's display scaling; a pick redraws the page
//! at once and is kept in this browser. Its Appearance section holds the High Contrast switch,
//! which takes effect at once everywhere on the page and is kept in this browser. Its Direct
//! Manipulation section holds the Larger Handles switch: the Solid tab above the picture draws
//! the bigger handles, its hint line under the toolbar names each one once a facet is selected,
//! and the choice is kept in this browser.

use super::overlay::{GuideOverlay, StepOverlay, render_tab_goal};
use crate::guide::{
    Goal, Group, Perform,
    viewing_events::{HELP_OPENED, PALETTE_OPENED},
};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![
        keyboard(),
        help_viewer(),
        command_palette(),
        glossary(),
        high_contrast(),
        interface_scale(),
        larger_handles(),
        interface_mode(),
    ]
}

fn keyboard() -> GuideOverlay {
    GuideOverlay::new("app-keyboard-shortcuts")
        .step(
            StepOverlay::of("Keys you will use")
                .line(
                    "You never need to learn these, because the command palette finds the actions of the page you are on. These are the ones people use all day.",
                    "You never need to learn these, because every action is also in the menus. These are the ones people use all day.",
                )
                .line(
                    "File: Ctrl+N new, Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as.",
                    "File: Alt+N new, Ctrl+O open, Ctrl+S save the design, Ctrl+Shift+S save the .asc.",
                )
                .line(
                    "Places: Ctrl+1, Ctrl+2 and Ctrl+3 switch the three top tabs, and Ctrl+E folds and unfolds the side panel of the Design place.",
                    "Tabs: Alt+1, Alt+2 and Alt+3 switch to the [[Render]], [[Solid]] and [[Diagram]] tabs.",
                )
                .line(
                    "Picture: 1, 2, 3, 4 and 5 switch the view mode, and S toggles Slice.",
                    "Solid tab: S toggles Slice, and Enter keeps and F flips a provisional slice.",
                )
                .drop_line("Search: Ctrl+F searches the library, and Ctrl+Shift+F filters the tier table.")
                .line(
                    "Everywhere: Ctrl+K opens the palette, Ctrl+, Preferences, F1 help for the screen, Esc backs out, and ? shows every shortcut.",
                    "Everywhere: Esc backs out, and ? shows every shortcut.",
                ),
        )
        .step(
            StepOverlay::of("Switch the view with a key")
                .line(
                    "The number keys choose the picture's view mode.",
                    "Alt and a number key choose the view tab.",
                )
                .line("Press 4 for the Diagram view.", "Press Alt+3 for the Diagram view."),
        )
        .step(
            StepOverlay::of("And back")
                .line(
                    "The keys 1 to 5 select Solid, Path-Traced, Solid and Path-Traced, Diagram and Ray-Traced.",
                    "Alt+1, Alt+2 and Alt+3 select [[Render]], [[Solid]] and [[Diagram]].",
                )
                .line("Press 1 for the Solid view.", "Press Alt+2 for the Solid view."),
        )
        .step(
            StepOverlay::of("Fold the side panel")
                .retitle("Open the Render tab")
                .highlight("live_render_tab")
                .goal_with_perform(render_tab_goal(), "The Render view", Perform::ViewMode(1))
                .line(
                    "Ctrl+E folds the side panel of the Design place away to its rail, so the picture takes the room, and unfolds it again.",
                    "Alt+1 opens the Render tab and Alt+2 returns to the Solid tab.",
                )
                .line("Press Ctrl+E.", "Press Alt+1.")
                .line(
                    "Press Ctrl+E again to bring the panel back.",
                    "Press Alt+2 to come back to the Solid tab.",
                )
                .line(
                    "The panel folds to a narrow rail, and the second press shows it again.",
                    "The Render view opens, and the second press brings back the Solid tab.",
                )
                .drop_line("From Cutting Instructions or Files & Downloads, Ctrl+E goes to the Design place first."),
        )
        .step(StepOverlay::of("Done").line(
            "The palette's rows show the key of each command, so it teaches you the shortcuts as you use it.",
            "The menus show the key of each command, so they teach you the shortcuts as you use them.",
        ))
}

/// The desktop's manual window is the browser's User Guide dialog: its sections, its menu item
/// and its Close button. The browser has no page help, so that step is left out.
fn help_viewer() -> GuideOverlay {
    GuideOverlay::new("app-help-viewer")
        .title("The User Guide")
        .summary("Read the User Guide inside the page: how to start, edit, solve, show and save a design, and what the browser keeps.")
        .step(
            StepOverlay::of("The manual is in the program")
                .retitle("The guide is in the page")
                .line(
                    "Every chapter of the manual is built into the program, so Help works without any file beside it.",
                    "The User Guide is part of the page: one dialog with a short section for each part of the work.",
                )
                .line(
                    "The help window has the chapter list on the left, with the sections of the open chapter under it, and a search box at the top.",
                    "Its sections run from Start a Design to Limits: starting, editing with the tier table and the inspector, solving, the views, the mouse, saving and exporting, what the browser remembers, and what it does not have.",
                )
                .line(
                    "Back and Forward walk your trail, like a browser.",
                    "Each section is a heading with a short text under it; scroll to read on.",
                )
                .drop_line("A link to another chapter opens in the same window."),
        )
        .step(
            StepOverlay::of("Open the manual")
                .retitle("Open the User Guide")
                .line(
                    "The manual opens in a window of its own, so this panel stays where it is.",
                    "The User Guide opens as a dialog over the page.",
                )
                .line(
                    "Choose Help, then User Manual in the menu bar.",
                    "Choose [[Help]], then [[User Guide]] in the menu bar.",
                )
                .line(
                    "A window titled Help opens on the contents page.",
                    "A dialog titled User Guide opens, starting with Start a Design.",
                )
                .goal(Goal::Event(HELP_OPENED.to_owned()), "The User Guide opened"),
        )
        .omit("Help for this screen")
        .step(
            StepOverlay::of("Search the manual")
                .retitle("Read and close the guide")
                .line(
                    "The search box finds sections, not only chapters.",
                    "The User Guide is a reference to come back to whenever you need it.",
                )
                .line(
                    "In the help window, click Search the Manual, or press Ctrl+F in it, and type a word, for example mast.",
                    "Scroll to Limits, the last section, to see what the browser build does not have.",
                )
                .line(
                    "Click a result to open that section.",
                    "Press Esc, or click [[Close]], to come back to the page.",
                ),
        )
}

/// The browser's command palette: Ctrl+K or Edit > Command Palette... opens it, the tabs are
/// Render, Solid and Diagram, and Toggle Slice Mode names the Solid tab as its reason.
fn command_palette() -> GuideOverlay {
    GuideOverlay::new("app-command-palette")
        .step(
            StepOverlay::of("A search box for the page's actions")
                .line(
                    "Press Ctrl+K (or Ctrl+Shift+P, or choose [[Edit]], then [[Command Palette...]]) to open it. The cursor is already in its search box.",
                    "Press Ctrl+K (or choose [[Edit]], then [[Command Palette...]]) to open it. The cursor is already in its search box.",
                )
                .line(
                    "Type a few letters of the action's name. The letters only have to appear in order, so sv finds Save and dsolve finds Deep Solve.",
                    "Type a few letters of the action's name. The letters only have to appear in order, so sv finds the Save commands and dsolve finds [[Deep Solve]].",
                )
                .allow_add(&[Group::Advanced]),
        )
        .step(
            StepOverlay::of("Run a command")
                .line(
                    "While the palette is open this panel stays visible at the top right of the window, so you can keep reading it.",
                    "While the palette is open this panel stays visible over it, so you can keep reading it.",
                )
                .line(
                    "Check that the highlighted row reads Diagram View, then press Enter.",
                    "Check that the highlighted row reads [[Diagram Tab]], then press Enter.",
                )
                .line(
                    "The Diagram view shows three flat panels, and the palette has closed.",
                    "The [[Diagram]] tab shows three flat panels, and the palette has closed.",
                )
                .goal(
                    Goal::All(vec![
                        Goal::Event(PALETTE_OPENED.to_owned()),
                        Goal::ViewMode(3),
                    ]),
                    "The Diagram tab chosen from the palette",
                ),
        )
        .step(
            StepOverlay::of("Dim rows explain themselves")
                .line(
                    "Open the palette and type slice. While the Diagram view shows, [[Toggle Slice Mode]] is dim and says Leave the Diagram view first.",
                    "Open the palette and type slice. While the Diagram tab shows, [[Toggle Slice Mode]] is dim and says Open the [[Solid]] tab first.",
                )
                .line(
                    "Close the palette with Esc, and press 1 to go back to the Solid view.",
                    "Close the palette with Esc, and press Alt+2 to go back to the Solid tab.",
                ),
        )
}

/// The browser's Glossary dialog: Help > Glossary opens it, Search the Terms narrows the list
/// as you type, and Esc or Close returns to the page. The browser has no hover notes and no
/// manual, so the lesson leaves the hover-note line out and sends the learner back to Help.
fn glossary() -> GuideOverlay {
    GuideOverlay::new("app-glossary")
        .summary("Look up the words of cutting and optics that the program uses.")
        .step(
            StepOverlay::of("Words of the craft")
                .line(
                    "The glossary explains the words the manual and the program use for cutting and for optics.",
                    "The glossary explains the words the program uses for cutting and for optics.",
                )
                .drop_line("Many hover notes end with See the glossary."),
        )
        .step(StepOverlay::of("Done").line(
            "The glossary is in the manual too, as its first appendix.",
            "Open it again from the [[Help]] menu whenever a word is new to you.",
        ))
}

/// The browser's High Contrast: the switch sits in the Preferences dialog's Appearance section,
/// takes effect at once everywhere on the page and is kept in this browser. The lesson keeps the
/// desktop's lines that hold on the web: Edit, Preferences... (Ctrl+,), Appearance, High
/// Contrast and Done are the browser's own, and the switch step keeps the goal that waits for
/// the switch and the close of Preferences.
fn high_contrast() -> GuideOverlay {
    GuideOverlay::new("prefs-high-contrast")
        .step(
            StepOverlay::of("What High Contrast changes").line(
                "It takes effect at once, in the main window and in the Compare and [[Rough Planner]] windows, including windows opened later.",
                "It takes effect at once, everywhere on the page.",
            ),
        )
        .step(StepOverlay::of("Switch it on").line(
            "The choice is saved at once and comes back the next time you start the program.",
            "The choice is saved at once in this browser and comes back the next time you open the page.",
        ))
}

/// The browser's Interface Scale: a pick redraws the page at once and is kept in this browser,
/// and Automatic follows the browser's zoom and the system's display scaling. The lesson has no
/// restart and no environment variable to name.
fn interface_scale() -> GuideOverlay {
    GuideOverlay::new("prefs-interface-scale")
        .step(
            StepOverlay::of("How the scale works")
                .line(
                    "The choices are Automatic, which follows your system's display scaling, and 75, 90, 100, 110, 125, 150, 175 and 200 percent.",
                    "The choices are [[Automatic]], which follows your browser's zoom and your system's display scaling, and 75, 90, 100, 110, 125, 150, 175 and 200 percent.",
                )
                .line(
                    "The scale is applied when the program starts, so a change takes effect after a restart.",
                    "The page redraws at the new scale at once.",
                )
                .line(
                    "Picking and dragging in the viewport use the same scale, so a scaled window still hits what it shows.",
                    "Picking and dragging in the picture use the same scale, so a scaled page still hits what it shows.",
                )
                .line(
                    "If you have set the SLINT_SCALE_FACTOR environment variable yourself, your value is used and this choice is ignored.",
                    "The zoom of your browser still applies on top of the choice.",
                ),
        )
        .step(
            StepOverlay::of("Choose a scale")
                .line(
                    "Choose [[Automatic]] again if you do not want the new size at the next start, then click [[Done]].",
                    "Choose [[Automatic]] again if you prefer the size your browser gives, then click [[Done]].",
                )
                .line(
                    "A note under the drop-down says it takes effect after a restart.",
                    "The page redraws at the new size.",
                ),
        )
        .step(StepOverlay::of("Done").line(
            "Close and reopen the program to see a new scale.",
            "The choice is saved in this browser and comes back the next time you open the page.",
        ))
}

/// The browser's Larger Handles: the switch sits in the Preferences dialog's Direct Manipulation
/// section, applies at once and is kept in this browser. The Solid tab above the picture draws
/// the bigger handles, and the hint line under its toolbar names each one once a facet is
/// selected. The lesson keeps the desktop's lines that hold on the web and names the Solid tab
/// and the saved choice as this browser has them.
fn larger_handles() -> GuideOverlay {
    GuideOverlay::new("prefs-larger-handles")
        .step(
            StepOverlay::of("Select a facet")
                .line(
                    "Click a facet of the stone in the Solid view.",
                    "Open the [[Solid]] tab above the picture and click a facet of the stone.",
                )
                .allow_add(&[Group::ViewTabs]),
        )
        .step(StepOverlay::of("Done").line(
            "The choice is saved and comes back the next time you start the program.",
            "The choice is saved in this browser and comes back the next time you open the page.",
        ))
}

/// The browser's Simple | Advanced switch: the pill in the header and the two Interface choices
/// of the Preferences dialog are one switch, and the page starts in Simple. The two switch steps
/// keep the desktop's pill-only instructions, the `mode_switch` outline and the switch events.
/// The "What Simple hides" step lists the controls the browser's Simple parks behind
/// `GuideModel.shows-advanced()`: the export, the Baseline menu of the command bar, the Tilt
/// Curve buttons, the Deep Solve part and the rows of the Optimize tab, the tier table's filter
/// box and row actions, and the rarely used rows of the Tier, Preform and Stone tabs, Design
/// Settings, Retarget and Render Settings. While the step is open the advanced controls stay on
/// screen, so the why keeps its first sentence and drops the desktop's Preview As note.
fn interface_mode() -> GuideOverlay {
    GuideOverlay::new("prefs-interface-mode")
        .step(StepOverlay::of("Two interfaces").line(
            "A new installation starts in Simple.",
            "The page starts in Simple until you choose Advanced.",
        ))
        .step(
            StepOverlay::of("What Simple hides")
                .line(
                    "Simple hides the Tilt Chart button, the RI Override and [[Preview As...]] of the Stone tab, the Viewer card and the [[Tilt]], [[Turn]] and [[Spin]] rows of the Lighting tab, and the advanced rows of the Render tab: library thumbnails, motion preview resolution, live and local compute and max ray bounces. In the tier editor it also hides the Tune, Run, Trials and [[Variants]] parts of the [[Optimize]] and [[History]] tabs.",
                    "Simple hides [[Export .gcs]] in the [[File]] menu, the [[Baseline]] menu of the command bar, the [[Tilt Chart]] buttons, the Deep Solve part and the [[Evaluation Budget / Seed]], [[Polish]], [[Only Selected Tiers]] and [[Vary Anchored Tiers]] rows of the [[Optimize]] tab, the tier table's filter box, [[Adopt All]], [[Steps / Mirror]] and [[Adopt Sel.]], and the rarely used rows of the Tier, Preform and Stone tabs, Design Settings, Retarget and Render Settings.",
                )
                .line(
                    "While this step is open, the advanced controls stay on screen, so you can see what Simple hides. The [[Advanced]] interface shows Preview As...; Simple hides it.",
                    "While this step is open, the advanced controls stay on screen, so you can see what Simple hides.",
                )
                .allow_add(&[Group::Advanced]),
        )
}
