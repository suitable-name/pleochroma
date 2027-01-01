use super::{fixtures::sample_fit, *};
use pleochroma::color::led::LedKind;

#[test]
fn a_click_centers_the_point_under_the_pointer() {
    // The 4:3 picture is drawn 266.67 wide from x = 66.67 in the pane.
    let pane = [400.0, 200.0];
    let picture = Some([32.0, 24.0]);
    for (old, zoom, click, expected) in [
        ([0.5, 0.5], 1, [100.0, 50.0], [0.125, 0.25]),
        ([0.125, 0.25], 1, [200.0, 100.0], [0.5, 0.5]),
        ([0.5, 0.5], 2, [200.0, 100.0], [0.5, 0.5]),
        ([0.5, 0.5], 2, [100.0, 50.0], [0.3125, 0.375]),
        ([0.1, 0.9], 2, [200.0, 100.0], [0.25, 0.75]),
        ([0.5, 0.5], 0, [100.0, 50.0], [0.125, 0.25]),
    ] {
        let new = centre_after_click(old, zoom, click, pane, picture)
            .unwrap_or_else(|| panic!("{old:?} zoom {zoom} {click:?} is on the picture"));
        assert!(
            new.iter().zip(expected).all(|(n, e)| (n - e).abs() < 1e-6),
            "{old:?} zoom {zoom} {click:?}: {new:?}"
        );
    }
    // On the padding, with the arguments swapped, and outside the pane.
    for click in [[10.0, 100.0], [50.0, 100.0], [900.0, 900.0]] {
        assert_eq!(
            centre_after_click([0.5, 0.5], 1, click, pane, picture),
            None,
            "{click:?}"
        );
    }
    assert_eq!(
        centre_after_click([0.5, 0.5], 1, [100.0, 50.0], [0.0, 0.0], picture),
        None
    );
    assert_eq!(
        centre_after_click([0.5, 0.5], 1, [100.0, 50.0], pane, None),
        None
    );
}

#[test]
fn lab_and_srgb_agree() {
    for srgb in [
        [0.8, 0.2, 0.1],
        [0.1, 0.5, 0.9],
        [0.5, 0.5, 0.5],
        [0.0, 0.0, 0.0],
    ] {
        let lab = srgb_to_lab(srgb);
        let bytes = lab_to_srgb8(lab);
        for c in 0..3 {
            let want = pleochroma::cast::f64_to_i32((srgb[c] * 255.0_f64).round());
            assert!(
                (i32::from(bytes[c]) - want).abs() <= 1,
                "{srgb:?} {bytes:?}"
            );
        }
    }
    // Out of gamut is clipped, not wrapped.
    let vivid = lab_to_srgb8([50.0, 120.0, 100.0]);
    assert_eq!(vivid[0], 255);
}

#[test]
fn equal_colours_differ_by_zero_and_the_gain_matters() {
    let a = [0.4_f32, 0.3, 0.2];
    assert!(delta_e_pixel_in(a, None, a, None) < 1e-4);
    assert!(delta_e_pixel_in(a, None, [0.2, 0.3, 0.4], None) > 5.0);
    let observed = vec![a; 4];
    let predicted = vec![[0.2_f32, 0.15, 0.1]; 4];
    let valid = vec![true; 4];
    let (off, _, off_stats) = delta_e_map_in(&observed, None, &predicted, None, &valid, 1.0);
    let (on, _, on_stats) = delta_e_map_in(&observed, None, &predicted, None, &valid, 2.0);
    assert!(off[0] > 5.0);
    assert!(on[0] < 1e-3);
    assert!(on_stats.mean < off_stats.mean);
}

#[test]
fn the_map_skips_invalid_and_non_finite_pixels() {
    let observed = vec![[0.5_f32; 3], [0.5; 3], [f32::NAN, 0.5, 0.5]];
    let predicted = vec![[0.4_f32; 3]; 3];
    let valid = [true, false, true];
    let (delta, used, s) = delta_e_map_in(&observed, None, &predicted, None, &valid, 1.0);
    assert_eq!(used, vec![true, false, false]);
    assert!(delta[0] > 0.0);
    assert_eq!(delta[1], 0.0);
    assert_eq!(s.count, 1);
}

#[test]
fn statistics_of_a_known_list() {
    let s = stats(vec![4.0, 1.0, 2.0, 3.0, 10.0]);
    assert_eq!(s.count, 5);
    assert!((s.mean - 4.0).abs() < 1e-6);
    assert_eq!(s.median, 3.0);
    assert_eq!(s.max, 10.0);
    assert_eq!(stats(Vec::new()), DeltaStats::default());
    assert!(stats_text(&s).contains("median 3.0"));
    assert!(stats_text(&DeltaStats::default()).contains("Nothing"));
}

/// In a 400x200 pane holding a square picture x=100 is the left edge of the picture (fraction 0,
/// not 0.25) and the gutter before it is no click.
#[test]
fn a_click_is_mapped_into_the_contained_picture_and_padding_is_rejected() {
    let pane = [400.0, 200.0];
    let square = [50.0, 50.0];
    assert_eq!(
        contained_fraction([100.0, 0.0], pane, square),
        Some([0.0, 0.0])
    );
    assert_eq!(
        contained_fraction([200.0, 100.0], pane, square),
        Some([0.5, 0.5])
    );
    assert_eq!(
        contained_fraction([300.0, 200.0], pane, square),
        Some([1.0, 1.0])
    );
    assert_eq!(contained_fraction([99.0, 100.0], pane, square), None);
    assert_eq!(contained_fraction([301.0, 100.0], pane, square), None);
    assert_eq!(contained_fraction([10.0, 10.0], pane, [0.0, 0.0]), None);
}

#[test]
fn a_click_on_a_pane_is_read_in_pixels_of_the_pane() {
    assert_eq!(
        contained_fraction([50.0, 20.0], [100.0, 40.0], [200.0, 80.0]),
        Some([0.5, 0.5])
    );
    assert_eq!(
        contained_fraction([0.0, 0.0], [100.0, 40.0], [200.0, 80.0]),
        Some([0.0, 0.0])
    );
}

/// The median of an even count averages the middle pair.
#[test]
fn the_median_of_an_even_count_is_the_mean_of_the_middle_pair() {
    let s = stats(vec![4.0, 1.0, 2.0, 3.0]);
    assert_eq!(s.median, 2.5);
    assert_eq!(stats(vec![1.0, 9.0]).median, 5.0);
}

/// The same stone color seen by two cameras with different matrices compares equal in the common
/// space, while reading both as sRGB shows a false difference.
#[test]
fn mixed_cameras_compare_equal_in_the_common_space() {
    let camera_a = [
        [0.6_f32, 0.3, 0.1, 0.0],
        [0.2, 0.7, 0.1, 0.0],
        [0.0, 0.1, 0.9, 0.0],
    ];
    let camera_b = [
        [0.5_f32, 0.4, 0.1, 0.0],
        [0.3, 0.5, 0.2, 0.0],
        [0.05, 0.05, 1.0, 0.0],
    ];
    let space_a = CameraSpace::from_camera_to_xyz(&camera_a).unwrap();
    let space_b = CameraSpace::from_camera_to_xyz(&camera_b).unwrap();
    // A camera-A value and the camera-B value that map to the same linear sRGB color.
    let value_a = [0.4_f32, 0.3, 0.2];
    let target = space_a.to_linear_srgb(value_a);
    // Solve b * x = target by Cramer's rule on the 3x3.
    let matrix = space_b.0;
    let det = |grid: [[f32; 3]; 3]| {
        let minor = |a: f32, b: f32, c: f32, d: f32| a.mul_add(b, -(c * d));
        let m0 = minor(grid[1][1], grid[2][2], grid[1][2], grid[2][1]);
        let m1 = minor(grid[1][0], grid[2][2], grid[1][2], grid[2][0]);
        let m2 = minor(grid[1][0], grid[2][1], grid[1][1], grid[2][0]);
        grid[0][2].mul_add(m2, grid[0][0].mul_add(m0, -(grid[0][1] * m1)))
    };
    let determinant = det(matrix);
    let solution: [f32; 3] = std::array::from_fn(|column| {
        let mut replaced = matrix;
        for row in 0..3 {
            replaced[row][column] = target[row];
        }
        det(replaced) / determinant
    });
    let common = delta_e_pixel_in(value_a, Some(&space_a), solution, Some(&space_b));
    assert!(common < 0.05, "common space difference {common}");
    assert!(
        delta_e_pixel_in(value_a, None, solution, None) > 1.0,
        "as sRGB they differ"
    );
    // The white backlight is white in every camera.
    let white = delta_e_pixel_in([1.0; 3], Some(&space_a), [1.0; 3], Some(&space_b));
    assert!(white < 0.05);
}

#[test]
fn the_lovo_table_flags_large_misses() {
    let fit = sample_fit();
    let names = vec!["+X upper".to_owned()];
    let rows = lovo_rows(fit.lovo.as_ref().unwrap(), &names);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].text.starts_with("+X upper:"));
    assert!(!rows[0].warn);
    assert!(rows[1].text.starts_with("View 2:"));
    assert!(rows[1].warn);
    assert!(rows[2].text.contains("Median 2.9"));
}

#[test]
fn a_view_without_a_name_is_called_by_its_number() {
    let names = vec!["A".to_owned()];
    assert_eq!(view_name(&names, 0), "A");
    assert_eq!(view_name(&names, 1), "View 2");
    assert_eq!(view_name(&[], 0), "View 1");
}

#[test]
fn the_model_table_names_the_choice() {
    let rows = model_rows(&sample_fit().comparison);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].text.starts_with("Smooth Spectrum Model (B)"));
    assert!(rows[1].text.contains("the only model fitted"));
}

#[test]
fn chips_are_sorted_and_labelled() {
    let chips = chip_rows(&sample_fit());
    let labels: Vec<_> = chips.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Base Zone, 7 mm, A",
            "Base Zone, 7 mm, D65",
            "Zone 1, 7 mm, D65",
            "Zone 1, 12 mm, A",
        ]
    );
    assert!(chips[0].text.contains("1.8 dE"));
    assert_ne!(chips[0].srgb, [0, 0, 0]);
}

#[test]
fn warnings_and_the_zoned_prompt() {
    let fit = sample_fit();
    let rows = warning_rows(&fit);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].warn);
    assert!(rows[1].text.contains("limits"));
    assert!(zoned_prompt(&fit).unwrap().starts_with("This looks zoned."));
    let mut calm = fit;
    calm.suggest_zoning = false;
    assert_eq!(zoned_prompt(&calm), None);
}

#[test]
fn every_light_has_a_plain_name_or_no_chip() {
    for (light, name) in [
        (Illuminant::D65, Some("D65")),
        (Illuminant::Planckian(2856.0), Some("A")),
        (Illuminant::Planckian(2856.9), Some("A")),
        (Illuminant::Planckian(4000.0), Some("4000 K")),
        (Illuminant::Led(LedKind::B3), Some("LED-B3")),
        (Illuminant::UvLongWave365, None),
        (Illuminant::UvShortWave254, None),
    ] {
        assert_eq!(illuminant_name(light).as_deref(), name, "{light:?}");
    }

    let mut fit = sample_fit();
    let mut unlit = fit.fits[0].predictions[0].clone();
    unlit.illuminant = Illuminant::UvLongWave365;
    fit.fits[0].predictions.push(unlit);
    assert_eq!(chip_rows(&fit), chip_rows(&sample_fit()));

    assert_eq!(zone_name(0), "Base Zone");
    assert_eq!(zone_name(2), "Zone 2");
}

#[test]
fn a_width_is_printed_as_the_fit_used_it() {
    for (mm, text) in [
        (7.0, "7 mm"),
        (6.5, "6.5 mm"),
        (7.4, "7.4 mm"),
        (12.5, "12.5 mm"),
        (7.000_01, "7.00001 mm"),
        (6.123_456, "6.123456 mm"),
    ] {
        assert_eq!(fit_width_text(mm), text);
    }
}

/// The heading of the sample fit after `change`.
fn changed(change: impl FnOnce(&mut ColourFit)) -> String {
    let mut fit = sample_fit();
    change(&mut fit);
    predicted_heading(&fit)
}

#[test]
fn the_heading_names_every_width_once() {
    assert_eq!(
        changed(|_| {}),
        "Predicted Colors (Reference 7 mm and 12 mm)"
    );
    assert_eq!(
        changed(|fit| {
            fit.fits[0].predictions.remove(0);
        }),
        "Predicted Colors (Reference 7 mm)"
    );
    assert_eq!(
        changed(|fit| fit.fits[0].predictions[0].size_mm = 6.5),
        "Predicted Colors (Reference 7 mm and 6.5 mm)"
    );
    assert_eq!(
        changed(|fit| fit.fits[0].predictions[0].size_mm = 7.000_01),
        "Predicted Colors (Reference 7 mm and 7.00001 mm)"
    );
    assert_eq!(
        changed(|fit| fit.fits[0].predictions.clear()),
        "Predicted Colors (Reference 7 mm)"
    );
    assert_eq!(
        changed(|fit| {
            fit.fits[0].predictions[0].size_mm = 6.5;
            let mut other = fit.fits[0].predictions[0].clone();
            other.size_mm = 12.0;
            fit.fits[0].predictions.push(other);
        }),
        "Predicted Colors (Reference 7 mm and 6.5 mm and 12 mm)"
    );
}

#[test]
fn two_close_widths_have_two_names() {
    for (size, last) in [
        (7.4, "Zone 1, 7.4 mm, D65"),
        (7.000_01, "Zone 1, 7.00001 mm, D65"),
    ] {
        let mut fit = sample_fit();
        fit.fits[0].predictions[0].size_mm = size;
        fit.fits[0].predictions[0].illuminant = Illuminant::D65;
        let labels: Vec<String> = chip_rows(&fit).into_iter().map(|chip| chip.label).collect();
        assert_eq!(
            labels,
            [
                "Base Zone, 7 mm, A",
                "Base Zone, 7 mm, D65",
                "Zone 1, 7 mm, D65",
                last,
            ]
        );
    }
}
