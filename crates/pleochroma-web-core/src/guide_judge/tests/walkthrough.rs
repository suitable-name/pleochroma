//! The web worked-example walkthrough's stages and goals: the material step outlines and opens
//! the inspector's Stone tab.

use super::super::wanted;
use pleochroma_editor::guide::{GuideCatalog, InspectorTab, WORKED_EXAMPLE_ID, WebLibrary};

#[test]
fn the_walkthrough_material_step_wants_the_stone_tab() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide(WORKED_EXAMPLE_ID, WebLibrary::Available)
        .expect("the walkthrough is offered on the web");
    let index = guide
        .steps
        .iter()
        .position(|step| step.title == "Pick a real material")
        .expect("the walkthrough has the material step");
    assert_eq!(guide.steps[index].highlight_target, "stone_tab");
    let wanted = wanted(&guide, index);
    assert_eq!(wanted.inspector_tab, Some(InspectorTab::Stone));
}
