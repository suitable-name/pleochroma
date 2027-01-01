//! What the loader and the checked writer refuse, each with the field named.

use super::super::{
    convert::CandidateSource,
    fixtures::{
        IDENTITY, block, expect_error, layout_with_axes, plain_block, sample_designs as designs,
        sample_layout, sample_layout_in, settings, write, write_with,
    },
    format::{RankedLayout, SerializeInput, parse_and_validate_plan, serialize_checked_plan},
};
use crate::rough_plan::{Axis, BoxFace, RoughBase, RoughCut, RoughModel};

#[test]
fn a_rank_used_twice_is_refused() {
    let layout = sample_layout();
    let ranked = [
        RankedLayout {
            rank: 4,
            layout: &layout,
        },
        RankedLayout {
            rank: 4,
            layout: &layout,
        },
    ];
    let error = expect_error(&write_with(&plain_block(), &ranked, &designs()));
    assert!(error.contains("layouts[1].rank 4 appears twice"), "{error}");
}

#[test]
fn a_design_that_no_stone_uses_is_refused() {
    let layout = sample_layout();
    let ranked = [RankedLayout {
        rank: 1,
        layout: &layout,
    }];
    let mut listed = designs();
    listed.push(listed[0].clone());
    listed[2].entry_id = 3;
    let error = expect_error(&write_with(&plain_block(), &ranked, &listed));
    assert!(error.contains("designs[2].entry_id 3"), "{error}");
    assert!(error.contains("not used by any stone"), "{error}");
}

#[test]
fn axes_that_are_not_unit_vectors_name_the_field() {
    let model = plain_block();
    let mut axes = IDENTITY;
    axes[0] = [2.0, 0.0, 0.0];
    let error = expect_error(&write(&model, &[layout_with_axes(&model, axes)]));
    assert!(error.contains("layouts[0].stones[1].axes[0]"), "{error}");
    assert!(error.contains("unit vector"), "{error}");

    // 1e-5 off unit length is beyond the 1e-6 tolerance.
    axes[0] = [1.000_01, 0.0, 0.0];
    let error = expect_error(&write(&model, &[layout_with_axes(&model, axes)]));
    assert!(error.contains("axes[0]"), "{error}");

    // 1e-8 off is fine.
    axes[0] = [1.000_000_01, 0.0, 0.0];
    parse_and_validate_plan(&write(&model, &[layout_with_axes(&model, axes)]))
        .expect("within tolerance");
}

#[test]
fn left_handed_and_skewed_axes_are_refused() {
    let model = plain_block();
    let left_handed = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]];
    let error = expect_error(&write(&model, &[layout_with_axes(&model, left_handed)]));
    assert!(error.contains("right-handed"), "{error}");
    assert!(error.contains("axes"), "{error}");

    let skewed = [[1.0, 0.0, 0.0], [0.6, 0.8, 0.0], [0.0, 0.0, 1.0]];
    let error = expect_error(&write(&model, &[layout_with_axes(&model, skewed)]));
    assert!(error.contains("perpendicular"), "{error}");
}

#[test]
fn nan_and_infinity_are_refused_with_the_field_path() {
    let mut layout = sample_layout();
    layout.total_carat = f64::NAN;
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(error.contains("layouts[0].total_carat"), "{error}");

    let mut layout = sample_layout();
    layout.stones[2].pose.center_mm[1] = f64::INFINITY;
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(
        error.contains("layouts[0].stones[2].center_mm[1]"),
        "{error}"
    );

    let mut layout = sample_layout();
    layout.cut_plan.slabs[0].bars[0].pieces_mm[1] = f64::NAN;
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(error.contains("slabs[0].bars[0].pieces_mm[1]"), "{error}");

    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: f64::INFINITY,
            y_mm: 12.0,
            z_mm: 10.0,
        },
        Vec::new(),
    );
    let error = expect_error(&write(&model, &[]));
    assert!(error.contains("rough.x_mm"), "{error}");

    let mut bad_designs = designs();
    bad_designs[0].fingerprint[1] = f64::NAN;
    let error = expect_error(&write_with(&plain_block(), &[], &bad_designs));
    assert!(error.contains("designs[0].fingerprint[1]"), "{error}");

    let mut bad_width = designs();
    bad_width[1].width_caliper = Some(0.0);
    let error = expect_error(&write_with(&plain_block(), &[], &bad_width));
    assert!(error.contains("designs[1].width_caliper"), "{error}");
}

#[test]
fn a_missing_field_is_named() {
    let text = write(&plain_block(), &[sample_layout()]);
    for field in ["specific_gravity", "kerf_mm", "material", "total_carat"] {
        let cut: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with(&format!("{field} =")))
            .collect::<Vec<_>>()
            .join("\n");
        let error = expect_error(&cut);
        assert!(error.contains(field), "{field}: {error}");
    }
}

#[test]
fn an_unknown_candidate_source_is_refused_with_the_field_named() {
    let text = write(&plain_block(), &[]).replace(
        "candidate_source = \"library\"",
        "candidate_source = \"mirror\"",
    );
    let error = expect_error(&text);
    assert!(error.contains("settings.candidate_source"), "{error}");
    assert!(error.contains("mirror"), "{error}");
}

#[test]
fn cuts_that_do_not_fit_are_refused_with_the_cut_named() {
    let same_axis = block(vec![RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Bottom],
        setbacks_mm: [1.0, 1.0],
    }]);
    let error = expect_error(&write(&same_axis, &[]));
    assert!(error.contains("rough.cuts[0].faces[1]"), "{error}");

    let zero_setback = block(vec![RoughCut::Corner {
        faces: [BoxFace::Top, BoxFace::Front, BoxFace::Right],
        setbacks_mm: [1.0, 0.0, 1.0],
    }]);
    let error = expect_error(&write(&zero_setback, &[]));
    assert!(error.contains("rough.cuts[0].setbacks_mm[1]"), "{error}");

    let too_long = block(vec![RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [50.0, 1.0],
    }]);
    let error = expect_error(&write(&too_long, &[]));
    assert!(error.contains("Cut 1"), "{error}");

    let through = block(vec![RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 30.0,
    }]);
    let error = expect_error(&write(&through, &[]));
    assert!(error.contains("depth"), "{error}");

    let on_cylinder = RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 10.0,
            length_mm: 20.0,
            axis: Axis::X,
        },
        vec![RoughCut::Edge {
            faces: [BoxFace::Top, BoxFace::Front],
            setbacks_mm: [1.0, 1.0],
        }],
    );
    let error = expect_error(&write(&on_cylinder, &[]));
    assert!(error.contains("block"), "{error}");
}

#[test]
fn layouts_must_agree_with_their_saw_plan_and_their_designs() {
    let mut layout = sample_layout();
    layout.stones.pop();
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(error.contains("layouts[0].stones"), "{error}");

    let mut layout = sample_layout();
    layout.stones[2].entry_id = 77;
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(error.contains("no entry in designs"), "{error}");

    let mut layout = sample_layout();
    layout.stones[0].pose.mm_per_unit = 0.0;
    let error = expect_error(&write(&plain_block(), &[layout]));
    assert!(error.contains("mm_per_unit"), "{error}");
}

#[test]
fn no_prefix_of_a_plan_and_no_junk_makes_the_loader_panic() {
    let model = block(vec![RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    }]);
    let text = write(&model, &[sample_layout_in(&model)]);
    assert!(parse_and_validate_plan(&text).is_ok());
    for end in 0..text.len() {
        if text.is_char_boundary(end) {
            let _ = parse_and_validate_plan(&text[..end]);
        }
    }
    let deep = "[".repeat(5_000);
    for junk in [
        "",
        "\0\0\0",
        "[[[[",
        "format =",
        "format = \"pleochroma-rough-plan\"\nversion = 1\n[[layouts]]\n[[layouts.slabs]]",
        "\u{feff}format = 1",
        deep.as_str(),
    ] {
        assert!(parse_and_validate_plan(junk).is_err(), "{junk:?}");
    }
    let oversized = "#".repeat(17 * 1024 * 1024);
    assert!(expect_error(&oversized).contains("too large"));
}

#[test]
fn the_checked_writer_refuses_what_could_not_be_opened_again() {
    let layouts = [RankedLayout {
        rank: 1,
        layout: &sample_layout(),
    }];
    let input = SerializeInput {
        name: "ok",
        created_at: 0,
        library_id: None,
        model: &plain_block(),
        material_name: "Quartz",
        weighed_ct: None,
        settings: &settings(),
        candidate_source: CandidateSource::Filter,
        designs: &designs(),
        layouts: &layouts,
    };
    let text = serialize_checked_plan(&input).expect("a good plan is written");
    assert!(parse_and_validate_plan(&text).is_ok());

    let mut broken = sample_layout();
    broken.total_carat = f64::NAN;
    let layouts = [RankedLayout {
        rank: 1,
        layout: &broken,
    }];
    let error = serialize_checked_plan(&SerializeInput {
        layouts: &layouts,
        ..input
    })
    .expect_err("a NaN total is refused at save time");
    assert!(error.contains("would not open again"), "{error}");
    assert!(error.contains("total_carat"), "{error}");
}

#[test]
fn a_rough_the_cuts_leave_nothing_of_is_refused_even_when_each_cut_is_fine_alone() {
    // Two face cuts take 7 mm off the top and 7 mm off the bottom of a 12 mm thick block:
    // each is shallower than the block, together they remove all of it.
    let hollow = block(vec![
        RoughCut::Face {
            normal: [0.0, 1.0, 0.0],
            depth_mm: 7.0,
        },
        RoughCut::Face {
            normal: [0.0, -1.0, 0.0],
            depth_mm: 7.0,
        },
    ]);
    let error = expect_error(&write(&hollow, &[]));
    assert!(error.starts_with("rough:"), "{error}");
}
