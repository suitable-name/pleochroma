//! The ordered record of label positions: the exact text, position and size of every
//! label of the four views of the octahedron and of the Standard Round Brilliant template.
//!
//! The leader placement is a search with many tie-breaks (rays, steps, levels, tier order); a
//! change to any of them moves labels without breaking a rule. These pins make such a move
//! visible: the test fails with the old and the new record.

use super::{
    tests::{config, octahedron, print},
    tests_pin_data::{OCTAHEDRON, Pin, TEMPLATE},
    tests_template::{template_brilliant, template_config},
    *,
};

/// How far a pinned position or size may differ from the drawn one, in drawing units.
const PIN_EPS: f32 = 1e-3;

/// The record of `view` as the array literal of [`super::tests_pin_data`].
fn record_of(view: &VectorView) -> String {
    let rows = view.labels.iter().fold(String::new(), |mut rows, label| {
        writeln!(
            rows,
            "    ({:?}, {:?}, {:?}, {:?}),",
            label.text, label.x, label.y, label.size
        )
        .expect("writing to a String cannot fail");
        rows
    });
    format!("// {}\n&[\n{rows}],\n", view.caption)
}

/// Whether `label` is the pinned label `pin`.
fn matches_pin(label: &VectorLabel, pin: &Pin) -> bool {
    label.text == pin.0
        && (label.x - pin.1).abs() <= PIN_EPS
        && (label.y - pin.2).abs() <= PIN_EPS
        && (label.size - pin.3).abs() <= PIN_EPS
}

/// Asserts that the labels of `views` are the pinned `pins`, view by view and in order. A view
/// whose pin is empty fails with the record to paste.
fn assert_pinned(name: &str, views: &[VectorView; 4], pins: &[&[Pin]; 4]) {
    let record: String = views.iter().map(record_of).collect();
    assert!(
        pins.iter().all(|pinned| !pinned.is_empty()),
        "{name}: RECORDING STEP, paste these arrays into tests_pin_data.rs:\n{record}"
    );
    for (view, pinned) in views.iter().zip(pins) {
        let drawn_count = view.labels.len();
        assert_eq!(
            drawn_count,
            pinned.len(),
            "{name} {}: the number of labels moved; the record is now:\n{record}",
            view.caption
        );
        for (index, (label, pin)) in view.labels.iter().zip(*pinned).enumerate() {
            assert!(
                matches_pin(label, pin),
                "{name} {} label {index}: drawn {label:?}, pinned {pin:?}; the record is now:\n{record}",
                view.caption
            );
        }
    }
}

/// The four views of the octahedron keep every label where it was pinned, in order.
///
/// Fails when the label placement (inside labels, wheel numbers, leader labels) moves, adds or
/// drops any label of these views, or when no record has been pinned yet.
#[test]
fn the_octahedron_views_keep_their_labels_where_they_were_pinned() {
    let style = DiagramStyle {
        facet_labels: (0..8).map(|index| format!("F{index}")).collect(),
        ..DiagramStyle::default()
    };
    let views = render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    assert_pinned("octahedron", &views, &OCTAHEDRON);
}

/// The four views of the round brilliant template keep every label where it was pinned,
/// in order; the template is built into the crate, so this pin never skips.
///
/// Fails when the label placement moves, adds or drops any label of these views, or when no
/// record has been pinned yet.
#[test]
fn the_template_views_keep_their_labels_where_they_were_pinned() {
    let (mesh, style, print) = template_brilliant();
    let views = render_vector_views(&mesh, &template_config(), &style, &print).expect("views");
    assert_pinned("template", &views, &TEMPLATE);
}

/// The two pictures have a 96-tooth wheel, tooth zero at the top and twelve
/// numbered positions eight teeth apart. Compute the positions
/// directly from the angle, including the pavilion mirror.
fn verify_wheel(numbers: &[VectorLabel], layout: &PanelLayout) {
    if !layout.kind.has_index_wheel() {
        assert_eq!(numbers, [] as [VectorLabel; 0]);
        return;
    }
    assert_eq!(numbers.len(), 12);
    for (step, number) in (0_u32..12).zip(numbers) {
        let angle = std::f64::consts::TAU * f64::from(step) / 12.0;
        let radius = f64::from(layout.wheel_radius_px) * 1.2;
        let sign = if layout.kind == PanelKind::Pavilion {
            -1.0
        } else {
            1.0
        };
        let x = angle
            .sin()
            .mul_add(sign * radius, f64::from(layout.center_x));
        let y = angle.cos().mul_add(-radius, f64::from(layout.center_y));
        assert_eq!(
            number.text,
            if step == 0 { 96 } else { step * 8 }.to_string()
        );
        assert!((x - f64::from(number.x)).abs() <= f64::from(PIN_EPS));
        assert!((y - f64::from(number.y)).abs() <= f64::from(PIN_EPS));
        assert!((number.size - 14.56).abs() <= PIN_EPS);
    }
}

/// Integrate signed triangles about the mean corner in double precision.
/// A reversed edge (for example one rounded across a collinear boundary)
/// subtracts its overlap rather than counting the same area twice.
fn centroid(piece: &Piece) -> glam::DVec2 {
    let point = |(x, y): (f32, f32)| glam::DVec2::new(f64::from(x), f64::from(y));
    let corners = &piece.points;
    assert!(corners.len() >= 3);
    let pivot = corners.iter().copied().map(point).sum::<glam::DVec2>() / corners.len() as f64;
    let mut moment = glam::DVec2::ZERO;
    let mut mass = 0.0;
    for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let a = point(a) - pivot;
        let b = point(b) - pivot;
        let area = a.perp_dot(b);
        mass += area;
        moment += (a + b) * (area / 3.0);
    }
    assert!(mass.abs() > 0.0);
    if mass.abs() <= 1e-3 {
        // A projected sliver uses the arithmetic mean of its corners.
        pivot
    } else {
        pivot + moment / mass
    }
}

/// Check the actual contour by counting signed crossings of a ray from the
/// anchor. A projected ring can double back over a near-collinear corner,
/// so test the intersection of edge half-planes only for a convex contour.
fn check_anchor(piece: &Piece, anchor: (f32, f32), tolerance: f32) {
    let point = |(x, y): (f32, f32)| glam::DVec2::new(f64::from(x), f64::from(y));
    let centre = centroid(piece);
    let at = point(anchor);
    let corners = &piece.points;
    assert!(
        (at - centre).abs().max_element() <= f64::from(PIN_EPS),
        "facet {} {corners:?}: centroid {centre:?}, anchor {at:?}",
        piece.facet_id
    );
    let mut winding = 0_i32;
    let mut convex = true;
    for (&a, &b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        let a = point(a);
        let b = point(b);
        let cross = (b - a).perp_dot(at - a);
        if a.y <= at.y && at.y < b.y && cross > 0.0 {
            winding += 1;
        } else if b.y <= at.y && at.y < a.y && cross < 0.0 {
            winding -= 1;
        }
        let side = |&corner| (b - a).perp_dot(point(corner) - a);
        if corners.iter().any(|c| side(c) > 0.0) && corners.iter().any(|c| side(c) < 0.0) {
            convex = false;
        }
    }
    assert_eq!(
        winding.abs(),
        1,
        "facet {} {corners:?}: anchor {at:?}",
        piece.facet_id
    );
    // A piece no wider than the tolerance (a culet seen end-on) has no edge for
    // `inside_convex` to test against; its anchor must then lie within the tolerance
    // of every corner instead.
    let tiny = corners
        .iter()
        .all(|&c| (point(c) - at).length() <= f64::from(tolerance));
    if tiny {
        return;
    }
    if convex {
        assert!(
            pieces::inside_convex(corners, anchor, tolerance),
            "facet {} {corners:?}: anchor {at:?} is outside the convex piece (tolerance {tolerance})",
            piece.facet_id
        );
    }
}

/// The leader follows the ray from the label centre to the anchor and
/// ends on the label box expanded on all four sides by 0.15 em.
fn check_line_end(line: &VectorLine, label: &VectorLabel) {
    let relative = |(x, y): (f32, f32)| {
        glam::DVec2::new(
            f64::from(x) - f64::from(label.x),
            f64::from(y) - f64::from(label.y),
        )
    };
    let ray = relative(line.from);
    let end = relative(line.to);
    assert!(end.dot(ray) > 0.0 && end.length() < ray.length());
    assert!(end.perp_dot(ray).abs() <= f64::from(PIN_EPS) * ray.length());
    let half = glam::DVec2::new(f64::from(label.box_width), f64::from(label.box_height)) * 0.5;
    let gap = (end.abs() - half).max_element();
    assert!((-0.15_f64).mul_add(f64::from(label.size), gap).abs() <= f64::from(PIN_EPS));
}

/// Verify the label centre and the complete rectangular footprint.
fn verify_inside(piece: &Piece, label: &VectorLabel, tolerance: f32) {
    let corners = &piece.points;
    let centre = centroid(piece);
    assert!(
        (centre.x - f64::from(label.x)).abs() <= f64::from(PIN_EPS)
            && (centre.y - f64::from(label.y)).abs() <= f64::from(PIN_EPS),
        "facet {} {corners:?}: centroid {centre:?}, label {label:?}",
        piece.facet_id
    );
    for dx in [-0.5, 0.5] {
        for dy in [-0.5, 0.5] {
            let at = (
                label.box_width.mul_add(dx, label.x),
                label.box_height.mul_add(dy, label.y),
            );
            assert!(
                pieces::inside_convex(corners, at, tolerance),
                "facet {} {corners:?}: label box corner {at:?} of {label:?} is outside (tolerance {tolerance})",
                piece.facet_id
            );
        }
    }
}

/// Re-run both placement phases with a full box scan and no exhausted-tier
/// shortcut. Try each facet at each level, then all remaining extras.
fn exhaustive_leaders(request: &Request<'_, '_>) -> Vec<LeaderLabel> {
    use leaders::Strictness;
    let (space, mut taken) = leaders::linear_scene(request);
    let mut waiting: Vec<_> = request
        .spots
        .iter()
        .zip(request.fitted)
        .filter_map(|(spot, &fits)| (!fits).then_some(spot))
        .collect();
    let radius =
        |(x, y): (f32, f32)| (x - request.layout.center_x).hypot(y - request.layout.center_y);
    waiting.sort_by(|a, b| {
        radius(b.centre)
            .total_cmp(&radius(a.centre))
            .then(a.facet_id.cmp(&b.facet_id))
    });
    let mut visited: BTreeSet<_> = request
        .spots
        .iter()
        .zip(request.fitted)
        .filter_map(|(spot, &fits)| fits.then_some(&spot.tier))
        .collect();
    let mut labels = Vec::new();
    for first in &waiting {
        if visited.insert(&first.tier) {
            let found = Strictness::ALL.into_iter().find_map(|level| {
                waiting
                    .iter()
                    .filter(|spot| spot.tier == first.tier)
                    .find_map(|spot| space.place(&mut taken, spot, level))
            });
            labels.extend(found);
        }
    }
    for spot in waiting {
        if !labels.iter().any(|label| label.facet_id == spot.facet_id) {
            labels.extend(space.place(&mut taken, spot, Strictness::Clear));
        }
    }
    labels.sort_by_key(|label| label.facet_id);
    labels
}

/// Replay the complete ordered label list. The end view of the reference
/// uses a physically rotated mesh, the public path rotates in projection.
fn verify_view(
    trace: &tests::Traced,
    actual: &VectorView,
    style: &DiagramStyle,
    print: &PrintSettings,
) {
    let mut view = trace.view.clone();
    assert_eq!(view.labels, actual.labels);
    assert_ne!(view.labels, [] as [VectorLabel; 0]);
    assert_eq!(
        (view.width, view.height, view.points_per_unit),
        (560.0, 600.0, 0.5)
    );
    assert!((view.caption_label.size - 16.8).abs() <= PIN_EPS);
    view.labels.clear();
    let sizes = TextSizes {
        full: 560.0 * 0.032,
        shrunk: (560.0 * 0.032) * 0.7,
        tooth: 560.0 * 0.026,
        caption: 560.0 * 0.03,
    };
    let mut measurer = Measurer::new().expect("the font opens");
    let tolerance = corner_tolerance(&view);
    let pieces = &trace.pieces;
    let layout = &trace.layout;
    let mut spots = label_spots(
        pieces,
        style,
        &print.facet_tiers,
        tolerance,
        &mut measurer,
        sizes,
    );
    let side = !layout.kind.has_index_wheel();
    if side {
        spots = one_per_tier(
            spots,
            view.stroke_width(LineWeight::Edge) * HAIRLINE_EDGE_STROKES,
        );
    }
    let fitted = push_inside_labels(&mut view, pieces, &spots, side);
    for (label, (spot, _)) in view
        .labels
        .iter()
        .zip(spots.iter().zip(&fitted).filter(|(_, fits)| **fits))
    {
        verify_inside(&pieces[spot.piece], label, tolerance);
        assert_eq!(label.text, style.facet_labels[spot.facet_id]);
        assert!(
            (label.size - 17.92).abs() <= PIN_EPS
                || (!side && (label.size - 12.544).abs() <= PIN_EPS)
        );
    }
    let inside = view.labels.len();
    if !side {
        let wheel = Wheel {
            teeth: 96,
            index_offset: 0.0,
        };
        push_index_wheel(&mut view, layout, wheel, sizes.tooth, &mut measurer);
    }
    verify_wheel(&view.labels[inside..], layout);
    let leaders = exhaustive_leaders(&Request {
        view: &view,
        layout,
        pieces,
        spots: &spots,
        fitted: &fitted,
        sizes,
    });
    assert_eq!(leaders, trace.leaders, "{}", view.caption);
    for leader in leaders {
        assert!((leader.label.size - 12.544).abs() <= PIN_EPS);
        assert_eq!(leader.label.text, style.facet_labels[leader.facet_id]);
        if let Some(line) = leader.line {
            assert!(actual.lines.contains(&line));
            assert_eq!(line.weight, LineWeight::Leader);
            let spot = spots
                .iter()
                .find(|spot| spot.facet_id == leader.facet_id)
                .expect("a leader belongs to a visible facet");
            let piece = &pieces[spot.piece];
            assert_eq!(piece.facet_id, leader.facet_id);
            assert_eq!(line.from, spot.centre);
            check_anchor(piece, line.from, tolerance);
            check_line_end(&line, &leader.label);
        }
        view.labels.push(leader.label);
    }
    assert_eq!(view.labels, actual.labels);
}

#[test]
fn the_eight_printed_views_agree_with_geometry_and_exhaustive_search() {
    let (mesh, style, settings) = template_brilliant();
    let octahedron_style = DiagramStyle {
        facet_labels: (0..8).map(|index| format!("F{index}")).collect(),
        ..DiagramStyle::default()
    };
    let mut leaders = 0;
    for (mesh, style, settings, config) in [
        (octahedron(), octahedron_style, print(), config()),
        (mesh, style, settings, template_config()),
    ] {
        let views = render_vector_views(&mesh, &config, &style, &settings).expect("views");
        let traces = tests::traced_views(&mesh, &config, &style, &settings);
        assert_eq!(traces.len(), 4);
        for (trace, view) in traces.iter().zip(&views) {
            verify_view(trace, view, &style, &settings);
        }
        leaders += tests::check_leader_labels_keep_clear(&mesh, &style, &settings, &config).0;
    }
    assert!(leaders > 0, "exercise the leader checks");
}
