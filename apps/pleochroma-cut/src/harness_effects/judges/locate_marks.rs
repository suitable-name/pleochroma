//! Where the Locate scenario clicks in its photos, and what the record it gets must say.
//!
//! The rig has the same refractive index inside and outside the stone, so light is not bent and
//! the corners of a cube and a point inside it can be projected with the core's own camera.

use glam::{DVec2, DVec3};
use pleochroma::cast::f64_to_f32;
use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile, ViewPose, box_points};

/// The size of each photo, width then height.
pub const PHOTO_PX: [u32; 2] = [1600, 1200];
/// The views the scenario marks: upper +X, lower -X, upper +Y, lower -Y.
pub const VIEWS: [usize; 4] = [0, 3, 4, 7];
/// The inclusion, from the middle of the cube, in mm.
pub const INSIDE: DVec3 = DVec3::new(0.8, -0.5, 0.3);
/// The farthest a located inclusion may be from its place on each axis, in mm.
const TOLERANCE_MM: f64 = 0.05;

/// The layout the rig window fills in for 150 mm, 30 degrees and a focal length of 1600 px.
#[must_use]
pub fn rig_views() -> Vec<ViewPose> {
    RigProfile::side_layout(
        150.0,
        30.0,
        Projection::Pinhole { focal_px: 1600.0 },
        PHOTO_PX,
    )
}

/// `pixel` as fractions of the picture.
fn fraction(pixel: DVec2) -> [f32; 2] {
    [
        f64_to_f32(pixel.x / f64::from(PHOTO_PX[0])),
        f64_to_f32(pixel.y / f64::from(PHOTO_PX[1])),
    ]
}

/// The half of a convex hull that `points`, sorted, give; without its last point.
fn chain(points: impl Iterator<Item = DVec2>) -> Vec<DVec2> {
    let mut chain: Vec<DVec2> = Vec::new();
    for point in points {
        while let [.., before, last] = chain[..]
            && (last - before).perp_dot(point - before) <= 1e-9
        {
            chain.pop();
        }
        chain.push(point);
    }
    chain.pop();
    chain
}

/// The outline of a cube of `edge_mm` around the rig's origin in the picture of `pose`.
///
/// The corners are fractions of the picture, in order.
#[must_use]
pub fn outline_of(pose: &ViewPose, edge_mm: f64) -> Vec<[f32; 2]> {
    let mut pixels: Vec<DVec2> = box_points(DVec3::splat(edge_mm / 2.0))
        .into_iter()
        .filter_map(|corner| pose.project(corner))
        .collect();
    pixels.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let mut hull = chain(pixels.iter().copied());
    hull.extend(chain(pixels.iter().rev().copied()));
    hull.into_iter().map(fraction).collect()
}

/// Where `point` shows in the picture of `pose`, as fractions of the picture.
#[must_use]
pub fn mark_of(pose: &ViewPose, point: DVec3) -> Option<[f32; 2]> {
    pose.project(point).map(fraction)
}

/// What is wrong with the record line of an inclusion that should be at `wanted`.
///
/// Within 0.05 mm on each axis is right.
#[must_use]
pub fn record_problem(row: &str, wanted: DVec3) -> Option<String> {
    let position = row
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(inside, _)| {
            let numbers: Option<Vec<f64>> = inside
                .split(',')
                .map(|text| text.trim().parse().ok())
                .collect();
            <[f64; 3]>::try_from(numbers?).ok()
        });
    let Some(position) = position else {
        return Some(format!("the record {row:?} names no position"));
    };
    let off = (DVec3::from_array(position) - wanted).abs().max_element();
    (off > TOLERANCE_MM).then(|| {
        format!(
            "the inclusion is at {row:?}, expected {:.2}, {:.2}, {:.2}",
            wanted.x, wanted.y, wanted.z
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locate_io::{
        axes::{Nudge, start_transform},
        marks::{ClickMode, MarkKind, MarkSet},
        pipeline::{self, Found},
    };
    use pleochroma_cut_core::rough_plan::locate::box_mesh;

    #[test]
    fn a_cube_drawn_from_the_rig_is_aligned_and_its_point_found() {
        let mesh = box_mesh(DVec3::splat(10.0)).expect("a box");
        let mut rig = RigProfile::new("test", rig_views(), 1.77);
        rig.surround_n = 1.77;
        let mut marks = MarkSet::new(8);
        let wide = |at: [f32; 2]| [f64::from(at[0]), f64::from(at[1])];
        for view in VIEWS {
            let outline = outline_of(&rig.views[view], 20.0);
            assert_eq!(outline.len(), 6, "view {view}: {outline:?}");
            for point in outline {
                assert!(
                    point.iter().all(|at| (0.0..=1.0).contains(at)),
                    "{point:?}"
                );
                marks.click(view, ClickMode::Outline.layer(), wide(point));
            }
            let mark = mark_of(&rig.views[view], INSIDE).expect("in front of the camera");
            assert!(mark.iter().all(|at| (0.0..=1.0).contains(at)), "{mark:?}");
            marks.click(view, ClickMode::Mark(MarkKind::Point).layer(), wide(mark));
        }
        let nudge = Nudge::from_texts(&<[String; 6]>::default()).expect("empty fields are zero");
        let start = start_transform(4, 0, DVec3::ZERO, &nudge).expect("two different axes");
        let aligned = pipeline::align(&mesh, &rig, &marks.outlines(&rig.views), start)
            .expect("the outlines align");
        assert!(aligned.accepted, "{aligned:?}");
        let solution = pipeline::solve(&mesh, &rig, aligned.transform, &marks).expect("solves");
        let Found::Point(located) = &solution.found else {
            panic!("a point mark gives a point: {solution:?}");
        };
        assert!((located.point_vec() - INSIDE).length() < 0.05, "{located:?}");
    }

    #[test]
    fn a_record_names_the_place_of_the_inclusion() {
        let wanted = DVec3::new(10.8, 9.5, 10.3);
        let rest = "mm, radius 0.50 mm, margin 0.30 mm, 4 views, rig Rig 1";
        for place in ["(10.80, 9.50, 10.30)", "(10.84, 9.46, 10.30)"] {
            assert_eq!(record_problem(&format!("1. {place} {rest}"), wanted), None);
        }
        for place in ["(10.87, 9.50, 10.30)", "(9.50, 10.80, 10.30)"] {
            let problem = record_problem(&format!("1. {place} {rest}"), wanted);
            assert!(
                problem.is_some_and(|text| text.ends_with("expected 10.80, 9.50, 10.30")),
                "{place}"
            );
        }
        for row in ["", "1. (10.80, 9.50) mm"] {
            let problem = record_problem(row, wanted);
            assert!(
                problem.is_some_and(|text| text.ends_with("names no position")),
                "{row}"
            );
        }
        assert_eq!(mark_of(&rig_views()[0], DVec3::new(500.0, 0.0, 300.0)), None);
    }
}
