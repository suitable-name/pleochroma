//! The real text of the raster diagram: tooth numbers at every size, the caption in its column,
//! the cost of a second frame, and equal bytes for equal frames.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind, legend::wheel_numbers, render_diagram,
    render_diagram_prepared_into,
};
use crate::{
    mesh_cache::CachedMesh,
    stroke::round_to_i32,
    text::{TextRole, Typesetter, centred_pen, drawn_box},
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

/// The closed box of these tests: facet 2 is the crown (`+Y`).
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

/// A style at display scale factor `scale`, whose facets carry names with umlauts and
/// Cyrillic letters.
fn named_style(scale: f32) -> DiagramStyle {
    DiagramStyle {
        facet_labels: ["Ä1", "Грань", "P1", "Привет", "Ä1", "P1"]
            .map(str::to_owned)
            .to_vec(),
        display_scale: scale,
        ..DiagramStyle::default()
    }
}

/// Whether any pixel of `frame` inside the box `(left, top, right, bottom)` (clamped to the
/// frame) differs from the background.
fn has_ink_in(frame: &DiagramFrame, style: &DiagramStyle, area: (f32, f32, f32, f32)) -> bool {
    let (x0, y0) = (round_to_i32(area.0).max(0), round_to_i32(area.1).max(0));
    let (x1, y1) = (
        round_to_i32(area.2).min(frame.width().cast_signed() - 1),
        round_to_i32(area.3).min(frame.height().cast_signed() - 1),
    );
    (y0..=y1).any(|y| {
        (x0..=x1).any(|x| {
            let at = (y.cast_unsigned() as usize * frame.width() as usize
                + x.cast_unsigned() as usize)
                * 4;
            frame.color()[at..at + 3] != style.background[..3]
        })
    })
}

/// The 96 tooth numbers of the gear never overlap at a narrow and at a wide frame and at the
/// display scale factors 1, 1.5 and 2; each is drawn (ink in its box) and tooth 0 is the
/// first. An estimate of the text width would draw crowded numbers into one another.
#[test]
fn gear_96_tooth_numbers_do_not_overlap_at_300_and_1200_px() {
    for (width, height) in [(300, 200), (1200, 800)] {
        for scale in [1.0_f32, 1.5, 2.0] {
            let style = named_style(scale);
            let frame = render_diagram(&box_mesh(), &config(width, height, 96), &style);
            let mut text = Typesetter::new().expect("the fonts open");
            for panel in frame
                .layout
                .panels
                .iter()
                .filter(|panel| panel.kind != PanelKind::Profile)
            {
                let numbers = wheel_numbers(panel, 96, 0.0, (scale, &mut text));
                let at = format!("{width}x{height}, scale {scale}, {:?}", panel.kind);
                assert_eq!(numbers.first().map(|n| n.tooth), Some(0), "{at}");
                assert!(numbers.len() >= 4, "{at}: the wheel is numbered");
                for (i, a) in numbers.iter().enumerate() {
                    assert!(
                        has_ink_in(&frame, &style, a.bounds()),
                        "{at}: {} is drawn",
                        a.text
                    );
                    for b in &numbers[i + 1..] {
                        assert!(
                            !a.area().overlaps(b.area()),
                            "{at}: {} overlaps {}",
                            a.text,
                            b.text
                        );
                    }
                }
            }
        }
    }
}

/// The caption of a panel is centred in its column and inside it, at a narrow and at a wide
/// frame and at every scale factor.
#[test]
fn the_caption_is_centred_and_stays_inside_its_column() {
    for (width, height) in [(900, 400), (1200, 800)] {
        for scale in [1.0_f32, 1.5, 2.0] {
            let style = named_style(scale);
            let frame = render_diagram(&box_mesh(), &config(width, height, 96), &style);
            let mut text = Typesetter::new().expect("the fonts open");
            for panel in &frame.layout.panels {
                let run = text.shape(panel.kind.caption(), TextRole::PanelCaption, scale);
                let local = drawn_box(&run);
                let pen = centred_pen(&run, panel.center_x, 0.0).0;
                let (left, right) = (pen + local.left, pen + local.right);
                let at = format!("{width}x{height}, scale {scale}, {:?}", panel.kind);
                assert!(
                    left >= panel.clip.0 as f32 && right <= (panel.clip.2 + 1) as f32,
                    "{at}"
                );
                let middle = f32::midpoint(left, right);
                assert!((middle - panel.center_x).abs() <= 1.0, "{at}: centred");
            }
        }
    }
}

/// The same frame drawn twice, from fresh frames and into a reused one, has the same bytes.
#[test]
fn equal_frames_have_equal_bytes() {
    let style = named_style(1.5);
    let config = config(600, 400, 96);
    let first = render_diagram(&box_mesh(), &config, &style);
    let second = render_diagram(&box_mesh(), &config, &style);
    assert_eq!(first.color(), second.color());
    let cached = CachedMesh::build(box_mesh(), 6).expect("a test mesh is tiny");
    let mut reused = DiagramFrame::default();
    render_diagram_prepared_into(&mut reused, &cached, &config, &style).expect("a small frame");
    assert_eq!(
        reused.color(),
        first.color(),
        "the first draw into a reused frame"
    );
    render_diagram_prepared_into(&mut reused, &cached, &config, &style).expect("a small frame");
    assert_eq!(
        reused.color(),
        first.color(),
        "the second draw, with warm caches"
    );
}

/// A second frame with the same texts shapes and rasterizes nothing: the caches of the frame's
/// typesetter serve every caption, number and label.
#[test]
fn a_second_frame_with_the_same_labels_shapes_nothing() {
    let style = named_style(1.0);
    let config = config(600, 400, 96);
    let cached = CachedMesh::build(box_mesh(), 6).expect("a test mesh is tiny");
    let mut frame = DiagramFrame::default();
    render_diagram_prepared_into(&mut frame, &cached, &config, &style).expect("a small frame");
    let warm = frame.text_stats();
    assert!(warm.shaped_runs > 0, "the first frame shapes its texts");
    assert!(warm.rasterized_glyphs > 0, "and rasterizes their glyphs");
    render_diagram_prepared_into(&mut frame, &cached, &config, &style).expect("a small frame");
    let again = frame.text_stats();
    assert_eq!(again.shaped_runs, warm.shaped_runs, "nothing shaped again");
    assert_eq!(
        again.rasterized_glyphs, warm.rasterized_glyphs,
        "nothing rasterized again"
    );
}
