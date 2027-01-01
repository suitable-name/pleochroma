use super::*;
use pleochroma_cut_core::design::ToolMotion;
use pleochroma_editor::{
    EditorSession,
    guide::{
        EVENTS, FacetAction, GuideCatalog, InspectorTab, PERFORM_COMMANDS, TIERS_MULTI_SELECTED,
        TierGesture, WebLibrary, lesson_start_spec, tier_position,
    },
    loading::parse_concave_tier_form,
};

#[test]
fn a_stop_says_what_it_was_given() {
    assert!(matches!(Stop::say("no"), Stop::Say(text) if text == "no"));
    assert_ne!(Stop::say("no"), Stop::Reported);
}

fn groove(tool: ConcaveTool, tool_angle_deg: Option<f64>, motion: ToolMotion) -> ConcaveTier {
    ConcaveTier {
        name: "Groove".to_owned(),
        angle_deg: -42.0,
        indices: vec![0.0, 24.0, 48.0, 72.0],
        instructions: String::new(),
        tool,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.25,
        tool_angle_deg,
        motion,
    }
}

#[test]
fn a_sequence_is_flattened_in_order() {
    let recipe = Perform::select("Crown Main").then(Perform::command(CMD_DUPLICATE));
    let atoms = plan(&recipe).expect("a plain sequence plans");
    assert_eq!(
        atoms,
        [
            Atom::Select("Crown Main".to_owned()),
            Atom::Command(Command::Duplicate)
        ]
    );
    let moved = plan(&Perform::move_up("Girdle", 2)).expect("a move plans");
    assert_eq!(moved.len(), 3, "the pick, then one move per place");
    assert_eq!(moved[2], Atom::Command(Command::MoveUp));
}

/// Plan the real web step, keeping its action unresolved until dispatch.
fn planned_action(lesson: &str, step: usize) -> TierAction {
    let guide = GuideCatalog::new()
        .web_guide(lesson, WebLibrary::Available)
        .expect("an offered lesson");
    let recipe = guide.steps[step].perform.as_ref().expect("a recipe");
    let atoms = plan(recipe).expect("a browser recipe");
    let [Atom::TierAction(action)] = atoms.as_slice() else {
        panic!("{lesson} step {step} needs exactly one tier action");
    };
    action.clone()
}

#[test]
fn chips_resolve_in_order_and_arithmetic_keeps_the_position_text() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let tier = tier_position(&session.design, "Crown Main").expect("the crown");
    let add = planned_action("tiers-arithmetic", 2);
    assert_eq!(
        add,
        TierAction::Facet {
            tier: "Crown Main".to_owned(),
            action: FacetAction::Add("96/16".to_owned()),
        }
    );
    let position = 6.0;
    let add_chip = TierGesture::Add { tier, position };
    assert_eq!(add.resolve(&session), Ok(add_chip));
    let expected = [
        add_chip,
        TierGesture::Remove { tier, position },
        TierGesture::Detach {
            tier,
            position: 84.0,
        },
        TierGesture::Remove {
            tier,
            position: 84.0,
        },
        TierGesture::Rotate { tier, teeth: 6.0 },
        TierGesture::Mirror(tier),
    ];
    for (i, gesture) in expected.into_iter().enumerate() {
        let action = planned_action("tiers-facet-chips", i);
        assert_eq!(action.resolve(&session), Ok(gesture));
        action.apply(&mut session).expect("the chip edit");
    }
    assert_eq!(session.history_position(), expected.len());
}

#[test]
fn the_row_actions_stay_distinct_from_bulk_commands() {
    assert_eq!(
        planned_action("tiers-adopt-imported-meets", 1),
        TierAction::AdoptOne
    );
    assert_eq!(
        planned_action("tiers-pin-to-mast", 1),
        TierAction::PinSolved("Upper Girdle".to_owned())
    );
}

#[test]
fn group_edits_require_the_exact_ticks_at_dispatch() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let [select, offset, delete] = [0, 1, 2].map(|i| planned_action("tiers-multi-select", i));
    let [crown, pavilion, extra] = ["Crown Main", "Pavilion Main", "Girdle"]
        .map(|name| tier_position(&session.design, name).expect("a template tier"));
    session.multi_selected.insert(extra);
    assert_eq!(
        select.resolve(&session),
        Ok(TierGesture::SelectPair([crown, pavilion]))
    );
    let effect = select.apply(&mut session).expect("tick two rows");
    assert_eq!(effect.event(), Some(TIERS_MULTI_SELECTED));
    assert_eq!(
        session.multi_selected,
        std::collections::BTreeSet::from([crown, pavilion])
    );
    assert_eq!(session.history_position(), 0);

    session.multi_selected.insert(extra);
    assert!(offset.resolve(&session).is_err());
    assert!(delete.resolve(&session).is_err());
    session.multi_selected.remove(&extra);
    assert_eq!(
        offset.resolve(&session),
        Ok(TierGesture::OffsetSelected(1.0))
    );
    offset.apply(&mut session).expect("offset the pair");
    assert_eq!(session.history_position(), 1);
    assert_eq!(delete.resolve(&session), Ok(TierGesture::DeleteSelected));
    delete.apply(&mut session).expect("delete the pair");
    assert!(session.multi_selected.is_empty());
    assert_eq!(session.design.tiers.len(), 2);
    assert_eq!(session.history_position(), 2);
}

#[test]
fn every_shared_command_has_a_browser_command_and_back() {
    for id in PERFORM_COMMANDS {
        let command = Command::from_id(id)
            .unwrap_or_else(|| panic!("the browser does not know the command {id:?}"));
        assert_eq!(command.id(), *id);
    }
    assert_eq!(
        Command::ALL.len(),
        PERFORM_COMMANDS.len(),
        "a command the shared list lacks"
    );
    assert_eq!(Command::from_id("no.such.command"), None);
}

#[test]
fn only_the_plain_view_toggles_report_their_own_event() {
    let reporting: Vec<Command> = Command::ALL
        .into_iter()
        .filter(|command| command.reported_event().is_some())
        .collect();
    assert_eq!(reporting, [Command::Snap, Command::Slice]);
    for command in reporting {
        let name = command.reported_event().expect("filtered above");
        assert!(EVENTS.contains(&name), "{name} is not a lesson event");
    }
}

#[test]
fn a_recipe_the_page_cannot_do_is_a_named_gap() {
    let step_series = |linked| StepSeries {
        name: "Step".to_owned(),
        start: "30".to_owned(),
        step: "4".to_owned(),
        count: 3,
        indices: "0:12:96".to_owned(),
        anchor: String::new(),
        linked,
    };
    assert_eq!(
        plan(&Perform::Steps(step_series(false))),
        Ok(vec![Atom::Steps(step_series(false))])
    );
    assert_eq!(
        plan(&Perform::Steps(step_series(true))),
        Ok(vec![Atom::Steps(step_series(true))])
    );
    assert_eq!(
        plan(&Perform::ClearRelation("Step3".to_owned())),
        Ok(vec![Atom::ClearRelation("Step3".to_owned())])
    );
    assert_eq!(
        plan(&Perform::PickMeetCorner("Table".to_owned())),
        Ok(vec![Atom::PickMeetCorner("Table".to_owned())])
    );
    assert_eq!(plan(&Perform::ViewMode(2)), Err(Gap::SolidWithTracer(2)));
    assert_eq!(plan(&Perform::ViewMode(5)), Err(Gap::SolidWithTracer(5)));
    assert!(matches!(plan(&Perform::ViewMode(9)), Err(Gap::Unknown(_))));
    assert!(
        Perform::inspector_tab(6).is_err() && Perform::inspector_tab(3).is_err(),
        "a tab the inspector does not have never becomes a recipe"
    );
    assert!(matches!(
        plan(&Perform::command("no.such.command")),
        Err(Gap::Unknown(_))
    ));
    assert!(matches!(
        plan(&Perform::GearIndexOffset("2.5".to_owned())),
        Err(Gap::Unknown(_))
    ));
    assert_eq!(
        plan(&Perform::command("help.shortcuts")),
        Ok(vec![Atom::Command(Command::Shortcuts)])
    );
    assert_eq!(
        plan(&Perform::command(Command::Manual.id())),
        Ok(vec![Atom::Command(Command::Manual)])
    );
    for view in [0, 1, 3, 4] {
        assert_eq!(
            plan(&Perform::ViewMode(view)),
            Ok(vec![Atom::ViewMode(view)])
        );
    }
    for tab in [0, 1, 2, 4, 5] {
        let recipe = Perform::inspector_tab(tab).expect("a real inspector tab");
        assert_eq!(plan(&recipe), Ok(vec![Atom::InspectorTab(tab)]));
    }
}

#[test]
fn the_stone_tab_is_a_recipe_tab() {
    let recipe = Perform::inspector_tab(5).expect("the Stone tab is an inspector tab");
    assert_eq!(plan(&recipe), Ok(vec![Atom::InspectorTab(5)]));
    assert_eq!(
        Perform::inspector_tab(6),
        Err("inspector tab 6 does not exist".to_owned())
    );
}

#[test]
fn a_gap_anywhere_refuses_the_whole_recipe() {
    let recipe = Perform::solve()
        .then(Perform::ViewMode(2))
        .then(Perform::undo());
    assert_eq!(plan(&recipe), Err(Gap::SolidWithTracer(2)));
}

#[test]
fn every_gap_says_something_to_the_learner() {
    for gap in [Gap::SolidWithTracer(2), Gap::Unknown("a thing".to_owned())] {
        let text = gap.to_string();
        assert!(!text.is_empty() && !text.ends_with('.'), "{text:?}");
    }
}

#[test]
fn a_new_design_keeps_its_card_and_spec() {
    let spec = lesson_start_spec(0);
    let recipe = Perform::NewDesign {
        template_index: 0,
        spec: Box::new(spec.clone()),
    };
    assert_eq!(
        plan(&recipe),
        Ok(vec![Atom::NewDesign {
            template_index: 0,
            spec: Box::new(spec)
        }])
    );
}

#[test]
fn the_browser_keeps_dirty_concave_drafts_and_accepts_a_clean_form() {
    assert_eq!(ConcaveForm::ensure_ready(false, false, false), Ok(()));
    assert_eq!(ConcaveForm::ensure_ready(true, false, false), Ok(()));
    for (dirty, warning) in [(true, false), (true, true), (false, true)] {
        assert_eq!(
            ConcaveForm::ensure_ready(true, dirty, warning),
            Err(Stop::say(
                "Save or discard the concave tier you are editing first."
            ))
        );
    }
}

#[test]
fn the_browser_plunge_uses_the_wheel_as_it_stands_at_dispatch() {
    let guide = GuideCatalog::new()
        .web_guide("tiers-concave-sphere-disc", WebLibrary::Available)
        .expect("the disc lesson");
    let add = plan(guide.steps[2].perform.as_ref().expect("add")).expect("add plan");
    let [Atom::AddConcave(form)] = add.as_slice() else {
        panic!("a new disc needs a complete form");
    };
    assert_eq!(form.fields.name, "Wheel");
    assert!(form.fields.reciprocating);
    let save = plan(guide.steps[3].perform.as_ref().expect("plunge")).expect("edit plan");
    let [Atom::EditConcave { tier, change }] = save.as_slice() else {
        panic!("the plunge must edit one live row");
    };
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let design = &mut session.design;
    design
        .concave_tiers
        .push(groove(ConcaveTool::Sphere, None, ToolMotion::Plunge));
    assert_eq!(
        ConcaveForm::edit(design, tier, change),
        Err(Stop::say(
            "There is no concave tier called 'Wheel' to change."
        ))
    );
    let mut wheel =
        parse_concave_tier_form(&form.fields, design.meta.gear_teeth).expect("the disc parses");
    wheel.diameter_ratio = 1.5_f64.next_up();
    wheel.tool_azimuth_deg = 10.0_f64.next_down();
    wheel.displacement = [-0.125, 0.1_f64.next_up(), 0.2];
    wheel.indices = vec![3.25, 38.0_f64.next_up()];
    wheel.instructions = "wide wheel".into();
    design.concave_tiers.push(wheel.clone());
    let (at, draft) = ConcaveForm::edit(design, tier, change).expect("live Wheel");
    assert_eq!(at, 1);
    assert_eq!(draft.tool_index, 3);
    wheel.motion = ToolMotion::Plunge;
    let saved = parse_concave_tier_form(&draft.fields, design.meta.gear_teeth)
        .expect("the browser can save the draft");
    assert_eq!(saved, wheel);
}

#[test]
fn the_tool_index_follows_the_combo_order() {
    for (at, tool) in ConcaveTool::ALL.iter().enumerate() {
        assert_eq!(
            tool_index(tool.code()),
            i32::try_from(at).expect("a handful of tools")
        );
        assert_eq!(
            tool_index(&tool.code().to_lowercase()),
            tool_index(tool.code())
        );
    }
    assert_eq!(tool_index("CYL"), 0);
    assert_eq!(tool_index("nonsense"), 0);
}

#[test]
fn a_concave_tier_fills_the_form_with_the_texts_the_form_reads_back() {
    let wheel = groove(ConcaveTool::Disc, Some(90.0), ToolMotion::Plunge);
    let form = concave_form(&wheel);
    assert_eq!(form.fields.name, "Groove");
    assert_eq!(form.fields.tool, "DSC");
    assert_eq!(form.tool_index, tool_index("DSC"));
    assert!(!form.fields.reciprocating);
    assert_eq!(form.fields.tool_angle_deg, "90");
    // Saved as the form saves it, the draft makes the same tier back.
    let parsed = parse_concave_tier_form(&form.fields, 96).expect("the draft parses");
    assert_eq!(parsed, wheel);
    let plain = concave_form(&groove(
        ConcaveTool::Cylinder,
        None,
        ToolMotion::Reciprocating,
    ));
    assert_eq!(plain.tool_index, 0);
    assert!(plain.fields.reciprocating);
    assert_eq!(plain.fields.tool_angle_deg, "");
}

#[test]
fn every_recipe_of_every_offered_lesson_plans() {
    let mut with_recipe = 0_usize;
    for library in [WebLibrary::Available, WebLibrary::Unavailable] {
        for guide in GuideCatalog::new().web_guides(library) {
            for step in &guide.steps {
                let Some(recipe) = &step.perform else {
                    continue;
                };
                with_recipe += 1;
                match plan(recipe) {
                    Ok(atoms) => assert!(
                        !atoms.is_empty(),
                        "{} / {}: an empty plan",
                        guide.id,
                        step.title
                    ),
                    Err(gap) => panic!("{} / {}: {gap}", guide.id, step.title),
                }
            }
        }
    }
    assert!(with_recipe > 0, "no offered lesson has a recipe");
}

#[test]
fn the_user_guide_command_plans_to_its_command_atom() {
    assert_eq!(
        plan(&Perform::command("help.manual")),
        Ok(vec![Atom::Command(Command::Manual)])
    );
}

#[test]
fn an_optimize_view_recipe_becomes_its_atom() {
    assert_eq!(
        plan(&Perform::OptimizeView(OptimizeView::Tune)),
        Ok(vec![Atom::OptimizeView(OptimizeView::Tune)])
    );
}

#[test]
fn a_history_view_recipe_becomes_its_atom() {
    let recipe = Perform::InspectorTab(InspectorTab::History)
        .then(Perform::HistoryView(HistoryView::Variants));
    assert_eq!(
        plan(&recipe),
        Ok(vec![
            Atom::InspectorTab(4),
            Atom::HistoryView(HistoryView::Variants),
        ])
    );
}
