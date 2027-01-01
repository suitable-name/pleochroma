//! The leader lines as drawn: a label at the end of a leader stays joined to its facet.

use super::{
    super::{
        DiagramConfig, DiagramFrame, PanelKind,
        label_plan::{LabelPlan, plan_labels},
        render_diagram,
    },
    EDGE, LABEL, WHEEL, config, facets, square, style,
};
use crate::{stroke::walk_line, text::Typesetter};
use glam::DVec3;

/// The frame the tests draw into: a crown panel about 150 px to the unit.
fn wide() -> DiagramConfig {
    DiagramConfig {
        width: 1200,
        height: 480,
        ..config()
    }
}

/// A small facet at height `0.3` in the middle of the crown, facet 1, among four facets at
/// height `around` that cover the rest of the crown. Facet 0 is the pavilion.
fn small_facet_among(around: f64) -> Vec<Vec<DVec3>> {
    const HALF: f64 = 0.03;
    vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-HALF, HALF), (-HALF, HALF), 0.3),
        square((HALF, 1.0), (-1.0, 1.0), around),
        square((-1.0, -HALF), (-1.0, 1.0), around),
        square((-HALF, HALF), (HALF, 1.0), around),
        square((-HALF, HALF), (-1.0, -HALF), around),
    ]
}

/// The drawn frame with facet 1 labelled, and the plan of that label.
fn labelled(rings: Vec<Vec<DVec3>>) -> (DiagramFrame, LabelPlan) {
    let mesh = facets(rings);
    let plain = render_diagram(&mesh, &wide(), &style(&[""; 6]));
    let labels = style(&["", LABEL, "", "", "", ""]);
    let frame = render_diagram(&mesh, &wide(), &labels);
    let crown = plain.layout.panel(PanelKind::Crown).expect("crown");
    let span = 0.06 * crown.scale;
    let mut plans = plan_labels(
        &plain,
        crown,
        &labels,
        &[(1, crown.center_x, crown.center_y, span, span)],
        &[],
        &mut Typesetter::new().expect("the fonts open"),
    );
    assert_eq!(plans.len(), 1, "the small facet gets its label");
    (frame, plans.remove(0))
}

/// The pixels of the plan's leader and the color each has in `frame`.
fn leader_pixels(frame: &DiagramFrame, plan: &LabelPlan) -> Vec<(i32, i32, [u8; 3])> {
    let (from, to) = plan.leader.expect("the small facet takes a leader");
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    let mut pixels = Vec::new();
    walk_line(from, to, crown.clip, |x, y, _| {
        let at = 4 * frame.idx(x, y).expect("inside the frame");
        let color = [frame.color[at], frame.color[at + 1], frame.color[at + 2]];
        pixels.push((x, y, color));
    });
    pixels
}

/// A leader is an annotation like the label at its end: it is drawn whole over the facets that
/// lie nearer to the viewer than the facet it names. The crown facets around the small one
/// stand higher here, lower, and level with it.
///
/// Fails when the leader is tested against the depth of the stone. The higher facets then hid
/// all of it but its start, and the label stood on another facet with nothing that joined it
/// to its own ("C2 84" on the facet C2 96 of a cutting sheet).
#[test]
fn a_leader_is_drawn_whole_over_higher_and_lower_facets() {
    for around in [0.5, 0.1, 0.3] {
        let (frame, plan) = labelled(small_facet_among(around));
        assert!(
            plan.on_stone,
            "around {around}: the label sits on the stone"
        );
        let pixels = leader_pixels(&frame, &plan);
        assert!(pixels.len() >= 20, "around {around}: {} px", pixels.len());
        for (x, y, color) in pixels {
            assert_eq!(color, EDGE, "around {around}: pixel ({x}, {y})");
        }
    }
}

/// Off the stone the same leader goes on in the wheel color, up to its label.
#[test]
fn a_leader_that_leaves_the_stone_reaches_its_label_in_the_wheel_color() {
    let rings = vec![
        square((-1.0, 1.0), (-1.0, 1.0), -0.3),
        square((-0.03, 0.03), (-0.03, 0.03), 0.3),
        square((0.03, 0.1), (-0.1, 0.1), 0.5),
        square((-0.1, -0.03), (-0.1, 0.1), 0.5),
        square((-0.03, 0.03), (0.03, 0.1), 0.5),
        square((-0.03, 0.03), (-0.1, -0.03), 0.5),
    ];
    let (frame, plan) = labelled(rings);
    assert!(!plan.on_stone, "the label sits beside the stone");
    let pixels = leader_pixels(&frame, &plan);
    let on_stone = |x: i32, y: i32| frame.idx(x, y).is_some_and(|at| frame.pick[at] != 0);
    let (over, beside): (Vec<_>, Vec<_>) =
        pixels.into_iter().partition(|&(x, y, _)| on_stone(x, y));
    assert!(!over.is_empty() && !beside.is_empty(), "both parts exist");
    assert!(over.iter().all(|&(_, _, color)| color == EDGE), "{over:?}");
    assert!(
        beside.iter().all(|&(_, _, color)| color == WHEEL),
        "{beside:?}"
    );
}
