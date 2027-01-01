//! Test topics for the `cuts` module: [`azimuth`] covers
//! [`super::StandardGemCuts::index_to_azimuth`] and its use in
//! [`super::StandardGemCuts::from_asc_schedule`]; [`dedup`] covers the
//! `.asc`-reconstruction plane dedup; [`zero_angle_side`] covers which side a
//! table or culet lands on.

mod azimuth;
mod database_angles;
mod dedup;
mod standard_cut_planes;
mod zero_angle_side;

/// The sentence for planes that cut nothing names the cutting instructions.
#[test]
fn an_over_constrained_file_names_the_cutting_instructions() {
    let text = super::CutError::OverConstrained {
        untouched_count: 1,
        plane_count: 9,
        untouched: vec![4],
    }
    .to_string();
    assert!(
        text.starts_with(
            "1 of 9 planes of the .asc file contribute no facet (untouched indices: [4]); \
             the cutting instructions are over-constrained"
        ),
        "{text}"
    );
}
