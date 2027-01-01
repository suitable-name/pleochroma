//! Synthetic input shapes for the background refusal scenarios.

use pleochroma_cut::{RoughPlanModel, harness_kit::FixtureDesign};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_formats::asc::to_asc_string;
use slint::Model;

pub(super) fn material_index(model: &RoughPlanModel<'_>, name: &str) -> Option<i32> {
    let index = model.get_materials().iter().position(|row| {
        row.as_str().rsplit_once(" (SG ").is_some_and(|(label, _)| label == name)
    })?;
    i32::try_from(index).ok()
}

pub(super) fn set_block_sizes(model: &RoughPlanModel<'_>, x: i32) {
    model.set_rough_x(x.to_string().into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
}

pub(super) const CUBE: &str = "\
v 0 0 0
v 10 0 0
v 10 10 0
v 0 10 0
v 0 0 10
v 10 0 10
v 10 10 10
v 0 10 10
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
";

pub(super) fn round_lesson_fixture() -> FixtureDesign {
    let title = "Round Brilliant";
    let design = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let mut schedule = design.to_asc_schedule().expect("the lesson fixture solves");
    schedule.headers = vec![title.to_owned()];
    FixtureDesign {
        title,
        file_name: "round-lesson-refusal.asc",
        asc: to_asc_string(&schedule).expect("the lesson fixture exports"),
    }
}
