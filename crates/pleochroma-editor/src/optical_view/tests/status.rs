use super::super::status::{Status, failed_pass, pass_detail, text};
use pleochroma::color::metrics::{OpticalImage, OpticalPixel};

#[test]
fn a_pass_is_named_by_its_size_and_samples_and_a_failure_by_its_reason() {
    let map = OpticalImage {
        width: 321,
        height: 163,
        samples: 4,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        origin: [0, 0],
        pixels: Vec::new(),
        total: OpticalPixel::default(),
    };
    assert_eq!(pass_detail(&map), "321 x 163 - 4 Samples/Pixel");
    assert_eq!(failed_pass("cancelled"), "Diagnostic Pass: cancelled");
}

#[test]
fn status_lines_join_state_and_detail() {
    assert_eq!(text(Status::Off, ""), "Off");
    assert_eq!(
        text(Status::Updating, "Camera Moving"),
        "Updating - Camera Moving"
    );
    assert_eq!(text(Status::Draft, ""), "Draft / Refining");
}
