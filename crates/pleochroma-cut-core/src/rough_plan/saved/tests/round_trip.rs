//! What is written is read back: the rough, the layouts, the settings and the keys a reader
//! does not know.

use super::super::{
    convert::{CandidateSource, settings_to_dto},
    dto::SavedPlanDto,
    fixtures::{
        LIBRARY_STAMP, TURN_3_4_5, block, exact_fit_layout_in, layout_with_axes, plain_block,
        sample_designs as designs, sample_layout, sample_layout_in, settings, write, write_with,
    },
    format::{LoadedPlan, RankedLayout, parse_and_validate_plan},
};
use crate::rough_plan::{Axis, BoxFace, RoughBase, RoughCut, RoughLayout, RoughModel};

fn assert_round_trip(model: &RoughModel) {
    let layouts = vec![sample_layout_in(model), layout_with_axes(model, TURN_3_4_5)];
    let text = write(model, &layouts);
    let loaded: LoadedPlan = parse_and_validate_plan(&text).expect("the plan loads");
    assert_eq!(&loaded.model, model);
    assert_eq!(loaded.layouts, layouts, "poses, slabs and totals survive");
    assert_eq!(loaded.settings, settings());
    assert_eq!(
        loaded.candidate_source,
        CandidateSource::Library,
        "the source is not the default, so it was read from the file"
    );
    assert_eq!(loaded.material_name, "Aquamarine");
    assert_eq!(loaded.weighed_ct, Some(8.9));
    assert_eq!(loaded.designs, designs());
    assert_eq!(loaded.name, "Test plan");
    assert_eq!(loaded.created_at, 1_790_000_000);
    assert_eq!(loaded.library_id, Some(LIBRARY_STAMP));
    assert_eq!(loaded.version, 1);
}

#[test]
fn a_block_with_every_kind_of_cut_round_trips_with_its_layouts() {
    assert_round_trip(&block(vec![
        RoughCut::Edge {
            faces: [BoxFace::Top, BoxFace::Front],
            setbacks_mm: [3.0, 2.0],
        },
        RoughCut::Corner {
            faces: [BoxFace::Bottom, BoxFace::Back, BoxFace::Left],
            setbacks_mm: [2.5, 2.5, 2.5],
        },
        RoughCut::Face {
            normal: [0.6, 0.0, 0.8],
            depth_mm: 1.0,
        },
    ]));
}

#[test]
fn a_cylinder_and_a_pebble_round_trip_with_their_layouts() {
    assert_round_trip(&RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 12.0,
            length_mm: 30.0,
            axis: Axis::Z,
        },
        vec![RoughCut::Face {
            normal: [0.0, 1.0, 0.0],
            depth_mm: 2.0,
        }],
    ));
    assert_round_trip(&RoughModel::new(
        RoughBase::Pebble {
            x_mm: 18.4,
            y_mm: 11.0,
            z_mm: 9.6,
        },
        vec![RoughCut::Face {
            normal: [1.0, 0.0, 0.0],
            depth_mm: 3.0,
        }],
    ));
}

#[test]
fn the_specific_gravity_comes_from_the_file_and_the_rank_is_kept() {
    let layout = sample_layout();
    let ranked = [RankedLayout {
        rank: 3,
        layout: &layout,
    }];
    let text = write_with(&plain_block(), &ranked, &designs());
    let loaded = parse_and_validate_plan(&text).expect("the plan loads");
    assert!((loaded.settings.specific_gravity - 3.51).abs() < 1e-12);
    let dto: SavedPlanDto = toml::from_str(&text).expect("the document parses");
    assert_eq!(dto.layouts[0].rank, 3);
}

#[test]
fn layouts_are_ordered_by_rank_whatever_order_the_file_lists_them() {
    let first = sample_layout();
    let mut second = sample_layout();
    second.stones.truncate(1);
    second.cut_plan.slabs.truncate(1);
    second.cut_plan.slabs[0].bars[0].pieces_mm.truncate(1);
    second.total_carat = second.stones[0].carat;
    second.total_volume_mm3 = second.stones[0].volume_mm3;
    second.yield_fraction = second.total_volume_mm3 / 2400.0;
    // The file lists rank 2 before rank 1.
    let ranked = [
        RankedLayout {
            rank: 2,
            layout: &second,
        },
        RankedLayout {
            rank: 1,
            layout: &first,
        },
    ];
    let text = write_with(&plain_block(), &ranked, &designs());
    let loaded = parse_and_validate_plan(&text).expect("the plan loads");
    assert_eq!(loaded.layouts, vec![first, second]);
}

#[test]
fn a_plan_without_layouts_is_a_plan() {
    let text = write(&plain_block(), &[]);
    let loaded = parse_and_validate_plan(&text).expect("the plan loads");
    assert_eq!(loaded.layouts, Vec::<RoughLayout>::new());
}

#[test]
fn an_exact_fit_layout_round_trips_and_keeps_its_marker() {
    let model = plain_block();
    let exact = exact_fit_layout_in(&model);
    let text = write(&model, &[exact.clone(), sample_layout()]);
    let loaded = parse_and_validate_plan(&text).expect("loads");
    assert_eq!(loaded.layouts[0], exact);
    assert!(loaded.layouts[0].exact_fit);
    assert!(!loaded.layouts[1].exact_fit);
}

#[test]
fn unknown_keys_and_tables_are_ignored() {
    let model = block(vec![RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    }]);
    let text = write(&model, &[sample_layout_in(&model)]);
    let extended = format!("future_key = \"x\"\n{text}\n[future]\nkey = 2\n")
        .replacen("[rough]\n", "[rough]\nfuture_field = 1\n", 1)
        .replacen("[settings]\n", "[settings]\nfuture_setting = true\n", 1);
    let plain = parse_and_validate_plan(&text).expect("plain loads");
    let loaded = parse_and_validate_plan(&extended).expect("extended loads");
    assert_eq!(loaded, plain);
}

#[test]
fn an_old_files_minimum_stone_count_is_accepted_and_ignored_and_never_written_back() {
    // `count` holds the design cap. The stone-count floor of older files (`min_count`) is read
    // and ignored, and never written; the test adds it after `count` by hand.
    let line = "count = 6\n";
    let text = write_with(&plain_block(), &[], &[]);
    assert!(
        !text.contains("min_count"),
        "the floor is never written:\n{text}"
    );
    assert!(text.contains(line), "{text}");

    let loaded = parse_and_validate_plan(&text).expect("a file without the key loads");
    assert_eq!(loaded.settings.max_designs, 6);

    // Any value of the old floor is read and changes nothing.
    for old in ["1", "3", "0", "7", "-1"] {
        let with_floor = text.replace(line, &format!("count = 6\nmin_count = {old}\n"));
        let loaded = parse_and_validate_plan(&with_floor)
            .unwrap_or_else(|e| panic!("min_count = {old} loads: {e}"));
        assert_eq!(loaded.settings, settings(), "min_count = {old}");
        assert_eq!(
            settings_to_dto(&loaded.settings, loaded.candidate_source).min_count,
            None,
            "min_count = {old} is not written back"
        );
    }
}

#[test]
fn the_candidate_source_is_saved_and_defaults_to_the_filter_for_older_files() {
    let line = "candidate_source = \"library\"\n";
    let text = write(&plain_block(), &[]);
    assert!(text.contains(line), "the key is written:\n{text}");

    let older = text.replace(line, "");
    assert_ne!(older, text);
    let loaded = parse_and_validate_plan(&older).expect("a file without the key loads");
    assert_eq!(loaded.candidate_source, CandidateSource::Filter);

    let filtered = text.replace(line, "candidate_source = \"filter\"\n");
    let loaded = parse_and_validate_plan(&filtered).expect("loads");
    assert_eq!(loaded.candidate_source, CandidateSource::Filter);
    assert!(loaded.candidate_source.uses_filter());
    assert!(!CandidateSource::Library.uses_filter());
    assert_eq!(
        CandidateSource::from_use_filter(false),
        CandidateSource::Library
    );
}
