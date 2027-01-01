//! Tests of the first entry into a mesh clipped by the planes of its outline and cuts.

use glam::DVec3;

use super::*;
use crate::rough_plan::shape::mesh_fixture::{C_SHAPE_OBJ, parse_obj};

/// The outline of the 20 mm cube the C-shaped fixture fills most of, and `x <= extra` when
/// given (a cut).
fn cube_planes(extra: Option<f64>) -> Vec<(DVec3, f64)> {
    let mut planes = vec![
        (DVec3::X, 20.0),
        (DVec3::NEG_X, 0.0),
        (DVec3::Y, 20.0),
        (DVec3::NEG_Y, 0.0),
        (DVec3::Z, 20.0),
        (DVec3::NEG_Z, 0.0),
    ];
    planes.extend(extra.map(|x| (DVec3::X, x)));
    planes
}

/// Where the ray enters the convex solid of `planes`.
fn convex_entry(planes: &[(DVec3, f64)], origin: DVec3, dir: DVec3) -> Option<(f64, DVec3)> {
    let (mut enter, mut exit, mut normal) = (f64::NEG_INFINITY, f64::INFINITY, None);
    for &(n, d) in planes {
        let slope = n.dot(dir);
        if slope.abs() < 1e-12 {
            continue;
        }
        let t = (d - n.dot(origin)) / slope;
        if slope < 0.0 {
            if t > enter {
                (enter, normal) = (t, Some(n));
            }
        } else {
            exit = exit.min(t);
        }
    }
    (enter <= exit)
        .then_some(normal)
        .flatten()
        .map(|n| (enter, n))
}

fn c_shape() -> RoughMesh {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    RoughMesh::new(&points, &tris).expect("the C shape")
}

fn entry(mesh: &RoughMesh, planes: &[(DVec3, f64)], origin: DVec3) -> Option<(f64, DVec3)> {
    let dir = DVec3::NEG_X;
    mesh.first_entry_within(planes, origin, dir, convex_entry(planes, origin, dir))
}

/// A ray through the notch of a concave scan enters at the notch's back wall,
/// not at the face of the convex hull that fills the notch.
#[test]
fn a_ray_through_a_notch_picks_the_back_wall() {
    let mesh = c_shape();
    let planes = cube_planes(None);
    let (t, normal) = entry(&mesh, &planes, DVec3::new(30.0, 10.0, 10.0)).expect("hits");
    assert!(
        (t - 20.0).abs() < 1e-9,
        "the wall at x = 10, not the hull at x = 20: {t}"
    );
    assert_eq!(normal, DVec3::X);
}

/// A cut in front of the notch's wall changes nothing for a ray that goes through the notch,
/// and a ray over solid material still enters at the outline.
#[test]
fn solid_material_and_a_cut_leave_the_outline_pick_alone() {
    let mesh = c_shape();
    let planes = cube_planes(Some(15.0));
    let (t, _) = entry(&mesh, &planes, DVec3::new(30.0, 10.0, 10.0)).expect("hits");
    assert!((t - 20.0).abs() < 1e-9, "{t}");
    let planes = cube_planes(None);
    let (t, normal) = entry(&mesh, &planes, DVec3::new(30.0, 2.0, 10.0)).expect("hits");
    assert!((t - 10.0).abs() < 1e-9, "{t}");
    assert_eq!(normal, DVec3::X);
}
