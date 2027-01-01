//! The library: importing designs, searching and filtering, loading a design into the editor, and
//! the Rough Planner.

use super::{FILES, VIEWPORT, event};
use crate::guide::{
    Goal, Guide, GuideCategory, GuideStep, StartingState, UiFact,
    tutorials::viewing_events::{
        ASC_EXPORTED, DESIGN_REPLACED, LIBRARY_DESIGN_SELECTED, LIBRARY_IMPORTED,
        LIBRARY_RANGE_SET, LIBRARY_SEARCH_CLEARED, LIBRARY_SEARCHED, LIBRARY_SHAPE_OR_GEAR_CHOSEN,
        LIBRARY_SORTED, ROUGH_PLAN_FINISHED, ROUGH_PLANNER_OPENED,
    },
};

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![
        import(),
        search(),
        filters(),
        load_design(),
        rough_planner(),
    ]
}

fn import() -> Guide {
    Guide::new(
        "library-import",
        "Import Designs into the Library",
        "Bring an .asc, .gem, .gcs or .psdd file into your local library.",
        GuideCategory::Library,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "Make a file to import",
            "Import needs a design file. This one writes one from the design on screen.",
        )
        .actions([
            "Choose [[File]] > [[Export Edited .asc...]] in the command bar.",
            "In the Save dialog choose a folder you will find again, then click [[Save]].",
        ])
        .check("A toast says Exported the edited design to the path you chose.")
        .why("You can also import a file you already have: .asc, a GemCAD .gem, a Gem Cut Studio .gcs or a .psdd design.")
        .goal(event(ASC_EXPORTED), "An .asc file written")
        .highlight("export_asc_button")
        .allow(FILES),
    )
    .step(
        GuideStep::new(
            "Import it",
            "The Import panel opens over the window, so this step carries everything you need.",
        )
        .actions([
            "Click [[Import]] at the top right of the window.",
            "Click [[Choose File...]] and pick the .asc file you just wrote.",
            "Wait for the import to finish. To import a whole folder instead, tick Include Subfolders first, then click [[Choose Folder...]]",
        ])
        .check("A toast and the status line at the top report what was imported, and the new design is selected in the library list.")
        .why("A .gem or .gcs file is converted to .asc cutting instructions, and the original file stays attached to the design. A file with the same name as one already in the library asks before it replaces it.")
        .goal(event(LIBRARY_IMPORTED), "A design imported")
        .highlight("library_import")
        .allow(FILES),
    )
    .step(
        GuideStep::new(
            "Previews",
            "After an import the program asks whether to draw pictures of the new designs.",
        )
        .actions([
            "Full Render makes front and top preview images with the selected preview renderer. Path-Traced favors optical accuracy; Ray-Traced makes faster, approximate previews.",
            "Quick (Solid) draws a flat-shaded picture of each in moments.",
            "Quick (Ray-Traced) makes a local draft preview without changing the saved choice of preview renderer.",
            "Skip draws nothing; you can make previews later from the Library menu or a design's right-click menu.",
            "Tick Remember My Choice to stop being asked.",
        ])
        .why("Every control is unlocked again."),
    )
}

fn search() -> Guide {
    Guide::new(
        "library-search",
        "Search the Library",
        "Find a design by title, designer or note, and select it to read its details.",
        GuideCategory::Library,
    )
    .starting(StartingState::CurrentDesign)
    .step(
        GuideStep::new(
            "The library list",
            "The library list on the left shows every design that matches your search and filters.",
        )
        .actions([
            "Its header reads [[Library]] (N of M): N designs are listed, of the M that match your search and filters. The list shows at most 1000 at a time.",
            "If the list is empty, run the tutorial Import Designs into the Library. It brings designs in from a file, so there is something to find.",
        ])
        .highlight("library_search")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Type in the search box",
            "The search box matches a design's title, designer, design ID and the notes of its tiers.",
        )
        .actions([
            "Put the cursor in the field at the top (or press Ctrl+F) and type a few letters of a title or a designer.",
        ])
        .check("The list shortens and both numbers in the header change.")
        .why("The Shape and Gear drop-downs next to the box narrow the list further.")
        .goal(event(LIBRARY_SEARCHED), "A search typed")
        .highlight("library_search")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Clear it",
            "A small cross appears in the box once there is text in it.",
        )
        .actions(["Click the cross at the right end of the search box."])
        .check("The whole list is back.")
        .why("Deleting the last letter with the Backspace key empties the box too.")
        .goal(event(LIBRARY_SEARCH_CLEARED), "The search box emptied")
        .highlight("library_search")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Select a design",
            "Selecting a design shows its details and its stone in the picture.",
        )
        .actions(["Click a card in the library list."])
        .check("The detail header shows the title, the designer and a row of chips for shape, gear, facets, proportions and refractive index.")
        .why("Right-click a card for more: Generate Previews, Compute Tilt Curves, Ignore, Exclude from Planner and Build This Design. Outside a tutorial a click also opens the design in the editor when nothing would be lost; this step holds that back.")
        .goal(event(LIBRARY_DESIGN_SELECTED), "A design selected")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Done",
            "To work on the selected design, open it in the editor: see the tutorial Load a Design into the Editor.",
        )
        .why("Every control is unlocked again."),
    )
}

fn filters() -> Guide {
    Guide::new(
        "library-filters",
        "Filter and Sort the Library",
        "Narrow the library by shape, gear and ranges, and put it in the order you like.",
        GuideCategory::Library,
    )
    .starting(StartingState::CurrentDesign)
    .step(
        GuideStep::new(
            "Pick a shape",
            "The Shape drop-down keeps only designs of one shape classification.",
        )
        .actions(["Open the [[Shape]] drop-down next to the search box and choose a shape."])
        .check("The list shortens. Choosing All Shapes puts it back.")
        .why("The Gear drop-down next to it does the same for the index gear: the number of teeth the design is cut on.")
        .goal(event(LIBRARY_SHAPE_OR_GEAR_CHOSEN), "A shape or gear chosen")
        .highlight("library_filters")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Range filters",
            "The Advanced Filters panel opens over the window, so this step carries everything you need.",
        )
        .actions([
            "Click [[Filters]], to the right of the Sort drop-down.",
            "Drag a handle of the [[Refractive Index]] slider and let go. The panel's first line counts how many designs match.",
            "Click outside the panel to close it.",
        ])
        .check("The Filters button turns amber with a dot while a filter is active.")
        .why("Each slider spans the range your catalog really has. RI Match centers a tolerance band on a refractive index, and Use Current Material takes the one in the viewport. Tilt Performance filters narrow by windowing, extinction or brilliance.")
        .goal(event(LIBRARY_RANGE_SET), "A range filter changed")
        .highlight("library_filters")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Sort the list",
            "The Sort drop-down puts the list in an order.",
        )
        .actions(["Open the [[Sort]] drop-down and choose [[Newest]]."])
        .check("The designs added last are at the top.")
        .why("The other orders are Library Order, Title and Recently Edited. Sorting works on the designs the filters leave. If the list is empty, no design matches the shape you chose in step 1: choose All Shapes to see the order.")
        .goal(event(LIBRARY_SORTED), "The sort order changed")
        .highlight("library_filters")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Put everything back",
            "An active filter is easy to forget, so the Filters button stays amber until you clear it.",
        )
        .actions([
            "Click [[Filters]], then [[Reset Filters]] at the bottom of the panel, then click outside the panel.",
            "Choose [[All Shapes]] and [[All Gears]] in the two drop-downs, take off a tag chip if one is lit, and clear the search box.",
        ])
        .check("The [[Filters]] button is no longer amber, the drop-downs read [[All Shapes]] and [[All Gears]], no tag chip is lit and the search box is empty.")
        .why("The sort order is not a filter, so it can stay as it is. If nothing narrows the list any more, this step is already done.")
        .goal(Goal::Ui(UiFact::LibraryNarrowed(false)), "Nothing narrows the list")
        .highlight("library_filters")
        .allow(VIEWPORT),
    )
}

fn load_design() -> Guide {
    Guide::new(
        "library-load-design",
        "Load a Design into the Editor",
        "Pick a design in the library and open it in the editor.",
        GuideCategory::Library,
    )
    .starting(StartingState::CurrentDesign)
    .step(
        GuideStep::new(
            "Open a design",
            "A click on a design in the library list opens it in the editor when nothing would be lost.",
        )
        .actions([
            "Click a card in the library list. If the list is empty, run the tutorial Import Designs into the Library.",
            "If a line above the tier table says the design is shown view-only, the design on screen has unsaved changes: Edit This Design on that line opens the clicked design after asking what to do with them, and the button that starts with Back keeps your own design.",
        ])
        .check("The tiers of the design are in the tier table of the Tiers tab and its stone is in the picture.")
        .why("A click also only shows the design while a Deep Solve, Optimize or Angle Sweep runs.")
        .goal(event(DESIGN_REPLACED), "A design loaded")
        .allow(FILES),
    )
    .step(
        GuideStep::new(
            "Where the design comes from",
            "The design is built from the entry's own file.",
        )
        .actions([
            "The editor reads the entry's .asc file; without one its .gem, and without that its .gcs.",
            "An entry with only an angle table is rebuilt from the table with placeholder depths, so solve it before you trust it.",
        ])
        .why("A design read from an .asc file has every tier pinned to the depth the file gives.")
        .allow(FILES),
    )
    .step(
        GuideStep::new(
            "What loading does not do",
            "Loading never changes the library entry.",
        )
        .actions([
            "Your edits belong to the design in the editor. Save writes them to a .psdd file and updates the library entry; Export Edited .asc writes a file and leaves the library alone.",
            "The status strip may offer to set the material when the design's refractive index matches a built-in one.",
        ])
        .why("Every control is unlocked again."),
    )
}

fn rough_planner() -> Guide {
    Guide::new(
        "library-rough-planner",
        "The Rough Planner",
        "Model a piece of rough and find the heaviest ways to cut stones from it.",
        GuideCategory::RoughPlanning,
    )
    .starting(StartingState::CurrentDesign)
    .step(
        GuideStep::new(
            "Open the Rough Planner",
            "The planner is a window of its own, so you can keep working in the library beside it.",
        )
        .actions(["Choose [[Library]], then [[Plan Rough...]] in the menu bar."])
        .check("A window opens with the step cards on the left, a 3D view in the middle and the layouts on the right.")
        .why("Closing the window only hides it: the model and the layouts stay until you quit. Its inputs are not remembered between launches, so save a plan you want to keep.")
        .goal(event(ROUGH_PLANNER_OPENED), "The Rough Planner opened")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Model the rough",
            "The [[Rough]] card describes the piece you hold.",
        )
        .actions([
            "Choose [[Block]], [[Cylinder]], [[Pebble]] or [[3D Scan]], then type its size in millimeters ([[Rough X]], [[Rough Y]] and [[Rough Z]] for a block).",
            "The live readout under the material shows the model's volume and weight in carats. Type your scale's weight over the [[Carat]] field to see a weight check, and [[Fit to Weight]] scales the model to it.",
            "Open the [[Shape Cuts]] card to take flat cuts off the shape with [[Edge]], [[Corner]] and [[Face]], or click an edge, a corner or a face in the 3D view.",
        ])
        .why("Quartz is the default material. Only materials with a known specific gravity are listed, because the specific gravity turns volume into carats.")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Plan",
            "The [[Plan Settings]] card says how many different designs and how many stones a layout may hold, and which designs to use.",
        )
        .actions([
            "Set [[Designs, up to]] to 1 to get the best layouts of a single design for this rough. Leave [[Stones, up to]] at [[No limit]] to let the planner fit as many stones as yield the most weight, or set the most stones you want to cut.",
            "Leave [[Candidate designs]] on [[Filter]], which uses the designs the library shows now. Narrow the library with a short search first so the first run is quick.",
            "Click [[Plan]], or press Ctrl+Enter.",
        ])
        .check("The stage line and a percentage show the progress, then up to ten layout cards appear on the right.")
        .why("The first plan measures every design it may use, once, and keeps the measurements, so later plans start straight away. If the rough is not valid, no plan starts and the red line above [[Plan]] says why.")
        .goal(event(ROUGH_PLAN_FINISHED), "A plan finished")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Read the layouts",
            "Each card is one layout, ranked by the weight of finished stone.",
        )
        .actions([
            "Show in Library filters the library to the designs of the layouts.",
            "[[Save All...]] (or [[Save 2 Starred...]] once you star layouts) keeps plans; the [[Saved Plans]] tab in the right column reopens them, and a plan can be shared as a file.",
            "A design that keeps winning but that you do not want to cut can be excluded with Exclude from Planner, in the ... menu of its row.",
        ])
        .why("Every control is unlocked again."),
    )
}
