// --- The Shift's rule: the pavilion moves only as far as safety asks ---

/// The new angle of every row of `plan`, bit for bit.
fn angle_bits(plan: &RetargetPlan) -> Vec<u64> {
    plan.rows
        .iter()
        .map(|row| row.new_angle.to_bits())
        .collect()
}

/// The pavilion rows `plan` moves, each beside the same row of `whole`.
fn pavilion_pairs<'a>(
    plan: &'a RetargetPlan,
    whole: &'a RetargetPlan,
) -> Vec<(&'a PlanRow, &'a PlanRow)> {
    plan.rows
        .iter()
        .zip(&whole.rows)
        .filter(|(row, _)| row.block == Block::Pavilion && row.moves)
        .collect()
}

#[test]
fn the_shift_moves_no_angle_when_the_critical_angle_gets_smaller() {
    let design = brilliant_at(1.72);
    assert_eq!(
        plan::shift_part(&design, 1.72, 1.7681).to_bits(),
        0.0_f64.to_bits()
    );
    let plan = build_shift_plan(&design, &target_at(1.7681), CrownShift::default(), &[]);
    assert!(plan.changes_nothing(), "{:?}", plan.rows);
    assert_eq!(plan.part.to_bits(), 0.0_f64.to_bits());
    assert_eq!(plan.stretch.to_bits(), 1.0_f64.to_bits());
    assert!(
        plan.moving_count() > 0,
        "the rows are listed all the same, so the dialog shows what stays"
    );
    assert!(
        plan.notes.iter().any(|note| note.starts_with(
            "No angle has to move: the critical angle gets smaller, so every pavilion facet has more margin than it had."
        )),
        "{:?}",
        plan.notes
    );
    assert!(
        !plan
            .notes
            .iter()
            .any(|note| note.contains("Crown tiers follow the pavilion")),
        "nothing follows a pavilion that stays: {:?}",
        plan.notes
    );
    // The whole change is still there for the callers that ask for it.
    let whole = build_plan(&design, &target_at(1.7681), CrownShift::default(), &[]);
    assert!(!whole.changes_nothing());
    assert_eq!(whole.part.to_bits(), 1.0_f64.to_bits());
}

#[test]
fn the_shift_of_one_material_into_itself_moves_no_angle() {
    let design = brilliant_at(1.72);
    assert_eq!(
        plan::shift_part(&design, 1.72, 1.72).to_bits(),
        0.0_f64.to_bits()
    );
    let plan = build_shift_plan(&design, &target_at(1.72), CrownShift::default(), &[]);
    assert!(plan.changes_nothing());
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("the critical angle stays where it is")),
        "{:?}",
        plan.notes
    );
}

#[test]
fn the_shift_stops_when_the_shallowest_pavilion_facet_is_two_degrees_over_the_new_critical_angle() {
    // 1.72 to quartz: the critical angle rises by 4.8 degrees. The pavilion main (40.75 degrees,
    // 5.2 over its critical angle) is the shallowest pavilion facet that moves; the culet lies
    // flat and decides nothing.
    let design = brilliant_at(1.72);
    let target = quartz();
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    assert!(
        plan.part > 0.2 && plan.part < 0.5,
        "about a third of the whole change, not {}",
        plan.part
    );
    assert_eq!(
        plan.part.to_bits(),
        plan::shift_part(&design, plan.n_from, plan.n_to).to_bits()
    );

    let whole = build_plan(&design, &target, CrownShift::default(), &[]);
    let pairs = pavilion_pairs(&plan, &whole);
    assert_ne!(pairs, Vec::new());
    let mut least = f64::INFINITY;
    for (row, all) in &pairs {
        let moved = row.new_angle - row.old_angle;
        let whole_move = all.new_angle - all.old_angle;
        assert!(
            plan.part.mul_add(-whole_move, moved).abs() < 1e-9,
            "{}: every pavilion angle moves by the same part of the whole change",
            row.name
        );
        assert!(
            row.new_angle.abs() > row.old_angle.abs(),
            "{} gets steeper",
            row.name
        );
        assert_eq!(row.risk, Some(Risk::Safe), "{} stays Safe", row.name);
        least = least.min(tier_margin_deg(row.new_angle, plan.n_to));
    }
    assert!(
        (2.0..2.0 + 1e-6).contains(&least),
        "the shallowest facet ends 2 degrees over the critical angle, and not a hair under: {least}"
    );

    // The crown follows the stretch of that part, not of the whole change.
    assert!(plan.stretch > 1.0 && plan.stretch < whole.stretch);
    assert_eq!(
        plan.stretch.to_bits(),
        plan::pavilion_stretch_at(&design, plan.n_from, plan.n_to, plan.part).to_bits()
    );
    for row in plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Crown && row.moves)
    {
        let ratio = row.new_angle.abs().to_radians().tan() / row.old_angle.abs().to_radians().tan();
        assert!(
            (ratio - plan.stretch).abs() < 1e-9,
            "{}: tan ratio {ratio} against stretch {}",
            row.name,
            plan.stretch
        );
    }
    let note = plan
        .notes
        .iter()
        .find(|note| note.starts_with("The pavilion moves by "))
        .unwrap_or_else(|| panic!("no note on the part in {:?}", plan.notes));
    assert!(
        note.ends_with(
            "as far as its shallowest facet needs to stay 2 degrees over the new critical angle, and no further."
        ),
        "{note}"
    );
}

#[test]
fn a_pavilion_that_keeps_two_degrees_over_a_larger_critical_angle_does_not_move() {
    // RBC-445 is a diamond design whose shallowest pavilion facet stands at 43 degrees: more
    // than 2 over quartz's critical angle, although that is 16 degrees larger than diamond's.
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    assert!(plan.n_to < plan.n_from);
    assert!(plan.changes_nothing(), "{:?}", plan.rows);
    assert!(
        plan.notes.iter().any(|note| note.starts_with(
            "No angle has to move: every pavilion facet stays at least 2 degrees over the new critical angle."
        )),
        "{:?}",
        plan.notes
    );
    for row in plan
        .rows
        .iter()
        .filter(|row| row.block == Block::Pavilion && row.moves)
    {
        assert_eq!(row.risk, Some(Risk::Safe), "{}", row.name);
    }
}

#[test]
fn a_facet_with_less_than_two_degrees_of_margin_asks_for_the_whole_change() {
    // At 1.58 the pavilion main has 1.5 degrees of margin. Into quartz it keeps exactly that,
    // which is what the whole change gives.
    let design = brilliant_at(1.58);
    let target = quartz();
    let main_margin = tier_margin_deg(
        design.tiers[design
            .tiers
            .iter()
            .position(|tier| tier.name == "Pavilion Main")
            .expect("the brilliant has a pavilion main")]
        .angle_deg,
        1.58,
    );
    assert!(
        main_margin > 0.5 && main_margin < 2.0,
        "the fixture's premise: {main_margin}"
    );
    assert_eq!(
        plan::shift_part(&design, 1.58, target.n_d).to_bits(),
        1.0_f64.to_bits()
    );
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    let whole = build_plan(&design, &target, CrownShift::default(), &[]);
    assert_eq!(angle_bits(&plan), angle_bits(&whole));
    assert_eq!(plan.stretch.to_bits(), whole.stretch.to_bits());
    assert!(
        plan.notes
            .iter()
            .any(|note| note.starts_with("The pavilion moves by the whole ")),
        "{:?}",
        plan.notes
    );
    for (row, _) in pavilion_pairs(&plan, &whole) {
        let before = tier_margin_deg(row.old_angle, plan.n_from);
        let after = tier_margin_deg(row.new_angle, plan.n_to);
        assert!(
            (after - before).abs() < 1e-9,
            "{} keeps the margin it has",
            row.name
        );
    }
}

#[test]
fn the_shift_leaves_the_stone_it_made_alone() {
    let design = brilliant_at(1.72);
    let target = quartz();
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    assert!(!plan.changes_nothing());
    let mut shifted = design;
    for row in plan.rows.iter().filter(|row| row.moves) {
        shifted.tiers[row.tier_index].angle_deg = row.new_angle;
    }
    // The same stone, asked the same question again: it stands where the Shift puts it.
    assert_eq!(
        plan::shift_part(&shifted, 1.72, target.n_d).to_bits(),
        0.0_f64.to_bits()
    );
    assert!(build_shift_plan(&shifted, &target, CrownShift::default(), &[]).changes_nothing());
}

#[test]
fn a_part_of_the_change_takes_every_crown_rule_that_part_of_its_way() {
    let design = brilliant_at(1.72);
    let target = quartz();
    for crown in crown_policies() {
        let whole = plan::build_plan_at(&design, 1.72, &target, crown, 1.0);
        assert_eq!(
            angle_bits(&whole),
            angle_bits(&build_plan(&design, &target, crown, &[])),
            "{crown:?}: a part of 1 is the whole change"
        );
        assert!(
            plan::build_plan_at(&design, 1.72, &target, crown, 0.0).changes_nothing(),
            "{crown:?}: a part of 0 moves nothing"
        );
        let half = plan::build_plan_at(&design, 1.72, &target, crown, 0.5);
        assert_eq!(half.part.to_bits(), 0.5_f64.to_bits());
        let follows = crown.follow_pavilion && !crown.scale_by_ratio;
        for (row, all) in half.rows.iter().zip(&whole.rows).filter(|(row, _)| row.moves) {
            if row.block == Block::Crown && follows {
                let ratio =
                    row.new_angle.abs().to_radians().tan() / row.old_angle.abs().to_radians().tan();
                assert!(
                    (ratio - half.stretch).abs() < 1e-9,
                    "{crown:?}, {}: the crown follows the stretch of the half",
                    row.name
                );
            } else {
                let moved = row.new_angle - row.old_angle;
                let whole_move = all.new_angle - all.old_angle;
                assert!(
                    0.5f64.mul_add(-whole_move, moved).abs() < 1e-9,
                    "{crown:?}, {}: {moved} is not half of {whole_move}",
                    row.name
                );
            }
        }
    }
}

#[test]
fn the_legacy_proposal_is_the_shift_of_the_rule() {
    // Nothing is pinned in a design that changes no angle, so the legacy gate has nothing to
    // refuse: the proposal is the plan's, with every row at the angle it has.
    let design = brilliant_at(1.72);
    let target = target_at(1.7681);
    let proposal = build_proposal(
        &design,
        &target,
        CrownShift::default(),
        RetargetMode::Shift,
        &[],
    )
    .expect("a Shift that moves no angle keeps every meet");
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    assert_eq!(proposal, plan.proposal());
    for row in &proposal.rows {
        assert_eq!(
            row.new_angle.to_bits(),
            row.old_angle.to_bits(),
            "{}",
            row.name
        );
    }
}

// --- The check holds the floor the Shift plans ---

/// `design` with the pavilion main of the Shift's plan `under` degrees under where the plan puts
/// it, as a check that turned it back leaves it.
fn turned_back(design: &Design, plan: &RetargetPlan, under: f64) -> (Design, usize) {
    let main = plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the brilliant has a pavilion main");
    let mut checked = design.clone();
    for row in plan.rows.iter().filter(|row| row.moves) {
        checked.tiers[row.tier_index].angle_deg = row.new_angle;
    }
    let angle = &mut checked.tiers[main.tier_index].angle_deg;
    *angle = if angle.is_sign_negative() {
        *angle + under
    } else {
        *angle - under
    };
    (checked, main.tier_index)
}

#[test]
fn a_facet_the_check_turned_under_its_floor_is_reported_only_for_a_shift_plan() {
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &quartz(), CrownShift::default(), &[]);
    assert!(plan.holds_floor && plan.part > 0.0 && plan.part < 1.0);
    let (checked, main) = turned_back(&design, &plan, 0.02);
    let short = check::floor_shortfalls(&plan, &checked);
    assert_eq!(short.len(), 1, "{short:?}");
    assert_eq!(short[0].0, main);
    assert!(
        (short[0].1 - 0.02).abs() < 1e-6,
        "0.02 degrees under, not {}",
        short[0].1
    );
    // The plan's own stone holds it.
    let (on_plan, _) = turned_back(&design, &plan, 0.0);
    assert_eq!(check::floor_shortfalls(&plan, &on_plan), Vec::new());
    // A plan of a given part is measured as it is: it asks for nothing.
    let part = plan::build_plan_at(&design, plan.n_from, &quartz(), CrownShift::default(), plan.part);
    assert!(!part.holds_floor);
    assert_eq!(check::floor_shortfalls(&part, &checked), Vec::new());
}

#[test]
fn the_rows_of_a_checked_plan_read_the_checked_stone() {
    let design = brilliant_at(1.72);
    let plan = build_shift_plan(&design, &quartz(), CrownShift::default(), &[]);
    let (checked, main) = turned_back(&design, &plan, 0.02);
    let shown = plan.with_checked(&design, &checked);
    let row = shown
        .rows
        .iter()
        .find(|row| row.tier_index == main)
        .expect("the main is listed");
    assert_eq!(
        row.new_angle.to_bits(),
        checked.tiers[main].angle_deg.to_bits()
    );
    let margin = row.margin_deg.expect("a pavilion row has a margin");
    assert!(
        (margin - 1.98).abs() < 1e-6,
        "the margin of the checked stone, not {margin}"
    );
    assert_eq!(row.risk, Some(Risk::Marginal));
    assert_eq!(shown.notes.len(), plan.notes.len() + 1, "{:?}", shown.notes);
    assert!(shown.notes.starts_with(&plan.notes), "the plan's notes stay");
    assert!(
        shown
            .notes
            .last()
            .is_some_and(|note| note.contains("the table shows the angles Apply commits")),
        "{:?}",
        shown.notes
    );

    // The plan's own stone: the same rows, and no note.
    let (on_plan, _) = turned_back(&design, &plan, 0.0);
    let same = plan.with_checked(&design, &on_plan);
    assert_eq!(same.notes, plan.notes);
    for (a, b) in same.rows.iter().zip(&plan.rows) {
        assert_eq!(a.new_angle.to_bits(), b.new_angle.to_bits(), "{}", a.name);
        assert_eq!(a.risk, b.risk, "{}", a.name);
    }
}

/// The census of 2026-11-27 (01:28): the Standard Round Brilliant (template card 1, diamond) to
/// quartz moves the pavilion by 9 % of the change, and the check turned the pavilion main back
/// 0.36 degrees under its floor. The check now asks again until the stone holds it.
#[test]
fn the_check_holds_the_floor_the_shift_plans() {
    let design = crate::templates::gallery_design(1);
    let target = quartz();
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &[]);
    assert!(
        plan.holds_floor && plan.part > 0.0 && plan.part < 1.0,
        "the premise: part {}",
        plan.part
    );
    let result = check::check_retarget(&check::CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        lighting: pleochroma::optics::LightingPreset::RingLights,
    });
    assert!(result.allows_apply(), "{}", result.validity.headline());
    let candidate = result.candidate.as_ref().expect("a valid check has a stone");
    assert_eq!(
        check::floor_shortfalls(&plan, candidate),
        Vec::new(),
        "every moving pavilion facet holds its floor"
    );
    let shown = plan.with_checked(&design, candidate);
    for row in shown
        .rows
        .iter()
        .filter(|row| row.moves && row.block == Block::Pavilion)
    {
        assert_eq!(row.risk, Some(Risk::Safe), "{} reads Safe", row.name);
    }
}
