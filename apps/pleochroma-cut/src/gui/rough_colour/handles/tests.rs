use super::*;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    zoning::{Zone, ZoneAbsorption, ZoneKernel},
};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{apply, apply_with_locks};

const SIZE: (u32, u32) = (800, 600);

const REACH: RoughReach = RoughReach {
    anchor: DVec3::ZERO,
    extent_mm: 10.0,
};

fn clear() -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()))
}

fn zoned_with(shape: ZoneShape) -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(clear());
    zoned.zones.push(Zone {
        shape,
        absorption: clear(),
    });
    zoned
}

fn view(camera: &Camera) -> ViewMap<'_> {
    ViewMap {
        camera,
        size: SIZE,
        centre: DVec3::ZERO,
        scale: 0.1,
    }
}

fn camera() -> Camera {
    Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera")
}

fn cylinder() -> ZonedAbsorption {
    zoned_with(ZoneShape::CoaxialCylinder {
        axis_point: DVec3::new(0.5, -0.5, 0.0),
        axis_dir: DVec3::Z,
        r_in: 0.0,
        r_out: 3.0,
    })
}

#[test]
fn each_shape_offers_its_handles_and_a_mesh_shell_none() {
    let none = ZoneLocks::new();
    let kinds = |zoned: &ZonedAbsorption| -> Vec<HandleKind> {
        handles_for(zoned, &none, 1, REACH)
            .iter()
            .map(|h| h.kind)
            .collect()
    };
    assert_eq!(
        kinds(&zoned_with(ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: 1.0
        })),
        vec![HandleKind::Offset, HandleKind::Axis]
    );
    assert_eq!(
        kinds(&zoned_with(ZoneShape::Slab {
            normal: DVec3::Y,
            offset_min: -1.0,
            offset_max: 1.0
        })),
        vec![
            HandleKind::OffsetMin,
            HandleKind::OffsetMax,
            HandleKind::Axis
        ]
    );
    assert_eq!(
        kinds(&cylinder()),
        vec![
            HandleKind::AxisPoint,
            HandleKind::Axis,
            HandleKind::OuterRadius
        ]
    );
    let tube = zoned_with(ZoneShape::CoaxialCylinder {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        r_in: 1.0,
        r_out: 3.0,
    });
    assert_eq!(
        kinds(&tube),
        vec![
            HandleKind::AxisPoint,
            HandleKind::Axis,
            HandleKind::OuterRadius,
            HandleKind::InnerRadius
        ]
    );
    assert_eq!(
        kinds(&zoned_with(ZoneShape::Sector {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Z,
            angle_from: 0.0,
            angle_to: 1.0
        })),
        vec![
            HandleKind::AxisPoint,
            HandleKind::Axis,
            HandleKind::AngleFrom,
            HandleKind::AngleTo
        ]
    );
    let shell = zoned_with(ZoneShape::MeshShell {
        vertices: Vec::new(),
        triangles: Vec::new(),
    });
    assert_eq!(handles_for(&shell, &none, 1, REACH), [] as [Handle; 0]);
    assert!(
        handles_for(&cylinder(), &none, 0, REACH).is_empty(),
        "the base has none"
    );
    assert!(
        handles_for(&cylinder(), &none, 2, REACH).is_empty(),
        "no such zone"
    );
}

#[test]
fn a_locked_parameter_shows_no_handle() {
    let zoned = cylinder();
    let (_, locks) = apply_with_locks(
        &zoned,
        &ZoneLocks::new(),
        &ZoneEdit::Lock {
            zone: 1,
            parameter: ZoneParameter::ROut,
        },
    )
    .unwrap();
    let kinds: Vec<_> = handles_for(&zoned, &locks, 1, REACH)
        .iter()
        .map(|h| h.kind)
        .collect();
    assert_eq!(kinds, vec![HandleKind::AxisPoint, HandleKind::Axis]);
    let (_, locks) = apply_with_locks(
        &zoned,
        &locks,
        &ZoneEdit::Lock {
            zone: 1,
            parameter: ZoneParameter::Direction,
        },
    )
    .unwrap();
    let kinds: Vec<_> = handles_for(&zoned, &locks, 1, REACH)
        .iter()
        .map(|h| h.kind)
        .collect();
    assert_eq!(kinds, vec![HandleKind::AxisPoint]);
}

#[test]
fn handles_sit_where_the_numbers_say() {
    let none = ZoneLocks::new();
    let handles = handles_for(&cylinder(), &none, 1, REACH);
    let outer = handles
        .iter()
        .find(|h| h.kind == HandleKind::OuterRadius)
        .unwrap();
    let (u, _) = axis_reference(DVec3::Z);
    assert!((outer.position - (DVec3::new(0.5, -0.5, 0.0) + u * 3.0)).length() < 1e-12);
    let axis = handles.iter().find(|h| h.kind == HandleKind::Axis).unwrap();
    assert!((axis.position - DVec3::new(0.5, -0.5, 3.0)).length() < 1e-12);
}

#[test]
fn the_radius_and_angle_handles_stand_on_the_edges_the_kernel_draws() {
    let tilted = |x: f64| DVec3::new(x, x.mul_add(-x, 1.0).sqrt(), 0.0);
    for axis_dir in [DVec3::Z, DVec3::X, tilted(0.89), tilted(0.91)] {
        let prism = zoned_with(ZoneShape::CoaxialPrism {
            axis_point: DVec3::ZERO,
            axis_dir,
            n_sides: 3,
            r_in: 0.0,
            r_out: 3.0,
            phase: 0.3,
        });
        let sector = zoned_with(ZoneShape::Sector {
            axis_point: DVec3::ZERO,
            axis_dir,
            angle_from: 0.2,
            angle_to: 1.2,
        });
        for (zoned, kind, inside_before, inside_after) in [
            (&prism, HandleKind::OuterRadius, 1, 0),
            (&sector, HandleKind::AngleFrom, 0, 1),
            (&sector, HandleKind::AngleTo, 1, 0),
        ] {
            let kernel = ZoneKernel::new(zoned);
            let handles = handles_for(zoned, &ZoneLocks::new(), 1, REACH);
            let handle = handles.iter().find(|h| h.kind == kind).unwrap();
            let Drag::Along { axis, .. } = handle.drag else {
                panic!("the handle moves along a line");
            };
            let before = kernel.zone_index_at(handle.position - axis * 0.01);
            let after = kernel.zone_index_at(handle.position + axis * 0.01);
            assert_eq!(
                (before, after),
                (inside_before, inside_after),
                "{kind:?} of axis {axis_dir}"
            );
        }
    }
}

/// The rough of the plane handle tests: a middle beside every plane, 20 mm across.
const BESIDE: RoughReach = RoughReach {
    anchor: DVec3::splat(10.0),
    extent_mm: 20.0,
};

/// The handles of the only zone, with `locked` locked, as `(kind, position, drag)`.
fn plane_handles(
    zoned: &ZonedAbsorption,
    locked: Option<ZoneParameter>,
    reach: RoughReach,
) -> Vec<(HandleKind, DVec3, Drag)> {
    let locks = locked.map_or_else(ZoneLocks::new, |parameter| {
        let lock = ZoneEdit::Lock { zone: 1, parameter };
        apply_with_locks(zoned, &ZoneLocks::new(), &lock).unwrap().1
    });
    handles_for(zoned, &locks, 1, reach)
        .into_iter()
        .map(|h| (h.kind, h.position, h.drag))
        .collect()
}

/// The drag of an offset handle of a plane with the normal X.
const fn along_x(parameter: ZoneParameter, start: f64) -> Drag {
    Drag::Along {
        axis: DVec3::X,
        parameter,
        start,
        per_mm: 1.0,
    }
}

/// The point over the middle of [`BESIDE`] with the X coordinate `x`.
const fn over_middle(x: f64) -> DVec3 {
    DVec3::new(x, 10.0, 10.0)
}

#[test]
fn the_handles_of_a_plane_stand_over_the_middle_of_the_rough() {
    let half_space = zoned_with(ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 4.0,
    });
    let offset = (
        HandleKind::Offset,
        over_middle(4.0),
        along_x(ZoneParameter::Offset, 4.0),
    );
    let turn = Drag::Turn {
        foot: over_middle(4.0),
    };
    let arrow = (HandleKind::Axis, over_middle(10.0), turn);
    let free = plane_handles(&half_space, None, BESIDE);
    assert_eq!(free, vec![offset, arrow]);
    let locked = plane_handles(&half_space, Some(ZoneParameter::Offset), BESIDE);
    assert_eq!(locked, Vec::new());
    let locked = plane_handles(&half_space, Some(ZoneParameter::Direction), BESIDE);
    assert_eq!(locked, vec![offset]);

    for extent_mm in [0.0, f64::NAN] {
        let reach = RoughReach {
            extent_mm,
            ..BESIDE
        };
        let short = plane_handles(&half_space, None, reach);
        assert_eq!(short[1].1, over_middle(7.0), "extent {extent_mm}");
    }
    let on_the_plane = RoughReach {
        anchor: DVec3::new(4.0, 1.0, 2.0),
        ..BESIDE
    };
    let own_foot = plane_handles(&half_space, None, on_the_plane);
    assert_eq!(own_foot[0].0, HandleKind::Offset);
    assert_eq!(own_foot[0].1, DVec3::new(4.0, 1.0, 2.0));

    the_handles_of_a_slab_stand_over_the_middle();
}

/// The slab rows of the test above.
fn the_handles_of_a_slab_stand_over_the_middle() {
    let slab = zoned_with(ZoneShape::Slab {
        normal: DVec3::X,
        offset_min: 8.0,
        offset_max: 12.0,
    });
    let low = (
        HandleKind::OffsetMin,
        over_middle(8.0),
        along_x(ZoneParameter::OffsetMin, 8.0),
    );
    let high = (
        HandleKind::OffsetMax,
        over_middle(12.0),
        along_x(ZoneParameter::OffsetMax, 12.0),
    );
    let turn = Drag::Turn {
        foot: over_middle(10.0),
    };
    let arrow = (HandleKind::Axis, over_middle(16.0), turn);
    for (locked, expected) in [
        (None, vec![low, high, arrow]),
        (Some(ZoneParameter::OffsetMin), vec![high]),
        (Some(ZoneParameter::OffsetMax), vec![low]),
        (Some(ZoneParameter::Direction), vec![low, high]),
    ] {
        assert_eq!(plane_handles(&slab, locked, BESIDE), expected, "{locked:?}");
    }
}

#[test]
fn the_tip_of_a_plane_stays_under_the_pointer() {
    let reach = RoughReach {
        anchor: DVec3::splat(10.0),
        extent_mm: 20.0,
    };
    let camera = camera();
    let map = ViewMap {
        centre: reach.anchor,
        scale: 0.05,
        ..view(&camera)
    };
    let arrow_of = |zoned: &ZonedAbsorption, reach: RoughReach| {
        let handles = handles_for(zoned, &ZoneLocks::new(), 1, reach);
        *handles.iter().find(|h| h.kind == HandleKind::Axis).unwrap()
    };
    let half_space = |offset| {
        zoned_with(ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset,
        })
    };
    let slab = zoned_with(ZoneShape::Slab {
        normal: DVec3::X,
        offset_min: 8.0,
        offset_max: 12.0,
    });
    for zoned in [half_space(10.0), half_space(2.0), slab] {
        let arrow = arrow_of(&zoned, reach);
        let Drag::Turn { foot } = arrow.drag else {
            panic!("the arrow of a plane turns it");
        };
        let start = map.screen(arrow.position).unwrap();
        let cursor = (start.0 + 40.0, start.1 - 25.0);
        let edit = drag_edit(&map, &arrow, start, cursor).unwrap();
        let ZoneEdit::TurnPlane {
            zone,
            direction,
            about,
        } = edit.clone()
        else {
            panic!("a turned plane");
        };
        assert_eq!(zone, 1);
        assert_eq!(about, foot);
        let under = map.screen(foot + direction).unwrap();
        assert!(
            (under.0 - cursor.0).abs() < 0.5 && (under.1 - cursor.1).abs() < 0.5,
            "{under:?} for {cursor:?}"
        );

        let turned = apply(&zoned, &edit).unwrap();
        let (normal, offset) = match turned.zones[0].shape {
            ZoneShape::HalfSpace { normal, offset } => (normal, offset),
            ZoneShape::Slab {
                normal,
                offset_min,
                offset_max,
            } => {
                assert!((offset_max - offset_min - 4.0).abs() < 1e-9);
                (normal, offset_min.midpoint(offset_max))
            }
            _ => panic!("a plane"),
        };
        assert!((normal - direction.normalize()).length() < 1e-9);
        assert!((normal - DVec3::X).length() > 1e-3, "the plane turned");
        assert!((foot.dot(normal) - offset).abs() < 1e-9, "the foot is on the plane");

        let new_arrow = arrow_of(&turned, RoughReach { anchor: foot, ..reach });
        let Drag::Turn { foot: new_foot } = new_arrow.drag else {
            panic!("the arrow of a plane turns it");
        };
        assert!((new_foot - foot).length() < 1e-9);
        let shaft = new_arrow.position - foot;
        assert!((shaft.normalize() - direction.normalize()).length() < 1e-9);
        assert!((shaft.length() - 6.0).abs() < 1e-9);
    }
}

#[test]
fn the_pointer_grabs_the_nearest_handle_in_reach_only() {
    let camera = camera();
    let map = view(&camera);
    let handles = handles_for(&cylinder(), &ZoneLocks::new(), 1, REACH);
    let outer_index = handles
        .iter()
        .position(|h| h.kind == HandleKind::OuterRadius)
        .unwrap();
    let at = map.screen(handles[outer_index].position).unwrap();
    assert_eq!(
        pick_handle(&map, &handles, (at.0 + 3.0, at.1 - 2.0), HIT_RADIUS_PX),
        Some(outer_index)
    );
    assert_eq!(
        pick_handle(&map, &handles, (at.0 + 60.0, at.1), HIT_RADIUS_PX),
        None
    );
}

#[test]
fn dragging_the_radius_handle_along_its_line_changes_the_radius_by_the_travel() {
    let camera = camera();
    let map = view(&camera);
    let zoned = cylinder();
    let handles = handles_for(&zoned, &ZoneLocks::new(), 1, REACH);
    let outer = handles
        .iter()
        .find(|h| h.kind == HandleKind::OuterRadius)
        .unwrap();
    // The cursor goes where the handle would be 1 mm further out: the radius becomes 4.
    let Drag::Along { axis, .. } = outer.drag else {
        panic!("a radius handle moves along a line");
    };
    let start = map.screen(outer.position).unwrap();
    let end = map.screen(outer.position + axis).unwrap();
    let edit = drag_edit(&map, outer, start, end).unwrap();
    let ZoneEdit::SetParameter {
        zone,
        parameter,
        value,
    } = edit
    else {
        panic!("a radius drag sets a parameter");
    };
    assert_eq!((zone, parameter), (1, ZoneParameter::ROut));
    assert!((value - 4.0).abs() < 0.1, "radius {value}");
    // Applying the edit through the same entry point the wizard uses changes the shape.
    let applied = apply(&zoned, &edit).unwrap();
    let ZoneShape::CoaxialCylinder { r_out, .. } = applied.zones[0].shape else {
        panic!("still a cylinder");
    };
    assert_eq!(r_out, value);
    // Dragging far the other way never makes a negative radius.
    let back = map.screen(outer.position - axis * 50.0).unwrap();
    let ZoneEdit::SetParameter { value, .. } = drag_edit(&map, outer, start, back).unwrap() else {
        panic!("a parameter");
    };
    assert!(value >= 0.0);
}

#[test]
fn dragging_an_offset_handle_moves_the_plane_along_its_normal() {
    let camera = camera();
    let map = view(&camera);
    let zoned = zoned_with(ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 1.0,
    });
    let handles = handles_for(&zoned, &ZoneLocks::new(), 1, REACH);
    let offset = handles
        .iter()
        .find(|h| h.kind == HandleKind::Offset)
        .unwrap();
    let start = map.screen(offset.position).unwrap();
    let end = map.screen(offset.position + DVec3::X * 2.0).unwrap();
    let ZoneEdit::SetParameter {
        parameter, value, ..
    } = drag_edit(&map, offset, start, end).unwrap()
    else {
        panic!("a parameter");
    };
    assert_eq!(parameter, ZoneParameter::Offset);
    assert!((value - 3.0).abs() < 0.25, "offset {value}");
    // No travel, no change.
    let ZoneEdit::SetParameter { value, .. } = drag_edit(&map, offset, start, start).unwrap()
    else {
        panic!("a parameter");
    };
    assert!((value - 1.0).abs() < 1e-9);
}

#[test]
fn an_angle_handle_turns_by_the_travel_over_the_radius() {
    let camera = camera();
    let map = view(&camera);
    let zoned = zoned_with(ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: 1.0,
    });
    let handles = handles_for(&zoned, &ZoneLocks::new(), 1, REACH);
    let to = handles
        .iter()
        .find(|h| h.kind == HandleKind::AngleTo)
        .unwrap();
    let Drag::Along { axis, per_mm, .. } = to.drag else {
        panic!("an angle handle moves along its tangent");
    };
    assert!(
        (per_mm - 0.25).abs() < 1e-12,
        "one radian per radius of 4 mm"
    );
    let start = map.screen(to.position).unwrap();
    let end = map.screen(to.position + axis * 0.4).unwrap();
    let ZoneEdit::SetParameter { value, .. } = drag_edit(&map, to, start, end).unwrap() else {
        panic!("a parameter");
    };
    assert!((value - 1.1).abs() < 0.02, "angle {value}");
}

#[test]
fn the_axis_point_and_the_arrow_tip_follow_the_pointer_in_the_view_plane() {
    let camera = camera();
    let map = view(&camera);
    let zoned = cylinder();
    let handles = handles_for(&zoned, &ZoneLocks::new(), 1, REACH);
    let point = handles
        .iter()
        .find(|h| h.kind == HandleKind::AxisPoint)
        .unwrap();
    let start = map.screen(point.position).unwrap();
    // Dragging right and up on the screen moves the point along the camera's right and up.
    let edit = drag_edit(&map, point, start, (start.0 + 40.0, start.1 - 30.0)).unwrap();
    let ZoneEdit::SetAxisPoint { point: moved, .. } = edit else {
        panic!("an axis point");
    };
    let delta = moved - point.position;
    let right = camera.right.as_dvec3();
    let up = camera.up.as_dvec3();
    assert!(delta.dot(right) > 0.0 && delta.dot(up) > 0.0);
    assert!(
        delta.dot(camera.forward.as_dvec3()).abs() < 1e-6,
        "no depth change"
    );
    // The tip: the direction becomes foot to tip, and a drag back onto the foot is refused.
    let tip = handles.iter().find(|h| h.kind == HandleKind::Axis).unwrap();
    let tip_screen = map.screen(tip.position).unwrap();
    let ZoneEdit::SetDirection { direction, .. } =
        drag_edit(&map, tip, tip_screen, (tip_screen.0 + 25.0, tip_screen.1)).unwrap()
    else {
        panic!("a direction");
    };
    assert!(
        direction.normalize().dot(DVec3::Z) < 1.0 - 1e-6,
        "the axis turned"
    );
    let applied = apply(&zoned, &ZoneEdit::SetDirection { zone: 1, direction }).unwrap();
    let ZoneShape::CoaxialCylinder { axis_dir, .. } = applied.zones[0].shape else {
        panic!("a cylinder");
    };
    assert!((axis_dir.length() - 1.0).abs() < 1e-9);
}

#[test]
fn a_degenerate_view_gives_no_edit() {
    let camera = camera();
    let map = ViewMap {
        scale: 0.1,
        ..view(&camera)
    };
    let handles = handles_for(&cylinder(), &ZoneLocks::new(), 1, REACH);
    // A handle behind the camera cannot be dragged.
    let behind = Handle {
        position: camera.origin.as_dvec3() * 20.0,
        ..handles[0]
    };
    assert!(drag_edit(&map, &behind, (0.0, 0.0), (10.0, 10.0)).is_none());

    // A turn with no direction, or with its handle behind the camera, is refused too.
    let plane = zoned_with(ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 4.0,
    });
    let reach = RoughReach {
        anchor: DVec3::splat(10.0),
        extent_mm: 20.0,
    };
    let near = ViewMap {
        centre: DVec3::splat(10.0),
        scale: 0.05,
        ..view(&camera)
    };
    let handles = handles_for(&plane, &ZoneLocks::new(), 1, reach);
    let arrow = *handles.iter().find(|h| h.kind == HandleKind::Axis).unwrap();
    let Drag::Turn { foot } = arrow.drag else {
        panic!("the arrow of a plane turns it");
    };
    assert!(near.screen(foot).is_some());
    let on_the_foot = Handle {
        position: foot,
        ..arrow
    };
    assert!(drag_edit(&near, &on_the_foot, (0.0, 0.0), (0.0, 0.0)).is_none());
    let behind_arrow = Handle {
        position: camera.origin.as_dvec3() * 20.0,
        ..arrow
    };
    assert!(drag_edit(&map, &behind_arrow, (0.0, 0.0), (10.0, 10.0)).is_none());
}

#[test]
fn the_overlay_has_a_shaft_per_arrow_and_lights_the_hovered_marker() {
    let camera = camera();
    let map = view(&camera);
    let handles = handles_for(&cylinder(), &ZoneLocks::new(), 1, REACH);
    let drawn = overlay(&map, &handles, Some(1));
    assert_eq!(drawn.markers.len(), handles.len());
    assert_eq!(drawn.segments.len(), 1, "only the axis arrow has a shaft");
    assert_eq!(
        drawn.markers.iter().map(|m| m.lit).collect::<Vec<_>>(),
        vec![false, true, false]
    );

    // The arrow of a plane has a shaft as well.
    let plane = zoned_with(ZoneShape::HalfSpace {
        normal: DVec3::X,
        offset: 4.0,
    });
    let reach = RoughReach {
        anchor: DVec3::splat(10.0),
        extent_mm: 20.0,
    };
    let near = ViewMap {
        centre: DVec3::splat(10.0),
        scale: 0.05,
        ..view(&camera)
    };
    let handles = handles_for(&plane, &ZoneLocks::new(), 1, reach);
    let drawn = overlay(&near, &handles, None);
    assert_eq!(
        drawn.markers.iter().map(|m| m.lit).collect::<Vec<_>>(),
        vec![false, false]
    );
    let arrow = handles.iter().find(|h| h.kind == HandleKind::Axis).unwrap();
    let Drag::Turn { foot } = arrow.drag else {
        panic!("the arrow of a plane turns it");
    };
    assert_eq!(
        drawn.segments,
        vec![Segment {
            from: near.screen(foot).unwrap(),
            to: near.screen(arrow.position).unwrap(),
        }]
    );
}

#[test]
fn drawing_colours_the_marker_pixels_and_stays_inside_the_buffer() {
    let (w, h) = (40_u32, 30_u32);
    let mut rgba = vec![0_u8; (w * h * 4) as usize];
    let drawn = Overlay {
        segments: vec![Segment {
            from: (8.0, 8.0),
            to: (30.0, 20.0),
        }],
        markers: vec![
            Marker {
                at: (20.0, 15.0),
                lit: false,
            },
            // Half outside the buffer: skipped without a panic.
            Marker {
                at: (-2.0, 1.0),
                lit: true,
            },
        ],
    };
    draw_overlay(&mut rgba, w, h, &drawn, [255, 200, 0], 1.0);
    let at = |x: usize, y: usize| &rgba[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 4];
    assert_eq!(at(20, 15), &[255, 200, 0, 255], "marker center");
    assert_eq!(at(8, 8), &[255, 200, 0, 255], "shaft start");
    assert_eq!(at(39, 29), &[0, 0, 0, 0], "untouched corner");
    // A frame drawn at twice the logical size scales the overlay.
    let mut big = vec![0_u8; (80 * 60 * 4) as usize];
    draw_overlay(&mut big, 80, 60, &drawn, [255, 200, 0], 2.0);
    assert_eq!(
        &big[(30 * 80 + 40) * 4..(30 * 80 + 40) * 4 + 4],
        &[255, 200, 0, 255]
    );
}

/// A segment that runs far outside the buffer (a point near the
/// camera projects to a huge coordinate) is clipped first, so the work is bounded by the
/// buffer's extent, and a saturated or non-finite marker centre is dropped without overflow.
#[test]
fn a_far_segment_is_clipped_to_the_buffer_and_extreme_markers_are_dropped() {
    let (from, to) = ((-1.0e9_f32, 5.0), (1.0e9_f32, 5.0));
    let (t0, t1) = clip_segment(from, to, 40.0, 30.0).expect("the segment crosses the buffer");
    // The clip parameters are f64 (an f32 parameter near 0.5 is 119 px coarse here).
    let walked = (t1 - t0) * f64::from(to.0 - from.0);
    assert!(
        walked <= 41.0,
        "the walk is the buffer's width, not 2e9: {walked}"
    );
    assert_eq!(
        clip_segment((-50.0, -50.0), (-10.0, -2.0), 40.0, 30.0),
        None
    );
    assert_eq!(clip_segment((0.0, f32::NAN), (5.0, 5.0), 40.0, 30.0), None);
    assert_eq!(
        clip_segment((f32::INFINITY, 0.0), (5.0, 5.0), 40.0, 30.0),
        None
    );

    let (w, h) = (40_u32, 30_u32);
    let mut rgba = vec![0_u8; (w * h * 4) as usize];
    let drawn = Overlay {
        segments: vec![Segment { from, to }],
        markers: vec![
            Marker {
                at: (f32::MAX, f32::MAX),
                lit: false,
            },
            Marker {
                at: (f32::NAN, 0.0),
                lit: false,
            },
            Marker {
                at: (-1.0e9, 3.0),
                lit: true,
            },
        ],
    };
    draw_overlay(&mut rgba, w, h, &drawn, [255, 200, 0], 1.0);
    let pixel = |x: usize, y: usize| &rgba[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 4];
    assert_eq!(
        pixel(0, 5),
        &[255, 200, 0, 255],
        "the visible part is drawn"
    );
    assert_eq!(pixel(39, 5), &[255, 200, 0, 255]);
    assert_eq!(pixel(20, 20), &[0, 0, 0, 0]);
}
