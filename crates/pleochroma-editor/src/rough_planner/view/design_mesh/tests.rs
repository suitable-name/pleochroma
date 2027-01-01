use super::*;
use pleochroma::geometry::stone_metrics::build_solid_mesh;

/// The six planes of an axis-aligned box `[-hx, hx] x [-hy, hy] x [-hz, hz]`.
fn box_planes(half: DVec3) -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, half.x),
        (DVec3::NEG_X, half.x),
        (DVec3::Y, half.y),
        (DVec3::NEG_Y, half.y),
        (DVec3::Z, half.z),
        (DVec3::NEG_Z, half.z),
    ]
}

/// The same box turned by `degrees` about y and moved by `shift`.
fn turned_box(half: DVec3, degrees: f64, shift: DVec3) -> Vec<(DVec3, f64)> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |v: DVec3| {
        DVec3::new(
            v.x.mul_add(cos, v.z * sin),
            v.y,
            (-v.x).mul_add(sin, v.z * cos),
        )
    };
    box_planes(half)
        .into_iter()
        .map(|(n, m)| {
            let turned = turn(n);
            (turned, m + turned.dot(shift))
        })
        .collect()
}

fn bounds(mesh: &DesignMesh) -> (DVec3, DVec3) {
    let (mut low, mut high) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for facet in &mesh.facets {
        for &p in &facet.ring {
            low = low.min(p);
            high = high.max(p);
        }
    }
    (low, high)
}

#[test]
fn a_turned_box_gets_its_width_on_x_and_its_length_on_z_and_is_centred() {
    // 2 wide, 3 tall, 6 long, turned 30 degrees and moved off the origin.
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::new(0.7, 0.2, -0.4));
    let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    let (low, high) = bounds(&mesh);
    assert!((low + high).length() < 1e-9, "bounding box is centered");
    // The frame comes from f32-rounded corners (like the planner's cached hull), so the
    // box is axis-aligned to about 1e-7 rad.
    assert!((high - low - DVec3::new(2.0, 3.0, 6.0)).length() < 1e-5);
    assert_eq!(mesh.facets.len(), 6);
}

/// The placement comes from the same solve as the mesh; it carries the mesh to its own frame.
#[test]
fn the_placement_is_the_one_the_mesh_was_solved_with() {
    let shift = DVec3::new(0.7, 0.2, -0.4);
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, shift);
    let (mesh, placement) = solve_design(&planes, &[]).expect("a box closes");
    let alone = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    assert_eq!(mesh.facets.len(), alone.facets.len());
    assert!((mesh.caliper_width() - alone.caliper_width()).abs() < 1e-12);
    // The box centre, turned into the caliper frame, is the placement's centre.
    let centre = DVec3::from_array(to_caliper_frame(shift.to_array(), placement.width_dir));
    assert!(
        (DVec3::from_array(placement.centre_units) - centre).length() < 1e-5,
        "{:?} against {centre:?}",
        placement.centre_units
    );
    assert!(solve_design(&[], &[]).is_none());
}

#[test]
fn the_caliper_width_is_the_extent_along_x() {
    // The box is 2 wide (x), 3 tall, 6 long, so the width is its 2 units.
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::ZERO);
    let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    assert!((mesh.caliper_width() - 2.0).abs() < 1e-5);
    assert!(DesignMesh { facets: Vec::new() }.caliper_width().abs() < f64::EPSILON);
}

/// The width that anchors the editor's millimetres is the caliper width, the box's own 2,
/// however the design is turned about the vertical axis in its own frame.
#[test]
fn the_anchor_width_is_the_caliper_width_at_every_turn() {
    for turn in [0.0, 10.0, 30.0, 45.0, 77.5] {
        let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), turn, DVec3::new(0.7, 0.2, -0.4));
        let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
        assert!(
            (mesh.caliper_width() - 2.0).abs() < 1e-5,
            "turned {turn}: {}",
            mesh.caliper_width()
        );
    }
}

#[test]
fn facet_normals_stay_unit_and_point_away_from_the_centre() {
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::ZERO);
    let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    for facet in &mesh.facets {
        assert!((facet.normal.length() - 1.0).abs() < 1e-9);
        let mid = facet.ring.iter().copied().sum::<DVec3>() / facet.ring.len() as f64;
        assert!(facet.normal.dot(mid) > 0.0, "outward normal");
    }
}

#[test]
fn the_caliper_frame_agrees_with_the_hull_pipeline_on_a_turned_box() {
    // The planner's own hull rotation (`rotate_into_caliper_frame`) applied to
    // the box's vertices as the vault stores them (f32) must give the same bounding
    // box, and the same centre to subtract, as this mesh (to the f32 rounding).
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::new(0.7, 0.2, -0.4));
    let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    let SolidStatus::Closed(raw) = build_solid_mesh(&planes) else {
        panic!("a box closes");
    };
    // Deliberate round trip through f32 to get the value the f32 GPU mesh stores.
    let corners: Vec<[f64; 3]> = raw
        .rings
        .iter()
        .flat_map(|(_, r)| {
            r.iter().map(|p| {
                p.to_array()
                    .map(|c| f64::from(pleochroma::cast::f64_to_f32(c)))
            })
        })
        .collect();
    let hull = rotate_into_caliper_frame(&corners).expect("outline");
    let hull_size = hull.size();
    let (mesh_low, mesh_high) = bounds(&mesh);
    let mesh_size = (mesh_high - mesh_low).to_array();
    for axis in 0..3 {
        assert!(
            (hull_size[axis] - mesh_size[axis]).abs() < 1e-5,
            "axis {axis}: hull {} vs mesh {}",
            hull_size[axis],
            mesh_size[axis]
        );
    }
    // Every mesh corner is a hull corner minus the hull's centre.
    let centre = DVec3::from_array(hull.centre());
    let hull_corners: Vec<DVec3> = hull
        .vertices
        .iter()
        .map(|&v| DVec3::from_array(v) - centre)
        .collect();
    for facet in &mesh.facets {
        for &corner in &facet.ring {
            assert!(
                hull_corners.iter().any(|&h| (h - corner).length() < 1e-5),
                "mesh corner {corner:?} is not a centered hull corner"
            );
        }
    }
    // And it is the design's own shape: 2 wide (x), 3 tall (y), 6 long (z).
    assert!((mesh_size[0] - 2.0).abs() < 1e-5 && (mesh_size[1] - 3.0).abs() < 1e-5);
    assert!((mesh_size[2] - 6.0).abs() < 1e-5);
}

#[test]
fn a_tied_outline_is_turned_the_way_the_stored_f32_hull_is() {
    // A square outline has four equal caliper widths, so which edge the frame follows
    // is decided by rounding noise. The mesh must follow the edge the f32 hull picks.
    let planes = turned_box(DVec3::new(1.5, 1.0, 1.5), 17.0, DVec3::new(9.3, 0.1, -4.7));
    let mesh = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    let SolidStatus::Closed(raw) = build_solid_mesh(&planes) else {
        panic!("a box closes");
    };
    // Deliberate round trip through f32 to get the value the f32 GPU mesh stores.
    let stored: Vec<[f64; 3]> = raw
        .rings
        .iter()
        .flat_map(|(_, r)| {
            r.iter().map(|p| {
                p.to_array()
                    .map(|c| f64::from(pleochroma::cast::f64_to_f32(c)))
            })
        })
        .collect();
    let hull = rotate_into_caliper_frame(&stored).expect("outline");
    // The facet whose outward normal points along the caliper width direction in the
    // design frame is the +x facet of the mesh.
    let [wx, wz] = hull.width_dir;
    let along_width = mesh
        .facets
        .iter()
        .filter(|facet| facet.normal.x > 0.999)
        .count();
    assert_eq!(along_width, 1, "one facet faces +x of the caliper frame");
    // Turning the +x mesh normal back into the design frame gives the hull's width
    // direction (a proper rotation about y: x -> (wx, 0, wz)).
    let facet = mesh
        .facets
        .iter()
        .find(|facet| facet.normal.x > 0.999)
        .expect("a +x facet");
    let back = DVec3::new(
        facet.normal.x.mul_add(wx, -facet.normal.z * wz),
        facet.normal.y,
        facet.normal.x.mul_add(wz, facet.normal.z * wx),
    );
    assert!(
        (back - DVec3::new(wx, 0.0, wz)).length() < 1e-5,
        "the mesh's width axis {back:?} is the hull's {wx}, {wz}"
    );
}

#[test]
fn a_concave_design_is_drawn_with_its_tool_cuts_in_the_flat_stones_frame() {
    // A ball dimple (radius 0.5) in the top face of a box turned 30 degrees. The dimple
    // sits inside the outline, so the carved hull is the flat box's and so are the frame
    // and the centre.
    let planes = turned_box(DVec3::new(1.0, 1.5, 3.0), 30.0, DVec3::new(0.7, 0.2, -0.4));
    let top = planes[2];
    let on_top = top.0 * top.1;
    // The tool primitive is uploaded as f32 GPU data; test coordinates are small.
    let to_f32 = pleochroma::cast::f64_to_f32;
    let tool = ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [to_f32(on_top.x), to_f32(on_top.y), to_f32(on_top.z), 0.5],
        axis: [0.0, 1.0, 0.0, 0.0],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    };
    let flat = design_mesh_from_planes(&planes, &[]).expect("a box closes");
    let carved = design_mesh_from_planes(&planes, &[tool]).expect("a carved box closes");
    assert!(
        carved.facets.len() > flat.facets.len(),
        "the dimple adds pieces: {} vs {}",
        carved.facets.len(),
        flat.facets.len()
    );
    let ((flat_low, flat_high), (low, high)) = (bounds(&flat), bounds(&carved));
    // The carved mesh snaps clipped pieces to a 1e-9.W grid and the tool is stored
    // in f32, so the boxes agree to rounding, not bit for bit.
    assert!(
        (flat_low - low).length() < 1e-6 && (flat_high - high).length() < 1e-6,
        "carved bounds {low:?}..{high:?} differ from flat {flat_low:?}..{flat_high:?}"
    );
    for facet in &carved.facets {
        assert!((facet.normal.length() - 1.0).abs() < 1e-9);
        let drawn = facet
            .edge_drawn
            .as_ref()
            .expect("a concave mesh has edge flags");
        assert_eq!(drawn.len(), facet.ring.len());
    }
    assert!(
        flat.facets.iter().all(|f| f.edge_drawn.is_none()),
        "a flat design draws every edge"
    );
}

#[test]
fn a_hidden_seam_run_stays_unstroked_where_the_flag_changes_mid_edge() {
    // Segment 0 -> 1 is a hidden seam, 1 -> 2 a drawn boundary, all on one straight line.
    // The solid crate's rule keeps the vertex where the flag changes, so the seam run is
    // not stroked and the boundary run is.
    let ring = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 1.0),
        DVec3::new(0.0, 0.0, 1.0),
    ];
    let visible = [false, true, false, false, false];
    let (corners, flags) = simplified_face(&ring, Some(&visible));
    assert_eq!(corners.len(), 5, "the flag change keeps its vertex");
    assert_eq!(flags, Some(visible.to_vec()));
}

/// The length of the edges the solid crate flags visible and of those it flags hidden, over the
/// carved mesh of `planes` minus `tools`.
fn flagged_lengths(planes: &[(DVec3, f64)], tools: &[ToolPrimitive]) -> (f64, f64) {
    let SolidStatus::Closed(raw) = build_solid_mesh_geom(planes, tools) else {
        panic!("the carved stone closes");
    };
    let flags = raw
        .edge_visible
        .as_ref()
        .expect("a concave mesh has edge flags");
    let (mut visible, mut hidden) = (0.0, 0.0);
    for ((_, ring), ring_flags) in raw.rings.iter().zip(flags) {
        for (at, &drawn) in ring_flags.iter().enumerate().take(ring.len()) {
            let length = (ring[(at + 1) % ring.len()] - ring[at]).length();
            if drawn {
                visible += length;
            } else {
                hidden += length;
            }
        }
    }
    (visible, hidden)
}

/// The stroked edges of a grooved design's mesh are the edges the solid crate flags visible,
/// and no stroke runs along a hidden seam. The simplified face must keep the vertex where
/// the flag changes along a straight line; a rule that dropped it would merge a hidden seam
/// run into a drawn boundary (or the reverse), which moves length between these two totals.
#[test]
fn a_grooved_designs_mesh_strokes_exactly_the_edges_the_solid_crate_flags_visible() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    // The library path skips the preform's planes.
    let planes = design.planes_from_solved(&solved);
    let planes = &planes[design.preform.plane_count()..];
    let (tools, _) = design
        .concave_tools_from_solved(&solved)
        .expect("the fixture's tools resolve");
    assert!(!tools.is_empty(), "premise: the design has tools");

    let (visible, hidden) = flagged_lengths(planes, &tools);
    assert!(
        hidden > 0.0,
        "premise: the carved mesh has hidden seam runs"
    );

    let mesh = design_mesh_from_planes(planes, &tools).expect("the carved stone closes");
    let (mut stroked, mut unstroked) = (0.0, 0.0);
    for facet in &mesh.facets {
        let flags = facet
            .edge_drawn
            .as_ref()
            .expect("a concave mesh has edge flags");
        for (at, &drawn) in flags.iter().enumerate() {
            let length = (facet.ring[(at + 1) % facet.ring.len()] - facet.ring[at]).length();
            if drawn {
                stroked += length;
            } else {
                unstroked += length;
            }
        }
    }
    assert!(unstroked > 0.0, "the seams are not stroked");
    assert!(
        (stroked - visible).abs() <= 1e-6 * visible,
        "stroked {stroked} against the {visible} the solid crate flags visible"
    );
    assert!(
        (unstroked - hidden).abs() <= 1e-6 * hidden,
        "unstroked {unstroked} against the {hidden} it flags hidden"
    );
}

#[test]
fn a_flat_face_without_flags_draws_every_edge_after_simplifying() {
    let ring = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 1.0),
        DVec3::new(0.0, 0.0, 1.0),
    ];
    let (corners, flags) = simplified_face(&ring, None);
    assert_eq!(corners.len(), 4);
    assert_eq!(flags, None);
}

#[test]
fn open_planes_give_no_mesh() {
    assert!(design_mesh_from_planes(&[(DVec3::X, 1.0), (DVec3::NEG_X, 1.0)], &[]).is_none());
    assert!(design_mesh_from_planes(&[], &[]).is_none());
}

#[test]
fn simplifying_a_ring_drops_repeats_and_midpoints() {
    let ring = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(0.5, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(1.0, 0.0, 1.0),
        DVec3::new(0.0, 0.0, 1.0),
    ];
    let (corners, _) = simplified_face(&ring, None);
    assert_eq!(corners.len(), 4);
    assert_eq!(simplified_face(&[], None).0, Vec::<DVec3>::new());
}
