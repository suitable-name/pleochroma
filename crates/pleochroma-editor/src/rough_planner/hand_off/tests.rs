//! Tests of the planned-stone hand-off: the edit batch applied to the design, the success
//! toast, stone picking, the rule record and the preform label.

use super::*;
use crate::{EditorSession, rough_planner::axis::stone::with_pose};
use pleochroma_cut_core::{
    CrystalAxis, OrientationRule, OrientationRuleKind, RuleStrength,
    crystal_axis::ColorPresetMemo,
    default_rule,
    rough_plan::{
        Axis, CutOrder, CutPlan,
        orientation::{RuleSetting, stone_orientation_row},
        rough_to_stone_map,
    },
};

fn layout_of(ids: &[i64]) -> RoughLayout {
    let stone = |entry_id| PlacedStone {
        entry_id,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [1.0; 3],
        stone_size_mm: [1.0; 3],
        table_axis: Axis::Y,
        carat: 0.1,
        volume_mm3: 1.0,
        pose: StonePose {
            center_mm: [0.5; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 1.0,
        },
    };
    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: ids.iter().map(|&id| stone(id)).collect(),
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 0.1,
        total_volume_mm3: 1.0,
        yield_fraction: 0.1,
        exact_fit: false,
    }
}

#[test]
fn pose_one_gives_the_planners_pose_back_against_best_color() {
    let layout = layout_of(&[7]);
    let planned = layout.stones[0].pose;
    let turned = pose_variant(&planned, 2).expect("a box pose");
    let wizard = BTreeMap::from([((0, 0), 2)]);
    let choice = StoneChoice {
        locked: true,
        reason: "flaw".to_owned(),
        ..StoneChoice::default()
    };
    let drawn = |choice: &StoneChoice| {
        let mut overrides = PlanSettingsOverrides::default();
        overrides.set_stone_choice(0, 0, choice.clone());
        effective_layout(&layout, 0, &overrides, &wizard).stones[0].pose
    };

    let back = with_pose(&choice, "0", Some(&planned)).expect("pose 1");
    let kept = StoneChoice {
        free_pose: Some(planned),
        ..choice.clone()
    };
    assert_eq!(back, kept);
    assert_eq!(drawn(&back), planned);

    let unturned = with_pose(&choice, "0", None).expect("pose 1");
    assert_eq!(unturned, choice);
    assert_eq!(drawn(&unturned), turned);

    let third = StoneChoice {
        pose: 3,
        ..choice.clone()
    };
    assert_eq!(with_pose(&choice, "3", Some(&planned)), Some(third));

    for text in ["4", "x", ""] {
        assert_eq!(with_pose(&choice, text, Some(&planned)), None, "{text}");
    }
}

/// A pose turned about the vertical axis (not the identity, so the hand-off must carry it).
fn turned_pose() -> StonePose {
    StonePose {
        center_mm: [10.0, 0.0, 0.0],
        axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        mm_per_unit: 2.0,
    }
}

fn target_with(pose: StonePose, placement: DesignPlacement) -> StoneTarget {
    let mut layout = layout_of(&[7]);
    layout.stones[0].pose = pose;
    StoneTarget {
        picked: PickedStone {
            layout_index: 0,
            stone_index: 0,
            entry_id: 7,
            title: "Oval".to_owned(),
            plan_name: None,
            rescale: false,
            layout,
            stone_reason: String::new(),
            rules: PlanSettingsOverrides::default(),
        },
        info: DesignInfo {
            placement,
            width_units: 1.0,
        },
        pose,
    }
}

/// The shown results and choices a pick reads, as a plain fixture.
struct ViewFixture {
    layouts: Vec<RoughLayout>,
    titles: BTreeMap<i64, String>,
    plan_overrides: PlanSettingsOverrides,
    overrides: PlanSettingsOverrides,
    wizard: BTreeMap<(u32, u32), u8>,
    plan_name: Option<String>,
    local_ids: BTreeMap<i64, i64>,
    rescaled: BTreeSet<i64>,
}

impl ViewFixture {
    fn view(&self) -> PickView<'_> {
        PickView {
            layouts: &self.layouts,
            titles: &self.titles,
            plan_overrides: &self.plan_overrides,
            overrides: &self.overrides,
            wizard: &self.wizard,
            plan_name: self.plan_name.as_deref(),
            local_ids: &self.local_ids,
            rescaled: &self.rescaled,
        }
    }
}

/// Two results: stones 9, 4, 9 (groups: 9 twice, then 4) and stones 4, 12 (4, then 12).
fn two_results() -> ViewFixture {
    ViewFixture {
        layouts: vec![layout_of(&[9, 4, 9]), layout_of(&[4, 12])],
        titles: BTreeMap::from([(4, "Oval".to_string())]),
        plan_overrides: PlanSettingsOverrides::default(),
        overrides: PlanSettingsOverrides::default(),
        wizard: BTreeMap::new(),
        plan_name: None,
        local_ids: BTreeMap::from([(4, 4), (9, 9), (12, 12)]),
        rescaled: BTreeSet::new(),
    }
}

fn planned(preform: Option<PreformSpec>) -> PlannedStone {
    PlannedStone {
        entry_id: 7,
        title: "Oval".to_owned(),
        preform,
        girdle_mm: 6.5,
        orientation: None,
        axis_plan: None,
        result_number: 3,
        stone_number: 1,
    }
}

fn a_plan() -> CrystalAxisPlan {
    CrystalAxisPlan {
        rule: None,
        origin: PlanRuleOrigin::Plan,
        reason: "cut for yield".to_owned(),
    }
}

fn piece() -> PreformSpec {
    PreformSpec::block(2.0, 2.0, 2.0)
}

#[test]
fn a_planned_stone_is_one_batch_of_width_preform_axis_and_rule() {
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::SetPreformYOffset { y_offset: 1.0 })
        .expect("the offset applies");
    let design = &session.design;
    assert_eq!(design.girdle_diameter_mm, None);
    assert_eq!(design.preform_y_offset, 1.0);
    let orientation = CrystalOrientation::from_angles(30.0, 120.0, Some(40.0));
    let plan = a_plan();
    let stone = PlannedStone {
        orientation: Some(orientation),
        axis_plan: Some(plan.clone()),
        ..planned(Some(piece()))
    };
    let edits = planned_stone_edits(design, &stone);
    let expected_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        c_axis_second_azimuth_deg: Some(40.0),
        ..StoneRenderEffects::default()
    };
    assert_eq!(
        edits,
        vec![
            Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.5)
            },
            Edit::SetPreform { preform: piece() },
            Edit::SetPreformYOffset { y_offset: 0.0 },
            Edit::SetRenderEffects {
                effects: expected_effects
            },
            Edit::SetCrystalAxisPlan { plan: Some(plan) },
        ]
    );
    // The whole batch applies in one undo step and Undo takes it back together.
    let mut session = EditorSession::fresh();
    session
        .apply(Edit::SetPreformYOffset { y_offset: 1.0 })
        .expect("the offset applies");
    let edits = planned_stone_edits(&session.design, &stone);
    session
        .apply(Edit::Batch(edits))
        .expect("the planned stone applies");
    assert_eq!(session.design.girdle_diameter_mm, Some(6.5));
    assert_eq!(session.design.preform, piece());
    assert_eq!(session.design.preform_y_offset, 0.0);
    assert!(session.design.render_effects.c_axis_override_enabled);
    assert_eq!(session.design.crystal_axis_plan, Some(a_plan()));
}

#[test]
fn an_unknown_axis_writes_no_axis_edit() {
    let session = EditorSession::fresh();
    let stone = PlannedStone {
        orientation: None,
        axis_plan: Some(a_plan()),
        ..planned(Some(piece()))
    };
    let edits = planned_stone_edits(&session.design, &stone);
    let has_axis = |edit: &Edit| {
        matches!(
            edit,
            Edit::SetRenderEffects { .. } | Edit::SetCrystalAxisPlan { .. }
        )
    };
    assert!(
        !edits.iter().any(has_axis),
        "no axis edit without an orientation: {edits:?}"
    );
    // Width and preform are still applied.
    assert_eq!(edits.len(), 2, "{edits:?}");
}

/// The edit is tried on a copy first, so a refused hand-off is known
/// before any document is replaced. Applying only after the design is installed cannot tell.
#[test]
fn a_refused_planned_edit_is_known_before_the_design_is_touched() {
    let design = EditorSession::fresh().design;
    let before = design.clone();
    let refused = planned(Some(PreformSpec::block(f64::NAN, 2.0, 2.0)));
    assert!(staged_edit(&design, &refused).is_err());
    assert_eq!(design, before);

    let accepted = staged_edit(&design, &planned(Some(piece())))
        .expect("usable sizes")
        .expect("width and preform differ");
    assert!(matches!(&accepted, Edit::Batch(edits) if edits.len() == 2));
    assert_eq!(design, before, "only a copy was edited");
}

/// A design the editor's session refuses to edit (its tier
/// identities are used up) refuses the hand-off before anything is replaced. A trial that
/// only applies the edit to the design lets it through.
#[test]
fn a_design_the_session_cannot_edit_refuses_the_hand_off() {
    let mut design = Design::concave_fixture();
    design.ensure_tier_ids();
    design.tiers.push(design.tiers[0].clone());
    design.next_tier_id = u64::MAX;
    let before = design.clone();
    assert!(staged_edit(&design, &planned(Some(piece()))).is_err());
    assert_eq!(design, before);
}

#[test]
fn opened_text_names_stone_and_result() {
    let stone = PlannedStone {
        title: "Oval".to_owned(),
        result_number: 1,
        stone_number: 2,
        ..planned(Some(piece()))
    };
    assert_eq!(
        opened_text(&stone, None),
        "Opened 'Oval' as stone 2 of layout #1: preform from the rough, width 6.50 mm"
    );
}

#[test]
fn the_toast_says_what_was_applied() {
    let with_preform = planned(Some(piece()));
    assert_eq!(
        opened_text(&with_preform, None),
        "Opened 'Oval' as stone 1 of layout #3: preform from the rough, width 6.50 mm"
    );
    assert_eq!(
        opened_text(&with_preform, Some("Melon - Oval color")),
        "Opened 'Oval' as stone 1 of layout #3: preform from the rough, width 6.50 mm, \
         color 'Melon - Oval color'"
    );
    let width_only = planned(None);
    assert_eq!(
        opened_text(&width_only, None),
        "Opened 'Oval' as stone 1 of layout #3: width 6.50 mm only"
    );
    assert_eq!(
        opened_text(&width_only, Some("Melon - Oval color")),
        "Opened 'Oval' as stone 1 of layout #3: width 6.50 mm, color 'Melon - Oval color'"
    );
}

#[test]
fn an_unknown_orientation_writes_nothing() {
    let session = EditorSession::fresh();
    assert!(orientation_edit(&session.design, None).is_none());
    assert!(plan_edit(&session.design, None, Some(&a_plan())).is_none());
}

#[test]
fn the_orientation_is_one_render_effects_edit_that_keeps_the_other_effects() {
    let mut session = EditorSession::fresh();
    session.design.render_effects.girdle_frosted = true;
    let orientation = CrystalOrientation::from_angles(30.0, 120.0, Some(40.0));
    let edit = orientation_edit(&session.design, Some(&orientation)).expect("an edit");
    assert!(matches!(edit, Edit::SetRenderEffects { .. }));
    session.apply(edit).expect("applies");
    let effects = session.design.render_effects;
    assert!(effects.c_axis_override_enabled && effects.girdle_frosted);
    assert!((effects.c_axis_tilt_deg - 30.0).abs() < 1e-5);
    assert!((effects.c_axis_azimuth_deg - 120.0).abs() < 1e-5);
    assert!(
        effects
            .c_axis_second_azimuth_deg
            .is_some_and(|t| (t - 40.0).abs() < 1e-5)
    );
    // Already there: nothing more to write.
    assert!(orientation_edit(&session.design, Some(&orientation)).is_none());
    // One undo takes it back.
    assert!(session.undo().expect("undoes").is_some());
    assert!(!session.design.render_effects.c_axis_override_enabled);
}

#[test]
fn the_plan_record_is_written_with_the_orientation_only() {
    let mut session = EditorSession::fresh();
    let orientation = CrystalOrientation::from_angles(30.0, 120.0, None);
    // No orientation: nothing about the axis is written.
    assert!(plan_edit(&session.design, None, Some(&a_plan())).is_none());
    let edit = plan_edit(&session.design, Some(&orientation), Some(&a_plan())).expect("an edit");
    assert!(matches!(edit, Edit::SetCrystalAxisPlan { .. }));
    session.apply(edit).expect("applies");
    assert_eq!(session.design.crystal_axis_plan, Some(a_plan()));
    // Already there: nothing more to write.
    assert!(plan_edit(&session.design, Some(&orientation), Some(&a_plan())).is_none());
    // A hand-off without a record clears the old one, in one undo step.
    let clear = plan_edit(&session.design, Some(&orientation), None).expect("an edit");
    session.apply(clear).expect("applies");
    assert_eq!(session.design.crystal_axis_plan, None);
    assert!(session.undo().expect("undoes").is_some());
    assert_eq!(session.design.crystal_axis_plan, Some(a_plan()));
}

#[test]
fn a_preform_of_a_mesh_rough_is_labelled_as_its_convex_outline() {
    use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel};
    let label = planned_source_label(None, 3, 1);
    assert_eq!(preform_label(label.clone(), false), label);
    let marked = preform_label(label.clone(), true);
    assert!(marked.starts_with(&label) && marked.ends_with("(convex outline of the rough)"));
    // The plan's own model decides, and a plan without a model has no mesh.
    assert!(!outline_only_of(None));
    let block = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    assert!(!outline_only_of(Some(&block)));
}

#[test]
fn the_source_label_names_the_plan_the_result_and_the_stone() {
    assert_eq!(
        planned_source_label(Some("Aqua pebble"), 3, 1),
        "Saved plan \"Aqua pebble\", layout 3, stone 1"
    );
    assert_eq!(
        planned_source_label(None, 3, 1),
        "Rough plan, layout 3, stone 1"
    );
}

#[test]
fn a_design_row_picks_the_first_stone_of_its_design_in_its_result() {
    let fixture = two_results();
    let view = fixture.view();

    let first = pick_stone(&view, 0, 0).expect("group 0 of result 0");
    assert_eq!(first.layout_index, 0);
    assert_eq!(
        first.stone_index, 0,
        "the first of the two stones of design 9"
    );
    assert_eq!(first.entry_id, 9);
    assert_eq!(first.title, "Design #9", "a design without a title");
    assert_eq!(first.layout.stones.len(), 3);

    let oval = pick_stone(&view, 0, 1).expect("group 1 of result 0");
    assert_eq!((oval.stone_index, oval.entry_id), (1, 4));
    assert_eq!(oval.title, "Oval");

    // The second result has its own order: one stone each, lower id first.
    let second = pick_stone(&view, 1, 1).expect("group 1 of result 1");
    assert_eq!(second.layout_index, 1);
    assert_eq!((second.stone_index, second.entry_id), (1, 12));
    let fourth = pick_stone(&view, 1, 0).expect("group 0 of result 1");
    assert_eq!((fourth.stone_index, fourth.entry_id), (0, 4));
}

#[test]
fn a_row_that_does_not_exist_picks_nothing() {
    let fixture = two_results();
    let view = fixture.view();
    assert!(pick_stone(&view, 2, 0).is_none(), "no third result");
    assert!(pick_stone(&view, 0, 2).is_none(), "no third group");
    let empty = ViewFixture {
        layouts: Vec::new(),
        titles: BTreeMap::new(),
        plan_overrides: PlanSettingsOverrides::default(),
        overrides: PlanSettingsOverrides::default(),
        wizard: BTreeMap::new(),
        plan_name: None,
        local_ids: BTreeMap::new(),
        rescaled: BTreeSet::new(),
    };
    assert!(pick_stone(&empty.view(), 0, 0).is_none(), "no results");
}

#[test]
fn only_a_loaded_plan_has_a_name() {
    let mut fixture = two_results();
    assert_eq!(
        pick_stone(&fixture.view(), 0, 0).expect("picked").plan_name,
        None
    );
    fixture.plan_name = Some("Aqua pebble".to_string());
    assert_eq!(
        pick_stone(&fixture.view(), 0, 0)
            .expect("picked")
            .plan_name
            .as_deref(),
        Some("Aqua pebble")
    );
}

#[test]
fn selecting_a_missing_source_never_requests_the_colliding_local_design() {
    let mut fixture = two_results();
    // Design 9 is gone; design 4 was found again under its title as local entry 9.
    fixture.local_ids = BTreeMap::from([(4, 9), (12, 12)]);
    fixture.rescaled = BTreeSet::from([4]);
    assert!(pick_stone(&fixture.view(), 0, 0).is_none());
    let found = pick_stone(&fixture.view(), 0, 1).expect("a different source has a verified match");
    assert_eq!(found.entry_id, 9);
    assert!(found.rescale);
    // The card shows the plan's own record of design 4, which is titled "Oval".
    assert_eq!(found.title, "Oval");
}

#[test]
fn a_design_the_plan_was_not_made_with_is_found_and_rescaled() {
    let mut fixture = two_results();
    // Design 9 changed; design 12 was matched by title to local entry 40; 4 is unchanged.
    fixture.local_ids = BTreeMap::from([(9, 9), (12, 40), (4, 4)]);
    fixture.rescaled = BTreeSet::from([9, 12]);
    let changed = pick_stone(&fixture.view(), 0, 0).expect("picked");
    assert_eq!(changed.entry_id, 9, "the design itself, edited");
    assert!(changed.rescale);

    let matched = pick_stone(&fixture.view(), 1, 1).expect("picked");
    assert_eq!(matched.entry_id, 40, "the entry its title resolved to");
    assert_eq!(matched.title, "Design #12", "the plan's own record of it");
    assert!(matched.rescale);

    let unchanged = pick_stone(&fixture.view(), 0, 1).expect("picked");
    assert_eq!(unchanged.entry_id, 4);
    assert!(!unchanged.rescale);
}

#[test]
fn the_hand_off_reads_the_cutters_own_pose() {
    let mut fixture = two_results();
    fixture.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 1,
            reason: "  for the window  ".to_owned(),
            ..StoneChoice::default()
        },
    );
    let picked = pick_stone(&fixture.view(), 0, 0).expect("picked");
    let planned_pose = fixture.layouts[0].stones[0].pose;
    let expected = StoneChoice {
        pose: 1,
        ..StoneChoice::default()
    }
    .pose_for(&planned_pose);
    assert_eq!(picked.layout.stones[0].pose, expected);
    assert_ne!(
        picked.layout.stones[0].pose, planned_pose,
        "pose 1 turns the stone"
    );
    // The Reason travels with the pick.
    assert_eq!(picked.stone_reason.trim(), "for the window");

    // A stone nobody turned keeps the planner's pose.
    let other = pick_stone(&fixture.view(), 0, 1).expect("picked");
    assert_eq!(other.layout.stones[1].pose, planned_pose);
}

#[test]
fn the_hand_off_reads_the_effective_layout_the_view_draws() {
    let mut fixture = two_results();
    fixture.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            pose: 1,
            reason: "for the window".to_owned(),
            ..StoneChoice::default()
        },
    );
    let picked = pick_stone(&fixture.view(), 0, 0).expect("picked");
    let drawn = effective_layout(&fixture.layouts[0], 0, &fixture.overrides, &fixture.wizard);
    assert_eq!(picked.layout, drawn);
}

#[test]
fn a_free_pose_is_the_stones_pose() {
    let mut fixture = two_results();
    let free = turned_pose();
    fixture.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            free_pose: Some(free),
            ..StoneChoice::default()
        },
    );
    let picked = pick_stone(&fixture.view(), 0, 0).expect("picked");
    assert_eq!(picked.layout.stones[0].pose, free);
}

#[test]
fn a_lock_or_a_reason_alone_does_not_change_the_pose() {
    let mut fixture = two_results();
    fixture.overrides.set_stone_choice(
        0,
        0,
        StoneChoice {
            locked: true,
            reason: "kept".to_owned(),
            ..StoneChoice::default()
        },
    );
    let picked = pick_stone(&fixture.view(), 0, 0).expect("picked");
    assert_eq!(
        picked.layout.stones[0].pose,
        fixture.layouts[0].stones[0].pose
    );
    assert_eq!(picked.stone_reason, "kept");
}

#[test]
fn the_request_carries_the_true_orientation_of_the_stone() {
    let placement = DesignPlacement::IDENTITY;
    let target = target_with(turned_pose(), placement);
    let rough = CrystalOrientation::from_angles(90.0, 0.0, None);
    let carried = stone_axis(Some(&rough), &target).expect("the rough has an orientation");

    // The rough's axis seen through the stone's actual pose.
    let map = rough_to_stone_map(&target.pose, &placement).expect("a proper pose");
    let expected = CrystalAxis::from_direction(map.rotation * rough.axis.direction());
    assert!((carried.axis.tilt_deg() - expected.tilt_deg()).abs() < 1e-9);
    assert!((carried.axis.azimuth_deg() - expected.azimuth_deg()).abs() < 1e-9);
    assert!(
        (carried.axis.azimuth_deg() - rough.axis.azimuth_deg()).abs() > 1.0,
        "the pose turned the axis"
    );
}

#[test]
fn the_hand_off_orientation_equals_the_planners_row() {
    let placement = DesignPlacement::IDENTITY;
    let target = target_with(turned_pose(), placement);
    let rough = CrystalOrientation::from_angles(35.0, 20.0, Some(40.0));
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
    let carried = stone_axis(Some(&rough), &target);
    let memo = ColorPresetMemo::default();
    let pose = &target.pose;
    let row = stone_orientation_row(&rough, pose, &placement, &sapphire, None, None, &memo)
        .expect("a usable pose");
    assert_eq!(carried, Some(row.orientation));
}

#[test]
fn an_unknown_rough_orientation_hands_off_nothing() {
    let target = target_with(turned_pose(), DesignPlacement::IDENTITY);
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
    assert_eq!(stone_axis(None, &target), None);
    assert_eq!(plan_record(None, &sapphire, &target), None);
}

#[test]
fn an_isotropic_material_has_no_rough_orientation_to_hand_off() {
    use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel};
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    let mut model = model;
    model.orientation = Some(CrystalOrientation::from_angles(20.0, 10.0, None));
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
    let diamond = GemMaterial::by_name("Diamond").expect("a built-in");
    assert!(rough_orientation(Some(&model), Some(&sapphire)).is_some());
    assert_eq!(rough_orientation(Some(&model), Some(&diamond)), None);
    assert_eq!(rough_orientation(None, Some(&sapphire)), None);
    assert_eq!(rough_orientation(Some(&model), None), None);
}

fn rules_with(plan: RuleSetting, design: Option<(i64, RuleSetting)>) -> PlanSettingsOverrides {
    let mut rules = PlanSettingsOverrides::default();
    rules.set_plan(plan);
    if let Some((entry_id, setting)) = design {
        rules.set_design(entry_id, setting);
    }
    rules
}

fn record_for(rules: PlanSettingsOverrides, reason: &str) -> Option<CrystalAxisPlan> {
    let mut target = target_with(turned_pose(), DesignPlacement::IDENTITY);
    target.picked.rules = rules;
    target.picked.stone_reason = reason.to_owned();
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
    let rough = CrystalOrientation::from_angles(20.0, 10.0, None);
    plan_record(Some(&rough), &sapphire, &target)
}

fn set(kind: OrientationRuleKind) -> RuleChoice {
    RuleChoice::Set(OrientationRule {
        kind,
        tolerance_deg: 12.0,
        strength: RuleStrength::Required,
    })
}

#[test]
fn an_untouched_plan_records_the_material_default() {
    let record = record_for(PlanSettingsOverrides::default(), "").expect("a record");
    assert_eq!(record.origin, PlanRuleOrigin::MaterialDefault);
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in");
    assert_eq!(record.rule, default_rule(&sapphire));
    assert_eq!(record.reason.len(), 0);
}

#[test]
fn the_plans_own_rule_and_a_designs_rule_are_told_apart() {
    let plan_rule = RuleSetting {
        choice: set(OrientationRuleKind::InTablePlane),
        reason: "plan reason".to_owned(),
        remembered_weight: None,
    };
    let plan_only = record_for(rules_with(plan_rule.clone(), None), "").expect("a record");
    assert_eq!(plan_only.origin, PlanRuleOrigin::Plan);
    assert_eq!(
        plan_only.rule.map(|rule| rule.kind),
        Some(OrientationRuleKind::InTablePlane)
    );
    assert_eq!(plan_only.reason, "plan reason");

    let design_rule = RuleSetting {
        choice: set(OrientationRuleKind::TableAcross),
        reason: "design reason".to_owned(),
        remembered_weight: None,
    };
    let both = record_for(rules_with(plan_rule, Some((7, design_rule))), "").expect("a record");
    assert_eq!(both.origin, PlanRuleOrigin::Design);
    assert_eq!(
        both.rule.map(|rule| rule.kind),
        Some(OrientationRuleKind::TableAcross)
    );
    assert_eq!(
        both.reason, "design reason",
        "the design's Reason wins over the plan's"
    );
}

#[test]
fn a_stone_reason_wins_and_an_ignored_axis_still_keeps_it() {
    let ignore = RuleSetting {
        choice: RuleChoice::Ignore,
        reason: String::new(),
        remembered_weight: None,
    };
    let record = record_for(rules_with(ignore, None), "  cut for yield ").expect("a record");
    assert_eq!(record.rule, None);
    assert_eq!(record.reason, "cut for yield");
    // Ignoring the axis with no Reason anywhere leaves nothing to record.
    let silent = RuleSetting {
        choice: RuleChoice::Ignore,
        reason: String::new(),
        remembered_weight: None,
    };
    assert_eq!(record_for(rules_with(silent, None), ""), None);
}
