//! What the writers put into a plan text, and what is read back from it.

use super::*;
use crate::rough_plan::{
    Axis, MAX_MESH_TRIANGLES, RoughCut, import_mesh,
    saved::{
        dto::MeshDto,
        fixtures::{
            block, plain_block, sample_designs, sample_layout, sample_layout_in, settings, write,
            write_with,
        },
        hull_base::frame_dto,
    },
    shape::hull::SourceFrame,
};
use glam::DVec3;

/// A 10 mm cube imported from a mesh of 12 triangles.
fn cube_mesh() -> RoughModel {
    let points: Vec<DVec3> = (0..8_u32)
        .map(|i| DVec3::new(f64::from(i & 1), f64::from((i >> 1) & 1), f64::from(i >> 2)) * 10.0)
        .collect();
    let triangles: [[u32; 3]; 12] = [
        [0, 2, 3],
        [0, 3, 1],
        [4, 5, 7],
        [4, 7, 6],
        [0, 1, 5],
        [0, 5, 4],
        [2, 6, 7],
        [2, 7, 3],
        [0, 4, 6],
        [0, 6, 2],
        [1, 3, 7],
        [1, 7, 5],
    ];
    let (base, _) = import_mesh(&points, &triangles).expect("the cube imports");
    RoughModel::new(base, Vec::new())
}

/// The fixture layout on `model`, written without the loader's checks.
fn written(model: &RoughModel) -> String {
    let layout = sample_layout_in(model);
    write_with(
        model,
        &[RankedLayout {
            rank: 1,
            layout: &layout,
        }],
        &sample_designs(),
    )
}

fn assert_same_summary(text: &str, start: &str) {
    let summary = parse_and_validate_plan(text)
        .expect("the plan loads")
        .summary();
    assert_eq!(summary, plan_summary(text));
    assert!(summary.starts_with(start), "{summary}");
}

#[test]
fn the_summary_of_a_loaded_plan_equals_that_of_its_text() {
    let block_plans: [(Vec<RoughLayout>, &str); 3] = [
        (Vec::new(), "0 layouts"),
        (vec![sample_layout()], "1 layout"),
        (vec![sample_layout(); 2], "2 layouts"),
    ];
    for (layouts, count) in block_plans {
        let text = write(&plain_block(), &layouts);
        assert_same_summary(&text, &format!("Block · Aquamarine · {count}"));
    }
    let cylinder = RoughModel::new(
        RoughBase::Cylinder {
            diameter_mm: 14.0,
            length_mm: 20.0,
            axis: Axis::Z,
        },
        Vec::new(),
    );
    let pebble = RoughModel::new(
        RoughBase::Pebble {
            x_mm: 18.4,
            y_mm: 11.0,
            z_mm: 9.6,
        },
        Vec::new(),
    );
    for (model, start) in [
        (cylinder, "Cylinder"),
        (pebble, "Pebble"),
        (cube_mesh(), "Hull"),
    ] {
        assert_same_summary(&written(&model), start);
    }
    assert_eq!(plan_summary("junk"), "Saved plan");
}

#[test]
fn the_facts_of_a_plan_are_the_same_from_its_text_and_from_the_loaded_plan() {
    let shapes = [
        plain_block(),
        RoughModel::new(
            RoughBase::Cylinder {
                diameter_mm: 14.0,
                length_mm: 20.0,
                axis: Axis::Z,
            },
            Vec::new(),
        ),
        RoughModel::new(
            RoughBase::Pebble {
                x_mm: 18.4,
                y_mm: 11.0,
                z_mm: 9.6,
            },
            Vec::new(),
        ),
        cube_mesh(),
    ];
    for model in shapes {
        for count in 0..3 {
            // `write` lists the designs the stones use: none for a plan without layouts.
            let text = write(&model, &vec![sample_layout_in(&model); count]);
            let loaded = parse_and_validate_plan(&text).expect("the plan loads");
            let facts = PlanFacts::of_text(&text).expect("a plan has facts");
            assert_eq!(facts, loaded.facts());
            assert_eq!(facts.layouts, count);
            assert_eq!(facts.summary(), loaded.summary());
            assert_eq!(facts.summary(), plan_summary(&text));
            let json = serde_json::to_string(&facts).expect("the facts serialize");
            assert_eq!(
                serde_json::from_str::<PlanFacts>(&json).expect("the facts read back"),
                facts
            );
        }
    }
    assert_eq!(PlanFacts::of_text("not a plan"), None);
    assert_eq!(plan_summary("not a plan"), "Saved plan");
}

/// The input of a save of `layout` on the plain block.
fn save_input<'a>(
    model: &'a RoughModel,
    settings: &'a PlanSettings,
    designs: &'a [SavedDesignDto],
    layouts: &'a [RankedLayout<'a>],
) -> SerializeInput<'a> {
    SerializeInput {
        name: "Written",
        created_at: 1_790_000_000,
        library_id: Some(5),
        model,
        material_name: "Aquamarine",
        weighed_ct: None,
        settings,
        candidate_source: CandidateSource::Library,
        designs,
        layouts,
    }
}

#[test]
fn the_written_plan_is_the_one_that_was_checked() {
    let model = plain_block();
    let settings = settings();
    let designs = sample_designs();
    let layout = sample_layout();
    let mut broken = layout.clone();
    broken.total_carat = f64::NAN;
    let assemble = |layout: &RoughLayout, frame, carried: &CarriedSections| {
        serialize_assembled_plan(
            &save_input(
                &model,
                &settings,
                &designs,
                &[RankedLayout { rank: 1, layout }],
            ),
            &PlanSettingsOverrides::default(),
            None,
            frame,
            carried,
        )
    };

    let written = assemble(&layout, None, &CarriedSections::default()).expect("written");
    assert_eq!(
        parse_and_validate_plan(&written.text),
        Ok(written.plan.clone())
    );

    let stray = CarriedSections {
        colour: None,
        wizard_best_color: false,
        wizard_pose_choices: vec![PoseChoiceDto {
            layout: 4,
            stone: 0,
            pose: 1,
        }],
    };
    let refused = [
        assemble(&broken, None, &CarriedSections::default()),
        assemble(&layout, None, &stray),
        assemble(
            &layout,
            Some(frame_dto(SourceFrame::IDENTITY)),
            &CarriedSections::default(),
        ),
    ];
    for result in refused {
        let error = result.expect_err("the text would not open");
        assert!(
            error.starts_with("The plan cannot be saved because it would not open again"),
            "{error}"
        );
    }
}

#[test]
fn a_mesh_at_the_triangle_limit_fits_the_file_with_a_full_list_of_layouts() {
    let mut doc: SavedPlanDto =
        toml::from_str(&write(&plain_block(), &[sample_layout()])).expect("a document");
    let count = u32::try_from(MAX_MESH_TRIANGLES).expect("the limit fits");
    doc.rough.mesh = Some(MeshDto {
        vertices: (0..100_002_u32)
            .map(|i| [0.0, 1.0, 2.0].map(|k| f64::from(i) / 7.0 + 100.0 + k))
            .collect(),
        triangles: (0..count)
            .map(|i| {
                let a = 90_000 + i % 9_000;
                [a, a + 1, a + 2]
            })
            .collect(),
    });
    let stone = doc.layouts[0].stones[0].clone();
    doc.layouts[0].stones = vec![stone; 99];
    doc.layouts = vec![doc.layouts[0].clone(); 10];
    let bytes = document_text(&doc).expect("written").len();
    assert!(bytes <= MAX_PAYLOAD_BYTES / 4 * 3, "{bytes}");
}

#[test]
fn the_same_plan_is_read_from_both_ways_of_writing_it() {
    let model = block(vec![RoughCut::Face {
        normal: [1.0, 1.0, 0.0],
        depth_mm: 1.0,
    }]);
    let doc: SavedPlanDto =
        toml::from_str(&write(&model, &[sample_layout_in(&model)])).expect("a document");
    let long = toml::to_string_pretty(&doc).expect("the long form");
    let short = document_text(&doc).expect("the short form");
    assert_eq!(
        parse_and_validate_plan(&long).expect("the long form loads"),
        parse_and_validate_plan(&short).expect("the short form loads")
    );
    assert!(
        short.lines().any(|line| line == "pieces_mm = [3.5, 3.2]"),
        "{short}"
    );
}

#[test]
fn every_writer_puts_an_array_on_one_line() {
    let model = plain_block();
    let settings = settings();
    let designs = sample_designs();
    let layout = sample_layout();
    let ranked = [RankedLayout {
        rank: 1,
        layout: &layout,
    }];
    let input = save_input(&model, &settings, &designs, &ranked);
    let overrides = PlanSettingsOverrides::default();
    let planned = serialize_plan_with_planned(&input, &overrides, None).expect("written");
    let assembled = serialize_assembled_plan(
        &input,
        &overrides,
        None,
        None,
        &CarriedSections::default(),
    )
    .expect("written");
    let loaded = serialize_loaded_plan(&assembled.plan).expect("written");
    for text in [planned, assembled.text, loaded] {
        assert!(!text.contains("[\n"), "{text}");
    }
}
