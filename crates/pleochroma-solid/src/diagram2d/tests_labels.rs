//! The facet labels of the raster diagram: their colors, their fit and their collisions.

mod leaders;

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind,
    label_plan::{LabelPlan, plan_labels},
    labels::draw_run,
    layout::{LONG_TICK_OUTER, PanelLayout, TICK_INNER},
    legend::wheel_numbers,
    render_diagram,
    tests::text_metrics,
};
use crate::{
    diagram2d::geometry::segments_cross,
    stroke::{ceil_to_i32, floor_to_i32, round_to_i32},
    text::{TextRole, Typesetter, has_ink},
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;

/// The label every test uses: about 29 px wide at scale 1.
const LABEL: &str = "C3 24";
const EDGE: [u8; 3] = [255, 0, 255];
const WHEEL: [u8; 3] = [0, 255, 0];

/// Whether `color` is a pixel of text drawn in [`WHEEL`] over the dark background: green leads.
/// Anti-aliased edges are partial blends, so a color is told by its lead, not compared whole.
const fn is_wheel(color: [u8; 3]) -> bool {
    color[1] > color[0] && color[1] > color[2]
}

/// Whether `color` is a pixel of text drawn in [`EDGE`] (magenta: red above green).
const fn is_edge(color: [u8; 3]) -> bool {
    color[0] > color[1]
}

/// A square ring at height `y`, `x` and `z` ranges given.
fn square(x: (f64, f64), z: (f64, f64), y: f64) -> Vec<DVec3> {
    vec![
        DVec3::new(x.0, y, z.0),
        DVec3::new(x.0, y, z.1),
        DVec3::new(x.1, y, z.1),
        DVec3::new(x.1, y, z.0),
    ]
}

/// A mesh of single-piece facets: facet `i` is `rings[i]`, facing up when its height is above
/// the girdle plane and down below it. Built by hand so the test pins the label placement,
/// not a tessellation.
fn facets(rings: Vec<Vec<DVec3>>) -> SolidMesh {
    let mut mesh = SolidMesh::default();
    let mut normals = Vec::new();
    for (id, ring) in rings.into_iter().enumerate() {
        let normal = if ring[0].y >= 0.0 {
            DVec3::Y
        } else {
            DVec3::NEG_Y
        };
        for &corner in &ring {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.facet_id.push(id);
        }
        normals.push(normal);
        mesh.edge_visible
            .get_or_insert_with(Vec::new)
            .push(vec![true; ring.len()]);
        mesh.rings.push((id, ring));
    }
    mesh.piece_normals = Some(normals);
    mesh
}

fn config() -> DiagramConfig {
    DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    }
}

fn style(labels: &[&str]) -> DiagramStyle {
    DiagramStyle {
        edge_color: EDGE,
        wheel_color: WHEEL,
        facet_labels: labels.iter().map(|label| (*label).to_string()).collect(),
        ..DiagramStyle::default()
    }
}

/// The pixels in which `labelled` differs from `plain`: the label and leader pixels, as
/// `(x, y, color)`.
fn differing(labelled: &DiagramFrame, plain: &DiagramFrame) -> Vec<(u32, u32, [u8; 3])> {
    let width = labelled.width() as usize;
    let mut found = Vec::new();
    let (labelled_pixels, _) = labelled.color().as_chunks::<4>();
    let (plain_pixels, _) = plain.color().as_chunks::<4>();
    for (index, (a, b)) in labelled_pixels.iter().zip(plain_pixels).enumerate() {
        if a != b {
            let x = u32::try_from(index % width).expect("a column fits in u32");
            let y = u32::try_from(index / width).expect("a row fits in u32");
            found.push((x, y, [a[0], a[1], a[2]]));
        }
    }
    found
}

/// `orientation` is positive for a point on the right-hand side of `origin -> a` as drawn (the
/// pixel `y` axis points down), negative on the left, zero on the line: the facts the doc of
/// the function states.
#[test]
fn the_orientation_sign_matches_its_doc_in_screen_axes() {
    use super::geometry::orientation;
    let (origin, east) = ((0.0, 0.0), (1.0, 0.0));
    assert!(
        orientation(origin, east, (0.0, 1.0)) > 0.0,
        "below the eastward line on the screen is its right-hand side"
    );
    assert!(
        orientation(origin, east, (0.0, -1.0)) < 0.0,
        "above it is the left-hand side"
    );
    assert!(orientation(origin, east, (2.0, 0.0)).abs() < f32::EPSILON);
}

/// A facet near the rim gets a leader whose end and label lie outside the stone, and
/// they are drawn in the wheel color there: in the dark edge color
/// on the dark background they would be invisible.
#[test]
fn a_rim_facet_leader_label_is_drawn_in_the_wheel_color_off_the_stone() {
    // Facet 0 gives the panels their size; facet 1 is the crown; facet 2 is a small facet
    // near the crown's rim, between 2.5 and 10 px across.
    let mesh = facets(vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-1.0, 1.0), (-1.0, 1.0), 0.3),
        square((0.94, 1.0), (-0.03, 0.03), 0.35),
    ]);
    // Keep a small facet but leave space for the leader and all the ink
    // between the rim and the wheel ticks. A blocked leader must be omitted.
    let config = DiagramConfig {
        width: 1200,
        height: 480,
        ..config()
    };
    let plain = render_diagram(&mesh, &config, &style(&["", "", ""]));
    let labelled = render_diagram(&mesh, &config, &style(&["", "", LABEL]));
    let crown = labelled.layout.panel(PanelKind::Crown).expect("crown");
    assert!((2.5..10.0).contains(&(0.06 * crown.scale)));
    let off_stone_in_wheel_color = differing(&labelled, &plain)
        .into_iter()
        .filter(|&(x, y, color)| labelled.pick_at(x, y).is_none() && is_wheel(color))
        .count();
    assert!(
        off_stone_in_wheel_color > 0,
        "the label outside the stone is drawn in the wheel color"
    );
    let invisible = differing(&labelled, &plain)
        .into_iter()
        .filter(|&(x, y, color)| labelled.pick_at(x, y).is_none() && is_edge(color))
        .count();
    assert_eq!(
        invisible, 0,
        "nothing is drawn in the edge color on the background"
    );
}

/// A 12 px facet with a 29 px label gets a leader, and no label pixel of a direct label
/// lies on the background. A test of the 10 px span alone would centre the label on the
/// facet and let its last characters fall on the background.
#[test]
fn a_twelve_pixel_facet_with_a_long_label_gets_a_leader_not_an_overhang() {
    // Facet 0 (pavilion) sizes the panels; facet 1 is alone on the crown panel, 12 px across.
    let mesh = facets(vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-0.275, 0.275), (-0.275, 0.275), 0.3),
    ]);
    let plain = render_diagram(&mesh, &config(), &style(&["", ""]));
    let labelled = render_diagram(&mesh, &config(), &style(&["", LABEL]));
    let changed = differing(&labelled, &plain);
    assert!(!changed.is_empty(), "the label is drawn");
    for &(x, y, color) in &changed {
        if labelled.pick_at(x, y).is_none() {
            assert!(
                !is_edge(color),
                "background pixel ({x}, {y}) is a direct label's"
            );
        }
    }
    let crown = labelled.layout.panel(PanelKind::Crown).expect("crown");
    // The text of a leader label sits clear of the facet, above it.
    assert!(
        changed
            .iter()
            .any(|&(_, y, color)| is_wheel(color) && (y as f32) < crown.center_y - 12.0),
        "the label sits at the end of a leader"
    );
}

/// A label that fits wholly on its facet stays a direct label, in the edge color on the
/// stone.
#[test]
fn a_label_that_fits_its_facet_stays_direct_on_the_stone() {
    let mesh = facets(vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-1.0, 1.0), (-1.0, 1.0), 0.3),
    ]);
    let plain = render_diagram(&mesh, &config(), &style(&["", ""]));
    let labelled = render_diagram(&mesh, &config(), &style(&["", LABEL]));
    let changed = differing(&labelled, &plain);
    assert_ne!(changed, vec![], "the label is drawn");
    let mut edge_colored = 0;
    for (x, y, color) in changed {
        assert!(
            labelled.pick_at(x, y).is_some(),
            "({x}, {y}) is on the stone"
        );
        assert!(!is_wheel(color), "({x}, {y}) is drawn in the wheel color");
        edge_colored += usize::from(is_edge(color));
    }
    assert!(
        edge_colored >= 10,
        "the text is in the edge color: {edge_colored} px"
    );
}

/// No two label boxes overlap and no leader crosses a label or another leader, on a
/// crowd of small facets whose long labels cannot all sit beside them.
#[test]
fn crowded_labels_never_overlap_each_other_or_a_leader() {
    let style = style(&[LABEL; 14]);
    let mut frame = DiagramFrame::blank(200, 120, style.background);
    let layout = PanelLayout {
        kind: PanelKind::Crown,
        center_x: 100.0,
        center_y: 60.0,
        scale: 1.0,
        wheel_radius_px: 50.0,
        clip: (0, 0, 199, 119),
        caption: (0, 0, 199, 0),
    };
    let mut spots = Vec::new();
    for id in 0..14u32 {
        let angle = id as f32 * std::f32::consts::TAU / 14.0;
        let (cx, cy) = (
            angle.sin().mul_add(40.0, 100.0),
            angle.cos().mul_add(-40.0, 60.0),
        );
        // A 6 x 6 px facet whose pixels carry its id.
        for dy in -3..3 {
            for dx in -3..3 {
                let idx = frame
                    .idx(round_to_i32(cx) + dx, round_to_i32(cy) + dy)
                    .expect("inside the frame");
                frame.pick[idx] = id + 1;
            }
        }
        spots.push((id, cx, cy, 6.0, 6.0));
    }
    let plans = plan_labels(
        &frame,
        &layout,
        &style,
        &spots,
        &[],
        &mut Typesetter::new().expect("the fonts open"),
    );
    assert!(
        plans.len() >= 2,
        "some labels find a place, got {}",
        plans.len()
    );
    for (i, a) in plans.iter().enumerate() {
        for b in &plans[i + 1..] {
            assert!(
                !a.area().overlaps(b.area()),
                "labels {} and {} overlap",
                a.facet_id,
                b.facet_id
            );
        }
        let Some((from, to)) = a.leader else {
            continue;
        };
        for b in plans.iter().filter(|b| b.facet_id != a.facet_id) {
            assert!(
                !b.area().crossed_by(from, to),
                "the leader of {} runs through the label of {}",
                a.facet_id,
                b.facet_id
            );
            if let Some((other_from, other_to)) = b.leader {
                assert!(
                    !segments_cross(from, to, other_from, other_to),
                    "the leaders of {} and {} cross",
                    a.facet_id,
                    b.facet_id
                );
            }
        }
    }
}

/// A blank 200 x 120 frame whose `side` x `side` pixels around `(x, y)` carry facet 0, and the
/// crown layout (centre `(100, 60)`) the labels are placed under.
fn frame_with_facet(x: i32, y: i32, side: i32) -> (DiagramFrame, PanelLayout) {
    let mut frame = DiagramFrame::blank(200, 120, DiagramStyle::default().background);
    for dy in 0..side {
        for dx in 0..side {
            let idx = frame
                .idx(x - side / 2 + dx, y - side / 2 + dy)
                .expect("inside the frame");
            frame.pick[idx] = 1;
            frame.depth[idx] = 0.0;
        }
    }
    let layout = PanelLayout {
        kind: PanelKind::Crown,
        center_x: 100.0,
        center_y: 60.0,
        scale: 1.0,
        wheel_radius_px: 50.0,
        clip: (0, 0, 199, 119),
        caption: (0, 0, 199, 0),
    };
    (frame, layout)
}

/// The plan of the text `label` of facet 0, whose spot is `span` px across on a facet of `side`
/// px, at display scale factor `display_scale`.
fn plan_of(label: &str, span: f32, side: i32, display_scale: f32) -> Vec<LabelPlan> {
    let (frame, layout) = frame_with_facet(60, 60, side);
    let style = DiagramStyle {
        display_scale,
        ..style(&[label])
    };
    plan_labels(
        &frame,
        &layout,
        &style,
        &[(0, 60.0, 60.0, span, span)],
        &[],
        &mut Typesetter::new().expect("the fonts open"),
    )
}

/// The plan of the label `A` (see [`plan_of`]).
fn plan_of_a(span: f32, side: i32, display_scale: f32) -> Vec<LabelPlan> {
    plan_of("A", span, side, display_scale)
}

/// The room a label needs: a facet under 2.5 px across gets no label at all, one from 2.5 px
/// to under 10 px a leader label, and one of 10 px or more the label directly on it, even
/// when the pixels under the facet would hold the text (the pick region is 24 px here). Fails
/// when either threshold moves.
#[test]
fn a_facet_gets_no_label_under_2_5_px_a_leader_under_10_px_and_a_direct_label_from_10_px() {
    assert_eq!(plan_of_a(2.4, 24, 1.0), vec![], "a sliver gets nothing");
    for span in [2.5, 6.0, 9.9] {
        let plans = plan_of_a(span, 24, 1.0);
        assert_eq!(plans.len(), 1, "span {span}");
        let (from, to) = plans[0].leader.expect("a leader label");
        assert_eq!(from, (60.0, 60.0), "the leader starts at the label spot");
        // The leader stops one label gap short of the label's box, outside it.
        let gap = plans[0].area().nearest_distance(to);
        assert!(
            (1.0 - 1e-3..=1.5).contains(&gap),
            "span {span}: stops {gap} from the label"
        );
    }
    let direct = plan_of_a(10.0, 24, 1.0);
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0].leader, None, "a roomy facet holds its label");
    assert!(direct[0].on_stone);
    assert!(
        (direct[0].run.size - text_metrics().size_px(TextRole::FacetLabel, 1.0)).abs() < 1e-4,
        "the text is drawn at the size of the table"
    );
}

/// The display scale factor grows the text and the room it needs: at factor 2 the label is
/// twice as large and the thresholds double (a leader under 5 px is a sliver, a direct label
/// from 20 px).
#[test]
fn the_display_scale_grows_the_text_and_the_room_a_label_needs() {
    assert_eq!(plan_of_a(4.9, 40, 2.0), vec![], "under 2.5 x 2");
    let leader = plan_of_a(19.9, 40, 2.0);
    assert_eq!(leader.len(), 1);
    assert!(leader[0].leader.is_some(), "under 10 x 2 is a leader label");
    let direct = plan_of_a(20.0, 40, 2.0);
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0].leader, None);
    let (one, two) = (plan_of_a(10.0, 24, 1.0)[0].run.size, direct[0].run.size);
    assert!(
        2.0f32.mul_add(-one, two).abs() < 1e-3,
        "{two} is not twice {one}"
    );
    // A scale that is zero, negative or not a number counts as 1.
    for unusable in [0.0, -1.0, f32::NAN] {
        assert_eq!(plan_of_a(10.0, 24, unusable), plan_of_a(10.0, 24, 1.0));
    }
}

/// The cap height of a direct facet label is the table value times the display scale factor
/// within a pixel, and never under 7 pixels (`Ä1` and `Грань` included: the letters outside
/// the old 5 x 7 font).
#[test]
fn a_facet_label_has_the_table_cap_height_at_every_scale() {
    for label in ["P1", "Ä1", "Грань"] {
        for scale in [1.0, 1.5, 2.0] {
            let plans = plan_of(label, 40.0 * scale, 100, scale);
            assert_eq!(plans.len(), 1, "{label} at {scale}");
            let cap = plans[0].run.cap_height;
            let expected = text_metrics().cap_height_px(TextRole::FacetLabel, scale);
            assert!(
                (cap - expected).abs() <= 1.0,
                "{label} at {scale}: {cap} against {expected}"
            );
            assert!(cap >= 7.0 - 1e-3, "{label} at {scale}: {cap} is under 7 px");
            let table = TextRole::FacetLabel.logical_size() * scale * 0.714;
            if table >= 7.0 {
                assert!(
                    (cap - table).abs() <= 1.0,
                    "{label} at {scale}: {cap} against the table {table}"
                );
            }
        }
    }
}

/// `Ä1`, `Грань` and `P1` each draw ink inside the box the plan measured and nothing outside it
/// (the regression test of the blank cells of the old font and of boxes that were not the
/// text's own).
#[test]
fn a_label_draws_ink_inside_the_box_that_was_measured_and_nothing_outside_it() {
    let mut text = Typesetter::new().expect("the fonts open");
    for label in ["Ä1", "Грань", "P1"] {
        let style = style(&[label]);
        let (frame, layout) = frame_with_facet(60, 60, 100);
        let plans = plan_labels(
            &frame,
            &layout,
            &style,
            &[(0, 60.0, 60.0, 100.0, 100.0)],
            &[],
            &mut text,
        );
        assert_eq!(plans.len(), 1, "{label}");
        let plan = &plans[0];
        assert!(has_ink(&plan.run), "{label} has ink");
        let mut drawn = frame.clone();
        draw_run(&mut drawn, &mut text, &plan.run, plan.pen, EDGE, None);
        let changed = differing(&drawn, &frame);
        assert!(changed.len() > 10, "{label} drew {} px", changed.len());
        let (left, right) = plan.area().x_range();
        let (top, bottom) = plan.area().y_range();
        for (x, y, _) in changed {
            let (x, y) = (x.cast_signed(), y.cast_signed());
            assert!(
                x >= floor_to_i32(left)
                    && x < ceil_to_i32(right)
                    && y >= floor_to_i32(top)
                    && y < ceil_to_i32(bottom),
                "{label}: pixel ({x}, {y}) outside the box ({left}, {top}, {right}, {bottom})"
            );
        }
    }
}

/// A label wider than its facet is not drawn on the facet: it goes to a leader, or is left out
/// (a long name must not overhang its facet into the background).
#[test]
fn a_label_wider_than_its_facet_is_not_drawn_on_the_facet() {
    let long = "Грань Ä1";
    // The facet holds a 24 px pick region; the text is about twice as wide.
    let plans = plan_of(long, 12.0, 24, 1.0);
    assert!(!plans.is_empty(), "the label finds a place for a leader");
    assert!(
        plans.iter().all(|plan| plan.leader.is_some()),
        "a label wider than its facet takes a leader: {plans:?}"
    );
    // On a facet wide enough for it the same text is a direct label.
    let roomy = plan_of(long, 90.0, 100, 1.0);
    assert_eq!(roomy.len(), 1);
    assert!(roomy.iter().all(|plan| plan.leader.is_none()), "{roomy:?}");
}

/// A box that covers the whole 200 x 120 test frame: every place a label could take is blocked.
fn whole_frame_box() -> super::geometry::TextBox {
    super::geometry::TextBox {
        centre: (100.0, 60.0),
        half: (100.0, 60.0),
    }
}

/// A frame where every clear place is blocked by a fixed text places no label (no
/// pass takes a place over the tooth numbers or the caption).
/// Without the fixed box the same facet gets its leader label.
#[test]
fn a_label_is_left_out_when_every_place_is_taken_by_the_fixed_texts() {
    let (frame, layout) = frame_with_facet(60, 60, 24);
    let style = style(&["A"]);
    let spot = [(0, 60.0, 60.0, 6.0, 6.0)];
    let mut text = Typesetter::new().expect("the fonts open");
    let free = plan_labels(&frame, &layout, &style, &spot, &[], &mut text);
    assert_eq!(free.len(), 1, "the facet has a clear place without the box");
    let blocked = plan_labels(
        &frame,
        &layout,
        &style,
        &spot,
        &[whole_frame_box()],
        &mut text,
    );
    assert_eq!(blocked, vec![], "no place is clear, so no label");
}

/// A single ink color cannot cover both the stone and the background. Alternating
/// occupied and empty columns make every candidate box cross the silhouette.
/// A fallback accepting the majority color would still draw the label.
#[test]
fn a_leader_is_omitted_when_every_box_straddles_the_silhouette() {
    let (mut frame, layout) = frame_with_facet(60, 60, 24);
    let style = style(&["A"]);
    let spot = [(0, 60.0, 60.0, 6.0, 6.0)];
    let mut text = Typesetter::new().expect("the fonts open");
    let clear = plan_labels(&frame, &layout, &style, &spot, &[], &mut text);
    assert_eq!(clear.len(), 1);
    assert!(clear[0].leader.is_some());

    let (column_pairs, _) = frame.pick.as_chunks_mut::<2>();
    for column_pair in column_pairs {
        *column_pair = [1, 0];
    }
    let blocked = plan_labels(&frame, &layout, &style, &spot, &[], &mut text);
    assert!(blocked.is_empty(), "every candidate crosses the silhouette");
}

/// A leader label never covers a tooth number or the caption: on a 6 px rim facet at the
/// crown's rim (gear 96, a 900 x 856 frame) no placed label overlaps a number of the wheel or
/// the box of the caption, and none touches the ring of the ticks.
#[test]
fn a_leader_label_keeps_off_the_tooth_numbers_the_caption_and_the_tick_ring() {
    let mesh = facets(vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-1.0, 1.0), (-1.0, 1.0), 0.3),
    ]);
    let config = DiagramConfig {
        width: 900,
        height: 856,
        gear_teeth: 96,
        ..config()
    };
    let frame = render_diagram(&mesh, &config, &style(&["", ""]));
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    let mut text = Typesetter::new().expect("the fonts open");
    let numbers = wheel_numbers(crown, 96, 0.0, (1.0, &mut text));
    assert!(!numbers.is_empty(), "the wheel prints tooth numbers");
    let caption = {
        let run = text.shape("Crown", TextRole::PanelCaption, 1.0);
        super::label_plan::text_box(crate::text::box_at(
            &run,
            (crown.center_x, crown.center_y - crown.wheel_radius_px),
        ))
    };
    let mut fixed: Vec<_> = numbers
        .iter()
        .map(super::legend::WheelNumber::area)
        .collect();
    fixed.push(caption);
    let (inner, outer) = (
        crown.wheel_radius_px * TICK_INNER,
        crown.wheel_radius_px * LONG_TICK_OUTER,
    );
    let centre = (crown.center_x, crown.center_y);
    // A 6 px facet at every angle of the rim, one at a time.
    for step in 0..24 {
        let angle = step as f32 * std::f32::consts::TAU / 24.0;
        let reach = crown.wheel_radius_px * 0.9;
        let (x, y) = (
            angle.sin().mul_add(reach, centre.0),
            angle.cos().mul_add(-reach, centre.1),
        );
        let mut canvas = frame.clone();
        for dy in -3..3 {
            for dx in -3..3 {
                if let Some(idx) = canvas.idx(round_to_i32(x) + dx, round_to_i32(y) + dy) {
                    canvas.pick[idx] = 1;
                    canvas.depth[idx] = 0.0;
                }
            }
        }
        let plans = plan_labels(
            &canvas,
            crown,
            &style(&[LABEL]),
            &[(0, x, y, 6.0, 6.0)],
            &fixed,
            &mut text,
        );
        for plan in &plans {
            for other in &fixed {
                assert!(
                    !plan.area().overlaps(*other),
                    "step {step}: the label covers a number or the caption"
                );
            }
            let area = plan.area();
            assert!(
                !(area.nearest_distance(centre) <= outer
                    && area.farthest_distance(centre) >= inner),
                "step {step}: the label touches the tick ring"
            );
        }
    }
}

/// Through the production wiring: `render_diagram` of a 900 x 856 frame (gear 96)
/// with a 6 px rim facet at the angle of tooth 24, labelled "G1 24". Every pixel the label and
/// its leader change, against the same frame without the label, lies outside every tooth number
/// of the wheel and outside the caption box, so `collect_fixed_texts` fills the fixed texts and
/// `draw_panel` hands them to the planner.
///
/// The facet position is searched until the planner's natural place for the label (no fixed texts)
/// meets a tooth number or the caption, so the planner must move it and the check cannot pass
/// vacuously.
///
/// Fails when `collect_fixed_texts` drops the tooth numbers or the caption, or `draw_panel`
/// passes no fixed texts to `draw_panel_labels` (the label then lands over a number).
#[test]
fn a_rendered_leader_label_keeps_off_the_tooth_numbers_and_the_caption() {
    use super::{
        geometry::TextBox,
        layout::caption_y,
        legend::{WheelNumber, keep_inside},
    };
    use crate::text::{box_at, centred_pen, drawn_box};

    let config = DiagramConfig {
        width: 900,
        height: 856,
        gear_teeth: 96,
        ..config()
    };
    let base = vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-1.0, 1.0), (-1.0, 1.0), 0.3),
    ];
    let probe = render_diagram(&facets(base.clone()), &config, &style(&["", ""]));
    let scale = probe.layout.panel(PanelKind::Crown).expect("crown").scale;
    let half = 3.0 / f64::from(scale);
    let mut text = Typesetter::new().expect("the fonts open");
    let overlaps = |area: TextBox, fixed: &[TextBox]| fixed.iter().any(|f| area.overlaps(*f));

    // The geometry is searched, so that the check cannot pass vacuously: a 6 px facet inside the
    // stone's extent (the layout does not move) at the angle `step` of 48 around the crown, at a
    // fraction of the stone's radius, under display scale 1 or 2. The test runs on the first one
    // whose NATURAL label place (the planner with no fixed texts) overlaps a tooth number or the
    // caption: there the planner has to move the label, and only the fixed texts make it.
    for display_scale in [1.0_f32, 2.0] {
        for fraction in [0.9, 0.7, 0.5] {
            for step in 0..48 {
                let angle = f64::from(step) * std::f64::consts::TAU / 48.0;
                // The stone's half extent is 1 in world units, so `fraction` is the reach.
                let (x, z) = (angle.cos() * fraction, angle.sin() * fraction);
                let mut rings = base.clone();
                rings.push(square((x - half, x + half), (z - half, z + half), 0.35));
                let mesh = facets(rings);
                let with_style = |labels: &[&str]| DiagramStyle {
                    display_scale,
                    ..style(labels)
                };
                let plain = render_diagram(&mesh, &config, &with_style(&["", "", ""]));
                let crown = plain.layout.panel(PanelKind::Crown).expect("crown");
                let numbers = wheel_numbers(crown, 96, 0.0, (display_scale, &mut text));
                let mut fixed: Vec<TextBox> = numbers.iter().map(WheelNumber::area).collect();
                // The caption box, placed as `draw_panel` places it.
                let run = text.shape(
                    PanelKind::Crown.caption(),
                    TextRole::PanelCaption,
                    display_scale,
                );
                let band = text.metrics().caption_band(display_scale);
                let local = drawn_box(&run);
                let pen = (
                    keep_inside(
                        centred_pen(&run, crown.center_x, 0.0).0,
                        crown.clip.0,
                        crown.clip.2,
                        (local.left, local.right),
                    ),
                    (caption_y(crown, plain.height(), band) + band.cap).round(),
                );
                fixed.push(super::label_plan::text_box(box_at(&run, pen)));
                let spot = (
                    2,
                    super::narrow(z).mul_add(scale, crown.center_x),
                    (-super::narrow(x)).mul_add(scale, crown.center_y),
                    6.0,
                    6.0,
                );
                let natural = plan_labels(
                    &plain,
                    crown,
                    &with_style(&["", "", LABEL]),
                    &[spot],
                    &[],
                    &mut text,
                );
                if !natural.iter().any(|plan| overlaps(plan.area(), &fixed)) {
                    continue;
                }
                let labelled = render_diagram(&mesh, &config, &with_style(&["", "", LABEL]));
                assert_eq!(plain.layout, labelled.layout, "a label moves no panel");
                let changed = differing(&labelled, &plain);
                assert!(
                    changed.len() > 10,
                    "the label is drawn: {} px",
                    changed.len()
                );
                for &(px, py, _) in &changed {
                    let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5);
                    for fixed_text in &fixed {
                        let ((left, right), (top, bottom)) =
                            (fixed_text.x_range(), fixed_text.y_range());
                        assert!(
                            !(cx > left && cx < right && cy > top && cy < bottom),
                            "pixel ({px}, {py}) of the label lies on a tooth number or the caption \
                             (scale {display_scale}, fraction {fraction}, step {step})"
                        );
                    }
                }
                return;
            }
        }
    }
    panic!("no facet position makes the natural label place meet a tooth number or the caption");
}

/// A label that has no ink (spaces, nothing) is not placed: no label and no leader to nothing.
#[test]
fn a_label_that_draws_no_ink_gets_no_leader() {
    let mut text = Typesetter::new().expect("the fonts open");
    assert!(has_ink(&text.shape("C3", TextRole::FacetLabel, 1.0)));
    assert!(has_ink(&text.shape("Ä1", TextRole::FacetLabel, 1.0)));
    assert!(!has_ink(&text.shape("   ", TextRole::FacetLabel, 1.0)));
    assert!(!has_ink(&text.shape("", TextRole::FacetLabel, 1.0)));
    let style = style(&["   "]);
    let mut frame = DiagramFrame::blank(100, 100, style.background);
    for dy in -5..5 {
        for dx in -5..5 {
            let idx = frame.idx(50 + dx, 50 + dy).expect("inside the frame");
            frame.pick[idx] = 1;
        }
    }
    let layout = PanelLayout {
        kind: PanelKind::Crown,
        center_x: 50.0,
        center_y: 50.0,
        scale: 1.0,
        wheel_radius_px: 40.0,
        clip: (0, 0, 99, 99),
        caption: (0, 0, 99, 0),
    };
    let plans = plan_labels(
        &frame,
        &layout,
        &style,
        &[(0, 50.0, 50.0, 10.0, 10.0)],
        &[],
        &mut text,
    );
    assert_eq!(plans, vec![], "no ink, no label and no leader");
}
