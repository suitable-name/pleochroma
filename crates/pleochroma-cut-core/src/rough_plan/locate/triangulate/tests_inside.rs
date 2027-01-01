//! Tests of `keep_inside`: a least-squares point that falls outside the stone is brought back to
//! its surface along the line from a point of a usable stretch, and reported as such.

use glam::DVec3;

use super::{InsideState, Line, Usable, keep_inside};
use crate::rough_plan::locate::{
    rig::{RigProfile, Rigid},
    test_support::{N_BK7, cube_mesh, octant_views, pinhole, rig_of},
    trace::{Leg, Scene},
};

/// A usable stretch from `from` to `to`.
fn usable(from: DVec3, to: DVec3) -> Usable {
    let leg = Leg { from, to };
    Usable {
        report: 0,
        line: Line {
            origin: from,
            dir: leg.dir(),
        },
        leg,
    }
}

fn rig() -> RigProfile {
    rig_of(octant_views(pinhole()), N_BK7, 1.0)
}

#[test]
fn a_point_inside_the_stone_stays_where_it_is() {
    let mesh = cube_mesh(10.0);
    let rig = rig();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let point = DVec3::new(1.0, 2.0, 3.0);
    let stretch = usable(DVec3::new(-5.0, 0.0, 0.0), DVec3::new(5.0, 0.0, 0.0));
    let (kept, state) = keep_inside(&scene, point, &[stretch]);
    assert_eq!(kept, point);
    assert_eq!(state, InsideState::Inside);
}

/// The point is 30 mm out on the x axis of a cube of half edge 10. The first stretch has its
/// middle outside the cube (it cannot be the pivot), the second has its middle at the origin. The
/// point is pulled back along the line from the origin to the surface at x = 10.
#[test]
fn a_point_outside_is_moved_to_the_surface_along_the_line_from_a_stretch_middle() {
    let mesh = cube_mesh(10.0);
    let rig = rig();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let point = DVec3::new(30.0, 0.0, 0.0);
    let far = usable(DVec3::new(20.0, 0.0, 0.0), DVec3::new(30.0, 0.0, 0.0));
    let near = usable(DVec3::new(-5.0, 0.0, 0.0), DVec3::new(5.0, 0.0, 0.0));
    let (kept, state) = keep_inside(&scene, point, &[far, near]);
    assert_eq!(state, InsideState::MovedInward);
    assert!(mesh.contains_point(kept), "the moved point is inside");
    assert!(
        (kept.x - 10.0).abs() < 1e-9,
        "the point is at the surface, x = {}",
        kept.x
    );
    assert!(
        kept.y == 0.0 && kept.z == 0.0,
        "the point stays on the line"
    );
}

/// No stretch has a middle inside the stone: there is nowhere to move the point from, and it is
/// reported as outside, unchanged.
#[test]
fn a_point_outside_with_no_stretch_inside_is_reported_as_outside() {
    let mesh = cube_mesh(10.0);
    let rig = rig();
    let scene = Scene::try_new(&mesh, &rig, Rigid::IDENTITY).expect("a sound rig");
    let point = DVec3::new(40.0, 0.0, 0.0);
    let far = usable(DVec3::new(20.0, 0.0, 0.0), DVec3::new(30.0, 0.0, 0.0));
    let (kept, state) = keep_inside(&scene, point, &[far]);
    assert_eq!(kept, point);
    assert_eq!(state, InsideState::Outside);
}
