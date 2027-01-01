//! The browser's Ordinary and Extraordinary Curves lesson: offered on every browser, with the
//! desktop lesson's switch sentence gone, the browser's message wording on the save, and the
//! last step omitted because the browser's Gem Material Editor draws neither the Inclusion
//! Families nor the Play-of-Color section.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{ALL_GROUPS, Group, Guide, GuideCatalog, GuideStep, StepField};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

#[test]
fn the_axis_curves_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("materials-axis-curves").expect("the axis-curves lesson is classified");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-axis-curves", library),
            "the axis-curves lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-axis-curves", library)
            .expect("the axis-curves lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Two rays, two curves",
                "Give the extraordinary ray a curve",
                "Use it on the design",
            ]
        );
        let text = words(&guide);
        for gone in [
            "side panel",
            "Ctrl+Alt+1",
            "Inclusion Families",
            "switch to Advanced",
            "toast",
            "after the built-ins",
        ] {
            assert!(
                !text.contains(gone),
                "the axis-curves lesson still says {gone:?}: {text}"
            );
        }

        let rays = step_titled(&guide, "Two rays, two curves");
        assert_eq!(
            rays.actions,
            [
                "Per-Axis Curves: Simple adds the birefringence to the main curve as one constant, so both rays disperse alike.",
                "Curves lets you type the Sellmeier or Cauchy coefficients of the extraordinary ray, so each ray has its own fire. A biaxial stone gets an alpha and a gamma curve.",
                "Some built-in materials, such as Sapphire, carry curves of their own. This lesson makes one for a material of your own.",
            ]
        );
        assert!(
            rays.allow.contains(&Group::Advanced),
            "the Per-Axis Curves switch shows during the first step"
        );

        let save = step_titled(&guide, "Give the extraordinary ray a curve");
        assert!(
            save.allow.contains(&Group::Advanced),
            "the Curves switch shows during the save step"
        );
        assert_eq!(
            save.check,
            "A message says Saved custom material with the name you typed."
        );

        let use_it = step_titled(&guide, "Use it on the design");
        assert_eq!(
            use_it.allow.as_slice(),
            ALL_GROUPS,
            "the last step leaves every control usable"
        );
    }
}

#[test]
fn the_axis_curves_lesson_marks_the_material_editor_controls() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-axis-curves", WebLibrary::Unavailable)
        .expect("the axis-curves lesson is offered on every browser");
    let save = step_titled(&guide, "Give the extraordinary ray a curve");
    assert_eq!(
        save.actions,
        [
            "Open the Stone tab of the inspector, below the tier table. Click the Material Menu button (\u{2026}) on the material card, then New/Edit Material..., which opens the Material Editor.",
            "Pick Sapphire in Load Preset Template. It fills in a uniaxial material.",
            "Type a Material Name that no built-in material uses, for example Tutorial curves.",
            "Under Per-Axis Curves, click Curves. Curve For reads Extraordinary Ray, and its fields start from a Cauchy fit of the numbers above.",
            "Change one coefficient a little, and read the line under the fields: nd, the spread and the Abbe number of that ray.",
            "Click Save.",
        ]
    );
    assert_eq!(
        save.field_control_names(StepField::Action(0)),
        ["Stone", "Material Menu", "New/Edit Material..."]
    );
    assert_eq!(
        save.field_control_names(StepField::Action(1)),
        ["Sapphire", "Load Preset Template"]
    );
    assert_eq!(
        save.field_control_names(StepField::Action(2)),
        ["Material Name"]
    );
    assert_eq!(
        save.field_control_names(StepField::Action(3)),
        ["Per-Axis Curves", "Curves", "Curve For"]
    );
    assert_eq!(save.field_control_names(StepField::Action(5)), ["Save"]);
    let rays = step_titled(&guide, "Two rays, two curves");
    assert_eq!(
        rays.field_control_names(StepField::Action(0)),
        ["Per-Axis Curves"]
    );
    assert_eq!(rays.field_control_names(StepField::Action(1)), ["Cauchy"]);
    let use_it = step_titled(&guide, "Use it on the design");
    assert_eq!(
        use_it.actions,
        [
            "In the Stone tab, open the Material list: your material is listed with the built-ins. Pick it.",
            "To change the curve later, pick it in the Material list, open the Gem Material Editor from the Material Menu and click Curves again.",
        ]
    );
    assert_eq!(
        use_it.field_control_names(StepField::Action(0)),
        ["Stone", "Material"]
    );
    assert_eq!(
        use_it.field_control_names(StepField::Action(1)),
        ["Material", "Gem Material Editor", "Material Menu", "Curves"]
    );
}
