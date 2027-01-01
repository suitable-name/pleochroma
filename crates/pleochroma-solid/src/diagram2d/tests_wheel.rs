//! The index wheel: tooth hit areas, the guides' index offset, the tooth
//! numbers, and the radials.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind,
    layout::{PanelLayout, index_azimuth, tooth_number, wheel_direction},
    legend::{draw_index_wheel, is_major_tick, tick_midpoint, tick_stride, wheel_numbers},
    render_diagram,
};
use crate::{stroke::round_to_i32, text::Typesetter};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

/// The closed box of the wheel tests: facet 2 is the crown (`+Y`).
fn box_mesh() -> SolidMesh {
    match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    }
}

fn config(width: u32, height: u32, gear_teeth: u32) -> DiagramConfig {
    DiagramConfig {
        width,
        height,
        gear_teeth,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    }
}

fn pixel(x: i32, y: i32) -> (u32, u32) {
    (
        u32::try_from(x).expect("an x inside the frame"),
        u32::try_from(y).expect("a y inside the frame"),
    )
}

/// The color of pixel `(x, y)` of `frame`.
fn color_at(frame: &DiagramFrame, x: i32, y: i32) -> [u8; 3] {
    let (x, y) = pixel(x, y);
    let o = (y as usize * frame.width() as usize + x as usize) * 4;
    [frame.color()[o], frame.color()[o + 1], frame.color()[o + 2]]
}

/// Whether the 3x3 pixels around `(x, y)` hold `rgb`.
fn near_color(frame: &DiagramFrame, x: i32, y: i32, rgb: [u8; 3]) -> bool {
    (-1..=1).any(|dy| (-1..=1).any(|dx| color_at(frame, x + dx, y + dy) == rgb))
}

/// Every tick's midpoint reads its own tooth: a later tooth must not
/// overwrite an earlier one wherever the 9 x 9 boxes overlap (pitch 4.7 px at 600 px).
#[test]
fn every_ticks_midpoint_reads_its_own_tooth() {
    for gear in [64, 96, 120] {
        for width in [300, 600, 1200] {
            let frame = render_diagram(
                &box_mesh(),
                &config(width, 400, gear),
                &DiagramStyle::default(),
            );
            for panel in frame
                .layout
                .panels
                .iter()
                .filter(|panel| panel.kind != PanelKind::Profile)
            {
                for tooth in 0..gear {
                    let (x, y) = tick_midpoint(panel, gear, 0.0, tooth);
                    let (px, py) = pixel(x, y);
                    assert_eq!(
                        frame.tooth_at(px, py),
                        Some(tooth),
                        "gear {gear}, width {width}, {:?}, tooth {tooth}",
                        panel.kind
                    );
                }
            }
        }
    }
}

/// The printed wheel and the raster wheel are one wheel. Every tooth's tick lies at the
/// same place (the printed tick's midpoint is the raster tick's hit-box centre, to the pixel it
/// is rounded to) and the numbers sit on the same long ticks, for 64, 96 and 120 teeth.
#[test]
fn the_printed_wheel_and_the_raster_wheel_tick_and_number_the_same_teeth() {
    use super::{
        layout::compute_single_panel_layout,
        legend::{is_major_tick, tick_stride},
        tests::text_metrics,
        vector::{LineWeight, PrintSettings, render_vector_views},
    };
    use std::collections::BTreeSet;

    let mesh = box_mesh();
    for gear in [64_u32, 96, 120] {
        let views = render_vector_views(
            &mesh,
            &config(600, 400, gear),
            &DiagramStyle::default(),
            &PrintSettings::new(1.0),
        )
        .expect("the box draws");
        let crown = &views[0];
        let layout = compute_single_panel_layout(&mesh, 600, 400, PanelKind::Crown, text_metrics());
        let ticks: Vec<_> = crown
            .lines
            .iter()
            .filter(|line| line.weight == LineWeight::Tick)
            .collect();
        assert_eq!(ticks.len(), gear as usize, "gear {gear}: a tick per tooth");
        for (tooth, line) in (0..gear).zip(&ticks) {
            let (raster_x, raster_y) = tick_midpoint(&layout, gear, 0.0, tooth);
            let printed_x = line.from.0.midpoint(line.to.0);
            let printed_y = line.from.1.midpoint(line.to.1);
            assert!(
                (printed_x - raster_x as f32).abs() <= 0.51
                    && (printed_y - raster_y as f32).abs() <= 0.51,
                "gear {gear}, tooth {tooth}: printed ({printed_x}, {printed_y}) vs raster \
                 ({raster_x}, {raster_y})"
            );
        }

        // Only long ticks carry a number, on both wheels; tooth 0 always does.
        let stride = tick_stride(gear);
        let long: BTreeSet<String> = (0..gear)
            .step_by(stride as usize)
            .filter(|&tooth| is_major_tick(tooth, stride, gear))
            .map(|tooth| tooth_number(tooth, gear).to_string())
            .collect();
        let printed: BTreeSet<String> = crown
            .labels
            .iter()
            .map(|label| label.text.clone())
            .collect();
        let raster: BTreeSet<String> = wheel_numbers(
            &layout,
            gear,
            0.0,
            (1.0, &mut Typesetter::new().expect("the fonts open")),
        )
        .into_iter()
        .map(|number| number.text)
        .collect();
        // The default style carries no facet labels, so every printed label is a tooth number.
        // Both wheels number exactly the same teeth, and at this size every long tick keeps its
        // number (no two number boxes meet), so both equal the long ticks.
        assert_eq!(
            printed, raster,
            "gear {gear}: the two wheels number different teeth"
        );
        assert_eq!(printed, long, "gear {gear}: numbers are not the long ticks");
        assert!(
            printed.contains(&gear.to_string()),
            "gear {gear}: tooth 0 is unnumbered"
        );
    }
}

/// A pixel between two ticks reads the nearer one.
#[test]
fn a_pixel_between_two_ticks_reads_the_nearer_one() {
    let frame = render_diagram(&box_mesh(), &config(600, 400, 96), &DiagramStyle::default());
    let panel = frame.layout.panel(PanelKind::Crown).expect("crown");
    let (first, second) = (
        tick_midpoint(panel, 96, 0.0, 10),
        tick_midpoint(panel, 96, 0.0, 11),
    );
    let squared = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
    let mut checked = 0;
    for step in 0..=8 {
        let t = step as f32 / 8.0;
        let probe = (
            round_to_i32(((second.0 - first.0) as f32).mul_add(t, first.0 as f32)),
            round_to_i32(((second.1 - first.1) as f32).mul_add(t, first.1 as f32)),
        );
        let (near_first, near_second) = (squared(probe, first), squared(probe, second));
        if near_first == near_second {
            continue;
        }
        let expected = if near_first < near_second { 10 } else { 11 };
        let (px, py) = pixel(probe.0, probe.1);
        assert_eq!(frame.tooth_at(px, py), Some(expected), "probe {probe:?}");
        checked += 1;
    }
    assert!(checked >= 6, "most probes are not ties, got {checked}");
}

/// Tooth 0 answers on both sides of its tick, not in one column only.
#[test]
fn tooth_0_answers_on_both_sides_of_its_tick() {
    let frame = render_diagram(&box_mesh(), &config(600, 400, 96), &DiagramStyle::default());
    let panel = frame.layout.panel(PanelKind::Crown).expect("crown");
    let (x, y) = tick_midpoint(panel, 96, 0.0, 0);
    for dx in [-1, 0, 1] {
        let (px, py) = pixel(x + dx, y);
        assert_eq!(frame.tooth_at(px, py), Some(0), "dx {dx}");
    }
}

/// No hit tag lies outside the clip of the panel that drew it. A narrow clip in a wider
/// frame: neither the hit boxes nor the numbers may spill into the next column.
#[test]
fn no_hit_tag_lies_outside_its_panels_clip() {
    let style = DiagramStyle::default();
    let mut frame = DiagramFrame::blank(64, 64, style.background);
    let layout = PanelLayout {
        kind: PanelKind::Crown,
        center_x: 30.0,
        center_y: 32.0,
        scale: 1.0,
        wheel_radius_px: 26.0,
        clip: (0, 0, 40, 63),
        caption: (0, 0, 40, 0),
    };
    draw_index_wheel(
        &mut frame,
        &layout,
        96,
        0.0,
        style.wheel_color,
        (1.0, &mut Typesetter::new().expect("the fonts open")),
    );
    let mut inside = 0;
    for y in 0..64u32 {
        for x in 0..64u32 {
            if frame.tooth_at(x, y).is_some() {
                assert!(x <= 40, "a tooth tag at x = {x} is outside the clip");
                inside += 1;
            }
        }
    }
    assert!(inside > 0, "the wheel still tags its hit areas");
}

/// The numbers of the numbered teeth are part of the hit area.
#[test]
fn a_pixel_on_a_tooth_number_reads_that_tooth() {
    let frame = render_diagram(&box_mesh(), &config(600, 400, 96), &DiagramStyle::default());
    for panel in frame
        .layout
        .panels
        .iter()
        .filter(|panel| panel.kind != PanelKind::Profile)
    {
        let numbers = wheel_numbers(
            panel,
            96,
            0.0,
            (1.0, &mut Typesetter::new().expect("the fonts open")),
        );
        assert_ne!(numbers.len(), 0, "the wheel is numbered");
        for number in numbers {
            let area = number.area();
            let (x, y) = (round_to_i32(area.centre.0), round_to_i32(area.centre.1));
            let (px, py) = pixel(x, y);
            assert_eq!(
                frame.tooth_at(px, py),
                Some(number.tooth),
                "{:?}, number {}",
                panel.kind,
                number.text
            );
        }
    }
}

/// Tooth 0 is written as the tooth count; on gear 96 `96`, not `0`.
#[test]
fn tooth_zero_is_spelled_as_the_tooth_count() {
    assert_eq!(tooth_number(0, 96), 96);
    assert_eq!(tooth_number(5, 96), 5);
    let frame = render_diagram(&box_mesh(), &config(600, 400, 96), &DiagramStyle::default());
    let panel = frame.layout.panel(PanelKind::Crown).expect("crown");
    let numbers = wheel_numbers(
        panel,
        96,
        0.0,
        (1.0, &mut Typesetter::new().expect("the fonts open")),
    );
    assert_eq!(numbers[0].tooth, 0);
    assert_eq!(numbers[0].text, "96");
    assert!(numbers.iter().all(|number| number.text != "0"));
}

/// The major-tick rhythm of a gear that is not a multiple of it puts the last number
/// beside the first (gear 65: `64` next to tooth 0). The rule is decided on the text boxes:
/// the number of tooth 0 is always printed and no two number boxes overlap.
#[test]
fn tooth_numbers_never_overlap_and_tooth_zero_is_always_present() {
    for gear in [65, 77, 120] {
        for (width, height) in [(300, 400), (900, 856)] {
            let scale = if height >= 400 { 2.0 } else { 1.0 };
            let style = DiagramStyle {
                display_scale: scale,
                ..DiagramStyle::default()
            };
            let frame = render_diagram(&box_mesh(), &config(width, height, gear), &style);
            for panel in frame
                .layout
                .panels
                .iter()
                .filter(|panel| panel.kind != PanelKind::Profile)
            {
                let numbers = wheel_numbers(
                    panel,
                    gear,
                    0.0,
                    (scale, &mut Typesetter::new().expect("the fonts open")),
                );
                assert_eq!(
                    numbers.first().map(|number| number.text.clone()),
                    Some(gear.to_string()),
                    "gear {gear}, {width}x{height}: the number of tooth 0 is present"
                );
                for (i, a) in numbers.iter().enumerate() {
                    for b in &numbers[i + 1..] {
                        assert!(
                            !a.area().overlaps(b.area()),
                            "gear {gear}, {width}x{height}, {:?}: {} overlaps {}",
                            panel.kind,
                            a.text,
                            b.text
                        );
                    }
                }
            }
        }
    }
    // Gear 65 at 300 px: tooth 64 would sit on tooth 0's number, so it is left out.
    let frame = render_diagram(&box_mesh(), &config(300, 400, 65), &DiagramStyle::default());
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    let numbers = wheel_numbers(
        crown,
        65,
        0.0,
        (1.0, &mut Typesetter::new().expect("the fonts open")),
    );
    assert!(numbers.iter().all(|number| number.tooth != 64));
}

/// With index offset 1.5 the mirror axis passes through the tick of index 0 and the
/// symmetry guides through the ticks of `k * teeth / order`. Guides that ignore the
/// offset are up to 5.6 degrees off the stone's own planes.
#[test]
fn the_guides_follow_the_index_offset() {
    let mut config = config(300, 400, 96);
    config.gear_index_offset = 1.5;
    config.symmetry_order = 4;
    config.mirror = true;
    let style = DiagramStyle::default();
    let frame = render_diagram(&box_mesh(), &config, &style);
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    // Between the stone and the ticks, where nothing else is drawn.
    let radius = 33.0_f32;
    let at = |index: f64| {
        let (right, up) = wheel_direction(index_azimuth(index, 1.5, 96), false);
        (
            round_to_i32(right.mul_add(radius, crown.center_x)),
            round_to_i32(up.mul_add(-radius, crown.center_y)),
        )
    };
    let (mx, my) = at(0.0);
    assert!(
        near_color(&frame, mx, my, style.mirror_line_color),
        "the mirror axis passes through the tick of index 0"
    );
    assert!(
        (mx - round_to_i32(crown.center_x)).abs() >= 2,
        "the axis is turned off the vertical"
    );
    let (sx, sy) = at(24.0);
    assert!(
        near_color(&frame, sx, sy, style.symmetry_line_color),
        "the guide k = 1 of 4 passes through the tick of index 24"
    );
}

/// A hovered facet gets its index radial, and it is visible over the stone. A radial at
/// depth 0 would be hidden by the stone
/// wherever its surface is more than 0.05 from the girdle plane.
#[test]
fn the_hover_radial_is_drawn_over_the_stone() {
    let style = DiagramStyle {
        hovered: Some(2),
        facet_index_on_gear: vec![Some(0.0); 6],
        ..DiagramStyle::default()
    };
    let frame = render_diagram(&box_mesh(), &config(300, 120, 96), &style);
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    let (x, y) = (
        round_to_i32(crown.center_x),
        round_to_i32(crown.center_y - 11.0),
    );
    assert!(
        near_color(&frame, x, y, style.hover_color),
        "the radial toward tooth 0 crosses the crown facet"
    );
    let plain = render_diagram(
        &box_mesh(),
        &config(300, 120, 96),
        &DiagramStyle {
            facet_index_on_gear: vec![Some(0.0); 6],
            ..DiagramStyle::default()
        },
    );
    assert!(!near_color(&plain, x, y, style.hover_color));
}

/// The long-tick rhythm: up to 64 teeth every 4th tick is long, above that every 8th; past the
/// cap of 240 ticks only every k-th tooth is drawn and the rhythm counts the drawn ticks, so a
/// 720-tooth wheel (stride 3) has its long ticks at every 24th tooth. Fails when either count
/// or the stride rule changes.
#[test]
fn the_long_tick_rhythm_counts_drawn_ticks_and_follows_the_gear_size() {
    for (gear, every) in [(32_u32, 4_u32), (64, 4), (65, 8), (96, 8), (240, 8)] {
        for tooth in 0..gear {
            assert_eq!(
                is_major_tick(tooth, 1, gear),
                tooth.is_multiple_of(every),
                "gear {gear}, tooth {tooth}"
            );
        }
    }
    for (gear, stride) in [(241_u32, 2_u32), (480, 2), (720, 3), (2400, 10)] {
        assert_eq!(tick_stride(gear), stride, "gear {gear}");
        let long: Vec<u32> = (0..gear)
            .step_by(stride as usize)
            .filter(|&tooth| is_major_tick(tooth, stride, gear))
            .collect();
        let expected: Vec<u32> = (0..gear).step_by((stride * 8) as usize).collect();
        assert_eq!(long, expected, "gear {gear}");
    }
}

/// With an index offset of 1.5 teeth every tick stands at the azimuth of its index plus the
/// offset: tooth `k` at `2 pi (k + 1.5) / 96` from straight up, toward the right on the crown
/// and toward the left on the pavilion. The positions are computed here from the formula, not
/// from the code's own helpers. Fails when the index offset is dropped from the ticks, or
/// the pavilion is not mirrored.
#[test]
fn ticks_stand_at_the_azimuth_of_their_index_plus_the_index_offset() {
    let style = DiagramStyle::default();
    for (kind, mirror) in [(PanelKind::Crown, 1.0_f32), (PanelKind::Pavilion, -1.0)] {
        let mut frame = DiagramFrame::blank(300, 300, style.background);
        let layout = PanelLayout {
            kind,
            center_x: 150.0,
            center_y: 150.0,
            scale: 1.0,
            wheel_radius_px: 100.0,
            clip: (0, 0, 299, 299),
            caption: (0, 0, 299, 0),
        };
        draw_index_wheel(
            &mut frame,
            &layout,
            96,
            1.5,
            style.wheel_color,
            (1.0, &mut Typesetter::new().expect("the fonts open")),
        );
        // The part every tick shares: from 0.94 to 1.0 of the radius.
        let radius = 97.0_f32;
        for tooth in [0_u32, 1, 12, 24, 47, 60, 95] {
            let phi = std::f32::consts::TAU * (tooth as f32 + 1.5) / 96.0;
            let (x, y) = (
                (mirror * radius).mul_add(phi.sin(), 150.0),
                radius.mul_add(-phi.cos(), 150.0),
            );
            assert!(
                near_color(&frame, round_to_i32(x), round_to_i32(y), style.wheel_color),
                "{kind:?}: no tick for tooth {tooth} at ({x}, {y})"
            );
        }
        // Without the reference, tooth 0 would stand straight up; here that spot lies between
        // the ticks of teeth 94 and 95.
        assert!(
            !near_color(&frame, 150, round_to_i32(150.0 - radius), style.wheel_color),
            "{kind:?}: a tick at the unrotated tooth 0"
        );
    }
}

/// On the pavilion panel a facet, its tick and its radial agree: the radial of a facet at index
/// 12 runs from the centre through the tick of tooth 12, up and to the left (the pavilion mirrors
/// the horizontal axis), and the crown panel, which does not draw that facet, has none. Fails
/// when the radial is not mirrored with the wheel or is drawn on the wrong panel.
#[test]
fn a_facet_its_tick_and_its_radial_agree_on_the_pavilion_panel() {
    // Facet 3 is the box's `-Y` face, the pavilion panel's own facet.
    let style = DiagramStyle {
        hovered: Some(3),
        facet_index_on_gear: vec![Some(12.0); 6],
        ..DiagramStyle::default()
    };
    let frame = render_diagram(&box_mesh(), &config(300, 120, 96), &style);
    let pavilion = frame.layout.panel(PanelKind::Pavilion).expect("pavilion");
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    // Beyond the stone and short of the ticks, an eighth of a turn from straight up.
    let offset = pavilion.wheel_radius_px * 0.9 * std::f32::consts::FRAC_1_SQRT_2;
    let at = |panel: &PanelLayout, side: f32| {
        (
            round_to_i32(side.mul_add(offset, panel.center_x)),
            round_to_i32(panel.center_y - offset),
        )
    };
    let (left_x, left_y) = at(pavilion, -1.0);
    assert!(
        near_color(&frame, left_x, left_y, style.hover_color),
        "the radial leans left"
    );
    let (right_x, right_y) = at(pavilion, 1.0);
    assert!(
        !near_color(&frame, right_x, right_y, style.hover_color),
        "not to the right"
    );
    for side in [-1.0, 1.0] {
        let (x, y) = at(crown, side);
        assert!(
            !near_color(&frame, x, y, style.hover_color),
            "the crown draws no radial"
        );
    }
    // The tick of tooth 12 lies on the radial's ray.
    let (tick_x, tick_y) = tick_midpoint(pavilion, 96, 0.0, 12);
    let (dx, dy) = (
        tick_x as f32 - pavilion.center_x,
        tick_y as f32 - pavilion.center_y,
    );
    let ray = std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (ray * (dy - dx)).abs() <= 1.0 && dx < 0.0 && dy < 0.0,
        "({dx}, {dy})"
    );
}
