//! The two jobs of locating an inclusion that run on a worker thread: aligning the mesh to the
//! rig from the stone's outlines, and solving the marks for the inclusion with the overlay
//! that verifies it. Both are thin wrappers over the core's `rough_plan::locate`, with the
//! messages put in words a cutter reads; neither touches a window.

use std::fmt::Write as _;

use pleochroma_cut_core::rough_plan::{
    locate::{
        AlignOptions, AlignResult, Ghost, LocateError, LocateOptions, Located, LocatedPolyline,
        MAX_GHOST_BOUNCES, OutlineView, Reprojection, RigProfile, Rigid, Scene, ViewStatus,
        align_mesh_to_rig, locate_point, locate_polyline, predict_ghosts, reproject,
    },
    shape::RoughMesh,
};

use super::{
    marks::{MarkKind, MarkSet},
    report::status_words,
};

/// The least miss distance, in mm, that keeps a predicted ghost image.
///
/// The prediction widens it to three times the point's spread (the larger of the ray residual and
/// the position uncertainty, as the margin of the inclusion does) when that is larger.
const GHOST_MISS_FLOOR_MM: f64 = 0.25;

/// How far a ghost's ray may pass from `located`'s point and still be listed, in mm.
///
/// The ray residual alone says only how well the rays agree: two views at a small angle meet
/// exactly whatever the click error along them, so their residual is near zero while the point
/// is poorly fixed. The position uncertainty is what widens the threshold then, the same
/// spread [`Located::suggested_margin_mm`] uses.
fn ghost_miss_mm(located: &Located) -> f64 {
    (3.0 * located.rms_mm.max(located.uncertainty_mm)).max(GHOST_MISS_FLOOR_MM)
}

/// What was located.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// A compact inclusion.
    Point(Located),
    /// A line or polygon, vertex by vertex.
    Line(LocatedPolyline),
}

impl Found {
    /// The margin the located place asks for, in mm: `max(0.3, 2 * u)`, with `u` the larger of
    /// the ray residual and the position uncertainty.
    #[must_use]
    pub fn margin_mm(&self) -> f64 {
        match self {
            Self::Point(located) => located.suggested_margin_mm(),
            Self::Line(line) => line.suggested_margin_mm(),
        }
    }
}

/// Where one located vertex shows in one photo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VertexReprojection {
    /// The vertex (0 for a point).
    pub vertex: usize,
    /// The reprojection, with the error against the user's click when there was one.
    pub reprojection: Reprojection,
}

/// What the verification overlay of one photo shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewOverlay {
    /// The located vertices re-projected into the photo.
    pub reprojections: Vec<VertexReprojection>,
    /// The predicted ghost images of a located point (none for a line).
    pub ghosts: Vec<Ghost>,
}

/// A located inclusion with the overlay of every view.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// The point or the line.
    pub found: Found,
    /// One overlay per view of the rig.
    pub overlays: Vec<ViewOverlay>,
}

/// Aligns `mesh` to the rig from the outlines, starting from `start`.
pub fn align(
    mesh: &RoughMesh,
    rig: &RigProfile,
    outlines: &[OutlineView],
    start: Rigid,
) -> Result<AlignResult, String> {
    align_mesh_to_rig(mesh, rig, outlines, start, &AlignOptions::default())
        .map_err(|error| error.to_string())
}

/// Solves the marks for the inclusion, and re-projects the result into every photo.
///
/// A point needs marks in at least two views; a line or polygon needs the same number of
/// vertices in every view that has one. The message of a refusal names the views and what
/// happened to their marks.
pub fn solve(
    mesh: &RoughMesh,
    rig: &RigProfile,
    alignment: Rigid,
    marks: &MarkSet,
) -> Result<Solution, String> {
    let scene = Scene::try_new(mesh, rig, alignment).map_err(|error| error.to_string())?;
    let names: Vec<String> = rig.views.iter().map(|view| view.name.clone()).collect();
    let options = LocateOptions::default();
    let views = rig.views.len();
    if marks.kind() == MarkKind::Point {
        let point_marks = marks.point_marks(&rig.views);
        if point_marks.len() < 2 {
            return Err("Mark the inclusion in at least two views.".to_owned());
        }
        let located = locate_point(&scene, &point_marks, &options)
            .map_err(|error| locate_error_text(&error, &names))?;
        let target = located.point_vec();
        let miss_mm = ghost_miss_mm(&located);
        let overlays = (0..views)
            .map(|view| {
                let marked = point_marks
                    .iter()
                    .find(|mark| mark.view == view)
                    .map(|mark| mark.pixel);
                ViewOverlay {
                    reprojections: reproject(&scene, view, target, marked)
                        .map(|reprojection| VertexReprojection {
                            vertex: 0,
                            reprojection,
                        })
                        .into_iter()
                        .collect(),
                    ghosts: predict_ghosts(&scene, view, target, MAX_GHOST_BOUNCES, miss_mm),
                }
            })
            .collect();
        return Ok(Solution {
            found: Found::Point(located),
            overlays,
        });
    }
    if let Some(problem) = marks.vertex_count_problem(&names) {
        return Err(problem);
    }
    let lines = marks.polylines(&rig.views);
    if lines.len() < 2 {
        return Err(format!(
            "Mark the {} in at least two views.",
            marks.kind().word()
        ));
    }
    let located = locate_polyline(&scene, &lines, marks.kind().closed(), &options)
        .map_err(|error| locate_error_text(&error, &names))?;
    let overlays = (0..views)
        .map(|view| {
            let drawn = lines.iter().find(|line| line.view == view);
            let reprojections = located
                .vertices
                .iter()
                .enumerate()
                .filter_map(|(vertex, found)| {
                    let marked = drawn.and_then(|line| line.pixels.get(vertex)).copied();
                    reproject(&scene, view, found.point_vec(), marked).map(|reprojection| {
                        VertexReprojection {
                            vertex,
                            reprojection,
                        }
                    })
                })
                .collect();
            ViewOverlay {
                reprojections,
                ghosts: Vec::new(),
            }
        })
        .collect();
    Ok(Solution {
        found: Found::Line(located),
        overlays,
    })
}

/// A refusal of the core in words: the views whose marks could not be used, and why.
fn locate_error_text(error: &LocateError, names: &[String]) -> String {
    let name = |view: usize| names.get(view).map_or("a view", String::as_str);
    match error {
        LocateError::TooFewViews { usable, views } => {
            let mut text = format!(
                "Only {usable} of the marks reach the stone's interior; at least 2 are needed."
            );
            for report in views {
                if report.status != ViewStatus::Used {
                    let _ = write!(
                        text,
                        " {}: {}.",
                        name(report.view),
                        status_words(report.status)
                    );
                }
            }
            text
        }
        LocateError::AtVertex { index, reason } => {
            format!("Vertex {}: {}", index + 1, locate_error_text(reason, names))
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locate_io::marks::MarkLayer;
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::locate::{InsideState, Projection, box_mesh};

    /// A located point of two views with the given residual and position uncertainty.
    fn located(rms_mm: f64, uncertainty_mm: f64) -> Located {
        Located {
            point: [0.0; 3],
            rms_mm,
            sigma_mm: rms_mm,
            used_views: 2,
            inside: InsideState::Inside,
            views: Vec::new(),
            uncertainty_mm,
        }
    }

    #[test]
    fn the_margin_follows_the_uncertainty_when_the_rays_agree() {
        for (rms_mm, uncertainty_mm, margin_mm) in [
            (0.0, 0.5, 1.0),
            (0.4, 0.1, 0.8),
            (0.0, 0.0, 0.3),
            (0.0, 0.15, 0.3),
        ] {
            let got = Found::Point(located(rms_mm, uncertainty_mm)).margin_mm();
            assert!(
                (got - margin_mm).abs() < 1e-12,
                "{rms_mm} {uncertainty_mm}: {got}"
            );
        }
    }

    /// A cube of 10 mm around the origin, a rig of eight cameras, and the stone's index equal
    /// to the surrounding index so the rays do not bend: the located point is then the
    /// straight-line one and can be checked exactly.
    fn fixture() -> (RoughMesh, RigProfile) {
        let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
        let views = RigProfile::side_layout(
            150.0,
            30.0,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        );
        let mut rig = RigProfile::new("test", views, 1.5);
        rig.surround_n = 1.5;
        (mesh, rig)
    }

    fn mark_point(rig: &RigProfile, point: DVec3, views: &[usize]) -> MarkSet {
        let mut marks = MarkSet::new(rig.views.len());
        for &view in views {
            marks.click(view, MarkLayer::Inclusion, seen_at(rig, view, point));
        }
        marks
    }

    /// Where `point` shows in the photo of `view`, as fractions of the picture.
    fn seen_at(rig: &RigProfile, view: usize, point: DVec3) -> [f64; 2] {
        let pose = &rig.views[view];
        let [x, y] = pose.project(point).expect("in front").to_array();
        [
            x / f64::from(pose.image_size[0]),
            y / f64::from(pose.image_size[1]),
        ]
    }

    #[test]
    fn a_point_marked_in_every_view_is_found_where_it_is() {
        let (mesh, rig) = fixture();
        let point = DVec3::new(0.8, -0.5, 0.3);
        let marks = mark_point(&rig, point, &[0, 1, 2, 3, 4, 5, 6, 7]);
        let solution = solve(&mesh, &rig, Rigid::IDENTITY, &marks).expect("solved");
        let Found::Point(located) = &solution.found else {
            panic!("a point");
        };
        assert!((located.point_vec() - point).length() < 1e-3, "{located:?}");
        assert_eq!(located.used_views, 8);
        assert_eq!(solution.overlays.len(), 8);
        assert!(
            solution
                .overlays
                .iter()
                .all(|overlay| overlay.reprojections.len() == 1),
            "every photo shows the point"
        );
        assert!(solution.found.margin_mm() >= 0.3);
    }

    #[test]
    fn one_mark_is_not_enough() {
        let (mesh, rig) = fixture();
        let marks = mark_point(&rig, DVec3::ZERO, &[0]);
        let message = solve(&mesh, &rig, Rigid::IDENTITY, &marks).unwrap_err();
        assert!(message.contains("at least two views"), "{message}");
    }

    #[test]
    fn a_line_needs_the_same_vertices_in_every_view() {
        let (mesh, rig) = fixture();
        let mut marks = MarkSet::new(8);
        marks.set_kind(MarkKind::Line);
        let line = MarkLayer::Inclusion;
        for point in [DVec3::new(-1.0, 0.0, 0.0), DVec3::new(1.0, 0.5, 0.0)] {
            for view in [0, 2] {
                marks.click(view, line, seen_at(&rig, view, point));
            }
        }
        marks.click(2, line, seen_at(&rig, 2, DVec3::new(2.0, 0.5, 0.0)));
        let message = solve(&mesh, &rig, Rigid::IDENTITY, &marks).unwrap_err();
        assert!(message.contains("same line vertices"), "{message}");
    }

    #[test]
    fn a_line_is_located_vertex_by_vertex() {
        let (mesh, rig) = fixture();
        let mut marks = MarkSet::new(8);
        marks.set_kind(MarkKind::Line);
        let line = MarkLayer::Inclusion;
        let ends = [DVec3::new(-1.0, 0.0, 0.0), DVec3::new(1.0, 0.5, 0.2)];
        for point in ends {
            for view in [0, 2, 4, 6] {
                marks.click(view, line, seen_at(&rig, view, point));
            }
        }
        let solution = solve(&mesh, &rig, Rigid::IDENTITY, &marks).expect("solved");
        let Found::Line(found) = &solution.found else {
            panic!("a line");
        };
        assert_eq!(found.vertices.len(), 2);
        for (vertex, end) in found.vertices.iter().zip(ends) {
            assert!((vertex.point_vec() - end).length() < 1e-3);
        }
        assert_eq!(solution.overlays[0].ghosts.len(), 0);
    }

    #[test]
    fn a_mark_that_misses_the_stone_is_explained_by_view_name() {
        let (mesh, rig) = fixture();
        let mut marks = MarkSet::new(8);
        let point = MarkLayer::Inclusion;
        // Far outside the stone's image in two views.
        marks.click(0, point, [0.0025, 0.0025]);
        marks.click(1, point, [0.0025, 0.0025]);
        let message = solve(&mesh, &rig, Rigid::IDENTITY, &marks).unwrap_err();
        assert!(message.contains("Only 0 of the marks"), "{message}");
        assert!(message.contains("+X upper"), "{message}");
        assert!(message.contains("misses the stone"), "{message}");
    }

    /// The ghost-miss threshold follows the position uncertainty too, not the
    /// ray residual alone: a point fixed by rays that agree (residual near zero) but cross at a
    /// small angle keeps the ghosts its uncertainty allows, as its margin does.
    #[test]
    fn the_ghost_miss_threshold_widens_with_the_position_uncertainty() {
        // Rays that agree, poorly fixed point: the uncertainty sets the threshold.
        assert!((ghost_miss_mm(&located(0.0, 0.5)) - 1.5).abs() < 1e-12);
        // Well fixed and agreeing: the floor.
        assert!((ghost_miss_mm(&located(0.01, 0.02)) - GHOST_MISS_FLOOR_MM).abs() < 1e-12);
        // Rays that disagree more than the point is uncertain: three times the residual.
        assert!((ghost_miss_mm(&located(0.4, 0.1)) - 1.2).abs() < 1e-12);
    }

    /// Two cameras on the same side 0.6 degrees apart give rays that
    /// agree exactly (residual near zero) yet fix the depth poorly. The solve reports a position
    /// uncertainty far above its residual, a pair at right angles reports a small one, and the
    /// headline the report shows carries both figures, so a zero residual is never read as a
    /// well-fixed point.
    #[test]
    fn near_parallel_rays_have_a_zero_residual_and_a_large_uncertainty_in_the_report() {
        let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
        let views = RigProfile::side_layout(
            150.0,
            0.3,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        );
        let mut rig = RigProfile::new("near parallel", views, 1.5);
        rig.surround_n = 1.5;
        let point = DVec3::new(0.8, -0.5, 0.3);
        let located = |views: &[usize]| {
            let marks = mark_point(&rig, point, views);
            let solution = solve(&mesh, &rig, Rigid::IDENTITY, &marks).expect("solved");
            let Found::Point(located) = &solution.found else {
                panic!("a point");
            };
            (
                located.clone(),
                crate::locate_io::report::found_summary(&solution.found),
            )
        };
        // Views 0 and 1 are +X upper and +X lower: the rays are 0.6 degrees apart.
        let (parallel, headline) = located(&[0, 1]);
        // Views 0 and 4 are +X upper and +Y upper: the rays are at right angles.
        let (crossing, _) = located(&[0, 4]);
        assert!(parallel.rms_mm < 1e-3, "the rays agree: {parallel:?}");
        assert!(
            parallel.uncertainty_mm > 10.0 * crossing.uncertainty_mm,
            "near-parallel rays leave the point poorly fixed: {} vs {}",
            parallel.uncertainty_mm,
            crossing.uncertainty_mm
        );
        assert!(parallel.uncertainty_mm > parallel.rms_mm);
        assert!(headline.contains("RMS"), "{headline}");
        assert!(headline.contains("position uncertainty"), "{headline}");
    }

    #[test]
    fn alignment_without_outlines_is_refused_in_words() {
        let (mesh, rig) = fixture();
        let message = align(&mesh, &rig, &[], Rigid::IDENTITY).unwrap_err();
        assert!(message.contains("outline"), "{message}");
    }
}
