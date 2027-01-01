//! Every `f32` of a custom material keeps its bits through the text of a design file.

use super::*;

/// The next `f32` above a positive `value`.
const fn above(value: f32) -> f32 {
    f32::from_bits(value.to_bits() + 1)
}

fn bits(rows: &[[f32; 3]]) -> Vec<[u32; 3]> {
    rows.iter().map(|row| row.map(f32::to_bits)).collect()
}

/// `snapshot` written in a design file and read back from the text alone.
fn persisted(snapshot: CustomMaterialSnapshot) -> CustomMaterialSnapshot {
    let mut file = sample_file();
    file.material.custom = Some(snapshot);
    let text = write(&file);
    assert!(text.contains("[material.custom]"), "{text}");
    read(&text).material.custom.expect("the snapshot is stored")
}

fn plain() -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(1.5, 0.0, 0.0, None, "Cubic", "Isotropic")
}

/// Fails when the writer or reader rounds a color
/// component, loses the sign of a negative zero or swaps two channels.
#[test]
fn a_body_color_keeps_its_bits_through_a_file() {
    for rgb in [
        [-0.0, f32::MIN_POSITIVE, 0.2],
        [above(0.2), 1.039_612_2, 1.0e-7],
        [0.1, above(0.1), above(above(0.1))],
    ] {
        let back = persisted(plain().with_body_color(Some(rgb)));
        let got = back.body_color().expect("the color is stored");
        assert_eq!(got.map(f32::to_bits), rgb.map(f32::to_bits), "{rgb:?}");
    }
    assert_eq!(persisted(plain()).body_color(), None);
}

/// Fails when a crystal-axis angle is rounded, loses the sign of a negative
/// zero, takes another angle's value or appears although it was never set.
#[test]
fn the_default_orientation_keeps_its_bits_through_a_file() {
    for angles in [
        [Some(-0.0), Some(35.0), Some(above(35.0))],
        [Some(above(0.2)), Some(f32::MIN_POSITIVE), Some(123.456_79)],
        [None, Some(0.1), None],
    ] {
        let [tilt, azimuth, second] = angles;
        let back = persisted(plain().with_default_orientation(tilt, azimuth, second));
        let returned = <[Option<f32>; 3]>::from(back.default_orientation());
        assert_eq!(
            returned.map(|v| v.map(f32::to_bits)),
            angles.map(|v| v.map(f32::to_bits)),
            "{angles:?}"
        );
    }
}

/// Fails when a band row (the body-color rows and the per-ray rows of all
/// three rays) is rounded, loses the sign of a negative zero, or two columns or rays change
/// places.
#[test]
fn band_rows_keep_their_bits_through_a_file() {
    let body = [
        [550.0, above(40.0), -0.0],
        [above(420.5), 2500.0, f32::MIN_POSITIVE],
    ];
    let o = [[500.0, 40.0, above(0.2)]];
    let e = [[above(510.0), 41.0, 0.1], [610.3, 30.1, -0.0]];
    let beta = [[above(above(520.0)), 42.0, 1.0e-7]];
    let rays = RayBandsTable::from_rows(&o, &e, Some(&beta));
    let back = persisted(
        plain()
            .with_absorption_bands(&body)
            .with_absorption_ray_bands(Some(rays)),
    );
    let got = back.absorption_bands().expect("the body rows are stored");
    assert_eq!(bits(&got), bits(&body));
    let got = back
        .absorption_ray_bands_per_mm
        .expect("the ray rows are stored");
    assert_eq!(bits(&got.o_rows()), bits(&o));
    assert_eq!(bits(&got.e_rows()), bits(&e));
    assert_eq!(
        bits(&got.beta_rows().expect("the beta ray is stored")),
        bits(&beta)
    );

    let uniaxial =
        persisted(plain().with_absorption_ray_bands(Some(RayBandsTable::from_rows(&o, &e, None))));
    let got = uniaxial.absorption_ray_bands_per_mm.expect("the ray rows");
    assert_eq!(got.beta_rows(), None);
    assert_eq!(uniaxial.absorption_bands_per_mm, None);
}
