//! The Rough Planner in depth (manual chapters 15 and 24): four lessons that follow the first one,
//! `library-rough-planner`, which opens the planner and runs a first plan.
//!
//! - `library-planner-model-rough`: the shapes, the 3D view, cutting in the picture, Undo and
//!   the mesh roughs.
//! - `library-planner-results`: layout cards, design rows, the Cut Plan and the library links.
//! - `library-planner-saved-plans`: saving layouts, opening a saved plan, exporting it.
//! - `library-planner-open-in-editor`: Open in Editor and what arrives on the bench.
//!
//! The planner is a window of its own, so none of its controls can be outlined from the guide
//! panel; every step names the control in words. What happens in the planner leaves no trace in
//! the design, so the steps wait for the events the desktop raises from `gui/rough_plan` (see
//! [`super::super::viewing_events`]). The lessons after the first one start by making a plan,
//! because a layout is what they are about.

use super::{FILES, VIEWPORT, event};
use crate::guide::{
    Goal, Group, Guide, GuideCategory, GuideStep, InspectorTab, StartingState,
    tutorials::viewing_events::{
        ROUGH_CUT_FROM_VIEW, ROUGH_CUT_PLAN_OPENED, ROUGH_DESIGN_SELECTED, ROUGH_MODEL_UNDONE,
        ROUGH_PLAN_EXPORTED, ROUGH_PLAN_FINISHED, ROUGH_PLAN_SAVED, ROUGH_PLANNER_OPENED,
        ROUGH_RESULT_SELECTED, ROUGH_SAVED_PLAN_OPENED, ROUGH_SHAPE_CHOSEN, ROUGH_SHOWN_IN_LIBRARY,
        ROUGH_STONE_OPENED, ROUGH_VIEW_MOVED,
    },
};

/// The Preform tab and Undo: the step that looks at the planned piece in the editor.
const PREFORM: &[Group] = &[Group::PreformTab, Group::History];

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![model_rough(), results(), saved_plans(), open_in_editor()]
}

/// The first step of the lessons that are about a layout: make a plan to read, save or open.
fn plan_a_layout() -> GuideStep {
    GuideStep::new(
        "Plan a Layout",
        "Layouts need a plan, so this lesson starts by making one.",
    )
    .actions([
        "Choose [[Library]], then [[Plan Rough...]] in the menu bar.",
        "Type a size in [[Rough X]], [[Rough Y]] and [[Rough Z]] (in millimeters), for example 18.4, 11 and 9.6.",
        "Use the arrows beside [[Designs, up to]] to choose 1 per layout, then click [[Plan]] or press Ctrl+Enter.",
    ])
    .check("Layout cards appear in the column on the right, up to ten; a small library or a narrow filter can give just one.")
    .why("The Rough Planner lesson explains every field of this form. A short search in the library first keeps the first plan quick, because the first plan measures every design it may use.")
    .goal(event(ROUGH_PLAN_FINISHED), "A plan finished")
    .allow(VIEWPORT)
}

fn model_rough() -> Guide {
    Guide::new(
        "library-planner-model-rough",
        "Model the Rough Shape",
        "Choose a rough shape, look at it from every side, cut it in the 3D view and take a cut back.",
        GuideCategory::RoughPlanning,
    )
    .starting(StartingState::CurrentDesign)
    .step(
        GuideStep::new(
            "Open the Planner",
            "The Rough Planner is a window of its own, and this lesson works in it.",
        )
        .actions(["Choose [[Library]], then [[Plan Rough...]] in the menu bar."])
        .check("A window opens with the rough on the left, a 3D view in the middle and the layouts on the right.")
        .why("The Rough Planner lesson covers the first plan. This one is about the model: its shape and the way you cut it.")
        .goal(event(ROUGH_PLANNER_OPENED), "The Rough Planner opened")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Choose a Shape",
            "The ROUGH section starts with four choices of shape.",
        )
        .actions([
            "Click [[Cylinder]]. [[Diameter]] and [[Length]] take the place of the three box sizes, and an Axis choice appears.",
            "Type 12 in [[Diameter]] and type 20 in [[Length]] (millimeters), pressing Enter after each. Axis Y, the default, is the direction the rod runs along.",
            "Pebble is the ellipsoid inscribed in the Rough X, Y and Z box, so it holds about half the volume of a Block of the same size.",
        ])
        .check("The readout under the material shows the model's volume and its weight in carats.")
        .why("Switching shape keeps the size as far as the shapes allow, and each switch is one undo step. 3D Scan is the fourth choice; the last step of this lesson is about it.")
        .goal(event(ROUGH_SHAPE_CHOSEN), "A shape chosen")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Look from Every Side",
            "The 3D view shows the rough you are modeling, and it is yours to turn.",
        )
        .actions([
            "Drag the picture with the left mouse button to orbit the rough, and roll the mouse wheel to zoom.",
            "Click [[Front]], [[Top]] and [[Side]] above the picture to snap the camera to those views.",
            "Click [[Reset]], or double-click anywhere blank in the picture, to go back to the starting view.",
        ])
        .check("The picture turns and zooms, and each view button snaps the camera at once.")
        .why("While you drag or roll the wheel the picture is drawn at half resolution and sharpens when you stop. Once you have clicked the picture, the arrow keys turn it, Plus and Minus zoom it and Home resets it.")
        .goal(event(ROUGH_VIEW_MOVED), "The view moved")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Cut in the Picture",
            "Flat cuts can be made in the 3D view itself, without the buttons.",
        )
        .actions([
            "Click [[Face from View]]. A banner over the picture reads Click a face \u{2014} Esc cancels.",
            "Move the pointer over the rough. When the hint says that the face will be cut flat, left-click there.",
            "On a block, an edge or a corner within a few pixels of the pointer can be clicked without Face from View.",
        ])
        .check("A numbered cut row appears under Shape Cuts, with how much it removes, and the cut face is tinted in the picture.")
        .why("A single click adds its cut after a moment, so that a double-click can add it at once. A cylinder and a pebble have no edges or corners, so +Edge and +Corner are dimmed for them, but a face cut works on every shape. Cuts are only made while the picture shows the Rough, and not while a plan runs.")
        .goal(event(ROUGH_CUT_FROM_VIEW), "A cut made in the picture")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Take the Cut Back",
            "Every finished edit of the model is one undo step.",
        )
        .actions([
            "Click the [[Undo]] arrow in the planner's header, beside New Rough, or press Ctrl+Z while no text box has the keyboard.",
            "Click the [[Redo]] arrow beside it, or press Ctrl+Y, to bring the cut back.",
        ])
        .check("The cut row disappears and the picture shows the rough without that cut.")
        .why("A step is adding or deleting a cut, switching the shape, finishing a size field with Enter, opening a saved plan or New Rough. The planner keeps 100 steps each way. New Rough in the header starts again with an empty block.")
        .goal(event(ROUGH_MODEL_UNDONE), "A model edit undone")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Roughs from a Scan",
            "A rough with a notch or a hollow can be imported as a mesh.",
        )
        .actions([
            "Click the [[3D Scan]] tile and pick a Wavefront .obj, an .stl or a .ply file. If [[Size (bounding box)]] on the scan card is far off, choose the unit in [[File units]] on the same card: the file is read again in that unit.",
            "A closed mesh is used as it is: stones keep out of the notches, and the weight and the yield use the mesh's own volume.",
            "A mesh that is open, crosses itself or has too many triangles falls back to its convex outline, and the status line says why.",
            "Add Inclusion... keeps stones clear of a flaw you know inside a mesh rough, and [[Fit to Weight]] scales the whole mesh to a weighed carat.",
        ])
        .why("A file that is read in the wrong unit is refused when it is smaller than 1 mm or larger than 2000 mm, and the message names the unit to try. Every control is unlocked again."),
    )
}

fn results() -> Guide {
    Guide::new(
        "library-planner-results",
        "Read the Planner's Layouts",
        "Pick a layout, a design and a Cut Plan, read the numbers on a card and find its designs in the library.",
        GuideCategory::RoughPlanning,
    )
    .starting(StartingState::CurrentDesign)
    .step(plan_a_layout())
    .step(
        GuideStep::new(
            "Pick a Layout",
            "Each card is one layout of stones in your rough, ranked by the weight of finished stone.",
        )
        .actions([
            "Click a card that is not outlined, if there is more than one. The card in view is outlined, and layout 1 is shown when a plan finishes; with one card, click [[Rough]] above the picture, then the card's header.",
            "Read its header: the rank, the total weight in carats, then the yield (the stones' volume as a share of the rough's volume) and the stone count.",
        ])
        .check("The 3D view shows that layout: the stones inside a faint glass volume of the rough.")
        .why("The Rough, Saw and Stones switches above the picture show or hide the rough, the amber saw pieces and the stones. Rough | Layout switches back to the model you are editing.")
        .goal(event(ROUGH_RESULT_SELECTED), "A layout picked")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Pick a Design",
            "A card has one row for each design it uses, most stones first.",
        )
        .actions([
            "Click a design row under the opened layout. Its text starts with the stone count, for example 2 \u{d7} Round Brilliant.",
            "Look at the picture: the stones of that design are outlined, and the color of each design matches the swatch on its row.",
        ])
        .check("The row is marked and its stones are outlined in the 3D view.")
        .why("Clicking a stone in the picture does the same, and clicking empty space clears the outline. Hover a stone to read its design, its weight and its slab, bar and piece number.")
        .goal(event(ROUGH_DESIGN_SELECTED), "A design picked")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Open the Cut Plan",
            "The Cut Plan is the written sawing order of a layout.",
        )
        .actions([
            "Click [[Cut Plan]] on a card.",
            "Read it from the top: the order of the cuts and what each one loses, then each slab, the bars cut from it and the pieces cut from each bar, with the design, size and weight of the stone in every piece.",
        ])
        .check("The cutting steps unfold under the card as text.")
        .why("The numbers restart at every level, and the hover text in the 3D view uses the same slab, bar and piece numbers. An exact single stone is not sawn, so its plan has no slabs: it names the design and the box around the stone.")
        .goal(event(ROUGH_CUT_PLAN_OPENED), "A Cut Plan opened")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Read the Numbers",
            "A card and its design rows carry more than the weight.",
        )
        .actions([
            "Under the stone count: the number of saw cuts and an upper estimate of the weight the saw turns to dust.",
            "Click [[All figures]] under the layout's main figures to show every design's Weight, Size, Ratios, Volume, Orientation, Fill, Optics; [[Hide figures]] folds them again.",
            "The summary line above the cards says how many layouts came from how many designs, and how long the plan took.",
            "Exclude from Planner, in the ... menu of a design row, keeps that design out of every later plan.",
        ])
        .why("The list is ranked by weight only, ties going to fewer stones, and at most three layouts share one set of designs. Beside the best mix of designs the planner also lists next-best mixes, so there are alternatives to compare. Weights and yields are an estimate for a rough that is clean, after your kerf and allowance.")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Find the Designs in the Library",
            "A layout uses designs from your library, and the library can show just those.",
        )
        .actions([
            "Click [[Show in Library]], under the cards, to list every design of the layouts in the library.",
            "To find one design, open the ... menu of its row and choose [[Show in Library]].",
        ])
        .check("The library list narrows under a banner that names the plan and how many designs it holds.")
        .why("A Clear link on the banner brings the whole list back. While the banner is on, Current Filter in the planner means exactly those designs.")
        .goal(event(ROUGH_SHOWN_IN_LIBRARY), "The designs shown in the library")
        .allow(VIEWPORT),
    )
}

fn saved_plans() -> Guide {
    Guide::new(
        "library-planner-saved-plans",
        "Save and Share Plans",
        "Save layouts as a plan, open the plan again and export it as a file.",
        GuideCategory::RoughPlanning,
    )
    .starting(StartingState::CurrentDesign)
    .step(plan_a_layout())
    .step(
        GuideStep::new(
            "Star and Save",
            "Nothing is saved unless you ask, and you choose which layouts to keep.",
        )
        .actions([
            "Mark layout 1 and layout 2, if there is one, with the star at the left of each card to keep them.",
            "Click the button that saves in the footer under the cards. It counts the stars, for example [[Save 1 Starred...]]; with no star it reads [[Save All...]] and saves every layout.",
            "A name row opens above the layouts with a suggested name. Click [[Save]].",
        ])
        .check("A line under the Layouts and Saved Plans tabs reads Saved, the number of layouts, and the name.")
        .why("Ctrl+S does the same as the save button, and saves every layout when none is starred. A saved plan holds the model and the settings the layouts were planned for, the material and the weighed carat, and the exact place of every stone.")
        .goal(event(ROUGH_PLAN_SAVED), "Layouts saved as a plan")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Open It Again",
            "The Saved Plans tab lists the plans in your library database.",
        )
        .actions([
            "Click the [[Saved Plans]] tab in the right column, or press Ctrl+O. The list takes the place of the layouts.",
            "Click the ... button on the card of the plan you just saved and choose [[Open]], or double-click the card.",
            "If the planner asks whether to replace unsaved layouts, click [[Replace]]. The layouts you starred are safe in the plan.",
        ])
        .check("A banner above the layouts names the saved plan and its date, and the left column holds the plan's rough and settings.")
        .why("Open puts the rough, the settings and the material back as one undo step and shows the layouts as they were saved; nothing is calculated again. Re-Plan in the banner plans again with the model and settings now in the left column. Layouts that were never saved are never replaced without asking.")
        .goal(event(ROUGH_SAVED_PLAN_OPENED), "A saved plan opened")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Share a Plan as a File",
            "A saved plan can leave the program as a file.",
        )
        .actions([
            "Click the [[Saved Plans]] tab, click the ... button on the plan's card and choose [[Export]].",
            "Choose a folder in the Save dialog, keep the suggested name, which ends in .psrd, and click [[Save]].",
        ])
        .check("A line under the Layouts and Saved Plans tabs says the plan was exported.")
        .why("A .psrd file is plain text. [[Import...]], under the list, reads one back as a new plan, in this program or in another copy of it. Rename in the same menu changes a plan's name in place, and Delete asks first.")
        .goal(event(ROUGH_PLAN_EXPORTED), "A plan exported")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Read the Status Chips",
            "A plan is checked against your library each time it is opened.",
        )
        .actions([
            "A deleted chip means the design is gone from the library. Its name stops being a link and its stones are drawn as plain gray boxes.",
            "A changed chip means the design is still there but its shape no longer matches the one the plan was made with. It is drawn with its current shape.",
            "A by title chip means the design's number is gone but one design has the same title and shape, so the planner uses that one. This is how a file from another library finds its designs.",
        ])
        .why("The full wording of each chip is on the line under the design's name. The plan does not record which designs were excluded from planning: that belongs to the library. Every control is unlocked again."),
    )
}

fn open_in_editor() -> Guide {
    Guide::new(
        "library-planner-open-in-editor",
        "From Plan to Editor",
        "Open a planned stone in the editor with the piece of rough it comes from.",
        GuideCategory::RoughPlanning,
    )
    .starting(StartingState::CurrentDesign)
    .step(plan_a_layout())
    .step(
        GuideStep::new(
            "Open a Stone in the Editor",
            "A layout can hand a stone to the editor, together with the rough it is cut from.",
        )
        .actions([
            "Click the card of layout 1 if it is not open; under its figures, [[Open in Editor]] opens the layout's first design.",
            "For another design, click the ... button on its row and choose [[Open in Editor]].",
            "If the design in the editor has unsaved changes you are asked to save, discard or cancel first.",
        ])
        .check("The main window shows the design, and a message names the stone and the layout it came from.")
        .why("The design opens as Load Selected opens it. The stone is the first one of that design in the layout. Open in Editor is dimmed while a plan runs and while a remote library is selected.")
        .goal(event(ROUGH_STONE_OPENED), "A planned stone opened in the editor")
        .allow(FILES),
    )
    .step(
        GuideStep::new(
            "Find the Planned Piece",
            "The piece of rough comes with the design as its preform.",
        )
        .actions(["Click [[Preform]] in the inspector below the tier table."])
        .check("A note under the shape box starts with Planned piece from the Rough Planner and names the layout and the stone.")
        .goal(Goal::InspectorTab(InspectorTab::Preform), "the Preform tab open")
        .highlight("preform_tab")
        .allow(PREFORM),
    )
    .step(
        GuideStep::new(
            "What Arrived",
            "One edit put the piece, the width and the orientation into the design.",
        )
        .actions([
            "The preform is the sawn piece the stone comes from: the stone's box plus the kerf and the allowances, clipped by the rough's outline. It may have any number of flat sides, and the number fields show its bounding box.",
            "Girdle Width is set to the stone's real width, and the piece follows the orientation you chose in the plan.",
            "Press [[Undo]] once to take the piece and the width back. Apply Preform replaces the piece with a Block or a Cylinder, and [[Undo]] brings the piece back.",
        ])
        .why("The piece is saved in the design file. Inclusions you gave the planner do not reach the editor, and a mesh rough arrives as its convex outline. Every control is unlocked again."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text a learner reads in `guide`, the goals included.
    fn texts(guide: &Guide) -> Vec<&str> {
        let mut texts = vec![guide.title.as_str(), guide.summary.as_str()];
        for step in &guide.steps {
            texts.extend([&step.title, &step.intro, &step.check, &step.why].map(String::as_str));
            texts.push(&step.waiting);
            texts.extend(step.actions.iter().map(String::as_str));
        }
        texts
    }

    #[test]
    fn the_planner_lessons_call_a_layout_a_layout() {
        let first = super::super::library::guides()
            .into_iter()
            .find(|guide| guide.id == "library-rough-planner")
            .expect("the first planner lesson");
        let mut lessons = guides();
        lessons.push(first);
        for lesson in &lessons {
            for text in texts(lesson) {
                assert!(
                    !text.to_lowercase().contains("result"),
                    "{}: {text}",
                    lesson.id
                );
            }
        }

        let read = lessons
            .iter()
            .find(|guide| guide.id == "library-planner-results")
            .expect("the lesson on the layouts");
        assert_eq!(read.title, "Read the Planner's Layouts");
        assert!(
            texts(read)
                .iter()
                .any(|text| text.contains("A layout picked")),
            "{:?}",
            texts(read)
        );
        assert!(
            read.steps[0]
                .intro
                .starts_with("Layouts need a plan"),
            "{}",
            read.steps[0].intro
        );
        assert!(
            read.steps[0].check.starts_with("Layout cards appear"),
            "{}",
            read.steps[0].check
        );
    }
}
