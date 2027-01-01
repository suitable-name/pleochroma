//! The walks of the Solve, auto-solve, status, verdict, Fix, Preform and yield lessons, and the
//! premises they state about the design.

use super::{RICH, STANDARD, Sim, act, events, guide_named, material, read, walk};
use crate::{
    guide::{GuideCatalog, InspectorTab, StartingState, StepField, WebLibrary},
    retarget::{metrics::MetricColumn, view::resolved_material_from_selection_for_design},
    verdict::{FixAction, Level, ReasonKind, Verdict, evaluate, gather, plan_fix},
    view_model::solid_status::status_text_and_is_problem,
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use pleochroma_cut_core::{Design, Edit, MissingAnchor};

/// The verdict of a design that solves, as the badge works it out (without the measured optics).
fn verdict_of(design: &Design) -> Verdict {
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    evaluate(&gather(design, Some(&solved), n_d, None))
}

/// The row of the tier called `name` in `design`.
fn row_in(design: &Design, name: &str) -> usize {
    design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("no tier is called {name:?}"))
}

/// Neither lesson asks the learner to pick another time before Off.
#[test]
fn off_is_picked_in_one_step() {
    const DESKTOP: &str = "Open the chevron on the right of the Solve button and choose Off \
                           under AUTO-SOLVE AFTER AN EDIT.";
    let catalog = GuideCatalog::new();
    for (id, title, web) in [
        (
            "solving-solve",
            "Turn auto-solve off",
            "Open the Auto: list next to the Solve button and choose Off.",
        ),
        (
            "solving-auto-solve",
            "Choose Off",
            "Open the Auto: list and choose Off.",
        ),
    ] {
        let desktop = catalog.get(id).expect("the desktop lesson");
        let browser = catalog
            .web_guide(id, WebLibrary::Unavailable)
            .expect("the web lesson");
        for (guide, line) in [(desktop, DESKTOP), (&browser, web)] {
            let step = guide
                .steps
                .iter()
                .find(|step| step.title == title)
                .expect("the step that chooses Off");
            assert_eq!(step.actions, [line], "{id}");
        }
    }
}

#[test]
fn the_solve_lesson_can_be_played() {
    walk(
        "solving-solve",
        vec![
            read(),
            act(|sim| sim.raise(events::AUTO_SOLVE_OFF)),
            act(|sim| sim.set_angle("Crown Main", "36")),
            act(Sim::solve),
            read(),
            read(),
        ],
    );
}

/// The status-strip lines of the solving lessons describe the strip the desktop draws: a mark,
/// the line Closed solid with its volume in the tooltip and in Details, a state word only for
/// Stale, Solving and Failed, and the Details button at the right end.
#[test]
fn the_status_lessons_describe_the_strip_the_desktop_draws() {
    for guide in super::all_guides() {
        for step in &guide.steps {
            for field in step.fields() {
                let text = step.text(field);
                for old in [
                    "with a volume",
                    "state word says Solved",
                    "The dot is green",
                    "at the right of the strip says",
                    "Click the link at the right end",
                ] {
                    assert!(
                        !text.contains(old),
                        "{} / {:?} {field:?} still says {old:?}: {text:?}",
                        guide.id,
                        step.title
                    );
                }
            }
        }
    }
    let guide = guide_named("solving-solve");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Read the result")
        .expect("the solve lesson reads the result");
    assert!(
        step.actions.iter().any(|action| {
            action.ends_with(
                "Left of the line the strip shows a state word only when something needs \
                 saying: Stale, Solving or Failed.",
            )
        }),
        "{:?}",
        step.actions
    );
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.settle();
    let (text, is_problem) = status_text_and_is_problem(&sim.session.design);
    assert!(!is_problem, "{text}");
    assert!(text.starts_with("Closed solid"), "{text}");
    let volume = text
        .split_once("volume ")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|number| number.parse::<f64>().ok())
        .expect("the status line carries the volume the lesson sends the learner to");
    assert!(volume > 0.0, "{text}");
}

#[test]
fn the_auto_solve_lesson_can_be_played() {
    walk(
        "solving-auto-solve",
        vec![
            read(),
            act(|sim| sim.raise(events::AUTO_SOLVE_OFF)),
            act(|sim| sim.set_angle("Crown Main", "36")),
            act(|sim| sim.raise(events::AUTO_SOLVE_ON)),
            act(|sim| {
                sim.set_angle("Crown Main", "34.5");
                // Auto-solve: nobody presses Solve, the solve lands by itself.
                sim.settle();
            }),
            read(),
        ],
    );
}

#[test]
fn the_status_lesson_can_be_played() {
    walk(
        "solving-status",
        vec![
            act(Sim::solve),
            read(),
            act(|sim| {
                let girdle = sim.row("Girdle");
                sim.apply(Edit::SetConstraint {
                    index: girdle,
                    constraint: MeetConstraint::MeetExisting,
                });
            }),
            act(Sim::solve),
            act(|sim| {
                let girdle = sim.row("Girdle");
                sim.apply(Edit::SetConstraint {
                    index: girdle,
                    constraint: MeetConstraint::ScaleReference(1.0),
                });
                sim.solve();
            }),
            read(),
        ],
    );
}

#[test]
fn a_girdle_with_no_anchor_does_not_solve_and_says_so() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    let girdle = sim.row("Girdle");
    sim.apply(Edit::SetConstraint {
        index: girdle,
        constraint: MeetConstraint::MeetExisting,
    });
    let error = sim
        .session
        .design
        .solve()
        .expect_err("the girdle has no anchor");
    assert!(
        error.to_string().contains("Girdle has no anchor"),
        "the strip's sentence: {error}"
    );
    sim.solve();
    assert!(!sim.solved, "a design that does not solve is not solved");
}

/// The status lesson quotes the sentence the solver writes about a girdle without an anchor,
/// and gives the reason in the same terms.
#[test]
fn the_status_lesson_quotes_the_message_of_the_solver() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("solving-status").expect("the status lesson");
    let step = |title: &str| {
        guide
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("no step is called {title:?}"))
    };
    let check: &str = &step("Solve the broken design").check;
    let quoted = format!(
        "the line reads: {}",
        MissingAnchor::block_sentence(Block::Girdle)
    );
    assert!(check.ends_with(&quoted), "{check}");
    let why: &str = &step("Take away the girdle's anchor").why;
    assert!(why.contains("needs one tier whose size is given"), "{why}");
    assert!(!why.contains("exact scale value"), "{why}");
}

#[test]
fn the_verdict_lesson_can_be_played() {
    walk(
        "solving-verdict",
        vec![
            act(Sim::solve),
            read(),
            act(|sim| sim.raise(events::VERDICT_OPENED)),
            read(),
            act(|sim| sim.set_material("Opal")),
            act(|sim| {
                sim.solve();
                sim.raise(events::VERDICT_OPENED);
            }),
            read(),
        ],
    );
}

#[test]
fn a_lower_index_material_gives_the_standard_brilliant_a_windowing_reason() {
    let mut sim = Sim::start(&StartingState::Template(STANDARD));
    sim.set_material("Opal");
    let verdict = verdict_of(&sim.session.design);
    assert_ne!(verdict.level, Level::Good, "{}", verdict.headline);
    let windowing = verdict
        .reasons
        .iter()
        .find(|reason| reason.kind == ReasonKind::Windowing)
        .expect("a pavilion facet is below the critical angle of opal");
    assert!(windowing.tier.is_some(), "Show has a tier to select");
}

/// The unnamed template is checked against the solve and geometry on both platforms.
#[test]
fn the_verdict_lesson_describes_the_badge_the_stone_really_shows() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue.get("solving-verdict").expect("the desktop lesson");
    let browser = catalogue
        .web_guide("solving-verdict", WebLibrary::Unavailable)
        .expect("the browser lesson");
    let mut sim = Sim::start(&desktop.starting_state);
    let design = &sim.session.design;
    assert_eq!(design.material.name, None);
    assert_eq!(design.material.refractive_index_override, None);
    let culet = row_in(design, "Culet");
    let first = verdict_of(design);
    assert_eq!(first.level, Level::Check);
    assert_eq!(first.headline, "Check 1 thing.");
    let [small] = first.reasons.as_slice() else {
        panic!("expected only the culet warning: {:?}", first.reasons);
    };
    assert_eq!(small.kind, ReasonKind::Undersized);
    assert_eq!(small.tier, Some(culet), "Show has a tier to select");
    assert_eq!(small.fix, None, "a small facet has no Fix");
    assert!(small.text.contains("too small to polish"), "{}", small.text);

    for guide in [desktop, &browser] {
        let badge = guide.steps[1].actions.join(" ");
        assert!(badge.contains(&format!("This stone reads {}", first.level.word())));
        assert!(badge.contains(&first.headline));
        assert!(badge.contains("too small to polish"));
        let reasons = &guide.steps[2].check;
        assert!(reasons.contains("Show appears for a reason tied to a tier"));
        assert!(reasons.contains("Culet reason has Show but no Fix"));
        assert!(!guide.steps[4].why.to_ascii_lowercase().contains("diamond"));
        assert!(!guide.steps.iter().any(|step| step.check.contains("no longer says Good")));
    }

    sim.set_material("Opal");
    let design = &sim.session.design;
    let geometry = verdict_of(design);
    assert_eq!(geometry.level, Level::Check, "{}", geometry.headline);
    assert!(geometry.reasons.iter().all(|reason| reason.level == Level::Check));
    assert!(geometry.reasons.contains(small), "the culet warning remains");
    let mut angles: Vec<_> = geometry
        .reasons
        .iter()
        .filter(|reason| reason.kind == ReasonKind::Windowing)
        .map(|reason| {
            assert!(reason.text.contains("critical angle"), "{}", reason.text);
            let tier = reason.tier.expect("a below-critical-angle reason has Show");
            design.tiers[tier].angle_deg.abs().to_bits()
        })
        .collect();
    angles.sort_unstable();
    assert_eq!(angles, [41.0_f64.to_bits(), 42.5_f64.to_bits()]);
    let again = &browser.steps[5];
    assert!(again.check.contains(&format!("still says {}", geometry.level.word())));
    assert!(again.check.contains("Pavilion Main and Lower Girdle"));
    assert!(again.why.contains("figures card in Solid"));
}

#[test]
fn attached_optics_give_the_desktop_verdict_lesson_three_whole_stone_problems() {
    let guide = guide_named("solving-verdict");
    let mut sim = Sim::start(&guide.starting_state);
    sim.set_material("Opal");
    let design = &sim.session.design;
    let solved = design.solve().expect("the design closes in Opal");
    let inputs = gather(design, Some(&solved), design.effective_refractive_index(), None);
    let geometry = evaluate(&inputs);
    assert_eq!(geometry.level, Level::Check);

    // Independent representative readings from the Opal lesson, attached as Cut attaches its
    // measurements after gathering the same solve and geometry.
    let measured = evaluate(&inputs.with_optics(Some(MetricColumn {
        brilliance_pct: 4.5,
        windowing_pct: 34.4,
        extinction_pct: 62.5,
        extinct_by_head_pct: None,
    })));
    assert_eq!(measured.level, Level::Problem);
    let problems: Vec<_> = measured
        .reasons
        .iter()
        .filter(|reason| reason.level == Level::Problem)
        .collect();
    assert_eq!(problems.len(), 3, "{}", measured.headline);
    for kind in [
        ReasonKind::OpticalWindowing,
        ReasonKind::OpticalExtinction,
        ReasonKind::OpticalBrilliance,
    ] {
        let reason = problems
            .iter()
            .find(|reason| reason.kind == kind)
            .expect("this measured figure is a Problem");
        assert_eq!(reason.tier, None);
        assert_eq!(reason.fix, None);
    }
    assert!(geometry.reasons.iter().all(|reason| measured.reasons.contains(reason)));
    let again = &guide.steps[5];
    assert!(again.check.contains(&format!("the badge says {}", measured.level.word())));
    assert!(again.check.contains("measured windowing, extinction and low brilliance"));
    assert!(again.why.contains("The optical reasons describe the whole stone"));
}

#[test]
fn the_verdict_fixes_lesson_can_be_played() {
    walk(
        "solving-verdict-fixes",
        vec![
            act(Sim::solve),
            act(|sim| {
                let table = sim.row("Table");
                sim.apply(Edit::RemoveTier { index: table });
            }),
            // A solve lands (button or auto-solve): the stone still closes without a table.
            act(Sim::settle),
            act(|sim| {
                let design = sim.session.design.clone();
                let n_d = design.effective_refractive_index();
                let plan =
                    plan_fix(&design, &FixAction::AddTable, n_d).expect("a table can be added");
                sim.apply(plan.edit);
            }),
            act(|sim| {
                let crown = sim.row("Crown Main");
                let mut tier = sim.session.design.tiers[crown].clone();
                let at = tier
                    .indices
                    .iter()
                    .position(|index| (*index - 12.0).abs() < 1e-9)
                    .expect("the crown mains include position 12");
                tier.indices[at] = 12.4;
                sim.apply(Edit::SetIndices {
                    index: crown,
                    indices: tier.indices,
                    detached: tier.detached,
                });
            }),
            act(|sim| {
                sim.settle();
                let design = sim.session.design.clone();
                let tier = row_in(&design, "Crown Main");
                let n_d = design.effective_refractive_index();
                let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier }, n_d)
                    .expect("the index can be snapped");
                sim.apply(plan.edit);
            }),
            read(),
        ],
    );
}

#[test]
fn the_snap_step_puts_the_crown_back_on_its_own_teeth() {
    let mut sim = Sim::start(&StartingState::Template(STANDARD));
    let crown = sim.row("Crown Main");
    let kept = sim.session.design.tiers[crown].indices.clone();
    let guide = guide_named("solving-verdict-fixes");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Type an index between two teeth")
        .expect("the lesson types an index");
    let action = step.text(StepField::Action(1));
    assert!(action.contains("change 12 to 12.4"), "{action}");
    let mut tier = sim.session.design.tiers[crown].clone();
    let at = tier
        .indices
        .iter()
        .position(|index| (*index - 12.0).abs() < 1e-9)
        .expect("the crown mains include position 12");
    tier.indices[at] = 12.4;
    sim.apply(Edit::SetIndices {
        index: crown,
        indices: tier.indices,
        detached: tier.detached,
    });
    sim.settle();
    let design = sim.session.design.clone();
    let n_d = design.effective_refractive_index();
    let plan = plan_fix(&design, &FixAction::SnapToTeeth { tier: crown }, n_d)
        .expect("the index can be snapped");
    sim.apply(plan.edit);
    assert_eq!(
        sim.session.design.tiers[crown].indices, kept,
        "the snapped crown is back on the template's teeth"
    );
}

#[test]
fn a_crown_with_no_table_is_a_reason_with_an_add_a_table_fix() {
    let mut sim = Sim::start(&StartingState::Template(STANDARD));
    let table = sim.row("Table");
    sim.apply(Edit::RemoveTier { index: table });
    let verdict = verdict_of(&sim.session.design);
    let reason = verdict
        .reasons
        .iter()
        .find(|reason| reason.kind == ReasonKind::MissingTable)
        .expect("the verdict notices the crown has no table");
    assert_eq!(reason.fix, Some(FixAction::AddTable));
    let n_d = sim.session.design.effective_refractive_index();
    let plan = plan_fix(&sim.session.design, &FixAction::AddTable, n_d).expect("a table fits");
    sim.apply(plan.edit);
    assert!(
        sim.session
            .design
            .tiers
            .iter()
            .any(|tier| tier.name == "Table")
    );
}

#[test]
fn an_index_between_two_teeth_is_a_reason_with_a_snap_to_teeth_fix() {
    let mut sim = Sim::start(&StartingState::Template(STANDARD));
    let crown = sim.row("Crown Main");
    let mut indices = sim.session.design.tiers[crown].indices.clone();
    let at = indices
        .iter()
        .position(|index| (*index - 12.0).abs() < 1e-9)
        .expect("the crown mains include position 12");
    indices[at] = 12.5;
    sim.apply(Edit::SetIndices {
        index: crown,
        indices,
        detached: Vec::new(),
    });
    let verdict = verdict_of(&sim.session.design);
    let reason = verdict
        .reasons
        .iter()
        .find(|reason| reason.kind == ReasonKind::OffGear)
        .expect("the verdict notices the index between two teeth");
    assert_eq!(reason.fix, Some(FixAction::SnapToTeeth { tier: crown }));
}

#[test]
fn the_preform_lesson_can_be_played() {
    walk(
        "solving-preform",
        vec![
            act(|sim| sim.open_tab(InspectorTab::Preform)),
            read(),
            act(|sim| {
                let mut preform = sim.session.design.preform.clone();
                assert!(
                    (preform.half_width - 1.5).abs() < 1e-9,
                    "the lesson says the rough starts at 1.5"
                );
                preform.half_width = 1.8;
                sim.apply(Edit::SetPreform { preform });
            }),
            act(Sim::settle),
            read(),
        ],
    );
}

#[test]
fn the_preform_lesson_lists_the_profile_in_screen_order() {
    let guide = guide_named("solving-preform");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Read the proportions")
        .expect("the lesson reads the proportions");
    let line = "The PROFILE box lists Table, Crown height, Crown angle, Girdle thickness, Pavilion depth, Pavilion angle and Total depth. L/W, C/W, P/W and G/W are on a row of their own under it.";
    assert_eq!(step.text(StepField::Action(0)), line);
}

#[test]
fn the_yield_lesson_can_be_played() {
    walk(
        "solving-yield-carat",
        vec![
            act(|sim| sim.set_material("Quartz")),
            act(|sim| sim.open_tab(InspectorTab::Preform)),
            act(|sim| {
                sim.apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: Some(8.0),
                });
            }),
            act(Sim::settle),
            read(),
        ],
    );
}

#[test]
fn the_yield_lesson_requires_the_current_girdle_width_to_be_eight_mm() {
    let catalog = GuideCatalog::new();
    let guide = catalog
        .get("solving-yield-carat")
        .expect("the yield lesson is registered");
    let sizing = guide
        .steps
        .iter()
        .find(|step| step.title == "Give the stone a size")
        .expect("the lesson prescribes a size");
    assert_eq!(sizing.waiting, "the girdle width set to 8 mm");

    let mut sim = Sim::start(&guide.starting_state);
    assert_eq!(sim.session.design.girdle_diameter_mm, None);
    assert!(!sim.met(&sizing.goal));
    for (width, met) in [(7.0, false), (8.0, true), (7.0, false)] {
        sim.apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(width),
        });
        assert_eq!(sim.session.design.girdle_diameter_mm, Some(width));
        assert_eq!(
            sim.met(&sizing.goal),
            met,
            "the current width is {width} mm"
        );
    }
}

#[test]
fn the_materials_the_lessons_name_are_known_and_in_the_order_the_text_says() {
    // Opal has the lowest index (the verdict lesson), and sapphire moves to quartz, the lower
    // index and so the larger critical angle (Retarget: Shift and Optimize).
    let sim = Sim::start(&StartingState::Template(STANDARD));
    let index = |name: &str| {
        let stone =
            resolved_material_from_selection_for_design(&material(name), &[], &sim.session.design)
                .unwrap_or_else(|problem| panic!("the lesson names {name}: {problem}"));
        assert_eq!(
            stone.name(),
            name,
            "the catalog supplies the species the lesson names"
        );
        stone.n_d()
    };
    let (opal, quartz, sapphire) = (index("Opal"), index("Quartz"), index("Sapphire"));
    assert!(opal < quartz && quartz < sapphire);
    assert!(
        (opal - 1.45).abs() < 0.01,
        "the lesson says opal is 1.45, not {opal}"
    );
}
