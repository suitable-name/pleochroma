//! The limits a file is held to: the design cap, the losses, the length of a name and the
//! sizes of the lists.

use super::super::{
    convert::{CandidateSource, layout_from_dto, layout_to_dto},
    dto::MAX_STONES_PER_LAYOUT,
    fixtures::{
        expect_error, plain_block, sample_designs as designs, sample_layout, settings, write,
        write_with,
    },
    format::{RankedLayout, SerializeInput, parse_and_validate_plan, serialize_plan_to_toml},
};
use crate::rough_plan::{BarCut, SlabCut};

#[test]
fn the_design_cap_is_reported_never_clamped() {
    for count in [0_u8, 100, 255] {
        let mut wide = settings();
        wide.max_designs = count;
        let layouts: [RankedLayout<'_>; 0] = [];
        let text = serialize_plan_to_toml(&SerializeInput {
            name: "n",
            created_at: 0,
            library_id: None,
            model: &plain_block(),
            material_name: "Quartz",
            weighed_ct: None,
            settings: &wide,
            candidate_source: CandidateSource::Filter,
            designs: &[],
            layouts: &layouts,
        })
        .expect("serialises");
        let error = expect_error(&text);
        assert!(error.contains("settings.count"), "{error}");
        assert!(error.contains(&count.to_string()), "{error}");
    }
    for count in [1_u8, 99] {
        let text =
            write_with(&plain_block(), &[], &[]).replace("count = 6", &format!("count = {count}"));
        assert_eq!(
            parse_and_validate_plan(&text)
                .expect("loads")
                .settings
                .max_designs,
            count
        );
    }
}

#[test]
fn the_losses_are_bounded_by_what_the_planner_form_accepts() {
    let text = write_with(&plain_block(), &[], &[]);
    for (line, replacement, path) in [
        ("kerf_mm = 0.3", "kerf_mm = 50.5", "settings.kerf_mm"),
        (
            "allowance_mm = 0.2",
            "allowance_mm = 51.0",
            "settings.allowance_mm",
        ),
        ("skin_mm = 0.0", "skin_mm = 1000.0", "settings.skin_mm"),
        (
            "min_width_mm = 1.0",
            "min_width_mm = 1000.5",
            "settings.min_width_mm",
        ),
    ] {
        assert!(text.contains(line), "the fixture writes {line}:\n{text}");
        let error = expect_error(&text.replace(line, replacement));
        assert!(error.contains(path), "{path}: {error}");
        assert!(error.contains("at most"), "{path}: {error}");
    }
    // The limits themselves are allowed.
    let edge = text
        .replace("kerf_mm = 0.3", "kerf_mm = 50.0")
        .replace("min_width_mm = 1.0", "min_width_mm = 1000.0");
    parse_and_validate_plan(&edge).expect("the limits are inside the range");
}

#[test]
fn a_name_longer_than_200_characters_is_refused() {
    let text = write(&plain_block(), &[]);
    let long = "n".repeat(201);
    let error = expect_error(&text.replacen("Test plan", &long, 1));
    assert!(error.contains("name is longer than 200"), "{error}");
    let fits = "n".repeat(200);
    let loaded = parse_and_validate_plan(&text.replacen("Test plan", &fits, 1)).expect("loads");
    assert_eq!(loaded.name.chars().count(), 200);
}

#[test]
fn a_plan_with_more_layouts_or_designs_than_a_planner_makes_is_refused() {
    let layout = sample_layout();
    let ranked: Vec<RankedLayout<'_>> = (1..=11)
        .map(|rank| RankedLayout {
            rank,
            layout: &layout,
        })
        .collect();
    let error = expect_error(&write_with(&plain_block(), &ranked, &designs()));
    assert!(error.contains("layouts lists 11 layouts"), "{error}");
    parse_and_validate_plan(&write_with(&plain_block(), &ranked[..10], &designs()))
        .expect("ten layouts are a full list");

    let many: Vec<_> = (1..=991)
        .map(|entry_id| {
            let mut design = designs()[0].clone();
            design.entry_id = entry_id;
            design
        })
        .collect();
    let error = expect_error(&write_with(&plain_block(), &[], &many));
    assert!(error.contains("designs lists 991 designs"), "{error}");
}

#[test]
fn saw_plans_and_stone_lists_beyond_the_planners_limits_are_refused() {
    let model = plain_block();
    let mut stones = layout_to_dto(&sample_layout(), 1);
    let stone = stones.stones[0].clone();
    let max = MAX_STONES_PER_LAYOUT;
    stones.stones = vec![stone; max + 1];
    let mut slab = stones.slabs[0].clone();
    let mut bar = slab.bars[0].clone();
    bar.pieces_mm = vec![bar.pieces_mm[0]; 48];
    slab.bars = vec![bar; 48];
    stones.slabs = vec![slab.clone(); 48];
    slab.bars.truncate(1);
    slab.bars[0].pieces_mm.truncate(1);
    stones.slabs.push(slab);
    let error = layout_from_dto(&stones, "layouts[0]").expect_err("the 48\u{b3} cap");
    assert_eq!(
        error,
        format!(
            "layouts[0].stones lists {} stones; a layout has at most {max}",
            max + 1
        ),
    );

    // 100 slabs, all but one empty: the stone list is short, the slab list is not.
    let mut slabs = sample_layout();
    slabs.stones.truncate(1);
    slabs.cut_plan.slabs.truncate(1);
    slabs.cut_plan.slabs[0].bars[0].pieces_mm.truncate(1);
    let empty = SlabCut {
        thickness_mm: 1.0,
        bars: Vec::new(),
    };
    slabs.cut_plan.slabs.extend(vec![empty; 99]);
    let error = expect_error(&write(&model, &[slabs.clone()]));
    assert!(
        error.contains("layouts[0].slabs lists 100 slabs"),
        "{error}"
    );

    // 100 bars in a slab.
    let bar = BarCut {
        width_mm: 1.0,
        pieces_mm: Vec::new(),
    };
    slabs.cut_plan.slabs.truncate(1);
    slabs.cut_plan.slabs[0].bars.extend(vec![bar; 99]);
    let error = expect_error(&write(&model, &[slabs]));
    assert!(
        error.contains("layouts[0].slabs[0].bars lists 100 bars"),
        "{error}"
    );
}
