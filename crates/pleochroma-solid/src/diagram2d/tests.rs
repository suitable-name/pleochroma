//! Unit tests for the panel visibility predicates, the index-wheel screen
//! mapping, full-frame rendering, and meet-marker point resolution.

use super::{
    fill::meet_marker_points,
    layout::{crown_visible, index_azimuth, pavilion_visible, profile_visible, wheel_direction},
    *,
};
use crate::text::{TextMetrics, TextRole, Typesetter};

/// The proportions of the compiled-in fonts, as the diagram works its sizes out from them.
pub(super) fn text_metrics() -> TextMetrics {
    Typesetter::new().expect("the fonts open").metrics()
}
use glam::{DVec3, Vec3};
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

/// "Visible" means "selected by the panel's own facet-visibility predicate" (see the
/// parent module's doc comment). The depth test, not the predicate, hides the far face
/// of a pair.
#[test]
fn cube_visibility_predicates_select_one_crown_facet_and_four_profile_facets() {
    let cube_normals = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    let crown_count = cube_normals.iter().filter(|&&n| crown_visible(n)).count();
    let pavilion_count = cube_normals
        .iter()
        .filter(|&&n| pavilion_visible(n))
        .count();
    let profile_count = cube_normals.iter().filter(|&&n| profile_visible(n)).count();

    assert_eq!(crown_count, 1, "only +Y should read as crown-facing");
    assert_eq!(pavilion_count, 1, "only -Y should read as pavilion-facing");
    assert_eq!(
        profile_count, 4,
        "the four vertical faces (+-X, +-Z) should all read as profile-facing"
    );
}

/// Gear 96, no index offset: index 0 must land at 12 o'clock
/// (straight up) on the crown panel, and index 24 (a quarter turn) at 3
/// o'clock -- see the parent module's doc comment for why crown sweeps clockwise.
#[test]
fn crown_index_wheel_places_index_0_at_top_and_index_24_at_three_oclock() {
    let phi0 = index_azimuth(0.0, 0.0, 96);
    let phi24 = index_azimuth(24.0, 0.0, 96);

    let (right0, up0) = wheel_direction(phi0, false);
    assert!(
        right0.abs() < 1e-5,
        "index 0 must have no horizontal offset"
    );
    assert!(up0 > 0.99, "index 0 must point straight up (screen_up > 0)");

    let (right24, up24) = wheel_direction(phi24, false);
    assert!(
        right24 > 0.99,
        "index 24 must point straight right (3 o'clock)"
    );
    assert!(up24.abs() < 1e-5, "index 24 must have no vertical offset");
}

/// The pavilion panel mirrors the horizontal axis, so the same index lands on
/// the OPPOSITE side (9 o'clock instead of 3 o'clock) while index 0 stays at
/// the top on both panels.
#[test]
fn pavilion_index_wheel_mirrors_the_horizontal_axis() {
    let phi24 = index_azimuth(24.0, 0.0, 96);
    let (right24, up24) = wheel_direction(phi24, true);
    assert!(
        right24 < -0.99,
        "index 24 must point left (9 o'clock) when mirrored"
    );
    assert!(up24.abs() < 1e-5);
}

/// A closed box's crown/pavilion/profile panels each pick back the expected
/// facet id at their own panel center -- the pick-buffer round trip the
/// hover/click wiring depends on.
#[test]
fn pick_buffer_round_trips_each_panels_center_to_the_right_facet() {
    let mesh = match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    };
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: true,
    };
    let style = DiagramStyle::default();
    let frame = render_diagram(&mesh, &config, &style);

    // Panel centers sit at column midpoints (300 / 3 = 100px per column).
    assert_eq!(
        frame.pick_at(50, 60),
        Some(2),
        "crown panel center must show the +Y facet (id 2)"
    );
    assert_eq!(
        frame.pick_at(150, 60),
        Some(3),
        "pavilion panel center must show the -Y facet (id 3)"
    );
    assert_eq!(
        frame.pick_at(250, 60),
        Some(4),
        "profile panel center must show the nearer of +-Z (id 4, +Z)"
    );

    assert_eq!(frame.panel_at(50, 60), Some(PanelKind::Crown));
    assert_eq!(frame.panel_at(150, 60), Some(PanelKind::Pavilion));
    assert_eq!(frame.panel_at(250, 60), Some(PanelKind::Profile));
}

/// The end view looks from world `-X`: the profile centre shows the `+Z` face (id 4), the end
/// view's centre shows the `-X` face (id 1), and the picked facet ids are the box's own.
#[test]
fn the_end_view_looks_from_minus_x_and_keeps_the_facet_ids() {
    let mesh = match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    };
    let config = DiagramConfig {
        width: 200,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: true,
    };
    let style = DiagramStyle::default();
    let profile = render_diagram_single_panel(&mesh, &config, &style, PanelKind::Profile);
    assert_eq!(profile.pick_at(100, 60), Some(4), "profile: the +Z face");
    let end = render_diagram_end_view(&mesh, &config, &style);
    assert_eq!(end.pick_at(100, 60), Some(1), "end view: the -X face");
    assert_eq!(end.panel_at(100, 60), Some(PanelKind::Profile));
    assert!(end.layout.enlarged, "one panel fills the frame");
}

/// A frame with a zero side is an empty frame for every entry point, with or without a stone:
/// the size as given, no pixel, no panel in the empty frame, and no hit answers. Fails when a
/// zero-sized frame allocates pixels, paints into them or answers a pick.
#[test]
fn an_empty_or_zero_sized_config_draws_nothing_and_answers_nothing() {
    let style = DiagramStyle::default();
    for mesh in [SolidMesh::default(), box_mesh()] {
        for (width, height) in [(0, 0), (0, 120), (120, 0)] {
            let config = DiagramConfig {
                width,
                height,
                gear_teeth: 96,
                gear_index_offset: 0.0,
                symmetry_order: 8,
                mirror: false,
            };
            let frames = vec![
                render_diagram(&mesh, &config, &style),
                render_diagram_single_panel(&mesh, &config, &style, PanelKind::Crown),
                render_diagram_end_view(&mesh, &config, &style),
            ];
            for frame in &frames {
                let at = format!("{width}x{height}");
                assert_eq!((frame.width, frame.height), (width, height), "{at}");
                assert_eq!(frame.color.len(), 0, "{at}: pixels");
                assert_eq!(frame.pick().len(), 0, "{at}: pick buffer");
                assert_eq!(frame.pick_at(0, 0), None, "{at}");
                assert_eq!(frame.tooth_at(0, 0), None, "{at}");
                assert_eq!(frame.panel_at(0, 0), None, "{at}");
            }
        }
        let empty = DiagramConfig {
            width: 0,
            height: 0,
            ..box_config()
        };
        assert_eq!(render_diagram(&mesh, &empty, &style).layout.panels.len(), 0);
    }
}

/// The inclusive pixel bounds `(min_x, min_y, max_x, max_y)` of the non-zero entries of
/// `buffer`, a row-major buffer `width` pixels wide; `None` when every entry is zero.
fn bounds_of(buffer: &[u32], width: u32) -> Option<(u32, u32, u32, u32)> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for (index, _) in buffer.iter().enumerate().filter(|&(_, &value)| value != 0) {
        let x = u32::try_from(index % width as usize).expect("a column fits in u32");
        let y = u32::try_from(index / width as usize).expect("a row fits in u32");
        bounds = Some(bounds.map_or((x, y, x, y), |(x0, y0, x1, y1)| {
            (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
        }));
    }
    bounds
}

/// How many pixels of `pick` that lie in the inclusive `clip` carry a facet.
fn stone_pixels_in(frame: &DiagramFrame, clip: (i32, i32, i32, i32)) -> usize {
    let (left, top, right, bottom) = clip;
    let mut count = 0;
    for y in top.max(0)..=bottom {
        for x in left.max(0)..=right {
            if frame
                .pick_at(x.cast_unsigned(), y.cast_unsigned())
                .is_some()
            {
                count += 1;
            }
        }
    }
    count
}

/// A frame of any size draws, including frames narrower than a two-digit tooth number:
/// the numbers are pulled inside their column with `keep_inside`. Every frame has the size asked
/// for, a pixel buffer of exactly that size and panel clips inside the frame; where a panel has
/// room (a column at least 11 px wide, a frame at least 40 px tall) its stone is painted.
/// Fails when a size gives a buffer of another length, a clip outside the frame, or a column
/// that paints nothing although it has room.
#[test]
fn a_tiny_frame_keeps_its_size_and_paints_what_fits() {
    let mesh = box_mesh();
    let style = DiagramStyle::default();
    for (width, height) in [
        (1, 1),
        (2, 2),
        (5, 5),
        (6, 40),
        (16, 16),
        (30, 10),
        (33, 300),
        (299, 299),
        (300, 300),
        (301, 40),
        (900, 300),
    ] {
        let config = DiagramConfig {
            width,
            height,
            ..box_config()
        };
        let at = format!("{width}x{height}");
        let pixel_bytes = width as usize * height as usize * 4;
        let roomy = width >= 33 && height >= 40;
        let three = render_diagram(&mesh, &config, &style);
        assert_eq!((three.width, three.height), (width, height), "{at}");
        assert_eq!(three.color.len(), pixel_bytes, "{at}");
        assert_eq!(three.layout.panels.len(), 3, "{at}");
        for panel in &three.layout.panels {
            let (left, top, right, bottom) = panel.clip;
            assert!(
                left >= 0
                    && top >= 0
                    && right < width.cast_signed()
                    && bottom < height.cast_signed(),
                "{at}: {:?} clip {:?} leaves the frame",
                panel.kind,
                panel.clip
            );
            if roomy {
                assert!(
                    stone_pixels_in(&three, panel.clip) > 0,
                    "{at}: {:?} paints nothing",
                    panel.kind
                );
            }
        }
        for panel in [PanelKind::Crown, PanelKind::Pavilion, PanelKind::Profile] {
            let single = render_diagram_single_panel(&mesh, &config, &style, panel);
            assert_eq!((single.width, single.height), (width, height), "{at}");
            assert_eq!(single.color.len(), pixel_bytes, "{at}");
            assert_eq!(single.layout.panels.len(), 1, "{at}");
            assert!(single.layout.enlarged, "{at}");
            assert_eq!(single.layout.panels[0].kind, panel, "{at}");
            if roomy {
                let whole = (0, 0, width.cast_signed() - 1, height.cast_signed() - 1);
                assert!(stone_pixels_in(&single, whole) > 0, "{at}: {panel:?}");
            }
        }
    }
}

/// The enlarged panel must fill the WHOLE frame width, not the one-third
/// column [`render_diagram`] gives it -- otherwise "enlarge this panel"
/// would just be a relabeled crop of the existing image.
#[test]
fn render_diagram_single_panel_fills_the_whole_frame() {
    let mesh = match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    };
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: false,
    };
    let style = DiagramStyle::default();
    let frame = render_diagram_single_panel(&mesh, &config, &style, PanelKind::Crown);

    // The crown panel's own center, now the FRAME's center (150, 60) rather
    // than a one-third column's (50, 60) -- see `render_diagram`'s own
    // matching assertion at column-center (50, 60).
    assert_eq!(
        frame.pick_at(150, 60),
        Some(2),
        "the enlarged panel's own center must show the +Y facet"
    );
    assert_eq!(frame.panel_at(150, 60), Some(PanelKind::Crown));
    // The one panel owns every pixel of the frame, background included.
    for (x, y) in [(0, 0), (299, 0), (0, 119), (299, 119), (200, 60), (299, 60)] {
        assert_eq!(frame.panel_at(x, y), Some(PanelKind::Crown), "({x}, {y})");
    }
    let panel = frame
        .layout
        .panel(PanelKind::Crown)
        .expect("the enlarged panel");
    assert_eq!(panel.clip, (0, 0, 299, 119), "the clip is the whole frame");
    assert!((panel.center_x - 150.0).abs() < 1e-3);

    // The stone is the top face, a square two world units across, centred on the frame's centre
    // and as large as the panel's scale makes it: a one-third column would put it at x = 50.
    let (min_x, min_y, max_x, max_y) =
        bounds_of(frame.pick(), config.width).expect("the stone is painted");
    let side = 2.0 * panel.scale;
    for (name, low, high, centre) in [
        ("x", min_x, max_x, panel.center_x),
        ("y", min_y, max_y, panel.center_y),
    ] {
        let extent = (high - low + 1) as f32;
        assert!(
            (extent - side).abs() <= 2.0,
            "{name}: {extent} px, expected {side}"
        );
        let middle = (low + high) as f32 / 2.0;
        assert!(
            (middle - centre).abs() <= 1.0,
            "{name}: centre {middle}, expected {centre}"
        );
    }
    // The index wheel spans the frame around the same centre, a ring of `wheel_radius_px`.
    let (left, _, right, _) =
        bounds_of(frame.tooth(), config.width).expect("the wheel has hit regions");
    assert!(
        (right - left) as f32 >= 1.8 * panel.wheel_radius_px,
        "the wheel spans {left}..{right}, radius {}",
        panel.wheel_radius_px
    );
    assert!(
        ((left + right) as f32 / 2.0 - panel.center_x).abs() <= 4.0,
        "the wheel is centred at {}",
        (left + right) as f32 / 2.0
    );
}

/// [`meet_marker_points`] must find the actual shared vertices between two
/// touching facets, not merely trust that a candidate pair (from
/// `FacetMap::meeting_facet_pairs`) really touches.
#[test]
fn meet_marker_points_finds_the_shared_edge_between_two_touching_facets() {
    let mesh = match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    };
    // Facet 0 (+X) and facet 2 (+Y) share the edge x=1, y=0.6, z in [-1, 1] --
    // two corners, (1, 0.6, -1) and (1, 0.6, 1).
    let points = meet_marker_points(&mesh, &[(0, 2)], 1e-4);
    assert_eq!(points.len(), 2, "got: {points:?}");
    for expected_z in [-1.0, 1.0] {
        assert!(
            points.iter().any(|p| (p.x - 1.0).abs() < 1e-6
                && (p.y - 0.6).abs() < 1e-6
                && (p.z - expected_z).abs() < 1e-6),
            "expected a marker at z={expected_z}, got: {points:?}"
        );
    }

    // An unrelated pair (facets that never touch) must find nothing.
    assert_eq!(meet_marker_points(&mesh, &[(0, 1)], 1e-4).len(), 0);
}

/// A one-piece "tool" mesh: a square at `y = 0` with facet id 0 whose piece normal is
/// `(0, normal_y, 0)`. Built by hand so the test pins the visibility rule, not any
/// tool tessellation.
fn tool_piece_mesh(normal_y: f64) -> SolidMesh {
    let normal = DVec3::new(0.0, normal_y, 0.0);
    let ring = vec![
        DVec3::new(-0.5, 0.0, -0.5),
        DVec3::new(-0.5, 0.0, 0.5),
        DVec3::new(0.5, 0.0, 0.5),
        DVec3::new(0.5, 0.0, -0.5),
    ];
    let mut mesh = SolidMesh::default();
    for &corner in &ring {
        mesh.positions.push(corner);
        mesh.normals.push(normal);
        mesh.facet_id.push(0);
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    mesh.rings.push((0, ring));
    mesh.piece_normals = Some(vec![normal]);
    mesh.edge_visible = Some(vec![vec![true; 4]]);
    mesh
}

#[test]
fn diagram_hides_undercut_tool_pieces_from_the_opposite_panel() {
    use pleochroma::geometry::meet_solver::Block;
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: true,
    };
    let pavilion_tool = DiagramStyle {
        tool_facet_block: vec![Some(Block::Pavilion)],
        ..DiagramStyle::default()
    };
    let crown_tool = DiagramStyle {
        tool_facet_block: vec![Some(Block::Crown)],
        ..DiagramStyle::default()
    };

    // An undercut wall of a pavilion tool: its normal points UP, which the crown
    // panel's normal test alone would accept.
    let undercut = tool_piece_mesh(1.0);
    let hidden = render_diagram(&undercut, &config, &pavilion_tool);
    assert_eq!(
        hidden.pick_at(50, 60),
        None,
        "a pavilion tool's upward-facing piece must not show on the crown panel"
    );
    let shown = render_diagram(&undercut, &config, &crown_tool);
    assert_eq!(
        shown.pick_at(50, 60),
        Some(0),
        "the same piece does show for a crown-block tool"
    );
    // A flat facet (no block entry) with the same normal is unaffected.
    let flat = render_diagram(&undercut, &config, &DiagramStyle::default());
    assert_eq!(flat.pick_at(50, 60), Some(0));

    // The ordinary pavilion wall: facing down, in its own block's panel.
    let wall = tool_piece_mesh(-1.0);
    let on_pavilion = render_diagram(&wall, &config, &pavilion_tool);
    assert_eq!(on_pavilion.pick_at(150, 60), Some(0));
    let on_crown_block = render_diagram(&wall, &config, &crown_tool);
    assert_eq!(
        on_crown_block.pick_at(150, 60),
        None,
        "a crown tool's piece never shows on the pavilion panel"
    );
}

/// The closed box the layout and outline tests draw: facet 0 is +X, 2 is +Y (crown),
/// 3 is -Y (pavilion), 4 is +Z.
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

fn box_config() -> DiagramConfig {
    DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 1.5,
        symmetry_order: 8,
        mirror: true,
    }
}

/// How many pixels of `frame` are exactly `rgb` (alpha ignored).
fn pixels_of_color(frame: &DiagramFrame, rgb: [u8; 3]) -> usize {
    let (pixels, _remainder) = frame.color.as_chunks::<4>();
    pixels.iter().filter(|px| px[..3] == rgb).count()
}

/// The RGBA pixel of `frame` at (`x`, `y`).
fn pixel_at(frame: &DiagramFrame, x: u32, y: u32) -> [u8; 4] {
    let at = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.color[at],
        frame.color[at + 1],
        frame.color[at + 2],
        frame.color[at + 3],
    ]
}

#[test]
fn the_three_panel_frame_carries_its_layout() {
    let config = box_config();
    let frame = render_diagram(&box_mesh(), &config, &DiagramStyle::default());
    let layout = &frame.layout;

    assert!(!layout.enlarged);
    assert_eq!(layout.gear_teeth, 96);
    assert!((layout.gear_index_offset - 1.5).abs() < 1e-12);
    let kinds: Vec<PanelKind> = layout.panels.iter().map(|panel| panel.kind).collect();
    assert_eq!(
        kinds,
        [PanelKind::Crown, PanelKind::Pavilion, PanelKind::Profile]
    );
    // Columns of 100 px: the centres are the column midpoints, and the clip rectangles
    // tile the frame without a gap or an overlap.
    for (index, panel) in layout.panels.iter().enumerate() {
        assert!((panel.center_x - 100.0_f32.mul_add(index as f32, 50.0)).abs() < 1e-3);
        assert!(panel.scale > 0.0 && panel.wheel_radius_px > 0.0);
        let column = i32::try_from(index).expect("a panel index fits in i32");
        assert_eq!(panel.clip.0, 100 * column);
        assert_eq!(panel.clip.2, 100 * (column + 1) - 1);
    }
    assert_eq!(layout.panel(PanelKind::Pavilion), Some(&layout.panels[1]));
}

#[test]
fn panel_at_finds_the_column_a_pixel_is_in() {
    let frame = render_diagram(&box_mesh(), &box_config(), &DiagramStyle::default());
    let layout = &frame.layout;
    let kind_at = |x: f32, y: f32| layout.panel_at(x, y).map(|panel| panel.kind);
    assert_eq!(kind_at(0.0, 0.0), Some(PanelKind::Crown));
    assert_eq!(kind_at(99.9, 119.9), Some(PanelKind::Crown));
    assert_eq!(kind_at(100.0, 60.0), Some(PanelKind::Pavilion));
    assert_eq!(kind_at(250.0, 60.0), Some(PanelKind::Profile));
    assert_eq!(kind_at(299.9, 0.0), Some(PanelKind::Profile));
    assert_eq!(kind_at(300.0, 60.0), None, "right of the frame");
    assert_eq!(kind_at(-0.5, 60.0), None, "left of the frame");
    assert_eq!(kind_at(50.0, 120.0), None, "below the frame");
    assert_eq!(DiagramLayout::default().panel_at(10.0, 10.0), None);
}

#[test]
fn an_enlarged_frame_carries_one_panel_spanning_the_frame() {
    let frame = render_diagram_single_panel(
        &box_mesh(),
        &box_config(),
        &DiagramStyle::default(),
        PanelKind::Pavilion,
    );
    let layout = &frame.layout;
    assert!(layout.enlarged);
    assert_eq!(layout.panels.len(), 1);
    assert!(layout.panel(PanelKind::Crown).is_none());
    let panel = layout
        .panel(PanelKind::Pavilion)
        .expect("the enlarged panel");
    assert!(
        (panel.center_x - 150.0).abs() < 1e-3,
        "the frame's own centre"
    );
    assert_eq!(panel.clip.0, 0);
    assert_eq!(panel.clip.2, 299);
    assert_eq!(layout.gear_teeth, 96);
}

#[test]
fn an_empty_frame_has_no_panels() {
    let config = DiagramConfig {
        width: 0,
        height: 0,
        ..box_config()
    };
    let frame = render_diagram(&SolidMesh::default(), &config, &DiagramStyle::default());
    assert_eq!(frame.layout.panels.len(), 0);
}

#[test]
fn project_point_lands_on_the_pixels_the_panel_drew() {
    let frame = render_diagram(&box_mesh(), &box_config(), &DiagramStyle::default());
    let layout = &frame.layout;
    let crown = layout.panel(PanelKind::Crown).expect("crown");
    let pavilion = layout.panel(PanelKind::Pavilion).expect("pavilion");
    let profile = layout.panel(PanelKind::Profile).expect("profile");

    // The axis is the centre of the crown and pavilion panels.
    let (x, y, _) = project_point(DVec3::ZERO, crown);
    assert!((x - crown.center_x).abs() < 1e-4 && (y - crown.center_y).abs() < 1e-4);

    // Crown looks down -Y with +X up the screen and +Z to the right; the pavilion
    // mirrors the horizontal axis; the profile has +X to the right and +Y up.
    let side = DVec3::new(0.5, 0.0, 0.25);
    let (cx, cy, _) = project_point(side, crown);
    assert!((cx - 0.25_f32.mul_add(crown.scale, crown.center_x)).abs() < 1e-3);
    assert!((cy - 0.5_f32.mul_add(-crown.scale, crown.center_y)).abs() < 1e-3);
    let (px, py, _) = project_point(side, pavilion);
    assert!((px - 0.25_f32.mul_add(-pavilion.scale, pavilion.center_x)).abs() < 1e-3);
    assert!((py - cy + (crown.center_y - pavilion.center_y)).abs() < 1e-3);
    let (sx, sy, _) = project_point(DVec3::new(0.5, 0.3, 0.0), profile);
    assert!((sx - 0.5_f32.mul_add(profile.scale, profile.center_x)).abs() < 1e-3);
    assert!((sy - 0.3_f32.mul_add(-profile.scale, profile.center_y)).abs() < 1e-3);

    // A point on the +Y face, projected on the crown panel, picks that facet back.
    let (fx, fy, _) = project_point(DVec3::new(0.2, 0.6, 0.2), crown);
    // The projected point lies inside the frame, so it is a small non-negative pixel.
    let pixel = |value: f32| {
        u32::try_from(crate::stroke::floor_to_i32(value)).expect("a pixel inside the frame")
    };
    let (crown_col, crown_row) = (pixel(fx), pixel(fy));
    assert_eq!(frame.pick_at(crown_col, crown_row), Some(2));
    let (bx, by, _) = project_point(DVec3::new(0.2, -0.6, 0.2), pavilion);
    let (pavilion_col, pavilion_row) = (pixel(bx), pixel(by));
    assert_eq!(frame.pick_at(pavilion_col, pavilion_row), Some(3));
}

#[test]
fn a_panel_kind_shows_the_facets_its_visibility_predicate_selects() {
    assert!(PanelKind::Crown.shows(Vec3::Y));
    assert!(!PanelKind::Crown.shows(Vec3::NEG_Y));
    assert!(PanelKind::Pavilion.shows(Vec3::NEG_Y));
    assert!(!PanelKind::Pavilion.shows(Vec3::Y));
    assert!(PanelKind::Profile.shows(Vec3::X));
    assert!(PanelKind::Profile.shows(Vec3::new(0.3, 0.9, 0.3).normalize()));
    assert!(!PanelKind::Profile.shows(Vec3::Y));
    // A girdle facet (no vertical component) is on neither wheel panel.
    assert!(!PanelKind::Crown.shows(Vec3::X) && !PanelKind::Pavilion.shows(Vec3::X));
}

#[test]
fn a_moved_facet_is_outlined_in_the_moved_color() {
    let mesh = box_mesh();
    let config = box_config();
    let plain = DiagramStyle::default();
    let moved_color = plain.moved_color;
    assert_eq!(
        pixels_of_color(&render_diagram(&mesh, &config, &plain), moved_color),
        0,
        "nothing is outlined before a drag moves a tier"
    );

    let moved = DiagramStyle {
        moved: vec![2],
        ..DiagramStyle::default()
    };
    assert!(
        pixels_of_color(&render_diagram(&mesh, &config, &moved), moved_color) > 0,
        "the crown facet in `moved` gets the moved outline"
    );

    // A selection keeps its own outline on a facet that is also in `moved`.
    let selected_too = DiagramStyle {
        moved: vec![2],
        selected: vec![false, false, true, false, false, false],
        ..DiagramStyle::default()
    };
    assert_eq!(
        pixels_of_color(&render_diagram(&mesh, &config, &selected_too), moved_color),
        0,
        "the selected outline wins the facet's edges"
    );
}

/// A viewport-sized frame (at least `LARGE_FRAME_MIN_HEIGHT` tall) draws each caption
/// scaled up and under its own panel, inside the panel's column, clear of the top edge the
/// viewport's border and toolbar cover; the tooth numbers stay inside their columns.
#[test]
fn a_large_frame_sets_each_caption_under_its_panel_and_scaled_up() {
    let config = DiagramConfig {
        width: 850,
        height: 856,
        ..box_config()
    };
    let style = DiagramStyle {
        display_scale: 2.0,
        ..DiagramStyle::default()
    };
    let frame = render_diagram(&box_mesh(), &config, &style);
    let metrics = text_metrics();
    let band = metrics.caption_band(style.display_scale);
    // At twice the factor the capitals are twice the table's 13 px size times the cap ratio.
    assert!((band.cap - metrics.cap_height_px(TextRole::PanelCaption, 2.0)).abs() < 1e-3);

    for panel in &frame.layout.panels {
        let top = layout::caption_y(panel, config.height, band);
        // Under the panel's own picture, inside the frame, and not on the top edge.
        assert!(
            top > panel.center_y,
            "{:?} caption sits under the panel",
            panel.kind
        );
        assert!(top + band.row <= config.height as f32 - 7.0);
        // The caption's ink exists in the caption's own rows, inside the panel's column.
        let (left, _, right, _) = panel.clip;
        let found = (0..config.height)
            .filter(|&y| (y as f32) >= top - 1.0 && (y as f32) <= top + band.row)
            .any(|y| {
                (left..=right).any(|x| pixel_at(&frame, x.cast_unsigned(), y) != style.background)
            });
        assert!(found, "{:?} caption is drawn in its rows", panel.kind);
    }
    // Nothing is drawn in the top 7 rows: the viewport border would cut a caption drawn there.
    for y in 0..7u32 {
        for x in 0..config.width {
            assert_eq!(pixel_at(&frame, x, y), style.background, "({x}, {y})");
        }
    }
}

/// A stone much deeper below the girdle plane than above it: in a viewport-sized frame the
/// whole profile, down to the deepest point, stays above the profile caption.
#[test]
fn a_large_frame_keeps_a_deep_profile_above_its_caption() {
    let mesh = match build_solid_mesh(&[
        (DVec3::X, 0.5),
        (DVec3::NEG_X, 0.5),
        (DVec3::Y, 0.2),
        (DVec3::NEG_Y, 1.6),
        (DVec3::Z, 0.5),
        (DVec3::NEG_Z, 0.5),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("deep-box fixture must close: {other:?}"),
    };
    let config = DiagramConfig {
        width: 850,
        height: 856,
        ..box_config()
    };
    let frame = render_diagram(&mesh, &config, &DiagramStyle::default());
    let profile = frame.layout.panel(PanelKind::Profile).expect("profile");
    let caption_top = layout::caption_y(profile, config.height, text_metrics().caption_band(1.0));
    for (name, y) in [("deepest", -1.6), ("highest", 0.2)] {
        let (_, screen_y, _) = layout::profile_project(DVec3::new(0.0, y, 0.0), profile);
        assert!(
            screen_y < caption_top,
            "the {name} point of the profile ({screen_y}) is above the caption ({caption_top})"
        );
        assert!(screen_y > 0.0, "the {name} point is inside the frame");
    }
}

/// A small frame keeps the caption on row 2 at glyph size and the unscaled wheel radius.
#[test]
fn a_small_frame_keeps_the_original_caption_row_and_wheel() {
    let frame = render_diagram(&box_mesh(), &box_config(), &DiagramStyle::default());
    for panel in &frame.layout.panels {
        let band = text_metrics().caption_band(1.0);
        assert!((layout::caption_y(panel, 120, band) - 2.0).abs() < 1e-6);
    }
    let crown = frame.layout.panel(PanelKind::Crown).expect("crown");
    // 300x120: 100 px columns, a 10 px caption row, so a 100 px box and a 0.86 ring.
    assert!((crown.wheel_radius_px - 43.0).abs() < 1e-3);
}
