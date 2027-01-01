//! Doc facts of the colour-fit light model (area CL).

const LIGHTING: &str = include_str!("../../src/rough_plan/colour_fit/forward/lighting.rs");

/// The module doc of `lighting.rs`, as one string with the comment marks and the line breaks
/// folded away.
fn lighting_doc() -> String {
    LIGHTING
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .map(|line| line.trim_start_matches("//!").trim())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The model takes the white frame for the panel's radiance, and the doc says what that
/// assumes (the lens vignetting at the pixel the exit ray reaches is not divided out), where it
/// is exact and where it is wrong, and what to do about it; the holder is stated to block the
/// camera ray, the legs outside the stone and the exit rays.
#[test]
fn the_light_model_doc_states_the_white_frame_assumption_and_the_holder() {
    let doc = lighting_doc();
    for text in [
        "# What the white frame is taken to be",
        "the panel's radiance times the lens vignetting",
        "cancels the vignetting at the camera ray's own pixel",
        "The model treats the level image as the panel's radiance.",
        "wrong by the vignetting difference between the two pixels",
        "Divide the frame by a vignetting model before building the",
        "The holder blocks the camera ray and every leg outside the stone, as well as the exit rays",
    ] {
        assert!(doc.contains(text), "lighting.rs lost the statement: {text}");
    }
}
