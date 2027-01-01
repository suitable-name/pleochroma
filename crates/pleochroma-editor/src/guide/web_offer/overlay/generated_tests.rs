//! Exercise the public paths with local designs, including text identical to
//! edits. A fixed-id overlay or a global string replacement cannot pass these.

use crate::{
    guide::{
        BuildGuideError, CMD_COMPARE, EIGHT_FOLD_INDICES, Goal, GoalContext, Guide, GuideCatalog,
        GuideCategory, GuideStep, MeetKind, Perform, Platform, StepField, TierEntry, WebLibrary,
        build_this_design_guide, goal_met, is_compare_step, reference_design, resolve_tier,
        solving_events::COMPARE_OPENED,
        tests::{plan_recipe, tier},
        web_adapt, web_text_problems,
    },
    view_model::solid_status::status_text_and_is_problem_from_solved,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

const TITLE: &str = "雪 [[Compare Visually]] ]] Tiers tab [[";
const RIM: &str = "Bord [[Add This Tier]] ]] Simple interface row in the tier list.";
const MATERIAL: &str = "Béryl [[Stone tab]] [[Stone tab]] ]] in the Stone tab of the side panel \
                        (Ctrl+Alt+1) to see the same margins.";

fn design_of(tiers: Vec<ConstraintTier>) -> Design {
    Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

fn local_design() -> Design {
    design_of(vec![tier(RIM, 90.0, &EIGHT_FOLD_INDICES)])
}

fn literals(step: &GuideStep, field: StepField) -> Vec<&str> {
    step.literal_ranges(field)
        .map(|range| &step.text(field)[range])
        .collect()
}

fn assert_preserved(source: &Guide, web: &Guide) {
    assert_eq!(web.id, source.id);
    assert_eq!(web.title, source.title);
    assert_eq!(web.summary, source.summary);
    assert_eq!(web.category, source.category);
    assert_eq!(web.starting_state, source.starting_state);
    assert_eq!(web.steps.len(), source.steps.len());
    for (index, (step, before)) in web.steps.iter().zip(&source.steps).enumerate() {
        assert_eq!(step.title, before.title);
        assert_eq!(step.completion_key(index), before.completion_key(index));
        assert_eq!(step.waiting, before.waiting);
        assert_eq!(step.highlight_target, before.highlight_target);
        assert_eq!(step.allow, before.allow);
        assert_eq!(step.perform, before.perform);
        for field in std::iter::once(StepField::Title).chain(before.fields()) {
            assert_eq!(literals(step, field), literals(before, field));
        }
    }
    let original = reference_design(source).expect("desktop reference");
    let held = reference_design(web).expect("web reference");
    assert_eq!(held.masts, original.masts);
    assert_eq!(held.design, original.design);
    let at = web.steps.len() - 2;
    assert!(is_compare_step(web, at));
    let compare = &web.steps[at];
    assert_eq!(compare.perform, Some(Perform::command(CMD_COMPARE)));
    let opened = [COMPARE_OPENED.to_owned()];
    let unsolved = GoalContext::new(original.design).events(&opened);
    assert!(!goal_met(&compare.goal, &unsolved));
    assert!(!goal_met(
        &compare.goal,
        &unsolved.solved_masts(original.masts)
    ));
}

fn registered_web(source: &Guide) -> Guide {
    let mut catalog = GuideCatalog::new();
    catalog.add_generated(source.clone()).expect("register");
    let id = source.id.as_str();
    assert!(catalog.is_generated(id));
    assert!(catalog.web_guide(id, WebLibrary::Unavailable).is_none());
    assert!(
        catalog
            .web_guides(WebLibrary::Unavailable)
            .iter()
            .all(|g| g.id != id)
    );
    let desktop = catalog.get(id).expect("desktop");
    assert_eq!(desktop.problem_on(Platform::Desktop), None);
    let (direct, diagnostics) = web_adapt(desktop);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let web = catalog.web_guide(id, WebLibrary::Available).expect("web");
    let mut offered = catalog
        .web_guides(WebLibrary::Available)
        .into_iter()
        .filter(|g| g.id == id);
    let listed = offered.next().expect("offered with library");
    assert!(offered.next().is_none());
    for view in [&direct, &web, &listed] {
        assert_eq!(view.problem_on(Platform::Web), None);
        let problems = web_text_problems(view, true);
        assert!(problems.is_empty(), "{problems:?}");
        assert_preserved(source, view);
        for (step, expected) in view.steps.iter().zip(&direct.steps) {
            assert_eq!(step.actions, expected.actions);
            assert_eq!(step.check, expected.check);
            assert_eq!(step.why, expected.why);
        }
    }
    let warnings = web_text_problems(desktop, true);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("an action names \"Tiers tab\"")),
        "{warnings:?}"
    );
    assert!(
        !warnings.iter().any(|w| w.contains("Simple interface")),
        "the browser has the Simple | Advanced switch: {warnings:?}"
    );
    web
}

#[test]
fn generated_exact_tiers_use_web_actions_with_and_without_material() {
    for (key, material) in [("local:Gem/1", Some(MATERIAL)), ("other-42", None)] {
        let mut design = local_design();
        design.material.name = material.map(str::to_owned);
        let source = build_this_design_guide(&design, None, TITLE, key).expect("local lesson");
        assert_eq!(source.id, format!("build:{key}"));
        let web = registered_web(&source);
        assert_eq!(web.title, format!("Build {TITLE}"));
        let [start, rim, solve, compare, end] = web.steps.as_slice() else {
            panic!("expected one flat tier and four bookends");
        };
        assert_eq!(literals(start, StepField::Intro), [TITLE]);
        assert_eq!(start.actions[0], "Choose File > New Design... (Alt+N).");
        assert!(matches!(start.perform, Some(Perform::NewDesign { .. })));
        assert!(matches!(&start.goal, Goal::All(goals) if matches!(
            goals.as_slice(), [Goal::Event(_), Goal::FreshDesign { gear_teeth: 96, .. }]
        )));
        assert_eq!(rim.actions[0], "Click + Add Tier.");
        assert_eq!(rim.actions[2], "Meets: Exact Scale Value \u{2014} 1.0");
        assert_eq!(rim.actions[3], format!("Name: {RIM}"));
        assert_eq!(rim.actions[5], "Click Add Tier.");
        assert_eq!(rim.field_control_names(StepField::Action(5)), ["Add Tier"]);
        assert_eq!(rim.check, format!("a {RIM} row in the tier table."));
        assert!(matches!(&rim.goal, Goal::TierMatches {
            name, constraint_kind: Some(MeetKind::ExactScale), ..
        } if name == RIM));
        assert_eq!(
            rim.perform,
            Some(Perform::Tier(TierEntry::add("90.0", 2, "1.0", RIM, "0 x8")))
        );
        assert_eq!(
            solve.actions[1],
            "Read the status strip at the bottom of the window."
        );
        assert!(matches!(solve.goal, Goal::SolvedClosed));
        assert_eq!(solve.perform, Some(Perform::solve()));
        assert_eq!(compare.actions.len(), 3);
        assert!(compare.actions[0].contains("Click Compare... on the command bar"));
        assert_eq!(
            compare.actions[1],
            "Read the table: every row should read Same."
        );
        assert!(compare.actions[2].contains("Compare Visually..."));
        assert!(matches!(
            &compare.goal,
            Goal::All(goals) if matches!(goals.first(), Some(Goal::DesignRebuilt { .. }))
        ));
        assert_eq!(end.title, format!("Your rebuild of {TITLE}"));
        assert!(end.is_manual());
        assert!(
            end.why
                .contains("Compare... again to see exactly what differs from the Baseline.")
        );
        assert!(end.actions[0].contains("File > Save Design (.psdd)"));
        assert!(end.actions[1].contains("File > Library..."));
        if let Some(name) = material {
            assert_eq!(literals(end, StepField::Action(2)), [name, name]);
            assert_eq!(
                end.actions[2],
                format!(
                    "The original is cut in {name}: set Material to {name} in the Stone tab of \
                     the inspector to see the same margins."
                )
            );
            assert_eq!(
                end.field_control_names(StepField::Action(2)),
                ["Material", "Stone"]
            );
            assert!(source.steps[4].actions[2].ends_with(
                " in the Stone tab of the side panel (Ctrl+Alt+1) to see the same margins."
            ));
        } else {
            assert_eq!(end.actions.len(), 2);
        }
        assert!(source.steps[0].actions[0].contains("in the command bar"));
        assert_eq!(source.steps[1].actions[5], "Click Add This Tier.");
        assert!(source.steps[1].why.contains("Simple interface"));
        assert_eq!(
            source.steps[1].actions[2],
            "Meets: Scale \u{2014} Scale Value: 1.0"
        );
        assert_eq!(
            source.steps[1].actions[1],
            "Angle (deg): 90.0 (or click Girdle Facet Preset (90\u{b0}, Scale = 1), which also \
             sets Meets)"
        );
        assert!(source.steps[3].actions[2].contains("Compare Visually..."));
        assert!(source.steps[4].actions[0].contains("Save (Ctrl+S)"));
    }
}

#[test]
fn generated_web_recipes_close_a_stone_and_match_the_original_after_solving() {
    let mut bottom = tier("P1", -42.0, &EIGHT_FOLD_INDICES);
    bottom.constraint = MeetConstraint::ScaleReference(0.63);
    let mut top = tier("C1", 33.0, &EIGHT_FOLD_INDICES);
    top.constraint = MeetConstraint::ScaleReference(0.71);
    let mut table = tier("Table", 0.0, &[]);
    table.constraint = MeetConstraint::ScaleReference(0.51);
    let target = design_of(vec![
        tier(RIM, 90.0, &EIGHT_FOLD_INDICES),
        bottom,
        top,
        table,
    ]);
    let source = build_this_design_guide(&target, None, TITLE, "closed").expect("lesson");
    let web = registered_web(&source);
    let mut rebuilt = design_of(Vec::new());
    for step in &web.steps {
        let Some(Perform::Tier(entry)) = &step.perform else {
            continue;
        };
        let row = resolve_tier(&rebuilt, entry).expect("tier recipe");
        assert_eq!(row.index, -1);
        let (at, edit) = plan_recipe(&rebuilt, &row).expect("tier recipe saves");
        assert_eq!(at, rebuilt.tiers.len());
        rebuilt.apply_edit(edit).expect("add tier");
        assert!(goal_met(&step.goal, &GoalContext::new(&rebuilt)));
    }
    assert_eq!(rebuilt.tiers.len(), 4);
    let before = GoalContext::new(&rebuilt);
    let solved = rebuilt.solve().expect("solve the rebuild");
    let masts: Vec<_> = solved.iter().map(|tier| tier.mast).collect();
    let (status, problem) = status_text_and_is_problem_from_solved(&rebuilt, &solved);
    let closed = !problem && status.starts_with("Closed solid");
    assert!(closed, "{status}");
    let sent = before.solved_closed(closed).solved_masts(&masts);
    let opened = [COMPARE_OPENED.to_owned()];
    let after = sent.events(&opened);
    for guide in [&source, &web] {
        let [.., solve, compare, _] = guide.steps.as_slice() else {
            panic!("missing closing steps");
        };
        for step in [solve, compare] {
            assert!(!goal_met(&step.goal, &before));
            assert!(goal_met(&step.goal, &after));
        }
    }
}

#[test]
fn generated_checklists_submit_every_group_with_add_tier() {
    // Four positions per tier and a 24-sided rough keep the 62-tier design under the solver's
    // plane cap and inside the solid engine's work limit when the generator checks it.
    let positions = [0.0, 24.0, 48.0, 72.0];
    let mut tiers = vec![tier(RIM, 90.0, &positions)];
    // Above the generator's meet-search limit each group uses exact depths.
    for index in 0..60 {
        tiers.push(tier(
            &format!("Facet {index} [[Add This Tier]] Tiers tab"),
            -20.0 - f64::from(index),
            &positions,
        ));
    }
    // A table closes the stone above the pavilion tiers.
    tiers.push(tier("T", 0.0, &[]));
    let design = Design::new(
        PreformSpec::cylinder(24, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    let mut source = build_this_design_guide(&design, None, TITLE, "groups").expect("large lesson");
    // Replacing the submit control must preserve the earlier control on the same line.
    let first = source
        .steps
        .iter_mut()
        .find(|step| matches!(step.perform, Some(Perform::Sequence(_))))
        .expect("grouped tiers");
    let field = StepField::Action(0);
    let marked = first
        .text(field)
        .replace("+ Add Tier", "[[+ Add Tier]]")
        .replace("Add This Tier", "[[Add This Tier]]");
    assert!(first.set_text(field, marked));
    let web = registered_web(&source);
    let mut grouped = 0;
    for step in &web.steps {
        let Some(Perform::Sequence(entries)) = &step.perform else {
            continue;
        };
        assert!(matches!(&step.goal, Goal::All(goals) if goals.len() == entries.len()));
        if grouped == 0 {
            assert_eq!(step.field_control_names(field), ["+ Add Tier", "Add Tier"]);
        }
        assert!(step.actions[0].contains("click + Add Tier"));
        assert!(step.actions[0].ends_with("and click Add Tier."));
        for (index, entry) in entries.iter().enumerate() {
            let Perform::Tier(tier) = entry else {
                panic!("each item adds a tier");
            };
            let name = tier.name.as_deref().expect("tier name");
            assert!(name.ends_with("[[Add This Tier]] Tiers tab"));
            assert!(step.actions[index + 1].starts_with(name));
            assert!(step.actions[index + 1].ends_with("meets Exact Scale Value \u{2014} 1.0"));
            grouped += 1;
        }
    }
    assert_eq!(grouped, 60);
}

#[test]
fn web_index_offset_and_cheater_steps_keep_the_advanced_controls_sentence() {
    let mut design = local_design();
    design.meta.gear_index_offset = 2.5;
    design.cheater_offsets_deg.insert(0, 1.5);
    let source = build_this_design_guide(&design, None, TITLE, "offsets").expect("offset lesson");
    let web = registered_web(&source);
    let mut offset_steps = 0;
    for (desktop, step) in source.steps.iter().zip(&web.steps) {
        let index = matches!(step.goal, Goal::GearIndexOffset(_));
        let cheater = matches!(step.goal, Goal::CheaterOffset { .. });
        if !index && !cheater {
            continue;
        }
        offset_steps += 1;
        assert!(
            desktop.why.contains("shows the Advanced controls"),
            "{:?} explains the Advanced controls on the desktop",
            step.title
        );
        // The browser's Simple interface hides the Index offset row and the Cheater Offset
        // field too; the step allows Group::Advanced, so it shows them and keeps the
        // desktop's sentence explaining why.
        assert!(
            step.why.contains("shows the Advanced controls"),
            "{:?}: {:?}",
            step.title,
            step.why
        );
        if index {
            assert_eq!(step.actions[1], "Index offset (teeth): 2.5 teeth");
        } else {
            assert!(
                step.actions
                    .iter()
                    .any(|action| action == "Cheater Offset (deg): 1.5"),
                "{:?}",
                step.actions
            );
        }
    }
    assert_eq!(offset_steps, 2);
}

fn add_groove(design: &mut Design, name: &str, motion: ToolMotion, note: &str) {
    let tier = ConcaveTier {
        name: name.to_owned(),
        angle_deg: -43.0,
        indices: vec![0.0, 12.0],
        instructions: note.to_owned(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.12, 0.04],
        diameter_ratio: 0.2,
        tool_angle_deg: None,
        motion,
    };
    design
        .apply_edit(Edit::AddConcaveTier {
            index: design.concave_tiers.len(),
            tier,
        })
        .expect("add a concave tier");
}

#[test]
fn generated_concave_steps_use_the_web_checkbox_and_keep_instructions_literal() {
    let note = "Stroke: Back and Forth (reciprocating) [[Tiers tab]] ]]";
    let mut design = local_design();
    for (name, motion) in [
        ("Courbe [[Stone tab]]", ToolMotion::Plunge),
        ("Rainure [[", ToolMotion::Reciprocating),
    ] {
        add_groove(&mut design, name, motion, note);
    }
    let source = build_this_design_guide(&design, None, TITLE, "grooves").expect("tool lesson");
    let web = registered_web(&source);
    let mut count = 0;
    for step in &web.steps {
        let Some(Perform::AddConcaveTier(tier)) = &step.perform else {
            continue;
        };
        count += 1;
        assert!(matches!(step.goal, Goal::ConcaveTierMatches { .. }));
        assert!(step.actions[0].starts_with("Click + Add Concave Tier"));
        assert_eq!(step.actions[4], format!("Note: {note}"));
        assert_eq!(literals(step, StepField::Action(4)), [note]);
        let stroke = if tier.motion == ToolMotion::Reciprocating {
            "Tick Reciprocating."
        } else {
            "Leave Reciprocating unticked."
        };
        assert_eq!(step.actions[step.actions.len() - 2], stroke);
    }
    assert_eq!(count, 2);
}

#[test]
fn matching_material_data_cannot_hide_a_stale_generated_instruction() {
    let mut design = local_design();
    design.material.name = Some(MATERIAL.to_owned());
    let mut guide = build_this_design_guide(&design, None, TITLE, "stale").expect("lesson");
    let end = guide.steps.last_mut().expect("closing step");
    assert!(end.set_text(
        StepField::Action(0),
        "Save your rebuild with Save (Ctrl+S), or keep it.",
    ));
    let (web, problems) = web_adapt(&guide);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("Save your rebuild with Save (Ctrl+S), or keep editing.")
            && problems[0].contains("matched nothing")
    );
    let end = web.steps.last().expect("closing step");
    let field = StepField::Action(2);
    assert_eq!(literals(end, field), [MATERIAL, MATERIAL]);
    assert!(
        end.text(field)
            .ends_with(" in the Stone tab of the inspector to see the same margins."),
        "{:?}",
        end.text(field)
    );
    assert_eq!(end.field_control_names(field), ["Material", "Stone"]);
}

#[test]
fn a_build_key_alone_does_not_require_generated_instructions() {
    // The browser's tier form has Add Tier; Add This Tier is desktop wording.
    let guide = Guide::new(
        "build:custom",
        "Custom",
        "A reading.",
        GuideCategory::BuildThisDesign,
    )
    .step(GuideStep::new("Read", "A custom lesson.").actions(["Click [[Add Tier]]."]));
    let (web, problems) = web_adapt(&guide);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(web.steps[0].actions, guide.steps[0].actions);
    let mut catalog = GuideCatalog::new();
    catalog.add_generated(guide).expect("custom lesson");
    assert_offers(&catalog, "build:custom");
}

fn assert_offers(catalog: &GuideCatalog, id: &str) {
    for (library, expected) in [
        (WebLibrary::Unavailable, false),
        (WebLibrary::Available, true),
    ] {
        assert_eq!(
            catalog.is_offered_on_web(id, library),
            expected,
            "{library:?}"
        );
        let single = catalog.web_guide(id, library);
        assert_eq!(single.is_some(), expected, "{library:?}");
        let mut listed = catalog
            .web_guides(library)
            .into_iter()
            .filter(|guide| guide.id == id);
        let first = listed.next();
        assert_eq!(first.is_some(), expected, "{library:?}");
        assert!(listed.next().is_none());
        if let (Some(one), Some(listed)) = (single, first) {
            assert_eq!(one.id, id);
            assert_eq!(one.steps.len(), listed.steps.len());
            assert_eq!(web_text_problems(&one, true), [] as [String; 0]);
        }
    }
}

#[test]
fn replacing_a_build_under_one_key_keeps_it_offered_with_the_library() {
    let mut catalog = GuideCatalog::new();
    let key = "Library/Design:71";
    let id = format!("build:{key}");
    let flat = design_of(vec![tier(
        "Edge [[+ Add Concave Tier]]",
        90.0,
        &EIGHT_FOLD_INDICES,
    )]);
    let mut curved = flat.clone();
    add_groove(&mut curved, "Channel", ToolMotion::Plunge, "");
    let mut unnamed = curved.clone();
    // An imported cut can lack the name required by the form; no lesson is made for it.
    unnamed.concave_tiers[0].name.clear();
    assert!(!catalog.is_offered_on_web(&id, WebLibrary::Available));
    for (design, has_curve_step) in [(&flat, false), (&curved, true)] {
        let lesson = build_this_design_guide(design, None, TITLE, key).expect("local lesson");
        let (web, problems) = web_adapt(&lesson);
        assert!(problems.is_empty(), "{problems:?}");
        let curve = web
            .steps
            .iter()
            .find(|step| matches!(step.goal, Goal::ConcaveTierMatches { .. }));
        assert_eq!(curve.is_some(), has_curve_step);
        if let Some(step) = curve {
            assert!(step.actions[0].starts_with("Click + Add Concave Tier"));
            assert!(
                step.actions
                    .iter()
                    .any(|a| a == "Leave Reciprocating unticked.")
            );
            assert!(step.perform.is_some(), "a named concave tier has a recipe");
        }
        catalog.add_generated(lesson).expect("register or replace");
        assert_offers(&catalog, &id);
    }
    let error = build_this_design_guide(&unnamed, None, TITLE, key)
        .expect_err("an unnamed concave tier cannot be typed");
    assert!(matches!(error, BuildGuideError::CannotTeach(_)), "{error}");
    // The catalogue keeps the curved lesson, which still teaches its concave tier.
    assert_offers(&catalog, &id);
    let lesson = build_this_design_guide(&flat, None, TITLE, key).expect("local lesson");
    catalog.add_generated(lesson).expect("replace");
    assert_offers(&catalog, &id);
}
