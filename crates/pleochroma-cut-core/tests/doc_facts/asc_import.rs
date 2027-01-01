//! Points about the manifest, default schedules and footnotes.

use pleochroma_cut_core::{Design, MaterialSelection, PreformSpec, ScheduleMeta};
use pleochroma_formats::asc::AscSchedule;

const MANIFEST: &str = include_str!("../../Cargo.toml");

/// The self dev-dependency with `path = "."` is the accepted form: it is in
/// the manifest and turns on `test-fixtures`, and this integration test target reaches
/// `Design::concave_fixture` through it.
#[test]
fn the_self_dev_dependency_turns_on_the_test_fixtures_feature() {
    let manifest: toml::Table = MANIFEST.parse().expect("the manifest is TOML");
    let entry = manifest["dev-dependencies"]["pleochroma-cut-core"]
        .as_table()
        .expect("the self dev-dependency is a table");
    assert_eq!(entry["path"].as_str(), Some("."));
    let features: Vec<&str> = entry["features"]
        .as_array()
        .expect("the self dev-dependency lists features")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(features, ["test-fixtures"]);
    // Compiles and runs only when the feature is on for this target.
    assert_ne!(Design::concave_fixture().concave_tiers.len(), 0);
}

fn diamond_design(meta: ScheduleMeta) -> Design {
    let mut design = Design::new(PreformSpec::block(2.0, 1.0, 2.0), meta, Vec::new());
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    design
}

/// Tests that build a design with `ScheduleMeta::default()` and name a
/// built-in material resolve that material's index, whatever the default schedule's own index
/// is; the default index only matters for a design with no recognized material.
#[test]
fn the_default_schedule_index_does_not_reach_a_design_with_a_built_in_material() {
    let default_index = ScheduleMeta::default().refractive_index;
    let with_material = diamond_design(ScheduleMeta::default());
    let other_index = ScheduleMeta {
        refractive_index: default_index + 0.25,
        ..ScheduleMeta::default()
    };
    assert_eq!(
        with_material.effective_refractive_index(),
        diamond_design(other_index).effective_refractive_index(),
        "the material wins over the schedule index"
    );
    assert!(
        (with_material.effective_refractive_index() - default_index).abs() > 0.1,
        "the material index is not the default schedule index"
    );
    let bare = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        Vec::new(),
    );
    assert_eq!(bare.effective_refractive_index(), default_index);
}

fn schedule_with_footnotes() -> AscSchedule {
    AscSchedule {
        gear_teeth: 96,
        symmetry_order: 8,
        refractive_index: 1.54,
        footnotes: vec!["first note".to_owned(), "second note".to_owned()],
        ..AscSchedule::default()
    }
}

/// `footnotes: schedule.footnotes.clone()` in `construct.rs` is not a
/// `clone()` on a `Copy` field: the field is a `Vec<String>`, so the copy is needed, and both
/// import paths hand the design its own copy of the notes in file order.
#[test]
fn both_asc_import_paths_copy_the_footnotes_into_the_design() {
    let schedule = schedule_with_footnotes();
    let preform = PreformSpec::block(2.0, 1.0, 2.0);
    for design in [
        Design::from_asc_schedule(preform.clone(), &schedule),
        Design::from_asc_schedule_with_meets(preform, &schedule),
    ] {
        assert_eq!(design.meta.footnotes, schedule.footnotes);
    }
}
