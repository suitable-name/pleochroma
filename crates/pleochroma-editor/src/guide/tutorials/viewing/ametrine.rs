//! The built-in zoned Ametrine material: its amethyst and citrine halves and how the
//! Path-Traced view shows them.

use super::{CLICK_PATH_TRACED, VIEWPORT, path_traced_view};
use crate::guide::{Goal, Group, Guide, GuideCategory, GuideStep, Perform, StartingState};

/// The Stone tab's material controls and Undo, for the Ametrine lesson.
const MATERIALS: &[Group] = &[Group::DesignSettings, Group::History];

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![ametrine()]
}

fn ametrine() -> Guide {
    Guide::new(
        "viewing-ametrine",
        "Look at Ametrine",
        "Pick the built-in Ametrine and see its amethyst and citrine halves in the Path-Traced view.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "What Ametrine is",
            "Ametrine is bicolor quartz: a purple amethyst half and a yellow-orange citrine half in one stone.",
        )
        .actions([
            "The built-in material has amethyst on one side of the plane through the stone's center that contains the table normal, and citrine on the other, with a sharp boundary.",
            "The boundary is fixed in the design's frame: it is the plane x = 0 of the model, with the citrine on the side of positive x. Seen face-up, the line runs along the design's Z axis through the center.",
            "Both halves are the same quartz with the same iron. The citrine half is the amethyst half after a heat treatment, so the stone darkens with size like every built-in material.",
        ])
        .why("The facets decide what the two halves do. To see the line elsewhere, choose or orient the design accordingly.")
        .highlight("stone_tab")
        .allow(MATERIALS),
    )
    .step(
        GuideStep::new(
            "Pick Ametrine",
            "The Stone tab's Material list sets the material of the open design at once.",
        )
        .actions([
            "Open the [[Stone]] tab of the side panel ([[View]] > [[Stone Properties...]], or Ctrl+Alt+1).",
            "Set Material to Ametrine. It applies at once.",
        ])
        .check("the Stone tab shows Ametrine.")
        .why("The swatch in the material pickers shows the amethyst half only.")
        .goal(Goal::Material("Ametrine".to_owned()), "the material set to Ametrine")
        .highlight("stone_tab")
        .allow(MATERIALS),
    )
    .step(
        GuideStep::new(
            "Look at both halves in Path-Traced",
            "The zones show where light travels through the stone, so the Path-Traced view is where to look.",
        )
        .actions([CLICK_PATH_TRACED])
        .check("The picture shows a purple half and a yellow-orange half that meet along one straight line.")
        .why("From Solid, the click gives Solid combined with Path-Traced, which shows the zones too; click Solid to turn the flat layer off. Ray-Traced shows the zones too; the Solid view alone shows a flat color.")
        .goal(path_traced_view(), "The Path-Traced view")
        .perform(Perform::ViewMode(1))
        .highlight("view_modes")
        .allow(VIEWPORT),
    )
    .step(
        GuideStep::new(
            "Why the color controls are gray",
            "The color of Ametrine is its two zones, so a single color has nothing to change.",
        )
        .actions([
            "A design's [[Body Color]] in the Stone tab and the [[Color]] control of the Render tab are grayed out with a note. The refractive-index override still applies.",
            "To change a zone, open [[New/Edit Material...]] in the Stone tab. The Color Pattern section shows both halves as swatches with the note Built-in pattern. Save the material under a new name to change it.",
            "Saving Ametrine under a new name makes a custom material that keeps both zones, and its pattern can then be edited in the Color Pattern window.",
        ])
        .why("The GPU renders Ametrine as long as the inclusions amount is zero. With inclusions the stone renders on the processor, like every zoned material. Every control is unlocked again."),
    )
}
