//! Unit tests of `body_color`: CIEDE2000, the Planckian display adaptation, the Beer-Lambert
//! transmittance guards and the single-spectrum entry.

use super::*;

#[test]
fn ciede2000_identical_is_zero() {
    let lab = [50.0, 10.0, -20.0];
    assert_eq!(delta_e_2000(lab, lab), 0.0);
}

#[test]
fn ciede2000_sharma_2005_full_test_set() {
    // (L1, a1, b1, L2, a2, b2, dE00): Sharma, Wu, Dalal (2005), Table 1, pairs 1-34.
    const SHARMA: [[f64; 7]; 34] = [
        [50.0, 2.6772, -79.7751, 50.0, 0.0, -82.7485, 2.0425],
        [50.0, 3.1571, -77.2803, 50.0, 0.0, -82.7485, 2.8615],
        [50.0, 2.8361, -74.0200, 50.0, 0.0, -82.7485, 3.4412],
        [50.0, -1.3802, -84.2814, 50.0, 0.0, -82.7485, 1.0000],
        [50.0, -1.1848, -84.8006, 50.0, 0.0, -82.7485, 1.0000],
        [50.0, -0.9009, -85.5211, 50.0, 0.0, -82.7485, 1.0000],
        [50.0, 0.0, 0.0, 50.0, -1.0, 2.0, 2.3669],
        [50.0, -1.0, 2.0, 50.0, 0.0, 0.0, 2.3669],
        [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0009, 7.1792],
        [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0010, 7.1792],
        [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0011, 7.2195],
        [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0012, 7.2195],
        [50.0, -0.0010, 2.49, 50.0, 0.0009, -2.49, 4.8045],
        [50.0, -0.0010, 2.49, 50.0, 0.0010, -2.49, 4.8045],
        [50.0, -0.0010, 2.49, 50.0, 0.0011, -2.49, 4.7461],
        [50.0, 2.5, 0.0, 50.0, 0.0, -2.5, 4.3065],
        [50.0, 2.5, 0.0, 73.0, 25.0, -18.0, 27.1492],
        [50.0, 2.5, 0.0, 61.0, -5.0, 29.0, 22.8977],
        [50.0, 2.5, 0.0, 56.0, -27.0, -3.0, 31.9030],
        [50.0, 2.5, 0.0, 58.0, 24.0, 15.0, 19.4535],
        [50.0, 2.5, 0.0, 50.0, 3.1736, 0.5854, 1.0000],
        [50.0, 2.5, 0.0, 50.0, 3.2972, 0.0, 1.0000],
        [50.0, 2.5, 0.0, 50.0, 1.8634, 0.5757, 1.0000],
        [50.0, 2.5, 0.0, 50.0, 3.2592, 0.3350, 1.0000],
        [
            60.2574, -34.0099, 36.2677, 60.4626, -34.1751, 39.4387, 1.2644,
        ],
        [
            63.0109, -31.0961, -5.8663, 62.8187, -29.7946, -4.0864, 1.2630,
        ],
        [61.2901, 3.7196, -5.3901, 61.4292, 2.2480, -4.9620, 1.8731],
        [35.0831, -44.1164, 3.7933, 35.0232, -40.0716, 1.5901, 1.8645],
        [
            22.7233, 20.0904, -46.6940, 23.0331, 14.9730, -42.5619, 2.0373,
        ],
        [36.4612, 47.8580, 18.3852, 36.2715, 50.5065, 21.2231, 1.4146],
        [90.8027, -2.0831, 1.4410, 91.1528, -1.6435, 0.0447, 1.4441],
        [90.9257, -0.5406, -0.9208, 88.6381, -0.8985, -0.7239, 1.5381],
        [6.7747, -0.2908, -2.4247, 5.8714, -0.0985, -2.2286, 0.6377],
        [2.0776, 0.0795, -1.1350, 0.9033, -0.0636, -0.5514, 0.9082],
    ];
    for (i, r) in SHARMA.iter().enumerate() {
        let de = delta_e_2000([r[0], r[1], r[2]], [r[3], r[4], r[5]]);
        let de_swapped = delta_e_2000([r[3], r[4], r[5]], [r[0], r[1], r[2]]);
        assert!(
            (de - r[6]).abs() < 1e-4,
            "pair {}: expected {}, got {de}",
            i + 1,
            r[6]
        );
        assert!(
            (de - de_swapped).abs() < 1e-9,
            "pair {} not symmetric",
            i + 1
        );
        // The least-squares residual used by the solver squares to the same value.
        let res = delta_e_2000_residual([r[0], r[1], r[2]], [r[3], r[4], r[5]]);
        let n = res.iter().map(|x| x * x).sum::<f64>().sqrt();
        assert!(
            (n - de).abs() < 1e-9,
            "pair {}: residual norm {n} vs {de}",
            i + 1
        );
    }
}

#[test]
fn planckian_swatch_is_adapted_to_d65_for_display_but_lab_is_under_own_white() {
    // A colorless stone under 3200 K: Lab relative to its own white is neutral and the
    // displayed sRGB is white (an un-adapted XYZ would render orange).
    let col = body_color(|_| 0.0, 5.0, Illuminant::Planckian(3200.0));
    assert!(
        col.lab[1].abs() < 0.5 && col.lab[2].abs() < 0.5,
        "{:?}",
        col.lab
    );
    assert!(
        col.srgb.iter().all(|&c| c >= 253),
        "colorless stone under 3200 K must display white, got {:?}",
        col.srgb
    );
    // The raw XYZ stays colorimetric (a 3200 K white is not the D65 white).
    assert!(
        col.xyz[0] > col.xyz[2],
        "3200 K white is orange in XYZ: {:?}",
        col.xyz
    );
    // D65 is untouched.
    assert_eq!(
        body_color(|_| 0.0, 5.0, Illuminant::D65).srgb,
        [255, 255, 255]
    );
}

#[test]
fn planckian_display_matches_the_renderers_incandescent_white_balance() {
    use crate::optics::raytracer::{
        apply_von_kries_white_balance, compute_illuminant_white_balance,
    };
    let alpha = |l: f64| {
        if (560.0..620.0).contains(&l) {
            0.4
        } else {
            0.02
        }
    };
    let col = body_color(alpha, 5.0, Illuminant::Planckian(3200.0));
    let xyz = Vec3::new(
        crate::cast::f64_to_f32(col.xyz[0]),
        crate::cast::f64_to_f32(col.xyz[1]),
        crate::cast::f64_to_f32(col.xyz[2]),
    );
    let adapted = apply_von_kries_white_balance(xyz, compute_illuminant_white_balance(3200.0));
    let (srgb, _) = xyz_to_srgb([
        f64::from(adapted.x),
        f64::from(adapted.y),
        f64::from(adapted.z),
    ]);
    assert_eq!(col.srgb, srgb);
}

fn color_bits(c: &BodyColor) -> ([u64; 3], [u64; 3], [u8; 3], bool) {
    (
        c.xyz.map(f64::to_bits),
        c.lab.map(f64::to_bits),
        c.srgb,
        c.out_of_gamut,
    )
}

#[test]
fn body_color_from_spectra_is_the_old_function() {
    let alpha = |l: f64| -> f64 {
        if (560.0..620.0).contains(&l) {
            0.4
        } else {
            0.02
        }
    };
    let t = |l: f64| (-alpha(l) * 5.0f64).exp();

    let planck = Illuminant::Planckian(3200.0);
    let old = body_color(alpha, 5.0, planck);
    let new = body_color_from_spectra(
        t,
        |l| planck.spectral_power(l),
        Some(compute_illuminant_white_balance(3200.0)),
    );
    assert_eq!(color_bits(&old), color_bits(&new));

    let old_d65 = body_color(alpha, 5.0, Illuminant::D65);
    let new_d65 = body_color_from_spectra(t, |l| Illuminant::D65.spectral_power(l), None);
    assert_eq!(color_bits(&old_d65), color_bits(&new_d65));
}

#[test]
fn ideal_transmitter_is_white() {
    let col = body_color(|_| 0.0, 5.0, Illuminant::D65);
    assert!((col.lab[0] - 100.0).abs() < 0.1);
    assert!(col.lab[1].abs() < 0.5);
    assert!(col.lab[2].abs() < 0.5);
    assert_eq!(col.srgb, [255, 255, 255]);
    assert!(!col.out_of_gamut);
}

/// One NaN wavelength of the transmittance does not make the color NaN.
#[test]
fn a_nan_transmittance_counts_as_opaque_and_stays_finite() {
    let col = body_color_transmittance(|l| if l > 550.0 { f64::NAN } else { 1.0 }, Illuminant::D65);
    assert!(col.xyz.iter().chain(&col.lab).all(|v| v.is_finite()));
}

/// An infinite absorption over a zero path is `inf * 0`; the stone is transparent.
#[test]
fn an_infinite_absorption_over_no_path_is_transparent() {
    let col = body_color(|_| f64::INFINITY, 0.0, Illuminant::D65);
    assert!(col.xyz.iter().all(|v| v.is_finite()));
    assert_eq!(col.srgb, [255, 255, 255]);
}

/// An unknown absorption (NaN coefficient or path) is opaque through every entry,
/// never a clear stone through one and black through another.
#[test]
fn an_unknown_absorption_is_opaque_through_every_entry() {
    use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};
    let nan = f64::NAN;
    let inf = f64::INFINITY;
    for (alpha, path) in [(nan, 5.0), (0.1, nan), (nan, 0.0)] {
        assert!(transmittance(alpha, path).is_nan(), "({alpha}, {path})");
    }
    for (alpha, path) in [(-3.0, 5.0), (0.0, 5.0), (0.1, 0.0), (inf, 0.0)] {
        assert_eq!(transmittance(alpha, path), 1.0, "({alpha}, {path})");
    }
    assert_eq!(transmittance(inf, 5.0), 0.0);
    assert_eq!(
        transmittance(0.1, 5.0).to_bits(),
        (-0.1_f64 * 5.0).exp().to_bits()
    );

    // The same fault, the same color, through the coefficient and the transmittance entries.
    let a = body_color(|l| if l > 550.0 { nan } else { 0.0 }, 5.0, Illuminant::D65);
    let b = body_color_transmittance(|l| if l > 550.0 { nan } else { 1.0 }, Illuminant::D65);
    assert_eq!(a.srgb, b.srgb);
    assert_eq!(color_bits(&a), color_bits(&b));
    assert!(a.xyz.iter().chain(&a.lab).all(|v| v.is_finite()));
    assert_ne!(
        a.srgb,
        body_color(|_| 0.0, 5.0, Illuminant::D65).srgb,
        "a NaN coefficient is not the clear stone"
    );

    // All NaN: the opaque black of a NaN path.
    let all = body_color(|_| nan, 5.0, Illuminant::D65);
    assert_eq!(all.srgb, [0, 0, 0]);
    assert_eq!(
        color_bits(&all),
        color_bits(&body_color(|_| 0.1, nan, Illuminant::D65))
    );

    // The tensor entry reads a NaN band the same way (a NaN peak is NaN at every wavelength).
    let tensor = AbsorptionTensor {
        o_ray: vec![AbsorptionBand::new(550.0, 40.0, f32::NAN)],
        e_ray: Vec::new(),
        beta_ray: None,
        is_pleochroic: false,
    };
    let swatch = body_colors(&tensor, 5.0, Illuminant::D65);
    assert_eq!(color_bits(&swatch.o_ray), color_bits(&all));
    assert_eq!(color_bits(&swatch.unpolarised), color_bits(&all));
}

#[test]
fn homogeneous_body_transmittance_matches_half_life_and_optical_depth_limits() {
    // A coefficient of ln(2) per millimetre halves the light for every millimetre.
    for (length_mm, expected) in [(0.0, 1.0), (1.0, 0.5), (2.0, 0.25), (4.0, 0.0625)] {
        let actual = transmittance(std::f64::consts::LN_2, length_mm);
        assert!((actual - expected).abs() < 2.0 * f64::EPSILON);
    }
    assert_eq!(transmittance(1.0, f64::INFINITY), 0.0);
    assert_eq!(transmittance(0.0, f64::INFINITY), 1.0);
    assert_eq!(transmittance(f64::INFINITY, -1.0), 1.0);
    assert!(transmittance(f64::NAN, 0.0).is_nan());
}

#[test]
fn the_ultraviolet_lamps_give_a_defined_black_swatch() {
    for ill in [Illuminant::UvLongWave365, Illuminant::UvShortWave254] {
        let col = body_color(|_| 0.0, 5.0, ill);
        assert_eq!(col, unlit_body_color());
    }
}

/// The clear tensor's swatches equal the single-spectrum entry's (the mixed and the
/// biaxial tensors are in `body_color/mixing_tests.rs`).
#[test]
fn body_colors_match_the_single_spectrum_entry() {
    use crate::optics::absorption::AbsorptionTensor;
    let tensor = AbsorptionTensor {
        o_ray: Vec::new(),
        e_ray: Vec::new(),
        beta_ray: None,
        is_pleochroic: false,
    };
    let colors = body_colors(&tensor, 5.0, Illuminant::D65);
    let clear = body_color(|_| 0.0, 5.0, Illuminant::D65);
    assert_eq!(color_bits(&colors.o_ray), color_bits(&clear));
    assert_eq!(color_bits(&colors.unpolarised), color_bits(&clear));
}

#[test]
fn an_illuminant_without_luminance_gives_the_unlit_swatch() {
    let col = body_color_from_spectra(|_| 1.0, |_| 0.0, None);
    assert_eq!(col, unlit_body_color());
}

#[test]
fn a_nan_path_is_opaque_black_with_a_finite_lab() {
    let col = body_color(|_| 0.1, f64::NAN, Illuminant::D65);
    assert_eq!(col.srgb, [0, 0, 0]);
    assert!(col.xyz.iter().chain(&col.lab).all(|v| v.is_finite()));
}

#[test]
fn a_narrow_green_transmittance_is_out_of_the_srgb_gamut() {
    let col = body_color_transmittance(
        |l| {
            if (515.0..=525.0).contains(&l) {
                1.0
            } else {
                0.0
            }
        },
        Illuminant::D65,
    );
    assert!(col.out_of_gamut, "{col:?}");
}

#[test]
fn total_absorber_is_black() {
    let col = body_color(|_| 1000.0, 5.0, Illuminant::D65);
    assert!(col.lab[0] < 0.1);
    assert_eq!(col.srgb, [0, 0, 0]);
}

#[test]
fn planckian_illuminant_runs() {
    let col = body_color(|_| 0.0, 5.0, Illuminant::Planckian(3200.0));
    assert!((col.lab[0] - 100.0).abs() < 0.1);
}

#[test]
fn lch_lab_round_trip_and_hue_range() {
    for lab in [[50.0, 20.0, -30.0], [70.0, -40.0, 10.0], [30.0, 0.0, 0.0]] {
        let back = lch_to_lab(lab_to_lch(lab));
        for k in 0..3 {
            assert!((back[k] - lab[k]).abs() < 1e-9, "{lab:?} -> {back:?}");
        }
    }
    let lch = lab_to_lch([50.0, 0.0, -10.0]);
    assert!((lch[2] - 270.0).abs() < 1e-9 && (lch[1] - 10.0).abs() < 1e-9);
    assert_eq!(lab_to_lch([50.0, 0.0, 0.0])[2], 0.0);
}

#[test]
fn swatches_darken_with_path_and_clear_is_white() {
    let s = body_color_swatches(&[0.0, 0.0, 0.0, 0.0, 0.1, 0.3, 0.2], &[3.0, 5.0, 10.0]);
    assert_eq!(s.len(), 3);
    let lum = |c: &[f32; 3]| c[0] + c[1] + c[2];
    assert!(lum(&s[0]) > lum(&s[1]) && lum(&s[1]) > lum(&s[2]));
    assert_eq!(
        body_color_swatches(&[0.0; 7], &[5.0]),
        vec![[1.0, 1.0, 1.0]]
    );
}

#[test]
fn srgb_to_lab_pure_white() {
    let lab = srgb_to_lab([1.0, 1.0, 1.0]);
    assert!((lab[0] - 100.0).abs() < 0.1);
    assert!(lab[1].abs() < 0.5);
    assert!(lab[2].abs() < 0.5);
}
