//! Tests of the lesson registry's own rules.

use super::may_finish_by_itself;
use pleochroma_cut_core::{Design, templates::TEMPLATES};
use pleochroma_editor::guide::{Guide, GuideCatalog, build_this_design_plan};

/// The steps of `guide` that may finish by themselves, checked against the lesson's own words.
fn announced_steps(guide: &Guide) -> Vec<(String, String)> {
    let mut hits = Vec::new();
    for step in &guide.steps {
        let may = may_finish_by_itself(&guide.id, &step.title);
        assert_eq!(
            may,
            step.why.contains("this step completes by itself"),
            "{}: {}",
            guide.id,
            step.title
        );
        if may {
            hits.push((guide.id.clone(), step.title.clone()));
        }
    }
    hits
}

#[test]
fn only_a_step_that_says_so_may_finish_by_itself() {
    let catalog = GuideCatalog::new();
    let hits: Vec<_> = catalog.all().iter().flat_map(announced_steps).collect();
    assert_eq!(
        hits,
        [(
            "new-design-walkthrough".to_owned(),
            "Solve and check".to_owned()
        )]
    );

    let spec = &TEMPLATES[0];
    let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    let plan = build_this_design_plan(&design, None, "Standard Round Brilliant", "harness-round")
        .expect("a lesson for the first template");
    assert_eq!(announced_steps(&plan.guide).len(), 1);

    assert!(!may_finish_by_itself("viewing-slice", "Solve and check"));
    assert!(!may_finish_by_itself("build:x", "Start a new design"));
}
