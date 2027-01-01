//! Brackets in a design belong to the learner, including text that looks like a control.

use super::{
    KEY, assert_rebuild_solves_to_the_original, design_of, follow_lesson, groove, ladder, plan_of,
    rbc_with_a_table_meet, step_titled,
};
use crate::guide::{
    BuildPlan, EIGHT_FOLD_INDICES, Goal, Group, Guide, GuideCatalog, GuideStep, Perform, Platform,
    StartingState, StepField, TierEntry, TierRecipe, WebLibrary, build_this_design_guide,
    build_this_design_plan, original_label, tests::tier,
};

const SOURCE: &str = "Étoile [[Fake title]] ]] 雪 [[";
const EDGE: &str = "Rim [[Fake tier]] ]] 海 [[";
const STONE: &str = "Béryl [[Fake stone]] ]] 青 [[";

fn literals(step: &GuideStep, field: StepField) -> Vec<&str> {
    step.literal_ranges(field)
        .map(|range| &step.text(field)[range])
        .collect()
}

/// Exercise the actual catalogue and the offered views. A web edit may change
/// instructions, but the original names and the lesson's progress keys must survive.
fn registered_views(guide: &Guide) -> [Guide; 2] {
    assert_eq!(guide.problem(), None);
    let id = format!("build:{KEY}");
    assert_eq!(guide.id, id);
    let mut catalog = GuideCatalog::new();
    catalog
        .add_generated(guide.clone())
        .expect("register lesson");
    assert!(catalog.is_generated(&id));
    assert!(
        catalog
            .web_guides(WebLibrary::Unavailable)
            .iter()
            .all(|g| g.id != id)
    );
    assert!(catalog.web_guide(&id, WebLibrary::Unavailable).is_none());
    let desktop = catalog.get(&id).expect("registered original").clone();
    let mut offered = catalog
        .web_guides(WebLibrary::Available)
        .into_iter()
        .filter(|g| g.id == id);
    let web = offered.next().expect("offered with the library");
    assert!(offered.next().is_none());
    assert_eq!(desktop.problem_on(Platform::Desktop), None);
    assert_eq!(web.problem_on(Platform::Web), None);
    for view in [&desktop, &web] {
        assert_eq!(view.id, id);
        assert_eq!(view.starting_state, StartingState::CurrentDesign);
        assert_eq!(view.steps.len(), guide.steps.len());
        for (index, step) in view.steps.iter().enumerate() {
            assert_eq!(
                step.completion_key(index),
                guide.steps[index].completion_key(index)
            );
            let screen = step.for_screen();
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                assert_eq!(screen.text(field), step.text(field));
                assert_eq!(literals(&screen, field), literals(step, field));
                for name in screen.field_control_names(field) {
                    assert!(!name.contains("Fake"), "{} {field:?}: {name}", step.title);
                }
                let prose = step.outside_marks(field);
                assert!(!prose.contains("Fake"), "{} {field:?}: {prose}", step.title);
            }
        }
    }
    [desktop, web]
}

fn assert_bookends(guide: &Guide) {
    assert_eq!(guide.title, format!("Build {SOURCE}"));
    assert_eq!(original_label(guide), format!("Original: {SOURCE}"));
    assert_eq!(
        guide
            .title_literal_ranges()
            .map(|r| &guide.title[r])
            .collect::<Vec<_>>(),
        [SOURCE]
    );
    assert_eq!(
        guide
            .summary_literal_ranges()
            .map(|r| &guide.summary[r])
            .collect::<Vec<_>>(),
        [SOURCE]
    );
    let start = &guide.steps[0];
    assert_eq!(literals(start, StepField::Intro), [SOURCE]);
    let end = guide.steps.last().expect("closing step");
    assert_eq!(end.title, format!("Your rebuild of {SOURCE}"));
    assert_eq!(literals(end, StepField::Title), [SOURCE]);
    let material: Vec<_> = (0..end.actions.len())
        .flat_map(|at| literals(end, StepField::Action(at)))
        .collect();
    assert_eq!(material, [STONE, STONE]);
}

#[test]
fn bracketed_design_tier_and_material_survive_registration_and_web_offering() {
    let mut target = design_of(&[
        tier(EDGE, 90.0, &EIGHT_FOLD_INDICES),
        tier("Lower slope", -43.0, &EIGHT_FOLD_INDICES),
        tier("Top slope", 32.0, &EIGHT_FOLD_INDICES),
    ]);
    target.material.name = Some(STONE.to_owned());
    let plan = build_this_design_plan(&target, None, SOURCE, KEY).expect("a local lesson");
    let original = build_this_design_guide(&target, None, SOURCE, KEY).expect("guide entry point");
    assert_eq!(plan.original_positions, [0, 1, 2]);
    assert_eq!(
        plan.recipes[0],
        TierRecipe {
            name: EDGE.to_owned(),
            angle: "90.0".to_owned(),
            indices: "0 x8".to_owned(),
            constraint_kind: 2,
            constraint_text: "1.0".to_owned(),
        }
    );
    assert_eq!(
        original.summary,
        format!(
            "Rebuild {SOURCE} from an empty design, 3 tiers in cutting order, then compare it \
             with the original."
        )
    );
    assert!(
        original.steps[0]
            .intro
            .starts_with(&format!("This lesson rebuilds {SOURCE} in 7 steps"))
    );
    assert!(
        original.steps.last().expect("last").actions[2].contains(&format!(
            "cut in {STONE}: set Material to {STONE} in the Stone tab"
        ))
    );
    assert_bookends(&plan.guide);
    for guide in registered_views(&original) {
        assert_bookends(&guide);
        let edge = step_titled(&guide, &format!("Add G1 {EDGE} (girdle)"));
        assert_eq!(literals(edge, StepField::Title), ["G1", EDGE]);
        assert_eq!(edge.actions[3], format!("Name: {EDGE}"));
        assert_eq!(literals(edge, StepField::Action(3)), [EDGE]);
        assert_eq!(
            literals(edge, StepField::Action(4)),
            ["0 x8", "0, 12, 24, 36, 48, 60, 72, 84"]
        );
        assert_eq!(edge.check, format!("a {EDGE} row in the tier table."));
        assert_eq!(literals(edge, StepField::Check), [EDGE]);
        assert_eq!(edge.waiting, format!("tier {EDGE} at 90.0 with 8 indices"));
        assert_eq!(literals(edge, StepField::Waiting), [EDGE, "90.0"]);
        assert_eq!(edge.completion_key(1), "goal:1");
        assert!(edge.allow.contains(&Group::Advanced));
        assert_eq!(edge.highlight_target, "inspector_tier");
        assert_eq!(
            edge.perform,
            Some(Perform::Tier(TierEntry::add(
                "90.0", 2, "1.0", EDGE, "0 x8"
            )))
        );
        let rebuilt = BuildPlan {
            guide,
            ..plan.clone()
        };
        assert_rebuild_solves_to_the_original(&target, &rebuilt);
    }
}

#[test]
fn named_meet_keeps_both_literal_facets_in_the_action_and_explanation() {
    let mut target = rbc_with_a_table_meet();
    let star = "Star [[Fake star]] 雪 [[";
    let main = "Main ]] [[Fake main]] ü";
    for facet in &mut target.tiers {
        match facet.name.as_str() {
            "Star" => star.clone_into(&mut facet.name),
            "Crown Main" => main.clone_into(&mut facet.name),
            _ => {}
        }
    }
    let plan = plan_of(&target);
    let names = format!("{star}, {main}");
    assert_eq!(plan.recipes[7].constraint_text, names);
    assert_eq!(plan.recipes[7].constraint_kind, 1);
    for (guide, entry) in registered_views(&plan.guide)
        .into_iter()
        .zip(["Facets \u{2014} Facet Names: ", "Named Facet(s) \u{2014} "])
    {
        let table = step_titled(&guide, "Add T Table (table)");
        assert_eq!(table.actions[2], format!("Meets: {entry}{names}"));
        assert_eq!(literals(table, StepField::Action(2)), [star, main]);
        assert!(table.why.contains(&format!("where {star} and {main} meet")));
        assert_eq!(literals(table, StepField::Why), [star, main]);
        assert!(!table.allow.contains(&Group::Advanced));
        assert_eq!(
            table.perform,
            Some(Perform::Tier(TierEntry::add("0.0", 1, &names, "Table", "")))
        );
    }
    assert_rebuild_solves_to_the_original(&target, &plan);
}

#[test]
fn grouped_checklist_preserves_literal_names_including_both_endpoints() {
    let mut target = ladder(30, 30);
    let first = "Eins [[Fake first]] ö [[";
    let middle = "Deux [[Fake middle]] é";
    let last = "六 ]] [[Fake last]]";
    for (index, name) in [(1, first), (3, middle), (6, last)] {
        name.clone_into(&mut target.tiers[index].name);
    }
    let plan = plan_of(&target);
    for guide in registered_views(&plan.guide) {
        let group = step_titled(&guide, "Add P1 to P6 (pavilion facets)");
        let Some(Perform::Sequence(entries)) = &group.perform else {
            panic!("a group has one entry for each row");
        };
        for (index, name) in [(1, first), (3, middle), (6, last)] {
            assert!(group.actions[index].starts_with(&format!("{name}: angle ")));
            assert_eq!(literals(group, StepField::Action(index))[0], name);
            let Perform::Tier(entry) = &entries[index - 1] else {
                panic!("a tier entry");
            };
            assert_eq!(entry.name.as_deref(), Some(name));
        }
        assert_eq!(
            group.check,
            format!("rows {first} to {last} in the tier table.")
        );
        assert_eq!(group.waiting, format!("tiers {first} to {last}"));
        for field in [StepField::Check, StepField::Waiting] {
            assert_eq!(literals(group, field), [first, last]);
        }
    }
    follow_lesson(&target, &plan);
}

#[test]
fn concave_name_and_free_form_instructions_stay_literal() {
    let mut target = design_of(&[tier("Slope", -42.0, &EIGHT_FOLD_INDICES)]);
    let name = "Rainure [[Fake curve]] ]] 中 [[";
    let note = "Finir à [[Fake note]] ]] 水 [[";
    let mut cut = groove();
    name.clone_into(&mut cut.name);
    note.clone_into(&mut cut.instructions);
    target.concave_tiers.push(cut);
    let plan = plan_of(&target);
    for guide in registered_views(&plan.guide) {
        let step = guide
            .steps
            .iter()
            .find(|step| matches!(step.goal, Goal::ConcaveTierMatches { .. }))
            .expect("concave tier");
        assert!(step.title.contains(name));
        assert!(literals(step, StepField::Title).contains(&name));
        assert_eq!(step.actions[1], format!("Name: {name}"));
        assert_eq!(literals(step, StepField::Action(1)), [name]);
        assert_eq!(step.actions[4], format!("Note: {note}"));
        assert_eq!(literals(step, StepField::Action(4)), [note]);
        assert_eq!(literals(step, StepField::Check), [name]);
        let Some(Perform::AddConcaveTier(tier)) = &step.perform else {
            panic!("named concave tier can be added");
        };
        assert_eq!(tier.name, name);
        assert_eq!(tier.instructions, note);
    }
    follow_lesson(&target, &plan);
}
