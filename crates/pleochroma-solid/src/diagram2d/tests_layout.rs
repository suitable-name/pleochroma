//! The panel layout and the pass details of a diagram frame: the profile's placement at every
//! frame height, the tiling clips, captions, outline order, the provisional
//! pass, meet markers, the label spot and the panel pick.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind,
    fill::{label_spot, meet_marker_points},
    legend::keep_inside,
    project_point, render_diagram,
};
use crate::{
    stroke::round_to_i32,
    text::{TextRole, Typesetter, centred_pen, drawn_box},
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

/// A closed box 1 wide, `top` above and `bottom` below the girdle plane. Facet 2 is the crown.
fn box_with(top: f64, bottom: f64) -> SolidMesh {
    match build_solid_mesh(&[
        (DVec3::X, 0.5),
        (DVec3::NEG_X, 0.5),
        (DVec3::Y, top),
        (DVec3::NEG_Y, bottom),
        (DVec3::Z, 0.5),
        (DVec3::NEG_Z, 0.5),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    }
}

fn config(width: u32, height: u32) -> DiagramConfig {
    DiagramConfig {
        width,
        height,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    }
}

/// How many pixels of `frame` are exactly `rgb`.
fn pixels_of_color(frame: &DiagramFrame, rgb: [u8; 3]) -> usize {
    let (pixels, _remainder) = frame.color().as_chunks::<4>();
    pixels.iter().filter(|px| px[..3] == rgb).count()
}

/// The profile keeps every corner of the stone inside the frame at every frame height:
/// scaled by the half extent about world `y = 0`, a pavilion much deeper than the crown
/// would reach below a 300 x 120 frame by about 20 px.
#[test]
fn the_profile_stays_inside_the_frame_at_every_height() {
    for (top, bottom) in [(0.2, 1.6), (1.6, 0.2), (0.1, 0.1), (0.5, 0.5)] {
        let mesh = box_with(top, bottom);
        for (width, height) in [(300, 120), (300, 299), (300, 300), (850, 856)] {
            let frame = render_diagram(&mesh, &config(width, height), &DiagramStyle::default());
            let profile = frame.layout.panel(PanelKind::Profile).expect("profile");
            let (left, _, right, _) = profile.clip;
            for y in [top, -bottom] {
                for x in [-0.5, 0.5] {
                    let (sx, sy, _) = project_point(DVec3::new(x, y, 0.5), profile);
                    let at =
                        format!("box {top}/{bottom}, frame {width}x{height}, corner ({x}, {y})");
                    assert!(
                        (0.0..=height as f32 - 1.0).contains(&sy),
                        "{at}: y = {sy} is outside the frame"
                    );
                    assert!(
                        (left as f32..=right as f32).contains(&sx),
                        "{at}: x = {sx} is outside the column"
                    );
                }
            }
        }
    }
}

/// At widths that are not a multiple of 3 every pixel column belongs to exactly one
/// panel, and `panel_at` agrees with the clip. The bounds `floor(i w / 3) ..
/// ceil((i + 1) w / 3) - 1` would share a column between neighbours.
#[test]
fn panel_clips_tile_the_frame_without_overlap() {
    for width in [300_u32, 301, 302, 100] {
        let frame = render_diagram(
            &box_with(0.6, 0.6),
            &config(width, 120),
            &DiagramStyle::default(),
        );
        for x in 0..width {
            let owners: Vec<PanelKind> = frame
                .layout
                .panels
                .iter()
                .filter(|panel| {
                    let column = i32::try_from(x).expect("a column fits in i32");
                    (panel.clip.0..=panel.clip.2).contains(&column)
                })
                .map(|panel| panel.kind)
                .collect();
            assert_eq!(owners.len(), 1, "width {width}, column {x}: {owners:?}");
            assert_eq!(
                frame.panel_at(x, 119),
                Some(owners[0]),
                "width {width}, column {x}"
            );
            assert_eq!(
                frame.layout.panel_at(x as f32, 5.0).map(|panel| panel.kind),
                Some(owners[0])
            );
        }
    }
}

/// The frame-level `panel_at` answers on a background pixel of each column, so a
/// double click anywhere in a column enlarges it. A lookup in the fill tags would give
/// `None` off the stone.
#[test]
fn panel_at_answers_on_a_background_pixel_of_each_column() {
    let frame = render_diagram(
        &box_with(0.6, 0.6),
        &config(300, 120),
        &DiagramStyle::default(),
    );
    let tags = frame.panel_tags();
    for (column, kind) in [
        (1_u32, PanelKind::Crown),
        (101, PanelKind::Pavilion),
        (201, PanelKind::Profile),
    ] {
        assert_eq!(frame.pick_at(column, 119), None, "a background pixel");
        assert_eq!(frame.panel_at(column, 119), Some(kind));
        let expected_tag = match kind {
            PanelKind::Crown => 1,
            PanelKind::Pavilion => 2,
            PanelKind::Profile => 3,
        };
        assert_eq!(tags[119 * 300 + column as usize], expected_tag);
    }
    assert_eq!(frame.panel_at(300, 5), None, "outside the frame");
}

/// A caption stays inside its column at any frame height. Clipping only
/// frames at least 300 px high would let `PAVILION` (47 px wide) run into the neighbouring column
/// of a 40 px column.
#[test]
fn a_caption_stays_inside_its_column_in_a_small_frame() {
    let style = DiagramStyle::default();
    let frame = render_diagram(&box_with(0.6, 0.6), &config(120, 120), &style);
    let width = frame.width();
    let mut text = Typesetter::new().expect("the fonts open");
    let mut seen = 0;
    // The caption rows (the capitals start on row 2); nothing else is drawn in rows 0..=9 of
    // a 120 px frame.
    for y in 0..=9u32 {
        for x in 0..width {
            let o = (y as usize * width as usize + x as usize) * 4;
            if frame.color()[o..o + 3] == style.background[..3] {
                continue;
            }
            seen += 1;
            let owner = frame
                .layout
                .panel_at(x as f32, y as f32)
                .expect("a pixel of the frame has a column");
            // The caption's own box: its pen is pulled back inside the column, so the ink of a
            // caption wider than the column starts at the column's left edge.
            let run = text.shape(owner.kind.caption(), TextRole::PanelCaption, 1.0);
            let local = drawn_box(&run);
            let pen_x = keep_inside(
                centred_pen(&run, owner.center_x, 0.0).0,
                owner.clip.0,
                owner.clip.2,
                (local.left, local.right),
            );
            let column = i32::try_from(x).expect("a column fits in i32");
            assert!(
                column >= round_to_i32(pen_x + local.left)
                    && column <= round_to_i32(pen_x + local.right),
                "{:?} caption pixel at x = {x} is not the column's own text",
                owner.kind
            );
        }
    }
    assert!(seen > 0, "the captions are drawn");
    // Every column carries its own caption's ink.
    for panel in &frame.layout.panels {
        let (left, _, right, _) = panel.clip;
        let inked = (2..=9u32).any(|y| {
            (left..=right).any(|x| {
                let o = (y as usize * width as usize + x.cast_unsigned() as usize) * 4;
                frame.color()[o..o + 3] != style.background[..3]
            })
        });
        assert!(inked, "{:?} has its caption", panel.kind);
    }
}

/// The caption rectangle of a panel layout is where the caption is drawn: at display scale 1 and
/// 2 it is the caption row of the panel's column, holds the caption's ink (about the capitals'
/// height tall), and nothing is drawn in the column below it.
#[test]
fn the_caption_rect_of_a_panel_holds_the_caption_ink_at_scale_1_and_2() {
    use super::{layout::caption_y, tests::text_metrics};

    for scale in [1.0_f32, 2.0] {
        let style = DiagramStyle {
            display_scale: scale,
            ..DiagramStyle::default()
        };
        let frame = render_diagram(&box_with(0.6, 0.6), &config(850, 856), &style);
        let (width, height) = (frame.width(), frame.height());
        let band = text_metrics().caption_band(scale);
        for panel in &frame.layout.panels {
            let (left, top, right, bottom) = panel.caption;
            assert_eq!(
                (left, right),
                (panel.clip.0, panel.clip.2),
                "{:?}",
                panel.kind
            );
            let expected = caption_y(panel, height, band);
            assert!(
                (top as f32 - expected).abs() < 1.0,
                "{:?} at {scale}",
                panel.kind
            );
            let inked = |y: i32| {
                (left..=right).any(|x| {
                    let o = (y.cast_unsigned() as usize * width as usize
                        + x.cast_unsigned() as usize)
                        * 4;
                    frame.color()[o..o + 3] != style.background[..3]
                })
            };
            let rows: Vec<i32> = (top..=bottom).filter(|&y| inked(y)).collect();
            assert!(
                !rows.is_empty(),
                "{:?} caption ink is in its rect at {scale}",
                panel.kind
            );
            let ink = (rows[rows.len() - 1] - rows[0] + 1) as f32;
            assert!(
                ink >= band.cap - 1.0 && ink <= band.row + 2.0,
                "{:?} ink {ink} rows at {scale}",
                panel.kind
            );
            assert!(
                (bottom + 1..height.cast_signed()).all(|y| !inked(y)),
                "{:?} nothing is drawn below the caption at {scale}",
                panel.kind
            );
        }
    }
}

/// The moved outline lies below every selection color, as documented: a facet that is
/// multi-selected and moved shows the selection color. Drawing `Moved` after
/// `MultiSelected` would overpaint it.
#[test]
fn a_multi_selected_and_moved_facet_shows_the_selection_color_on_top() {
    let style = DiagramStyle {
        moved: vec![2],
        multi_selected: vec![2],
        ..DiagramStyle::default()
    };
    let frame = render_diagram(&box_with(0.6, 0.6), &config(300, 120), &style);
    assert!(pixels_of_color(&frame, style.multi_selected_color) > 0);
    assert_eq!(pixels_of_color(&frame, style.moved_color), 0);
}

/// The diagram has the provisional pass too, and it wins every other outline.
#[test]
fn a_provisional_facet_is_outlined_over_a_selected_one() {
    let style = DiagramStyle {
        provisional: vec![2],
        selected: vec![false, false, true, false, false, false],
        ..DiagramStyle::default()
    };
    let frame = render_diagram(&box_with(0.6, 0.6), &config(300, 120), &style);
    assert!(pixels_of_color(&frame, style.provisional_color) > 0);
    assert_eq!(pixels_of_color(&frame, style.selected_color), 0);
}

/// A meet marker is found on any piece of a split facet, not on its first piece only.
#[test]
fn a_meet_marker_is_found_on_the_second_piece_of_a_split_facet() {
    let ring = |points: [(f64, f64, f64); 3]| points.map(|(x, y, z)| DVec3::new(x, y, z)).to_vec();
    let mut mesh = SolidMesh::default();
    mesh.rings
        .push((0, ring([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 0.0, 1.0)])));
    mesh.rings
        .push((0, ring([(5.0, 0.0, 5.0), (6.0, 0.0, 5.0), (6.0, 0.0, 6.0)])));
    mesh.rings
        .push((1, ring([(5.0, 0.0, 5.0), (5.0, 1.0, 5.0), (6.0, 1.0, 5.0)])));
    let points = meet_marker_points(&mesh, &[(0, 1)], 1e-4);
    assert_eq!(points, vec![DVec3::new(5.0, 0.0, 5.0)]);
}

/// A triangle's label spot lies strictly inside it. The midpoint of the bounding box lies
/// on the hypotenuse.
#[test]
fn a_triangle_facets_label_spot_lies_strictly_inside_it() {
    let triangle = [(0.0, 0.0, 0.0), (30.0, 0.0, 0.0), (0.0, 30.0, 0.0)];
    let (cx, cy, w, h) = label_spot(&triangle);
    assert!(cx > 0.0 && cy > 0.0 && cx + cy < 30.0, "({cx}, {cy})");
    assert!((w - 30.0).abs() < 1e-4 && (h - 30.0).abs() < 1e-4);
}
