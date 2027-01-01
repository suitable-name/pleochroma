//! The legend of an exported picture and the facet names of the hover read-out.

use super::super::{
    legend::{check_legend_fits, draw_legend, legend_entries, legend_minimum_size},
    text::{design_facet_labels, facet_labels},
};
use pleochroma::{
    color::ColorSpace, geometry::meet_solver::MeetConstraint,
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_cut_core::{
    design::{ConstraintTier, Design},
    templates::TEMPLATES,
};

/// The picture: a quiet blue, 320 x 200, so `em` is 10, the padding 5 and a row 15.
const SIZE: [u32; 2] = [320, 200];
const BEAUTY: [u8; 4] = [10, 20, 90, 255];

fn style(layers: [bool; 4], scintillation: bool, map_mode: bool) -> OpticalPresentation {
    OpticalPresentation {
        layers,
        opacity: 0.45,
        map_mode,
        high_contrast: false,
        scintillation,
    }
}

fn drawn(style: OpticalPresentation) -> Vec<u8> {
    let mut picture = BEAUTY.repeat(320 * 200);
    draw_legend(&mut picture, SIZE, style, ColorSpace::Srgb, true).expect("the legend draws");
    picture
}

fn at(picture: &[u8], x: usize, y: usize) -> [u8; 4] {
    let at = (y * 320 + x) * 4;
    [
        picture[at],
        picture[at + 1],
        picture[at + 2],
        picture[at + 3],
    ]
}

/// Windowing and brilliance give a title row and two swatches, in
/// the overlay's colors, in the bottom left corner. Fails when no legend is drawn (the corner
/// stays the picture's blue), or when a swatch is not the color of its layer.
#[test]
fn the_legend_stands_in_the_bottom_left_corner_with_the_chosen_layers() {
    let chosen = style([true, false, true, false], false, false);
    let names: Vec<&str> = legend_entries(chosen, true)
        .iter()
        .map(|entry| entry.label)
        .collect();
    assert_eq!(names, ["Windowing (/)", "Brilliance (Dots)"]);
    let picture = drawn(chosen);
    // Three rows of 15 and two paddings: 55 high, 5 above the bottom, so its top is at 140.
    // Swatch of row i: x 10..20, y 140 + 5 + 15 i + 2.
    assert_eq!(at(&picture, 15, 167), [0, 166, 255, 255]);
    assert_eq!(at(&picture, 15, 182), [51, 217, 115, 255]);
    // The panel's background, and the picture outside it.
    assert_eq!(at(&picture, 6, 141), [24, 24, 28, 255]);
    assert_eq!(at(&picture, 300, 10), BEAUTY);
    assert_eq!(at(&picture, 2, 197), BEAUTY);
    // The names are written: light pixels beside the first swatch.
    let light = (25..90)
        .flat_map(|x| (160..175).map(move |y| (x, y)))
        .filter(|&(x, y)| at(&picture, x, y)[0] > 180)
        .count();
    assert!(light > 10, "{light} light pixels in the first name");
}

/// Another choice of layers is another legend, and the Diagnostic Map names its
/// neutral stone. Fails when the legend does not follow the style.
#[test]
fn the_legend_follows_the_chosen_layers_and_the_map_mode() {
    let fire = style([false, false, false, true], true, true);
    let entries = legend_entries(fire, true);
    let colors: Vec<[u8; 3]> = entries.iter().map(|entry| entry.rgb).collect();
    assert_eq!(colors, [[255, 242, 13], [217, 204, 255], [46, 46, 46]]);
    assert_ne!(
        drawn(fire),
        drawn(style([true, false, false, false], false, false))
    );
    let mut short = vec![0; 16];
    assert!(draw_legend(&mut short, SIZE, fire, ColorSpace::Srgb, true).is_err());
}

/// The Brilliance row of a picture without energies says that it is not available; the
/// other rows stay.
///
/// Fails when the legend names a layer that was not drawn as if it were.
#[test]
fn the_legend_says_when_the_brilliance_layer_is_not_available() {
    let chosen = style([true, false, true, false], false, false);
    let names = |energy_computed| -> Vec<&str> {
        legend_entries(chosen, energy_computed)
            .iter()
            .map(|entry| entry.label)
            .collect()
    };
    assert_eq!(
        names(false),
        ["Windowing (/)", "Brilliance (Not Available)"]
    );
    assert_eq!(names(true), ["Windowing (/)", "Brilliance (Dots)"]);
}

/// A picture of exactly the measured size gets the whole legend; one pixel less in either
/// direction is refused and keeps its pixels.
///
/// Fails when the legend is cut to the picture and reported as drawn.
#[test]
fn a_legend_that_does_not_fit_is_refused_without_touching_the_picture() {
    let chosen = OpticalPresentation {
        layers: [true; 4],
        opacity: 0.45,
        map_mode: true,
        high_contrast: false,
        scintillation: true,
    };
    // Below 440 pixels on the shorter side the text size stays 10.
    let [width, height] = legend_minimum_size([200, 200], chosen).expect("the font opens");
    assert!(width > 5 && height > 32, "{width} x {height}");
    let draw = |size: [u32; 2], energy_computed| {
        let mut picture = BEAUTY.repeat((size[0] * size[1]) as usize);
        let drawn = draw_legend(
            &mut picture,
            size,
            chosen,
            ColorSpace::Srgb,
            energy_computed,
        );
        let untouched = picture == BEAUTY.repeat((size[0] * size[1]) as usize);
        (drawn, untouched)
    };

    assert_eq!(check_legend_fits([width, height], chosen), Ok(()));
    for energy_computed in [true, false] {
        let (drawn, untouched) = draw([width, height], energy_computed);
        assert_eq!(drawn, Ok(()));
        assert!(!untouched, "the legend is drawn");
    }
    for size in [
        [width - 1, height],
        [width, height - 1],
        [1, height],
        [5, height],
        [width, 32],
        [4096, 32],
        [5, 4096],
    ] {
        let refused = check_legend_fits(size, chosen).expect_err("too small");
        assert!(refused.contains("too small"), "{refused}");
        let (drawn, untouched) = draw(size, true);
        assert!(drawn.is_err(), "{size:?}");
        assert!(untouched, "{size:?} keeps its pixels");
    }
    // The lower edge of the panel's last swatch and its right edge are inside the picture:
    // eight rows of 15 and two paddings above a margin of 5, swatches from x 10 to 20.
    let mut picture = BEAUTY.repeat((width * height) as usize);
    draw_legend(&mut picture, [width, height], chosen, ColorSpace::Srgb, true).expect("it fits");
    let pixel = |x: u32, y: u32| {
        let from = ((y * width + x) * 4) as usize;
        picture[from..from + 4].to_vec()
    };
    assert_eq!(height, 7 * 15 + 2 * 5 + 5);
    assert_eq!(pixel(10, 5 + 6 * 15 + 2), [46, 46, 46, 255]);
    assert_eq!(pixel(19, 5 + 6 * 15 + 11), [46, 46, 46, 255]);
    assert_eq!(pixel(width - 1, 0), [24, 24, 28, 255]);
    assert_eq!(pixel(0, height - 1), BEAUTY);
}

/// The hover's names are the design's on-facet labels by plane id,
/// the ones the diagrams print on the stone, and a surface past the planes is a concave tool by
/// its ordinal. Fails when the labels do not cover the planes or name a tool surface as a facet.
#[test]
fn the_hover_names_come_from_the_design_and_tools_by_ordinal() {
    let spec = &TEMPLATES[0];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let empty = Design::try_fresh_from_spec(fresh).expect("the template's schedule is valid");
    let table = ConstraintTier {
        angle_deg: 0.0,
        name: "Top".to_owned(),
        indices: Vec::new(),
        constraint: MeetConstraint::ScaleReference(0.3),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let design = Design::new(empty.preform, empty.meta, vec![table]);
    let masts = design.solve().expect("a scale reference solves");
    let labels = design_facet_labels(&design, &masts).expect("the masts fit");
    // A facet is labelled by its tier's code, not its name: the one 0 degree tier is `T`.
    let table_plane = labels
        .iter()
        .position(|label| label == "T")
        .expect("the table's plane carries the table's code");
    let planes = labels.len();
    assert_eq!(facet_labels(Some(&labels), planes, table_plane), "T");
    assert_eq!(
        facet_labels(Some(&labels), planes, planes),
        "Concave Tool Surface 1 (Tier Label Unavailable)"
    );
    assert_eq!(design_facet_labels(&design, &[]), None);
}
