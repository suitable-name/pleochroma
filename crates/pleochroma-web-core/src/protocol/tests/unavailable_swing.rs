//! A scintillation swing that was not computed stays unavailable across the wire.

use pleochroma::color::metrics::{OpticalImage, scintillation_index_at};

use super::*;

/// A computed swing of 0.5 reads 50 after the wire, and a map traced without the layer
/// has no reading.
///
/// Fails when the wire drops the swing or its flag, or a swing that was never computed comes
/// back as a measured zero.
#[test]
fn a_swing_crosses_the_wire_and_a_map_without_one_says_so() {
    let native = OpticalImage::from(&wire_image());
    assert!(native.scint_computed);
    let index = scintillation_index_at(&native, 0).expect("a computed pixel");
    assert!((index - 50.0).abs() < 1.0e-4, "{index}");

    let mut without = native;
    without.scint_computed = false;
    for pixel in &mut without.pixels {
        pixel.scint_swing = 0.0;
        pixel.scint_poses = 0;
    }
    let wire = OpticalImageData::from(&without);
    let bytes = postcard::to_allocvec(&wire).expect("encodes");
    let decoded: OpticalImageData = postcard::from_bytes(&bytes).expect("decodes");
    let back = OpticalImage::from(decoded);
    assert!(!back.scint_computed);
    assert_eq!(scintillation_index_at(&back, 0), None);
    assert_eq!(back.scintillation_pct(), None);
    let text = pleochroma_editor::optical_view::text::summary_text(&back, true);
    assert!(!text.contains("Scintillation"), "{text}");
}
