//! End-to-end controls for the form, source index and geometry-specific target.

use super::*;
use crate::{
    material::{design_material_options, parse_design_material_form},
    material_lookup::MaterialSource,
    retarget::view::{
        TargetForm, initial_target, initial_target_index, resolve_target, resolve_target_selection,
        resolved_material_from_selection, resolved_material_from_selection_for_design,
    },
};
use pleochroma::{cast::f64_to_f32, render_setup::material_for_stone_oriented};
use pleochroma_cut_core::{
    CrystalAxis,
    material::pattern::{PatternAxis, TemplateId, follow_noted_pattern, template},
};

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

// A genuine cut and no pinned tiers in scope. Both modes can make a proposal,
// so failing to parse cannot hide behind an unrelated refusal by the solver.
fn current_stone() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![ConstraintTier {
            angle_deg: 90.0,
            name: "Girdle".to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(0.75),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    );
    design.material = named("Diamond");
    design.material.specific_gravity_override = Some(3.55);
    design
}

fn modes() -> [RetargetMode; 2] {
    [
        RetargetMode::Shift,
        RetargetMode::Optimize(OptimizeConfig {
            max_evaluations: 4,
            ..OptimizeConfig::default()
        }),
    ]
}

fn form<'a>(options: &'a [String], name: &str, text: &'a str) -> TargetForm<'a> {
    TargetForm {
        options,
        combo_index: initial_target_index(&named(name), options).expect("listed"),
        ri_override_text: text,
    }
}

fn assert_form_refused(
    design: &Design,
    custom: &[GemMaterial],
    input: TargetForm<'_>,
    reason: &str,
) {
    // No front end plans, searches or applies without a resolved target, so the refusal of
    // these two calls is the whole gate.
    let before = design.clone();
    assert_eq!(
        resolve_target_selection(design, custom, input).unwrap_err(),
        reason
    );
    assert_eq!(resolve_target(design, custom, input).unwrap_err(), reason);
    assert_eq!(*design, before);
}

#[test]
fn invalid_target_text_keeps_the_parser_reason_and_never_proposes_the_current_diamond() {
    let design = current_stone();
    let options = design_material_options(&[]);
    let invalid = "Refractive index override must be a finite number greater than 1.0.";
    for (text, reason) in [
        ("bad", "Refractive index 'bad' is not a number."),
        (
            "(1 +",
            "Refractive index '(1 +' cannot be calculated: a number or tier name is missing at the end.",
        ),
        (
            "1/0",
            "Refractive index '1/0' cannot be calculated: it divides by zero.",
        ),
        ("NaN", invalid),
        ("inf", invalid),
        ("-inf", invalid),
        ("1", invalid),
        ("0.91", invalid),
    ] {
        let input = form(&options, "Quartz", text);
        assert_eq!(
            parse_design_material_form(input.combo_index, text, &options, &design.material)
                .unwrap_err(),
            reason
        );
        assert_form_refused(&design, &[], input, reason);
    }
    // A finite value outside tracer range gets past parsing, but cannot be rated.
    let text = f64::MAX.to_string();
    let input = form(&options, "Quartz", &text);
    let reason = format!(
        "The refractive index {text} cannot be traced. Enter a finite value that stays above 1 \
         and within range at tracer precision in the Stone tab."
    );
    assert_form_refused(&design, &[], input, &reason);
}

#[test]
fn stale_and_out_of_range_entries_cannot_choose_another_target() {
    let design = current_stone();
    let options = design_material_options(&[]);
    let quartz = form(&options, "Quartz", "1.65");
    let changed = [GemMaterial::new_custom("AAA", 1.72, 0.02, 0.0, [0.0; 3])];
    let message = "The material list has changed. Pick a target material again.";
    assert_ne!(
        initial_target_index(&named("Quartz"), &design_material_options(&changed)),
        Ok(quartz.combo_index)
    );
    assert_form_refused(&design, &changed, quartz, message);
    for combo_index in [-1, i32::MAX] {
        let invalid = TargetForm {
            combo_index,
            ..quartz
        };
        assert_form_refused(&design, &[], invalid, message);
    }
    let malformed = TargetForm {
        ri_override_text: "bad",
        ..quartz
    };
    assert_form_refused(
        &design,
        &changed,
        malformed,
        "Refractive index 'bad' is not a number.",
    );
}

#[test]
fn missing_names_and_absent_sentinels_cannot_initialise_another_choice() {
    let design = current_stone();
    let options = design_material_options(&[]);
    let mut missing = named("My Garnet");
    for typed in [None, Some(1.74)] {
        missing.refractive_index_override = typed;
        assert_eq!(
            initial_target_index(&missing, &options).unwrap_err(),
            "Material 'My Garnet' is not in the library. Pick another material for this design."
        );
        let problem = MaterialProblem::NotInCatalog("My Garnet".to_owned());
        assert_eq!(
            resolved_material_from_selection(&missing, &[], diamond_n_d()),
            Err(problem.clone())
        );
        assert_eq!(
            resolved_material_from_selection_for_design(&missing, &[], &design),
            Err(problem)
        );
    }
    let mut blank = named(" ");
    assert_eq!(initial_target_index(&blank, &options), Ok(0));
    assert!(initial_target_index(&blank, &[]).is_err());
    assert!(initial_target_index(&blank, &options[1..]).is_err());
    blank.refractive_index_override = Some(1.78);
    assert!(initial_target_index(&blank, &[]).is_err());
    assert!(initial_target_index(&blank, &options[..options.len() - 1]).is_err());
}

#[test]
fn a_target_of_none_is_refused_and_never_read_as_diamond() {
    for index in [1.54, 1.90, diamond_n_d()] {
        for selection in [MaterialSelection::none(), named("  ")] {
            let error = resolved_material_from_selection(&selection, &[], index)
                .expect_err("an explicit choice is required");
            assert_eq!(error, MaterialProblem::MissingTarget);
            assert_eq!(error.to_string(), "Pick a target material.");
        }
    }
}

#[test]
fn the_dialog_refuses_a_design_without_material_on_open() {
    let mut design = brilliant_at(1.72);
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.72;
    let options = design_material_options(&[]);
    let seed = initial_target(&design.material, &options);
    assert_eq!(seed.combo_index, 0);
    assert_eq!(seed.ri_text, "");
    assert_eq!(seed.error.as_deref(), Some("Pick a target material."));
    let input = TargetForm {
        options: &options,
        combo_index: seed.combo_index,
        ri_override_text: &seed.ri_text,
    };
    assert_form_refused(&design, &[], input, "Pick a target material.");
}

#[test]
fn a_target_the_catalog_does_not_have_is_refused() {
    let options = design_material_options(&[]);
    let mut design = current_stone();
    design.material = named("Deleted Garnet");
    design.material.refractive_index_override = Some(1.76);
    let error = resolved_material_from_selection_for_design(&design.material, &[], &design)
        .expect_err("the override cannot replace a missing species");
    assert_eq!(
        error.to_string(),
        "Material Deleted Garnet is not in the library. Pick a material in the Stone tab, \
         or save the custom material again."
    );
    let seed = initial_target(&design.material, &options);
    assert_eq!(
        seed.error.as_deref(),
        Some(
            "Material 'Deleted Garnet' is not in the library. Pick another material for this design."
        )
    );
    assert_eq!(seed.combo_index, 0);
    assert_eq!(seed.ri_text, "");
    let input = TargetForm {
        options: &options,
        combo_index: seed.combo_index,
        ri_override_text: &seed.ri_text,
    };
    assert_form_refused(&design, &[], input, "Pick a target material.");
}

#[test]
fn a_typed_index_without_a_name_is_a_valid_target() {
    let design = current_stone();
    let options = design_material_options(&[]);
    let mut typed = MaterialSelection::none();
    typed.refractive_index_override = Some(1.76);
    let seed = initial_target(&typed, &options);
    assert_eq!(seed.error, None);
    assert_eq!(seed.ri_text, "1.76");
    assert_eq!(usize::try_from(seed.combo_index), Ok(options.len() - 1));
    let input = TargetForm {
        options: &options,
        combo_index: seed.combo_index,
        ri_override_text: &seed.ri_text,
    };
    assert_eq!(resolve_target_selection(&design, &[], input), Ok(typed));
    let (_, target) = resolve_target(&design, &[], input).expect("explicit typed choice");
    let proposal = shift_for(&design, &target, CrownShift::default(), &[]).proposal();
    let material = proposal.target.material().expect("optical target");
    assert_eq!(material.source(), &MaterialSource::Typed(1.76));
    assert_eq!(material.n_d(), 1.76);
}

#[test]
fn named_typed_and_unspecified_choices_keep_distinct_materials() {
    let mut design = current_stone();
    design.meta.refractive_index = 1.90;
    let custom = [GemMaterial::new_custom(
        "My Garnet",
        1.74,
        0.02,
        0.0,
        [0.0; 3],
    )];
    let options = design_material_options(&custom);
    let quartz_form = form(&options, "Quartz", "");
    let (chosen, quartz_target) = resolve_target(&design, &custom, quartz_form).expect("Quartz");
    assert_eq!(chosen.name.as_deref(), Some("Quartz"));
    assert_eq!(chosen.refractive_index_override, None);
    assert_eq!(quartz_target, resolved(&chosen));
    assert_eq!(quartz_target.name(), "Quartz");
    assert_ne!(quartz_target.n_d().to_bits(), diamond_n_d().to_bits());

    let mut typed = MaterialSelection::none();
    typed.refractive_index_override = Some(1.625);
    let input = TargetForm {
        options: &options,
        combo_index: initial_target_index(&typed, &options).expect("custom index"),
        ri_override_text: "13 / 8",
    };
    let (selection, material) = resolve_target(&design, &custom, input).expect("typed");
    // The design is Diamond: a typed index names another material, so its specific gravity
    // does not travel.
    assert_eq!(selection.specific_gravity_override, None);
    assert_eq!(selection, typed);
    assert_eq!(material.source(), &MaterialSource::Typed(1.625));
    assert_eq!(material.rendered(9.0).dispersion.n_d(), 1.625);

    let blank = TargetForm {
        combo_index: 0,
        ri_override_text: " ",
        ..input
    };
    assert_form_refused(&design, &custom, blank, "Pick a target material.");
    design.meta.refractive_index = 1.54;
    assert_form_refused(&design, &custom, blank, "Pick a target material.");
    // The same index still identifies Quartz for ordinary rating.
    let mut source = design.clone();
    source.material = MaterialSelection::none();
    let guessed = crate::material_lookup::design_stone_material(&source, &custom)
        .expect("source schedule match");
    assert_eq!(
        guessed.source(),
        &MaterialSource::Guessed {
            name: "Quartz".to_owned(),
            index: 1.54,
        }
    );

    for text in ["  ", "1.635"] {
        let input = form(&options, "my garnet", text);
        let (chosen, target) = resolve_target(&design, &custom, input).expect("custom");
        assert_eq!(chosen.name.as_deref(), Some("My Garnet"));
        // Diamond's specific gravity stays with the diamond: the species changes.
        assert_eq!(chosen.specific_gravity_override, None);
        let typed = text.parse::<f64>().ok();
        assert_eq!(chosen.refractive_index_override, typed);
        let index = typed.unwrap_or_else(|| f64::from(custom[0].dispersion.n_d()));
        assert_eq!(
            target.source(),
            &MaterialSource::Named("My Garnet".to_owned())
        );
        assert_eq!(target.n_d(), index);
        assert_eq!(target.critical_angle_deg(), critical_angle_deg(index));
        assert_eq!(target.rendered(0.0).dispersion.n_d(), f64_to_f32(index));
        let proposal = shift_for(&design, &target, CrownShift::default(), &custom).proposal();
        assert_eq!(proposal.target.material(), Some(&target));
        assert_eq!(proposal.target.n_d(), index);
    }
}

fn assert_source_refused(design: &Design, problem: &MaterialProblem) {
    let crown = CrownShift::default();
    let target = quartz();
    assert_eq!(
        build_plan(design, &target, crown, &[]),
        Err(problem.clone())
    );
    assert_eq!(
        build_shift_plan(design, &target, crown, &[]),
        Err(problem.clone())
    );
    OPTIMIZER_CONFIG.set(None);
    for mode in modes() {
        assert_eq!(
            build_proposal(design, &target, crown, mode, &[]),
            Err(RetargetError::Material(problem.clone()))
        );
    }
    assert_eq!(OPTIMIZER_CONFIG.get(), None);
}

#[test]
fn missing_and_invalid_sources_fail_before_planning_or_scoring() {
    let mut design = current_stone();
    design.meta.refractive_index = diamond_n_d();
    design.material = named("My Garnet");
    for typed in [None, Some(1.74)] {
        design.material.refractive_index_override = typed;
        assert_source_refused(
            &design,
            &MaterialProblem::NotInCatalog("My Garnet".to_owned()),
        );
    }
    for index in [1.0, 0.9, 1.0 + f64::EPSILON, f64::INFINITY] {
        for selection in [named("Diamond"), MaterialSelection::none()] {
            design.material = selection;
            design.material.refractive_index_override = Some(index);
            assert_source_refused(&design, &MaterialProblem::InvalidRefractiveIndex(index));
        }
        design.material = MaterialSelection::none();
        design.meta.refractive_index = index;
        assert_source_refused(&design, &MaterialProblem::InvalidRefractiveIndex(index));
        design.meta.refractive_index = diamond_n_d();
    }
}

#[test]
fn explicit_custom_and_unmatched_schedule_indices_drive_the_actual_shift() {
    let mut design = current_stone();
    let custom = [GemMaterial::new_custom(
        "Diamond", 1.75, 0.02, 0.0, [0.0; 3],
    )];
    let custom_index = f64::from(custom[0].dispersion.n_d());
    assert!((custom_index - diamond_n_d()).abs() > 0.5);
    let target = quartz();
    let crown = CrownShift::default();
    design.meta.refractive_index = 1.90;
    let mut typed = MaterialSelection::none();
    typed.refractive_index_override = Some(1.81);
    for (selection, expected) in [
        (named("Diamond"), custom_index),
        (typed, 1.81),
        (MaterialSelection::none(), 1.90),
    ] {
        let mut brilliant = brilliant_at(1.54);
        brilliant.meta.refractive_index = design.meta.refractive_index;
        brilliant.material = selection.clone();
        let whole = plan_for(&brilliant, &target, crown, &custom);
        let shift = shift_for(&brilliant, &target, crown, &custom);
        assert_eq!(whole.n_from, expected);
        assert_eq!(shift.n_from, expected);
        let row = whole
            .rows
            .iter()
            .find(|row| row.moves && row.block == Block::Pavilion)
            .expect("a sloping pavilion");
        assert_eq!(row.guard, AngleGuard::Within);
        let old = brilliant.tiers[row.tier_index].angle_deg;
        let actual = retarget_angle_deg(old, expected, target.n_d());
        let wrong = retarget_angle_deg(old, diamond_n_d(), target.n_d());
        assert!((actual - wrong).abs() > 1.0);
        assert_eq!(row.new_angle.to_bits(), actual.to_bits());
        let moved = shift
            .rows
            .iter()
            .find(|r| r.tier_index == row.tier_index)
            .expect("same pavilion tier");
        assert!(moved.new_angle.abs() > old.abs());
        assert!(
            (-shift.part)
                .mul_add(actual - old, moved.new_angle - old)
                .abs()
                < 1e-9
        );

        // A separate unpinned control exercises the angle-only preservation gate.
        design.material = selection;
        let proposal = build_proposal(&design, &target, crown, RetargetMode::Shift, &custom)
            .expect("valid geometry");
        assert_eq!(
            proposal,
            plan::build_shift_plan_from(&design, expected, &target, crown)
                .expect("valid source index")
                .proposal()
        );
    }
}

fn patterned(axis: PatternAxis, wavelength: f32) -> MaterialSelection {
    let mut pattern = template(TemplateId::Bicolor, axis);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[wavelength, 40.0, 0.3]]);
    }
    let mut selection = named("Sapphire");
    selection.color_pattern_override = Some(pattern);
    selection
}

fn expected_sapphire(design: &Design, selection: &MaterialSelection) -> GemMaterial {
    let solved = design.solve().expect("fixture solves");
    let stone = PreparedStone::new(design, &solved).expect("a closed starting stone");
    let mm = design.girdle_diameter_mm.unwrap_or_default();
    let host = selection.apply_overrides_at_width(GemMaterial::sapphire(), mm);
    let gamma = CrystalAxis::slider_direction(90.0, 0.0);
    let mut expected = material_for_stone_oriented(
        host,
        f64_to_f32(mm),
        stone.finished().geometry().planes,
        Some((gamma, None)),
    );
    follow_noted_pattern(&mut expected);
    expected
}

#[test]
fn the_proposal_and_optimizer_use_the_targets_pattern_on_the_real_starting_stone() {
    let mut design = current_stone();
    design.material = patterned(PatternAxis::ACROSS, 420.0);
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    let selection = patterned(PatternAxis::FollowsCrystalAxis, 520.0);
    let target = resolved_material_from_selection_for_design(&selection, &[], &design)
        .expect("target Sapphire");
    assert_eq!(target, resolved(&selection));
    let before = target.clone();
    let crown = CrownShift::default();
    assert_eq!(retarget_scope(&design).0, [] as [usize; 0]);
    let plan = shift_for(&design, &target, crown, &[]);
    assert_eq!(plan.n_to, target.n_d());
    assert_eq!(plan.target.material(), Some(&target));
    assert_eq!(plan.with_checked(&design, &design).target, plan.target);
    assert_eq!(plan.with_angles(&design, &[]).target, plan.target);
    for width in [Some(12.0), None, Some(5.0), Some(12.0)] {
        design.girdle_diameter_mm = width;
        let expected = expected_sapphire(&design, &selection);
        let current = expected_sapphire(&design, &design.material);
        assert!(expected.zoning.is_some());
        assert_ne!(expected.zoning, current.zoning);
        OPTIMIZER_GEM.set(None);
        let proposal = build_proposal(&design, &target, crown, modes()[1], &[])
            .expect("the girdle alone has no pinned angles in scope");
        assert_eq!(OPTIMIZER_GEM.take(), Some(expected));
        assert_eq!(proposal.target.material(), Some(&before));
    }
    assert_eq!(target, before);
}

#[test]
fn an_invalid_target_pattern_reports_its_own_problem_and_keeps_plain_host_color() {
    use pleochroma_cut_core::material::pattern::PATTERN_FORMAT_VERSION;

    let mut design = current_stone();
    design.material = patterned(PatternAxis::ACROSS, 420.0);
    let mut selection = patterned(PatternAxis::FollowsCrystalAxis, 520.0);
    let pattern = selection
        .color_pattern_override
        .as_mut()
        .expect("target pattern");
    pattern.version = PATTERN_FORMAT_VERSION + 1;
    let target =
        resolved_material_from_selection_for_design(&selection, &[], &design).expect("usable host");
    let proposal = shift_for(&design, &target, CrownShift::default(), &[]).proposal();
    let retained = proposal.target.material().expect("optical target");
    let reason = retained.pattern_problem(12.0).expect("target warning");
    assert!(
        reason.contains("color pattern cannot be applied"),
        "{reason}"
    );
    assert_eq!(retained.rendered(12.0), GemMaterial::sapphire());
    assert!(resolved(&design.material).rendered(12.0).zoning.is_some());
}

#[test]
fn a_reused_biaxial_target_takes_both_axes_from_each_design() {
    let mut design = current_stone();
    let target = resolved(&named("Tanzanite"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let material = plan.target.material().expect("optical target");
    let solved = design.solve().expect("fixture solves");
    let stone = PreparedStone::new(&design, &solved).expect("a closed starting stone");
    let planes = stone.finished().geometry().planes;
    let original = material.rated(&design, planes);
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 20.0;
    design.render_effects.c_axis_second_azimuth_deg = Some(30.0);
    let first = material.rated(&design, planes);
    assert_eq!(first.c_axis, CrystalAxis::slider_direction(90.0, 20.0));
    assert_ne!(first.c_axis, original.c_axis);
    design.render_effects.c_axis_second_azimuth_deg = Some(60.0);
    let second = material.rated(&design, planes);
    assert_eq!(first.c_axis, second.c_axis);
    assert_ne!(first.alpha_axis, second.alpha_axis);
    design.render_effects.c_axis_override_enabled = false;
    assert_eq!(material.rated(&design, planes), original);
}

#[test]
fn a_retarget_to_another_material_drops_the_specific_gravity_override() {
    let mut design = current_stone();
    design.material = named("Quartz");
    design.material.specific_gravity_override = Some(2.65);
    let options = design_material_options(&[]);
    let sapphire = TargetForm {
        options: &options,
        combo_index: initial_target_index(&named("Sapphire"), &options)
            .expect("Sapphire is listed"),
        ri_override_text: "",
    };
    let selection =
        resolve_target_selection(&design, &[], sapphire).expect("Sapphire is in the list");
    assert_eq!(selection.name.as_deref(), Some("Sapphire"));
    assert_eq!(selection.specific_gravity_override, None);
}

#[test]
fn a_retarget_within_the_same_material_keeps_the_specific_gravity_override() {
    let mut design = current_stone();
    design.material = named("QUARTZ");
    design.material.specific_gravity_override = Some(2.65);
    let options = design_material_options(&[]);
    let quartz = TargetForm {
        options: &options,
        combo_index: initial_target_index(&named("Quartz"), &options).expect("Quartz is listed"),
        ri_override_text: "",
    };
    for ri_override_text in ["", "1.61"] {
        let input = TargetForm {
            ri_override_text,
            ..quartz
        };
        let selection = resolve_target_selection(&design, &[], input).expect("Quartz is listed");
        assert_eq!(selection.name.as_deref(), Some("Quartz"));
        assert_eq!(selection.specific_gravity_override, Some(2.65));
    }
}
