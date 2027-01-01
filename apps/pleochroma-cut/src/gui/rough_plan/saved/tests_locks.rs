use super::{
    convert::CandidateSource,
    dto::{LOCKED_TAIL_SCHEMA_VERSION, SavedPlanDto},
    fixtures::{
        exact_fit_layout_in, plain_block, sample_designs as designs, sample_layout, settings,
        volume_of,
    },
    format::{
        CarriedSections, RankedLayout, SerializeInput, parse_and_validate_plan,
        serialize_assembled_plan,
    },
};
use crate::gui::rough_plan::axis::layouts::locked_stones;
use pleochroma_cut_core::rough_plan::{
    CutPlan, PlanSettings, RoughLayout,
    job::append_locked,
    orientation::{PlanSettingsOverrides, StoneChoice},
    saved::convert::locked_tail,
};

fn encode(layout: &RoughLayout, settings: &PlanSettings) -> Result<String, String> {
    let ids = &layout.stones;
    let used = designs()
        .into_iter()
        .filter(|design| ids.iter().any(|stone| stone.entry_id == design.entry_id))
        .collect::<Vec<_>>();
    serialize_assembled_plan(
        &SerializeInput {
            name: "Locked plan",
            created_at: 1_700_000_123,
            library_id: None,
            model: &plain_block(),
            material_name: "Aquamarine",
            weighed_ct: None,
            settings,
            candidate_source: CandidateSource::Library,
            designs: &used,
            layouts: &[RankedLayout { rank: 1, layout }],
        },
        &PlanSettingsOverrides::default(),
        None,
        None,
        &CarriedSections::default(),
    )
    .map(|written| written.text)
}

#[test]
fn exact_and_sawn_layouts_keep_a_chosen_lock_in_a_separate_tail() {
    let model = plain_block();
    let mut before = sample_layout();
    let chosen = StoneChoice {
        pose: 2,
        locked: true,
        reason: "Keep it".into(),
        ..StoneChoice::default()
    };
    let mut rules = PlanSettingsOverrides::default();
    rules.set_stone_choice(0, 1, chosen.clone());
    let retained = locked_stones(&before, 0, &rules);
    assert_eq!(retained[0].pose, chosen.pose_for(&before.stones[1].pose));
    assert_ne!(retained[0].pose, before.stones[1].pose);
    before.stones.truncate(1);
    before.cut_plan.slabs.truncate(1);
    before.cut_plan.slabs[0].bars[0].pieces_mm.truncate(1);
    for mut layout in [exact_fit_layout_in(&model), before] {
        append_locked(&mut layout, &retained, Some(volume_of(&model)));
        let file = encode(&layout, &settings()).expect("write locked layout");
        let dto: SavedPlanDto = toml::from_str(&file).expect("document");
        assert_eq!(dto.version, LOCKED_TAIL_SCHEMA_VERSION);
        assert_eq!(dto.layouts[0].stones.len(), 1);
        assert_eq!(dto.layouts[0].locked_tail.len(), 1);
        let loaded = parse_and_validate_plan(&file).expect("round trip");
        assert_eq!(loaded.layouts, vec![layout]);
        assert_eq!(locked_tail(&loaded.layouts[0]), 1);
        let unsupported = file.replacen("version = 7", "version = 6", 1);
        assert!(
            parse_and_validate_plan(&unsupported)
                .expect_err("old version")
                .contains("locked_tail")
        );
    }
}

#[test]
fn a_cap_of_one_can_keep_one_existing_stone_with_no_saw_pieces() {
    let model = plain_block();
    let mut layout = exact_fit_layout_in(&model);
    let stone = layout.stones.remove(0);
    layout.exact_fit = false;
    layout.cut_plan = CutPlan { slabs: Vec::new() };
    let limit = PlanSettings {
        max_designs: 1,
        max_stones: 1,
        ..settings()
    };
    append_locked(&mut layout, &[stone], Some(volume_of(&model)));
    let file = encode(&layout, &limit).expect("locked-only layout");
    let loaded = parse_and_validate_plan(&file).expect("opens");
    assert_eq!(loaded.layouts, vec![layout.clone()]);
    append_locked(&mut layout, &[stone], Some(volume_of(&model)));
    assert!(
        encode(&layout, &limit)
            .expect_err("combined cap")
            .contains("exceeding the plan limit of 1")
    );
}
