//! The Crystal Axis in the editor: orienting a sapphire, a tourmaline and a tanzanite with the
//! Stone tab's presets and Second Axis, and turning the axis with the handle over the stone.
//!
//! Manual chapter: "Crystal Axis".
//!
//! Each lesson chooses its material first. The tourmaline uses the rectangular Emerald Step
//! Cut, the others the Rich Teaching Design. The preset steps listen for the UI events in
//! [`crate::guide::tutorials::viewing_events`]. The tourmaline steps also read the saved
//! angles. The rough's axis lesson is in `crystal_axis_rough.rs`.

use super::{EFFECTS, VIEWPORT, check, event, path_traced, pick_material};
use crate::{
    crystal_axis::SECOND_AXIS_NOTE,
    guide::{
        Goal, GoalContext, Group, Guide, GuideCategory, GuideStep, Perform, StartingState,
        tutorials::viewing_events::{
            CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN, CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_DRAG_CANCELLED,
            CRYSTAL_AXIS_DRAGGED, CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN, CRYSTAL_AXIS_SET_FOR_STONE,
            CRYSTAL_AXIS_SHOWN, CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN, CRYSTAL_SECOND_AXIS_CHANGED,
            color_preset_event,
        },
    },
};
use pleochroma_cut_core::ColorPresetId;

/// The click that shows the Crystal Axis line over the stone, shared by the lessons that show
/// it: the toolbar's Crystal Axis button, or the Show menu in a narrow view. A line that is
/// already showing is clicked twice.
pub const SHOW_AXIS_ACTION: &str = "Click [[Crystal Axis]] in the toolbar above the picture. In a narrow view it is in the toolbar's [[Show]] menu: click [[Show]], then [[Crystal Axis]]. If the line is already showing, click it twice.";

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![sapphire(), tourmaline(), tanzanite(), set_axis()]
}

fn sapphire() -> Guide {
    Guide::new(
        "materials-orient-sapphire",
        "Orient a Sapphire",
        "Choose the direction of a sapphire's crystal axis for one stone, see the axis over the picture and read how much the stone doubles.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "One special direction",
            "A sapphire has one special direction, its crystal axis, and the stone looks different depending on how that axis lies in the cut stone.",
        )
        .actions([
            "The axis is a line through the stone, not an arrow: it has no front and no back.",
            "Tilt is how far the axis leans away from the straight-up direction through the table, from 0 to 90 degrees. Azimuth is the direction it leans toward, around the table, from 0 to 360 degrees.",
            "Light is split in two inside the stone, so the color you see and the doubling of the facets seen through the table depend on the axis. The Stone tab lets you choose its direction for one stone.",
        ])
        .why("Nothing changes in the design until you choose a direction. As Material keeps the axis the material has.")
        .allow(VIEWPORT),
    )
    .step(pick_material(
        "Sapphire",
        "The Crystal Axis section of the Stone tab belongs to a material that has an axis, so start with the Sapphire.",
        "A material without a crystal axis, such as Diamond, says so in the Crystal Axis section and offers nothing to turn.",
    ))
    .step(path_traced(
        "The color and the doubling show where light travels through the stone, so the Path-Traced view is where to look.",
    ))
    .step(
        GuideStep::new(
            "Show the Crystal Axis",
            "A line over the stone shows where its axis lies.",
        )
        .actions([SHOW_AXIS_ACTION])
        .check("A purple line crosses the stone with a round handle marked [[c-axis]] at its upper end, and [[Crystal Axis]] is lit.")
        .why("The choice is remembered. The line also switches itself on, for the session, the first time you set an axis.")
        .goal(event(CRYSTAL_AXIS_SHOWN), "The Crystal Axis line shown")
        .highlight("crystal_axis_toggle")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Set the axis for this stone",
            "Set for This Stone saves a direction of your own in the design.",
        )
        .actions([
            "In the Stone tab, find Crystal Axis.",
            "Click [[Set for This Stone]].",
        ])
        .check("Tilt and Azimuth sliders appear under the presets, set to the material's own axis, so the picture does not jump.")
        .why("It is one step in the history and Undo takes it back. As Material, next to it, goes back to the axis the material has.")
        .goal(event(CRYSTAL_AXIS_SET_FOR_STONE), "Set for This Stone chosen")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Look through the table",
            "The presets turn the axis to a direction that is useful to cut for.",
        )
        .actions([
            "Under the presets, click [[Through the Table]].",
        ])
        .check("The preset is lit, Tilt reads 0 degrees and the axis line stands straight up through the table.")
        .why("Looking along the axis, a stone shows the color of that direction only. The other two presets are In the Table Plane and Along the Width.")
        .goal(event(CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN), "Through the Table chosen")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Read the Doubling",
            "Two more numbers stand under the figures card over the picture once a stone has an axis.",
        )
        .actions([
            "If the figures card over the picture shows only one short line, click its arrow to open it. Axis and [[Doubling]] show only while the card is open.",
            "Axis is the angle between the crystal axis and the table normal. It reads 0 degrees here.",
            "Doubling is how far apart, in arc-minutes, the two rays of the split light leave the stone. Straight down along the axis the light stays one ray. It splits where it crosses the stone, so the figure is not zero. Choose [[In the Table Plane]] in the Stone tab and watch it change.",
        ])
        .why("The Doubling figure is measured on the picture, so it appears a moment after the picture settles. An isotropic material has no Axis or Doubling to show.")
        .allow(EFFECTS),
    )
}

/// Both Stone tabs show whole degrees. The Emerald Step Cut's short span is along X
/// (0 or 180 degrees) and its long span along Z (90 degrees). A preset click alone
/// cannot tell us whether the stone has actually turned.
fn flat_tourmaline(ctx: &GoalContext<'_>, azimuths: &[f64]) -> bool {
    let effects = &ctx.design.render_effects;
    ctx.material
        .or(ctx.design.material.name.as_deref())
        .is_some_and(|name| name.trim().eq_ignore_ascii_case("Tourmaline"))
        && effects.c_axis_override_enabled
        && (89.5..=90.0).contains(&effects.c_axis_tilt_deg)
        && (0.0..=360.0).contains(&effects.c_axis_azimuth_deg)
        && azimuths.contains(&effects.c_axis_azimuth_deg.round())
}

fn tourmaline_turn() -> GuideStep {
    GuideStep::new(
        "Set Azimuth to 90 degrees",
        "Turn the flat axis a quarter turn so it runs the length of the stone.",
    )
    .actions([
        "Leave [[Tilt]] at 90 degrees. Move the [[Azimuth]] slider a quarter of the way from the left until it reads 90 degrees.",
        "Let the Path-Traced picture settle. Look at the color in the long rows of facets.",
    ])
    .check("Tilt and Azimuth both read 90 degrees. The axis now runs from one short end to the other.")
    .why("Azimuth turns the axis in the table plane while Tilt stays fixed.")
    .goal(
        check("the tourmaline axis runs lengthwise", |ctx| {
            flat_tourmaline(ctx, &[90.0])
        }),
        "Tourmaline with Tilt and Azimuth both at 90 degrees",
    )
    .highlight("stone_tab")
    .allow(EFFECTS)
}

fn tourmaline() -> Guide {
    Guide::new(
        "materials-tourmaline-axis-in-table",
        "Tourmaline With the Axis in the Table",
        "Turn a tourmaline's crystal axis along the length and width of an Emerald Step Cut and compare the two Path-Traced views.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(8))
    .step(
        GuideStep::new(
            "Where the axis lies decides the color",
            "The direction of light through tourmaline affects how much light it absorbs. Turning the crystal axis can change the color you see.",
        )
        .actions([
            "Look at the outline of the Emerald Step Cut. The distance between the long sides is the width. The distance between the short ends is the length.",
            "With the axis flat in the table plane, you can turn it from one direction to the other.",
        ])
        .why("On this cut, [[In the Table Plane]] and [[Along the Width]] give the same line. Use Azimuth to turn the axis lengthwise between the two presets.")
        .allow(VIEWPORT),
    )
    .step(pick_material(
        "Tourmaline",
        "Keep the rectangular cut and change the material to Tourmaline.",
        "The Stone tab shows Crystal Axis for materials that have an axis.",
    ))
    .step(path_traced(
        "Use the Path-Traced picture to compare the same facets with the axis in each direction.",
    ))
    .step(
        GuideStep::new(
            "Lay the axis in the table plane",
            "Start with a flat axis across the width of the stone.",
        )
        .actions([
            "In the Stone tab, find Crystal Axis.",
            "Click [[In the Table Plane]].",
        ])
        .check("Tilt reads 90 degrees and Azimuth reads 0 degrees. The axis runs between the long sides.")
        .why("The preset turns on Set for This Stone. Tourmaline's own axis can already lie this way, so the picture may look the same.")
        .goal(
            Goal::All(vec![
                event(CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN),
                check("the tourmaline axis lies at zero azimuth", |ctx| {
                    flat_tourmaline(ctx, &[0.0])
                }),
            ]),
            "In the Table Plane chosen with Tilt at 90 degrees and Azimuth at 0 degrees",
        )
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(tourmaline_turn())
    .step(
        GuideStep::new(
            "Turn it along the width",
            "Return the axis to the shortest direction across the girdle.",
        )
        .actions([
            "Click [[Along the Width]], the next preset under [[In the Table Plane]].",
        ])
        .check("Tilt stays at 90 degrees. Azimuth reads 0 or 180 degrees. Both describe the same line across the width.")
        .why("Along the Width uses the solved stone's outline. On this cut the two presets agree, so use the angles to check the turn.")
        .goal(
            Goal::All(vec![
                event(CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN),
                check("the tourmaline axis lies across the width", |ctx| {
                    flat_tourmaline(ctx, &[0.0, 180.0, 360.0])
                }),
            ]),
            "Along the Width chosen with the flat axis across the girdle",
        )
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Compare the two",
            "Compare the lengthwise and widthwise views with the same lighting.",
        )
        .actions([
            "Let the picture settle. To repeat the comparison, set [[Azimuth]] to 90 degrees, then click [[Along the Width]]. Pause after each turn and look at the same facets.",
            "Click [[As Material]] to put the material's own axis back, and [[Undo]] to take a choice back.",
        ])
        .why("The color difference may be subtle. The quarter turn in Azimuth tells you the axis changed direction even if the pictures look alike.")
        .allow(EFFECTS),
    )
}

fn tanzanite() -> Guide {
    Guide::new(
        "materials-best-blue-tanzanite",
        "Best Blue Tanzanite",
        "Turn the Second Axis of a tanzanite and use the presets named by the colors they give, Best Blue Face-Up and Violet Face-Up.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "Three directions, three colors",
            "Tanzanite has three principal directions that stand at right angles to each other, and it shows a different color along each of them, mostly a deep blue and a violet.",
        )
        .actions([
            "Orienting it takes two things: the [[Crystal Axis]], and the [[Second Axis]], which turns the other two directions around the Crystal Axis from 0 to 180 degrees.",
            "The presets named by the color they give, [[Best Blue Face-Up]] and [[Violet Face-Up]], set both at once so that the color shown beside the name is the one you see through the table.",
        ])
        .why("Only a material with three different directions has a Second Axis. A uniaxial stone such as a sapphire needs the Crystal Axis only.")
        .allow(VIEWPORT),
    )
    .step(pick_material(
        "Tanzanite",
        "The color-named presets belong to the material, so start with the Tanzanite.",
        "A material without color-named presets shows none in the Crystal Axis section.",
    ))
    .step(path_traced(
        "The colors show where light travels through the stone, so the Path-Traced view is where to look.",
    ))
    .step(
        GuideStep::new(
            "Set the Second Axis",
            "The Second Axis belongs to the axis you set for this stone.",
        )
        .actions([
            "In the Stone tab, find Crystal Axis and click [[Set for This Stone]].",
            "Under Second Axis, click [[Set]], and drag the Turn slider a little to the right.",
        ])
        .check("[[Turn]] appears under [[Second Axis]], a second line with a handle marked [[X (α)]] joins the line marked [[Z (γ)]] over the stone, and the picture's color shifts as you drag.")
        .why("While the Second Axis is Not Set, a note under the controls says the color across the first axis is approximate, because the material's own second direction is used.")
        .goal(event(CRYSTAL_SECOND_AXIS_CHANGED), "The Second Axis changed")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Choose Best Blue Face-Up",
            "A color preset sets the Crystal Axis and the Second Axis in one click.",
        )
        .actions([
            "Under the presets, click [[Best Blue Face-Up]].",
        ])
        .check("The preset is lit, the swatch beside its name shows the color you now see through the table, and the picture turns to the stone's best blue.")
        .why("It is one step in the history, however many numbers it changes.")
        .goal(
            event(color_preset_event(ColorPresetId::BestBlueFaceUp)),
            "Best Blue Face-Up chosen",
        )
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Choose Violet Face-Up",
            "The other preset shows the other color.",
        )
        .actions([
            "Click [[Violet Face-Up]].",
        ])
        .check("Violet Face-Up is lit, its swatch is violet and the picture turns violet.")
        .why("Both are the same stone. Only the direction of the rough it is cut from changes, and that is the choice the cutter makes.")
        .goal(
            event(color_preset_event(ColorPresetId::VioletFaceUp)),
            "Violet Face-Up chosen",
        )
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Why the Second Axis matters",
            "The note under the controls tells you when the color is only approximate.",
        )
        .actions([
            format!("Click [[Not Set]] under Second Axis and read the note: {SECOND_AXIS_NOTE}"),
            "Click [[Violet Face-Up]] again to get the exact color back, and [[Undo]] to take a choice back."
                .to_owned(),
        ])
        .why("The Crystal Axis and the Second Axis are saved with the design, so it opens the way you left it.")
        .allow(EFFECTS),
    )
}

fn set_axis() -> Guide {
    set_axis_late(set_axis_early())
}

fn set_axis_early() -> Guide {
    Guide::new(
        "materials-set-crystal-axis",
        "Set a Stone's Crystal Axis",
        "Turn a stone's crystal axis with the handle over the picture, cancel a turn with Escape, undo it, and go back to the material's own axis.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "Turn the axis with your hand",
            "With the Crystal Axis showing, its handle can be dragged, as well as the sliders in the Stone tab.",
        )
        .actions([
            "The handle is the round marker at the upper end of the axis line, marked [[c-axis]]. Dragging it turns the axis around the stone's center, from straight up to flat.",
            "The picture follows while you drag, and one drag is one step in the history.",
            "Escape during a drag puts the axis back as it was when you pressed.",
        ])
        .why("The first drag also turns on Set for This Stone, with the angles the stone already showed, so the stone does not jump.")
        .allow(VIEWPORT),
    )
    .step(pick_material(
        "Sapphire",
        "The handle belongs to a material that has an axis, so start with the Sapphire.",
        "A stone without a crystal axis shows no line and no handle.",
    ))
    .step(
        GuideStep::new(
            "Show the Crystal Axis",
            "The handle is part of the line over the stone.",
        )
        .actions([SHOW_AXIS_ACTION])
        .check("A purple line crosses the stone with a round handle marked [[c-axis]] at its upper end.")
        .why("The choice is remembered. The line also switches itself on, for the session, the first time you set an axis.")
        .goal(event(CRYSTAL_AXIS_SHOWN), "The Crystal Axis line shown")
        .highlight("crystal_axis_toggle")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Drag the handle",
            "Press on the handle, move, and let go.",
        )
        .actions([
            "Hold the mouse button down on the round [[c-axis]] handle, drag it to a new place and let go.",
        ])
        .check("The line leans to where you let go, the Stone tab shows Set for This Stone with a new Tilt and Azimuth, and the Axis angle over the picture has changed.")
        .why("The handle is only grabbed when you press on it. A press anywhere else orbits the picture as before.")
        .goal(event(CRYSTAL_AXIS_DRAGGED), "The handle dragged")
        .highlight("solid_viewport")
        // The handle edits the design's effects, so it needs the lock the Stone tab needs.
        .allow(EFFECTS),
    )
}

fn set_axis_late(guide: Guide) -> Guide {
    guide
    .step(
        GuideStep::new(
            "Escape puts it back",
            "A turn you did not want can be dropped before you let go.",
        )
        .actions([
            "Press on the handle again and drag it somewhere else, but do not let go.",
            "Press Escape. Then let go.",
        ])
        .check("The line jumps back to where it was before this drag.")
        .why("Only this drag is dropped: the turn you made before stays.")
        .goal(event(CRYSTAL_AXIS_DRAG_CANCELLED), "The drag cancelled with Escape")
        .highlight("solid_viewport")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Undo the turn",
            "Every turn is one step in the history, however long the drag was.",
        )
        .actions([
            "Click [[Undo]], or press Ctrl+Z.",
        ])
        .check("The stone looks as the material has it again, and the Stone tab shows As Material selected.")
        .why("The whole drag comes back in one step. Redo, Ctrl+Y, brings it again. If you skipped the drag, there is nothing to undo and this step is already done.")
        .goal(
            check("the stone has the material's own axis again", |ctx| {
                !ctx.design.render_effects.c_axis_override_enabled
            }),
            "The stone on the material's own axis",
        )
        .perform(Perform::undo())
        .allow(&[Group::History]),
    )
    .step(
        GuideStep::new(
            "Back to the material's axis",
            "Set for This Stone and As Material are the two ends of the choice.",
        )
        .actions([
            "In the Stone tab, find Crystal Axis.",
            "Click [[Set for This Stone]] to give the stone an axis of its own again, then click [[As Material]] to hand it back to the material.",
        ])
        .check("As Material is selected, the Tilt and Azimuth sliders are gone and the line lies on the material's own axis.")
        .why("As Material is how a design with an axis of its own goes back: the stone is again rendered as it was cut from the rough.")
        .goal(event(CRYSTAL_AXIS_AS_MATERIAL), "As Material chosen")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
}
