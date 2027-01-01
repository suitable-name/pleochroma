//! The Rough Planner's Saved Plans tab: the browser's saved plan cards and list carry the
//! desktop's texts, a save keeps the shapes an opened saved plan recorded, and a save writes
//! the layouts and Crystal Axis settings as they stand on screen.

use super::{assert_mirrored, web_app};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::{
    crystal_axis::{OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{
        fit::StonePose,
        job::replace_stone,
        orientation::{PlanSettingsOverrides, RuleChoice, RuleSetting, StoneChoice},
        saved::{
            convert::CandidateSource,
            dto::{PoseChoiceDto, RoughColourDto},
            fixtures::{
                LIBRARY_STAMP, SPECIFIC_GRAVITY, plain_block, sample_designs, sample_layout,
                sample_stones, settings, volume_of,
            },
            format::{
                CarriedSections, SerializeInput, parse_and_validate_plan, payload_version_of,
                serialize_loaded_plan,
            },
        },
        zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
    },
};
use pleochroma_web_core::planner_save::{ranked_for_save, serialize_saved_plan};
use std::{collections::BTreeMap, fs};

/// The browser's Saved Plans tab mirrors the desktop's `saved_list.slint`: the card's menu,
/// inline rename and delete question, the empty list and Import.
#[test]
fn the_browser_saved_plans_mirror_the_desktop() {
    assert_mirrored(
        &["components/rough_planner/saved_list.slint"],
        &["planner/saved_list.slint"],
        &[],
    );
}

/// The browser save hands the shown plan's recorded shapes to the shared design-record
/// builder: an opened saved plan's design records keep the shapes its file recorded even
/// when the library measures the designs differently today, while a fresh plan's empty
/// shapes fall back to those measurements.
#[test]
fn the_browser_save_stores_an_opened_plans_recorded_shapes() {
    let Some(web_app) = web_app() else {
        return;
    };
    let save = fs::read_to_string(web_app.join("src/planner/results/save.rs"))
        .expect("the browser planner save module");
    let flat = save.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("design_records(&ranked, &plan.titles, &plan.shapes, measures)"),
        "save_payload does not hand the plan's recorded shapes to design_records"
    );
    assert!(
        !flat.contains("fn design_records("),
        "the browser save still builds its design records without the recorded shapes"
    );
}

/// A right-handed orthonormal pose for a stone turned by hand.
const fn free_pose() -> StonePose {
    StonePose {
        center_mm: [1.0, 2.0, 3.0],
        axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        mm_per_unit: 2.5,
    }
}

/// The Crystal Axis rules and stone choices of a cutter's edits after planning: an edited plan
/// rule and design rule, a choice on a row the save leaves out, a box pose, a lock with a Reason
/// that needs escaping, and a free pose.
fn edited_overrides() -> PlanSettingsOverrides {
    let mut overrides = PlanSettingsOverrides::default();
    overrides.set_plan(RuleSetting {
        choice: RuleChoice::Set(OrientationRule {
            kind: OrientationRuleKind::InTablePlane,
            tolerance_deg: 10.0,
            strength: RuleStrength::Required,
        }),
        reason: "cut for color".to_string(),
        remembered_weight: None,
    });
    overrides.set_design(
        1,
        RuleSetting {
            choice: RuleChoice::Ignore,
            reason: "this one lies flat".to_string(),
            remembered_weight: None,
        },
    );
    overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 1,
            locked: true,
            ..StoneChoice::default()
        },
    );
    overrides.set_stone_choice(
        1,
        0,
        StoneChoice {
            pose: 2,
            locked: true,
            reason: "kept \"the window\"\n\\flat".to_string(),
            ..StoneChoice::default()
        },
    );
    overrides.set_stone_choice(
        1,
        1,
        StoneChoice {
            pose: 3,
            ..StoneChoice::default()
        },
    );
    overrides.set_stone_choice(
        2,
        1,
        StoneChoice {
            free_pose: Some(free_pose()),
            ..StoneChoice::default()
        },
    );
    overrides
}

/// A save writes the layouts with the cutter's re-fit edits applied and the Crystal Axis rules
/// and stone choices as they stand: the edited rules and the planned rules in `[axis]`, and
/// the stone choices in the `[[pose_choices]]` and `[[axis.stones]]` sections, moved to the
/// positions of the saved layouts with a choice on an unsaved row dropped.
#[test]
fn a_browser_save_writes_the_edited_layouts_rules_and_stone_choices() {
    let model = plain_block();
    let plan_settings = settings();
    // Row 1 with its last stone re-fitted to a heavier stone of the same piece.
    let mut edited = sample_layout();
    let mut fitted = sample_stones()[2];
    fitted.volume_mm3 = 6.0;
    fitted.carat = 6.0 * SPECIFIC_GRAVITY / 200.0;
    assert!(
        replace_stone(&mut edited, 2, fitted, Some(volume_of(&model))),
        "the fixture layout has a third stone to re-fit"
    );
    // The layouts on screen: rows 1 and 2 are starred, and row 1 was re-fitted.
    let layouts = vec![sample_layout(), edited.clone(), sample_layout()];
    let keep = [false, true, true];
    let ranked = ranked_for_save(&layouts, &keep, true);
    assert_eq!(
        ranked.iter().map(|entry| entry.rank).collect::<Vec<_>>(),
        vec![2, 3],
        "the saved layouts keep the ranks they had on screen"
    );
    assert_eq!(
        ranked[0].layout, &edited,
        "row 1 is saved as it was re-fitted"
    );
    let stored_designs = sample_designs();
    let overrides = edited_overrides();
    let planned = PlanSettingsOverrides::default();
    let text = serialize_saved_plan(
        &SerializeInput {
            name: "Edited after planning",
            created_at: 1_790_000_000,
            library_id: Some(LIBRARY_STAMP),
            model: &model,
            material_name: "Aquamarine",
            weighed_ct: Some(8.9),
            settings: &plan_settings,
            candidate_source: CandidateSource::Library,
            designs: &stored_designs,
            layouts: &ranked,
        },
        &overrides,
        Some(&planned),
        None,
        &CarriedSections::default(),
    )
    .expect("the edited plan saves");
    let loaded = parse_and_validate_plan(&text).expect("the saved plan opens again");
    assert_eq!(loaded.layouts, vec![edited, sample_layout()]);
    assert_eq!(loaded.overrides.plan, overrides.plan);
    assert_eq!(loaded.overrides.designs, overrides.designs);
    assert_eq!(
        loaded.overrides.stones,
        BTreeMap::from([
            (
                (0, 0),
                StoneChoice {
                    pose: 2,
                    locked: true,
                    reason: "kept \"the window\"\n\\flat".to_string(),
                    ..StoneChoice::default()
                }
            ),
            (
                (0, 1),
                StoneChoice {
                    pose: 3,
                    ..StoneChoice::default()
                }
            ),
            (
                (1, 1),
                StoneChoice {
                    free_pose: Some(free_pose()),
                    ..StoneChoice::default()
                }
            ),
        ]),
        "the stone choices move to the saved layouts and the unsaved row's choice is dropped"
    );
    assert_eq!(
        loaded.planned_rules,
        Some(planned),
        "the rules the layouts were planned with are recorded"
    );
    assert_eq!(payload_version_of(&text), Some(5));
}

/// A plan with only a box pose and no edited rules saves the pose as a `[[pose_choices]]`
/// section and needs the schema version that holds that section.
#[test]
fn a_box_pose_alone_saves_as_a_pose_choice_section() {
    let model = plain_block();
    let plan_settings = settings();
    let layouts = vec![sample_layout()];
    let ranked = ranked_for_save(&layouts, &[false], false);
    let stored_designs = sample_designs();
    let mut overrides = PlanSettingsOverrides::default();
    overrides.set_stone_choice(
        0,
        1,
        StoneChoice {
            pose: 3,
            ..StoneChoice::default()
        },
    );
    let text = serialize_saved_plan(
        &SerializeInput {
            name: "One pose",
            created_at: 1_790_000_000,
            library_id: Some(LIBRARY_STAMP),
            model: &model,
            material_name: "Aquamarine",
            weighed_ct: None,
            settings: &plan_settings,
            candidate_source: CandidateSource::Library,
            designs: &stored_designs,
            layouts: &ranked,
        },
        &overrides,
        None,
        None,
        &CarriedSections::default(),
    )
    .expect("the plan with a box pose saves");
    assert!(text.contains("[[pose_choices]]"), "{text}");
    assert!(!text.contains("[axis"), "{text}");
    assert_eq!(payload_version_of(&text), Some(4));
    let loaded = parse_and_validate_plan(&text).expect("the saved plan opens again");
    assert_eq!(loaded.overrides, overrides);
    assert_eq!(loaded.planned_rules, None);
}

/// The browser save builds its payload from the layouts on screen with the cutter's re-fit and
/// hand-turn edits laid over them and from the Crystal Axis rules and stone choices as they
/// stand, and hands the rules the plan was planned with to the shared text writer, as the
/// desktop snapshot does.
#[test]
fn the_browser_save_writes_the_edited_layouts_and_crystal_axis_settings() {
    let Some(web_app) = web_app() else {
        return;
    };
    let save = fs::read_to_string(web_app.join("src/planner/results/save.rs"))
        .expect("the browser planner save module");
    let flat = save.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("let layouts = axis::layouts_with_edits(state);"),
        "the save does not take the layouts on screen with the cutter's edits"
    );
    assert!(
        flat.contains("&state.history.overrides"),
        "the save does not take the Crystal Axis rules and stone choices as they stand"
    );
    assert!(
        flat.contains("Some(&plan.overrides)"),
        "the save does not record the rules the plan was planned with"
    );
    assert!(
        flat.contains("serialize_saved_plan("),
        "the save does not write the stone choices into the saved text"
    );
    assert!(
        !flat.contains("serialize_assembled_plan("),
        "the save writes its payload without the stone choice sections"
    );
}

/// An opened plan whose file records the rules its layouts were planned with keeps that record
/// through a re-save made from the rules the plan holds: `[axis.planned]` still separates the
/// rules the cutter holds from the rules the layouts were planned with.
#[test]
fn re_saving_an_opened_plan_keeps_the_rules_its_layouts_were_planned_with() {
    let model = plain_block();
    let plan_settings = settings();
    let layouts = vec![sample_layout()];
    let ranked = ranked_for_save(&layouts, &[false], false);
    let stored_designs = sample_designs();
    let input = || SerializeInput {
        name: "Planned earlier",
        created_at: 1_790_000_000,
        library_id: Some(LIBRARY_STAMP),
        model: &model,
        material_name: "Aquamarine",
        weighed_ct: None,
        settings: &plan_settings,
        candidate_source: CandidateSource::Library,
        designs: &stored_designs,
        layouts: &ranked,
    };
    let edited = edited_overrides();
    let planned = PlanSettingsOverrides::default();
    let carried = CarriedSections::default();
    let text = serialize_saved_plan(&input(), &edited, Some(&planned), None, &carried)
        .expect("the edited plan saves");
    let opened = parse_and_validate_plan(&text).expect("the saved plan opens again");
    assert_eq!(opened.planned_rules, Some(planned.clone()));
    let planned_of_opened = opened.planned_overrides();
    assert!(
        planned_of_opened.stones.is_empty(),
        "the stone choices stay with the results on screen"
    );

    let resaved = serialize_saved_plan(
        &input(),
        &opened.overrides,
        Some(&planned_of_opened),
        None,
        &carried,
    )
    .expect("the opened plan saves again");
    let again = parse_and_validate_plan(&resaved).expect("the re-saved plan opens again");
    assert_eq!(again.overrides.plan, opened.overrides.plan);
    assert_eq!(again.overrides.designs, opened.overrides.designs);
    assert_eq!(
        again.planned_rules,
        Some(planned),
        "the planned rules survive a re-save of the opened plan"
    );
}

/// A starred save without a star covers no row, and the browser asks the shared refusal.
#[test]
fn the_browser_refuses_an_empty_selection_too() {
    assert!(ranked_for_save(&[sample_layout()], &[false], true).is_empty());
    let Some(web_app) = web_app() else {
        return;
    };
    let save = fs::read_to_string(web_app.join("src/planner/results/save.rs"))
        .expect("the browser planner save module");
    let flat = save.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("save_refusal("), "the refusal is not asked");
    assert!(flat.contains("NO_LAYOUTS_TO_SAVE"));
    assert!(!flat.contains("There are no results to save"));
}

/// A save of a subset keeps the opened plan's color and moves the
/// color wizard's choices to the saved layouts, dropping the one of a layout left out. A
/// writer that drops the carried sections fails both assertions.
#[test]
fn a_save_of_a_subset_moves_the_carried_color_choices() {
    let model = plain_block();
    let plan_settings = settings();
    let layouts = vec![sample_layout(), sample_layout(), sample_layout()];
    let ranked = ranked_for_save(&layouts, &[false, false, true], true);
    let stored_designs = sample_designs();
    let colour = RoughColourDto {
        version: ZONING_FORMAT_VERSION,
        zoned_json: encode_zoned(&ZonedAbsorption::new(ZoneAbsorption::per_mm(
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(480.0, 40.0, 0.05)]),
        )))
        .expect("the zones are valid"),
        fit_json: "{\"fit\":true}".to_string(),
        created: 1_700_000_123,
    };
    let choice = |layout, pose| PoseChoiceDto {
        layout,
        stone: 1,
        pose,
    };
    let carried = CarriedSections {
        colour: Some(colour.clone()),
        wizard_pose_choices: vec![choice(0, 2), choice(2, 3)],
        wizard_best_color: true,
    };
    let text = serialize_saved_plan(
        &SerializeInput {
            name: "Colored",
            created_at: 1_790_000_000,
            library_id: Some(LIBRARY_STAMP),
            model: &model,
            material_name: "Aquamarine",
            weighed_ct: None,
            settings: &plan_settings,
            candidate_source: CandidateSource::Library,
            designs: &stored_designs,
            layouts: &ranked,
        },
        &PlanSettingsOverrides::default(),
        None,
        None,
        &carried,
    )
    .expect("the colored plan saves");
    let loaded = parse_and_validate_plan(&text).expect("the saved plan opens again");
    assert_eq!(loaded.colour, Some(colour));
    assert_eq!(loaded.wizard_pose_choices, vec![choice(0, 3)]);
}

/// The browser keeps the Stone Orientation through a save, and a plan without it writes no
/// key.
#[test]
fn the_file_key_round_trips() {
    let model = plain_block();
    let plan_settings = settings();
    let layouts = vec![sample_layout()];
    let ranked = ranked_for_save(&layouts, &[true], true);
    let stored_designs = sample_designs();
    let colour = RoughColourDto {
        version: ZONING_FORMAT_VERSION,
        zoned_json: encode_zoned(&ZonedAbsorption::new(ZoneAbsorption::per_mm(
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(480.0, 40.0, 0.05)]),
        )))
        .expect("the zones are valid"),
        fit_json: "{\"fit\":true}".to_string(),
        created: 1_700_000_123,
    };
    let save = |best: bool, poses: Vec<PoseChoiceDto>| {
        let carried = CarriedSections {
            colour: Some(colour.clone()),
            wizard_pose_choices: poses,
            wizard_best_color: best,
        };
        serialize_saved_plan(
            &SerializeInput {
                name: "Colored",
                created_at: 1_790_000_000,
                library_id: Some(LIBRARY_STAMP),
                model: &model,
                material_name: "Aquamarine",
                weighed_ct: None,
                settings: &plan_settings,
                candidate_source: CandidateSource::Library,
                designs: &stored_designs,
                layouts: &ranked,
            },
            &PlanSettingsOverrides::default(),
            None,
            None,
            &carried,
        )
        .expect("the plan saves")
    };
    let load = |text: &str| parse_and_validate_plan(text).expect("the saved plan opens again");

    let chosen = save(true, Vec::new());
    assert!(load(&chosen).wizard_best_color);

    let plain = save(false, Vec::new());
    assert!(!plain.contains("wizard_best_color"), "{plain}");
    assert!(!load(&plain).wizard_best_color);

    let posed = save(
        false,
        vec![PoseChoiceDto {
            layout: 0,
            stone: 1,
            pose: 2,
        }],
    );
    assert!(load(&posed).wizard_best_color, "the pose says so");

    let written = serialize_loaded_plan(&load(&chosen)).expect("written back");
    assert!(written.contains("wizard_best_color = true"), "{written}");
}

/// The browser planner hands an opened plan's planned rules to the shown plan (for the rule
/// warning, the stone rows and `[axis.planned]` on a re-save), resets the stone choices and
/// changed layouts when results install, and carries the locked stones of the selected result
/// into a re-plan.
#[test]
fn the_browser_planner_keeps_planned_rules_resets_edits_and_carries_locks() {
    let Some(web_app) = web_app() else {
        return;
    };
    let read = |relative: &str| {
        let text = fs::read_to_string(web_app.join(relative))
            .unwrap_or_else(|error| panic!("{relative} is missing: {error}"));
        text.chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>()
    };
    let saved = read("src/planner/saved.rs");
    assert!(
        saved.contains("letplanned_rules=plan.planned_overrides();"),
        "apply_opened does not keep the opened plan's planned rules"
    );
    assert!(
        saved.contains("overrides:planned_rules,"),
        "the shown plan does not carry the planned rules"
    );
    let results = read("src/planner/results.rs");
    assert!(
        results.contains("state.history.reset_for_shown(unsaved,&plan.layouts,&reasons);"),
        "installing new results does not reset the stone choices and changed layouts"
    );
    let run = read("src/planner/run.rs");
    assert!(
        run.contains("letmutlocked=super::axis::locked_for_plan(ui)?;"),
        "a re-plan does not carry the locked stones of the selected result"
    );
    assert!(
        run.contains("super::axis::locked_reasons_for_plan(ui)"),
        "a re-plan drops the Reasons of its locked stones"
    );
    assert!(
        run.contains("state.kept_reasons=kept_reasons"),
        "the run does not keep the locked stones' Reasons for the fresh results"
    );
    assert!(
        !run.contains("locked:Vec::new()"),
        "a re-plan still passes no locked stones"
    );
}
