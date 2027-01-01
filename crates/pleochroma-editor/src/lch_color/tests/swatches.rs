//! Direction swatches and on-demand conversion of the stone's color.

use super::*;

#[test]
fn the_legacy_triple_comes_from_the_stones_own_swatch() {
    let solve = solved(12.0);
    let at_stone = *solve.swatches.last().expect("the stone's own swatch");
    let nearest = |rgb: [f32; 3]| {
        pleochroma_cut_core::material::color::nearest_legacy_rgb(srgb_to_lab(rgb.map(f64::from)))
    };
    let expected = nearest(at_stone);
    assert_ne!(
        nearest(solve.swatches[1]),
        expected,
        "the 5 mm color differs"
    );
    assert_eq!(solve.legacy_triple(), expected);
    let stored = recoloured_with_solve(&MaterialSelection::none(), &solve).expect("an edit");
    assert_eq!(stored.body_color_override, Some(expected));
}

/// A swatch shows the stone its caption names: the 5 mm stone is the open stone when that is
/// 5 mm wide.
#[test]
fn the_fixed_swatches_are_stones_of_the_captioned_width() {
    let path = face_up_path_mm(Some(5.0));
    let solve = solved(path);
    let solution = solve_body_color(
        &BodyColorTarget {
            lch: BLUE,
            path_mm: path,
        },
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    let paths = [3.0, 5.0, 10.0].map(|width| face_up_path_mm(Some(width)));
    assert_eq!(solve.swatches[1], solve.swatches[3]);
    assert_eq!(
        solve.swatches[..3],
        body_color_swatches(&solution.amplitudes_per_mm, &paths)[..]
    );
    assert_eq!(
        swatch_labels(5.0),
        ["3 mm", "5 mm", "10 mm", "This stone 5.0 mm"]
    );
}

#[test]
fn only_a_legacy_consumer_searches_for_a_triple() {
    LEGACY_SEARCHES.set(0);
    let solves = solve_axes(&[BLUE, GREEN], &[], 7.5, &AtomicBool::new(false)).expect("solved");
    assert_eq!(solves.len(), 2);
    assert_ne!(solves[0].swatches, solves[1].swatches);
    assert_eq!(LEGACY_SEARCHES.get(), 0);

    let stored = recoloured_with_solve(&MaterialSelection::none(), &solves[0]).expect("an edit");
    assert!(stored.body_color_override.is_some());
    assert_eq!(LEGACY_SEARCHES.get(), 1);
}

#[test]
fn the_direction_swatches_lead_with_the_face_up_color() {
    let tensor = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(450.0, 3000.0, 0.8)],
        vec![AbsorptionBand::energy(620.0, 3000.0, 0.5)],
    );
    let biaxial = AbsorptionTensor::biaxial(
        tensor.o_ray.clone(),
        vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
        tensor.e_ray.clone(),
    );
    let rgb = |color: &BodyColor| color.srgb.map(|byte| f32::from(byte) / 255.0);
    for (absorption, count) in [(&tensor, 3), (&biaxial, 4)] {
        let colors = body_colors(absorption, 5.0, Illuminant::D65);
        let mut expected = vec![rgb(&colors.unpolarised), rgb(&colors.o_ray)];
        if count == 4 {
            expected.push(rgb(colors.beta_ray.as_ref().expect("the middle ray")));
        }
        expected.push(rgb(&colors.e_ray));
        for (i, color) in expected.iter().enumerate() {
            assert!(
                !expected[..i].contains(color),
                "distinct colors: {expected:?}"
            );
        }
        let swatches = direction_swatches(absorption, 5.0);
        assert_eq!(swatches.len(), count);
        assert_eq!(swatches, expected);
    }
    assert_eq!(
        direction_swatches(&AbsorptionTensor::isotropic(Vec::new()), 5.0).len(),
        3,
        "the colorless tensor also gives face-up, o and e"
    );
}
