//! Walks of the lesson in `viewing/ametrine.rs`.

use super::{Sim, act, guide_named, read, walk};
use crate::guide::{GuideCategory, StartingState};

#[test]
fn the_ametrine_lesson_picks_the_material_and_looks_at_it_path_traced() {
    walk(
        "viewing-ametrine",
        vec![
            read(),
            act(|sim| sim.set_material("Ametrine")),
            // The Path-Traced pill of the viewport toolbar.
            act(Sim::click_path),
            read(),
        ],
    );
}

#[test]
fn another_material_is_not_ametrine_and_solid_is_not_path_traced() {
    let guide = guide_named("viewing-ametrine");
    let mut sim = Sim::start(&guide.starting_state);
    sim.set_material("Quartz");
    assert!(!sim.met(&guide.steps[1].goal));
    sim.set_material("Ametrine");
    assert!(sim.met(&guide.steps[1].goal));
    sim.show(0);
    assert!(!sim.met(&guide.steps[2].goal));
    sim.click_path();
    assert!(sim.met(&guide.steps[2].goal));
}

#[test]
fn the_ametrine_lesson_sits_in_the_materials_and_starts_from_the_rich_teaching_design() {
    let guide = guide_named("viewing-ametrine");
    assert_eq!(guide.category, GuideCategory::Materials);
    assert!(
        matches!(
            guide.starting_state,
            StartingState::CurrentDesign | StartingState::Template(5)
        ),
        "the Ametrine lesson works with the open design or the Rich Teaching Design"
    );
}

#[test]
fn no_color_lesson_mentions_what_the_manual_keeps_out_of_the_interface() {
    let guide = guide_named("viewing-ametrine");
    for step in &guide.steps {
        let text = format!(
            "{} {} {} {} {}",
            step.title,
            step.intro,
            step.actions.join(" "),
            step.check,
            step.why
        )
        .to_lowercase();
        for word in [
            concat!("col", "our"),
            "chromophore",
            concat!("fluor", "escen"),
            concat!("uv", " lamp"),
            concat!(" a", "i "),
        ] {
            assert!(
                !text.contains(word),
                "viewing-ametrine, {:?}: the text contains {word:?}",
                step.title
            );
        }
    }
}
