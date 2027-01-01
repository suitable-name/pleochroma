//! Text on paper and one label per tier in the side views: the minimum size of
//! every printed text, the leader labels at the floor, the tiers reported when there is no room,
//! and the side views' tier labels.

use super::{
    sizes::{CAPTION_SIZE, LABEL_SHRINK, LABEL_SIZE, TOOTH_SIZE, TextSizes},
    tests::{
        config, draw_pieces, empty_view, layout_of, octahedron, pentalume, pentalume_config,
        pentalume_from, piece, print, print_with_tiers, square, style_of, traced_views,
    },
    tests_template::{template_brilliant, template_config},
    *,
};
use crate::diagram2d::geometry::TextBox;
use glam::DVec3;
use std::collections::BTreeSet;

/// The scale of the Letter template's view cell: a cell 160.8 pt wide, less the 4 pt inset on
/// each side, over the drawing's 560 units.
const LETTER_POINTS_PER_UNIT: f32 = 0.2728;

/// The tolerance of the point comparisons below.
const POINT_EPS: f32 = 1e-3;

/// Measured: at the Letter template's scale the sizes the views were first drawn
/// in (fractions of the 560 unit side) print below the floor, so every text class needs it.
#[test]
fn the_first_sizes_print_below_the_floor_on_the_letter_template() {
    for (class, fraction) in [
        ("inside label at full size", LABEL_SIZE),
        (
            "inside label shrunk and leader label",
            LABEL_SIZE * LABEL_SHRINK,
        ),
        ("tooth number", TOOTH_SIZE),
        ("caption", CAPTION_SIZE),
    ] {
        let points = 560.0 * fraction * LETTER_POINTS_PER_UNIT;
        assert!(points < MIN_PRINT_PT, "{class}: {points} pt");
    }
    // With the floor, each is the floor.
    let sizes = TextSizes::new(560.0, 600.0, LETTER_POINTS_PER_UNIT);
    for size in [sizes.full, sizes.shrunk, sizes.tooth, sizes.caption] {
        assert!(
            size * LETTER_POINTS_PER_UNIT >= MIN_PRINT_PT - POINT_EPS,
            "{size}"
        );
    }
}

/// The sizes of every text of `view`, in points: its labels and its caption.
fn text_sizes_pt(view: &VectorView) -> Vec<f32> {
    view.labels
        .iter()
        .chain(std::iter::once(&view.caption_label))
        .map(|label| view.size_pt(label))
        .collect()
}

/// For every scale a sheet template places a view at, no text of a printed view is below
/// the floor: inside labels, leader labels, tooth numbers and the caption.
#[test]
fn no_printed_text_is_below_the_floor_at_any_scale() {
    let octahedron_style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    // Without the library Pentalume is skipped (the skip line is printed); the octahedron and the
    // round brilliant template, a real design that is always there, run.
    let mut cases = Vec::new();
    if let Some((mesh, style, tiers)) = pentalume() {
        cases.push((mesh, style, tiers, pentalume_config()));
    }
    let (template_mesh, template_style, template_tiers) = template_brilliant();
    cases.push((
        template_mesh,
        template_style,
        template_tiers,
        template_config(),
    ));
    cases.push((
        octahedron(),
        octahedron_style,
        PrintSettings::new(1.0),
        config(),
    ));
    let mut measured = 0;
    for scale in [0.2, 0.27, LETTER_POINTS_PER_UNIT, 0.5, 1.0] {
        for (mesh, style, tiers, config) in &cases {
            let print = PrintSettings {
                points_per_unit: scale,
                ..tiers.clone()
            };
            let views = render_vector_views(mesh, config, style, &print).expect("views");
            for view in &views {
                for points in text_sizes_pt(view) {
                    assert!(
                        points >= MIN_PRINT_PT - POINT_EPS,
                        "{} at {scale}: {points} pt",
                        view.caption
                    );
                }
                measured += text_sizes_pt(view).len();
            }
        }
    }
    // The assertion looked at many texts: the tooth numbers, the captions and the labels.
    assert!(measured > 100, "{measured} texts");
}

/// A facet that cannot hold its label at the floor gets a leader label at the floor, not a
/// smaller label inside. At a scale where the floor is below the first size the same facet holds
/// the label.
#[test]
fn a_facet_too_small_for_the_floor_gets_a_leader_label_at_the_floor() {
    // An 18 unit square: the label of one character fits it at 17.9 units, not at 22.
    let pieces = [
        square(0, 180.0, 200.0, 200.0),
        square(1, 120.0, 230.0, 18.0),
    ];
    let style = style_of(&["BIG", "A"]);
    let at = |points_per_unit: f32| {
        draw_pieces(
            &pieces,
            &layout_of(PanelKind::Crown),
            &config(),
            &style,
            &PrintSettings {
                points_per_unit,
                ..print_with_tiers(&[0, 1])
            },
        )
        .expect("the drawing is finite")
    };
    let roomy = at(0.5);
    assert_eq!(roomy.leaders.len(), 0);
    let inside = roomy
        .view
        .labels
        .iter()
        .find(|label| label.text == "A")
        .expect("the label of the small facet");
    assert!(inside.size > 17.0, "{inside:?}");

    let tight = at(LETTER_POINTS_PER_UNIT);
    let floor = MIN_PRINT_PT / LETTER_POINTS_PER_UNIT;
    assert_eq!(tight.leaders.len(), 1, "{:?}", tight.leaders);
    let leader = &tight.leaders[0];
    assert_eq!(leader.label.text, "A");
    assert!(leader.label.size >= floor - POINT_EPS, "{:?}", leader.label);
    // The only "A" is the leader label: nothing smaller sits inside the facet.
    assert_eq!(
        tight
            .view
            .labels
            .iter()
            .filter(|label| label.text == "A")
            .count(),
        1
    );
    for points in text_sizes_pt(&tight.view) {
        assert!(points >= MIN_PRINT_PT - POINT_EPS, "{points} pt");
    }
}

/// A view with more tiers than it has places for reports the tiers it could not place; it
/// prints nothing smaller than the floor, nothing outside the view, and does not drop a tier
/// silently.
#[test]
fn a_view_with_more_tiers_than_places_returns_the_unplaced_tiers() {
    let small = DiagramConfig {
        width: 100,
        height: 100,
        ..config()
    };
    let layout = PanelLayout {
        kind: PanelKind::Profile,
        center_x: 50.0,
        center_y: 50.0,
        scale: 1.0,
        wheel_radius_px: 40.0,
        clip: (0, 0, 99, 99),
        caption: (0, 0, 99, 0),
    };
    let mut pieces = vec![square(0, 20.0, 20.0, 60.0)];
    let mut labels = vec!["BIG".to_string()];
    for index in 0..60_usize {
        let (column, row) = (index % 10, index / 10);
        pieces.push(square(
            index + 1,
            (column as f32).mul_add(5.0, 24.0),
            (row as f32).mul_add(5.0, 24.0),
            2.0,
        ));
        labels.push(format!("T{index:02}"));
    }
    let style = DiagramStyle {
        facet_labels: labels,
        ..DiagramStyle::default()
    };
    let print = PrintSettings {
        points_per_unit: LETTER_POINTS_PER_UNIT,
        facet_tiers: (0..61).map(Some).collect(),
    };
    let drawn = draw_pieces(&pieces, &layout, &small, &style, &print).expect("finite");
    let unplaced: Vec<&TierKey> = drawn
        .visible
        .keys()
        .filter(|tier| !drawn.labelled.contains(*tier))
        .collect();
    assert_eq!(drawn.visible.len(), 61);
    assert!(unplaced.len() >= 50, "{} unplaced", unplaced.len());
    assert_eq!(drawn.labelled.len() + unplaced.len(), 61);
    for points in text_sizes_pt(&drawn.view) {
        assert!(points >= MIN_PRINT_PT - POINT_EPS, "{points} pt");
    }
    for leader in &drawn.leaders {
        let area = TextBox::of_label(&leader.label);
        assert!(area.inside(100.0, 100.0), "{:?}", leader.label);
    }
}

/// A drawn view with these tiers visible (`id`, text) and these labelled.
fn drawn_with(visible: &[(usize, &str)], labelled: &[usize]) -> Drawn {
    Drawn {
        view: empty_view(),
        leaders: Vec::new(),
        visible: visible
            .iter()
            .map(|&(id, text)| (TierKey::Id(id), text.to_string()))
            .collect(),
        labelled: labelled.iter().map(|&id| TierKey::Id(id)).collect(),
    }
}

/// A tier labelled in some view is not reported in any; a tier labelled in none is
/// reported in every view where it has a facet.
#[test]
fn a_tier_is_unlabelled_only_when_no_view_labels_it() {
    let views = finish_views([
        drawn_with(&[(1, "X"), (2, "Y")], &[1]),
        drawn_with(&[(2, "Y")], &[]),
        drawn_with(&[], &[]),
        drawn_with(&[(1, "X")], &[]),
    ]);
    assert_eq!(views[0].unlabelled, vec!["Y".to_string()]);
    assert_eq!(views[1].unlabelled, vec!["Y".to_string()]);
    assert_eq!(views[2].unlabelled, Vec::<String>::new());
    assert_eq!(views[3].unlabelled, Vec::<String>::new());
}

/// The placement does not depend on the scale while the floor is below every size the
/// views were first drawn in: Pentalume at 0.5, 1 and 2 points per unit is the same drawing.
#[test]
fn the_placement_is_the_same_at_every_scale_above_the_floor() {
    let Some((mesh, style, tiers)) = pentalume() else {
        return;
    };
    let at = |points_per_unit: f32| {
        let print = PrintSettings {
            points_per_unit,
            ..tiers.clone()
        };
        render_vector_views(&mesh, &pentalume_config(), &style, &print).expect("views")
    };
    let first = at(0.5);
    for scale in [1.0, 2.0] {
        for (a, b) in first.iter().zip(&at(scale)) {
            assert_eq!(a.lines, b.lines, "{} at {scale}", a.caption);
            assert_eq!(a.labels, b.labels, "{} at {scale}", a.caption);
            assert_eq!(a.unlabelled, b.unlabelled, "{} at {scale}", a.caption);
        }
    }
}

/// In a side view a tier is labelled once, on its facet with the largest visible area,
/// whichever of its facets comes first (the lower facet id wins only a tie).
///
/// Fails when the choice ignores the areas: with the large facet second the label then sits on
/// the small first facet (`x` near 430).
#[test]
fn a_side_view_labels_a_tier_once_on_its_largest_facet() {
    for large_first in [true, false] {
        let (large, small) = if large_first { (0, 1) } else { (1, 0) };
        let pieces = [
            square(large, 100.0, 200.0, 150.0),
            square(small, 400.0, 200.0, 60.0),
        ];
        let drawn = draw_pieces(
            &pieces,
            &layout_of(PanelKind::Profile),
            &config(),
            &style_of(&["T", "T"]),
            &print(),
        )
        .expect("finite");
        let labels: Vec<&VectorLabel> = drawn
            .view
            .labels
            .iter()
            .filter(|label| label.text == "T")
            .collect();
        assert_eq!(
            labels.len(),
            1,
            "large facet first {large_first}: {labels:?}"
        );
        assert!(
            labels[0].x > 100.0 && labels[0].x < 250.0,
            "large facet first {large_first}: {:?}",
            labels[0]
        );
        // The crown view keeps a label on every facet.
        let plan = draw_pieces(
            &pieces,
            &layout_of(PanelKind::Crown),
            &config(),
            &style_of(&["T", "T"]),
            &print(),
        )
        .expect("finite");
        assert_eq!(plan.view.labels.iter().filter(|l| l.text == "T").count(), 2);
    }
}

/// A facet that is a hairline in a side view gets no label and no leader start.
#[test]
fn a_hairline_facet_gets_no_label_and_no_leader_in_a_side_view() {
    let pieces = [
        square(0, 180.0, 200.0, 200.0),
        piece(
            1,
            vec![
                (200.0, 300.0),
                (380.0, 300.0),
                (380.0, 300.3),
                (200.0, 300.3),
            ],
        ),
    ];
    let drawn = draw_pieces(
        &pieces,
        &layout_of(PanelKind::Profile),
        &config(),
        &style_of(&["BIG", "H"]),
        &print_with_tiers(&[0, 1]),
    )
    .expect("finite");
    assert!(!drawn.view.labels.iter().any(|label| label.text == "H"));
    assert!(drawn.leaders.iter().all(|leader| leader.facet_id != 1));
    assert!(drawn.visible.contains_key(&TierKey::Id(1)));
    assert!(!drawn.labelled.contains(&TierKey::Id(1)));
    assert!(drawn.labelled.contains(&TierKey::Id(0)));
}

/// A slab: facet 0 a top face tilted by 0.0015 (it faces the crown and, barely, the profile, where
/// it is a hairline), facet 1 the flat bottom, facet 2 a wall facing the profile.
fn slab_mesh() -> SolidMesh {
    let tilt = 0.0015;
    let top = [
        DVec3::new(-1.0, 0.5 + tilt, -1.0),
        DVec3::new(1.0, 0.5 + tilt, -1.0),
        DVec3::new(1.0, 0.5 - tilt, 1.0),
        DVec3::new(-1.0, 0.5 - tilt, 1.0),
    ];
    let bottom = [
        DVec3::new(-1.0, -0.5, -1.0),
        DVec3::new(1.0, -0.5, -1.0),
        DVec3::new(1.0, -0.5, 1.0),
        DVec3::new(-1.0, -0.5, 1.0),
    ];
    let wall = [
        DVec3::new(-1.0, -0.5, 1.0),
        DVec3::new(1.0, -0.5, 1.0),
        DVec3::new(1.0, 0.5, 1.0),
        DVec3::new(-1.0, 0.5, 1.0),
    ];
    let mut mesh = SolidMesh::default();
    for (facet_id, (ring, normal)) in [
        (top, DVec3::new(0.0, 1.0, tilt).normalize()),
        (bottom, DVec3::NEG_Y),
        (wall, DVec3::Z),
    ]
    .into_iter()
    .enumerate()
    {
        for &corner in &ring {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.facet_id.push(facet_id);
        }
        mesh.rings.push((facet_id, ring.to_vec()));
    }
    mesh
}

/// A tier whose only facing facet is a hairline in the profile is labelled in another view,
/// and is not reported.
#[test]
fn a_tier_that_is_a_hairline_in_the_profile_is_labelled_in_another_view() {
    let style = style_of(&["T0", "B", "W"]);
    let views = render_vector_views(
        &slab_mesh(),
        &config(),
        &style,
        &print_with_tiers(&[0, 1, 2]),
    )
    .expect("views");
    let [crown, profile, _, pavilion] = &views;
    let has = |view: &VectorView, text: &str| view.labels.iter().any(|label| label.text == text);
    assert!(!has(profile, "T0"), "a hairline is not labelled");
    assert!(has(profile, "W"));
    assert!(has(crown, "T0"));
    assert!(has(pavilion, "B"));
    for view in &views {
        assert!(
            view.unlabelled.is_empty(),
            "{}: {:?}",
            view.caption,
            view.unlabelled
        );
    }
}

/// The side views of Pentalume hold each tier code at most once. Without the design library
/// the test returns after the `skipped: ...` line that `pleochroma_vault::test_designs`
/// writes; a skipped test is not a pass.
#[test]
fn the_side_views_of_pentalume_hold_each_tier_code_once() {
    check_pentalume_side_views(
        pleochroma_vault::test_designs::library_path().as_deref(),
        &mut std::io::stderr(),
    );
}

/// The side view check on the Pentalume of `library`; `false`, with the skip line written to
/// `report`, when it was not there and nothing was checked.
fn check_pentalume_side_views(
    library: Option<&std::path::Path>,
    report: &mut dyn std::io::Write,
) -> bool {
    let Some((mesh, style, print)) = pentalume_from(library, report) else {
        return false;
    };
    check_side_views_hold_each_code_once(&mesh, &style, &print, &pentalume_config());
    true
}

/// A synthetic five-fold stone on an 80 tooth gear, standing in for Pentalume in a test library.
const SYNTHETIC_PENTAGON: &str = "GemCad 5.0\n\
    g 80 0\n\
    y 5 y\n\
    I 1.54\n\
    H Synthetic pentagon\n\
    a -45 0.85 0 n P 16 32 48 64\n\
    a 90 1 0 n G 16 32 48 64\n\
    a 45 0.85 0 n C 16 32 48 64\n\
    a 0 0.45 n T\n";

/// Without a library the Pentalume check does not run and says it was
/// skipped; with a library that holds the file it runs its assertions and says nothing. Fails
/// when the check returns before the shared library helper, or the helper drops the skip line.
#[test]
fn a_missing_pentalume_skips_visibly_and_a_present_one_runs_the_check() {
    let path = std::env::temp_dir().join(format!(
        "pleochroma_vector_skip_{}.sqlite",
        std::process::id()
    ));
    let mut report = Vec::new();
    assert!(!check_pentalume_side_views(Some(&path), &mut report));
    let line = String::from_utf8(report).expect("the skip line is UTF-8");
    assert!(
        line.starts_with("skipped: Pentalume Sapphire could not be read from"),
        "{line}"
    );

    pleochroma_vault::test_designs::write_library(
        &path,
        pleochroma_vault::test_designs::TestDesign::Pentalume,
        SYNTHETIC_PENTAGON,
    );
    let mut report = Vec::new();
    let ran = check_pentalume_side_views(Some(&path), &mut report);
    std::fs::remove_file(&path).expect("the test library is removed");
    assert!(ran, "the present file reaches the side view assertions");
    assert_eq!(report, [] as [u8; 0]);
}

/// The side views of the round brilliant template, a real design that is always there, hold
/// each tier code at most once.
#[test]
fn the_side_views_of_the_template_hold_each_tier_code_once() {
    let (mesh, style, print) = template_brilliant();
    check_side_views_hold_each_code_once(&mesh, &style, &print, &template_config());
}

/// Asserts that the profile and end views of `mesh` hold no tier code twice and at least three
/// different ones.
fn check_side_views_hold_each_code_once(
    mesh: &SolidMesh,
    style: &DiagramStyle,
    print: &PrintSettings,
    config: &DiagramConfig,
) {
    let views = render_vector_views(mesh, config, style, print).expect("views");
    for view in [&views[1], &views[2]] {
        let mut seen = BTreeSet::new();
        for label in &view.labels {
            assert!(
                seen.insert(label.text.clone()),
                "{} holds {} twice",
                view.caption,
                label.text
            );
        }
        assert!(seen.len() >= 3, "{}: {seen:?}", view.caption);
    }
}

/// Every tier of the standard fixtures is labelled in at least one of the four views, and
/// none is reported.
#[test]
fn every_tier_of_the_standard_fixtures_is_labelled_in_some_view() {
    let octahedron_style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    // Without the library Pentalume is skipped (the skip line is printed); the octahedron and the
    // round brilliant template, a real design that is always there, run.
    let mut cases = Vec::new();
    if let Some((mesh, style, tiers)) = pentalume() {
        cases.push((mesh, style, tiers, pentalume_config()));
    }
    let (template_mesh, template_style, template_tiers) = template_brilliant();
    cases.push((
        template_mesh,
        template_style,
        template_tiers,
        template_config(),
    ));
    cases.push((octahedron(), octahedron_style, print(), config()));
    for (mesh, style, print, config) in &cases {
        let views = render_vector_views(mesh, config, style, print).expect("views");
        let labelled: BTreeSet<&str> = views
            .iter()
            .flat_map(|view| view.labels.iter())
            .map(|label| label.text.as_str())
            .collect();
        // The tiers with a facet in at least one of the four views.
        let drawn_somewhere: BTreeSet<&str> = traced_views(mesh, config, style, print)
            .iter()
            .flat_map(|traced| traced.pieces.iter())
            .filter_map(|piece| style.facet_labels.get(piece.facet_id))
            .map(String::as_str)
            .filter(|text| !text.is_empty())
            .collect();
        assert!(drawn_somewhere.len() >= 3, "{drawn_somewhere:?}");
        for tier in drawn_somewhere {
            assert!(labelled.contains(tier), "no view labels {tier}");
        }
        for view in &views {
            assert!(view.unlabelled.is_empty(), "{}", view.caption);
        }
    }
}
