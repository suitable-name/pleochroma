//! Pass 2 of the calibration: the coated diagonal triangulated through the glass.

use std::collections::BTreeSet;

use glam::{DVec2, DVec3};

use super::{CalibrationError, CubeSpec, DiagonalLine};
use crate::rough_plan::locate::{
    rig::{RigProfile, Rigid},
    solve::levenberg_marquardt,
    trace::{Scene, trace_pixel},
    triangulate::Line,
};

/// Whether `point` (mesh frame) is seen through the glass from `view`: the straight line of
/// sight to it meets the surface before the point does.
pub(in super::super) fn seen_through(scene: &Scene<'_>, view: usize, point: DVec3) -> bool {
    let Some(pose) = scene.rig.views.get(view) else {
        return false;
    };
    let Some(pixel) = pose.project(scene.alignment.to_rig(point)) else {
        return false;
    };
    let Some((origin, dir)) = scene.camera_ray(view, pixel) else {
        return false;
    };
    let along = (point - origin).dot(dir);
    let slack = 1e-6 * scene.mesh_scale();
    scene
        .mesh
        .first_hit(origin, dir, 0.0)
        .is_some_and(|hit| hit.t < along - slack)
}

/// The signed gap between a ray and the line through `point` along `along`.
fn line_gap(ray: &Line, point: DVec3, along: DVec3) -> f64 {
    let cross = ray.dir.cross(along);
    let length = cross.length();
    let rel = ray.origin - point;
    if length < 1e-9 {
        (rel - along * rel.dot(along)).length()
    } else {
        rel.dot(cross) / length
    }
}

/// How far the line fit starts from the nominal edge, in mm.
///
/// The two ends move in opposite directions, so the start is off in position and direction.
/// The result shows what the rays say, not where the fit began.
const START_OFFSET_MM: DVec3 = DVec3::new(0.6, -0.5, 0.4);

/// Fits the line that every ray meets as closely as possible.
///
/// It starts from the nominal ends `start_a` and `start_b`, moved by +/- [`START_OFFSET_MM`].
/// Returns two points of the fitted line.
fn fit_line(rays: &[Line], start_a: DVec3, start_b: DVec3) -> (DVec3, DVec3) {
    let (start_a, start_b) = (start_a + START_OFFSET_MM, start_b - START_OFFSET_MM);
    let begin = [
        start_a.x, start_a.y, start_a.z, start_b.x, start_b.y, start_b.z,
    ];
    let fit = levenberg_marquardt(&begin, &[1e-4; 6], 80, &|p| {
        let first = DVec3::new(p[0], p[1], p[2]);
        let second = DVec3::new(p[3], p[4], p[5]);
        let along = (second - first).normalize_or_zero();
        rays.iter().map(|ray| line_gap(ray, first, along)).collect()
    });
    (
        DVec3::new(fit.params[0], fit.params[1], fit.params[2]),
        DVec3::new(fit.params[3], fit.params[4], fit.params[5]),
    )
}

/// The rays of the clicks along diagonal edge `edge`, from every view that sees its midpoint
/// `middle` through the glass, and the views that contributed. Views that do not go in `skipped`.
fn gather_edge_rays(
    scene: &Scene<'_>,
    lines: &[DiagonalLine],
    edge: u8,
    middle: DVec3,
    skipped: &mut Vec<String>,
) -> (Vec<Line>, BTreeSet<usize>) {
    let mut rays = Vec::new();
    let mut views = BTreeSet::new();
    for item in lines.iter().filter(|item| item.edge == edge) {
        if !seen_through(scene, item.view, middle) {
            skipped.push(format!(
                "diagonal edge {} in view {} is not seen through the glass",
                edge + 1,
                item.view + 1
            ));
            continue;
        }
        let before = rays.len();
        rays.extend(item.pixels.iter().filter_map(|&pixel| {
            let path = trace_pixel(scene, item.view, DVec2::from_array(pixel), 0).ok()?;
            let leg = path.legs.first().copied()?;
            Some(Line {
                origin: leg.from,
                dir: leg.dir(),
            })
        }));
        if rays.len() > before {
            views.insert(item.view);
        }
    }
    (rays, views)
}

/// Pass 2: triangulates the edges of the coated diagonal through the glass with the refractive
/// solver and compares them with the true edges and plane.
///
/// `rig` is the refined rig of pass 1 and `edge_mm` the fitted edge. An edge is triangulated
/// from the clicks of the views that see it through the glass (the straight line of sight to its
/// middle meets a face first) and needs at least two such views.
///
/// # Errors
///
/// [`CalibrationError`] for an unusable rig or cube, or when no diagonal edge was seen through
/// the glass by two views.
pub(in super::super) fn check_diagonal(
    rig: &RigProfile,
    cube: &CubeSpec,
    edge_mm: f64,
    lines: &[DiagonalLine],
) -> Result<DiagonalCheck, CalibrationError> {
    rig.validate().map_err(CalibrationError::Rig)?;
    cube.check()?;
    let mesh = CubeSpec::mesh(edge_mm).map_err(CalibrationError::Mesh)?;
    let mut glass = rig.clone();
    glass.stone_n = cube.n_d;
    let scene = Scene::new(&mesh, &glass, Rigid::IDENTITY);
    let corners = cube.diagonal_corners(edge_mm);
    let (plane_point, plane_normal) = (corners[0], cube.diagonal_normal());
    let mut edges = Vec::new();
    let mut skipped = Vec::new();
    for edge in 0..4_u8 {
        let (end_a, end_b) = (
            corners[usize::from(edge)],
            corners[(usize::from(edge) + 1) % 4],
        );
        let middle = end_a.midpoint(end_b);
        let (rays, views) = gather_edge_rays(&scene, lines, edge, middle, &mut skipped);
        if views.len() < 2 {
            skipped.push(format!(
                "diagonal edge {} has fewer than two views through the glass",
                edge + 1
            ));
            continue;
        }
        if rays.len() < 4 {
            skipped.push(format!(
                "diagonal edge {} has fewer than four usable clicks",
                edge + 1
            ));
            continue;
        }
        let (fit_a, fit_b) = fit_line(&rays, end_a, end_b);
        let along = (fit_b - fit_a).normalize_or_zero();
        let foot = |truth: DVec3| fit_a + along * (truth - fit_a).dot(along);
        let ends = [end_a, end_b].map(foot);
        edges.push(EdgeDeviation {
            edge,
            views: views.len(),
            rays: rays.len(),
            end_deviation_mm: [(ends[0] - end_a).length(), (ends[1] - end_b).length()],
            end_plane_mm: ends.map(|end| plane_normal.dot(end - plane_point).abs()),
        });
    }
    if edges.is_empty() {
        return Err(CalibrationError::NoDiagonalEdges);
    }
    let rms =
        |values: Vec<f64>| (values.iter().map(|v| v * v).sum::<f64>() / values.len() as f64).sqrt();
    Ok(DiagonalCheck {
        deviation_rms_mm: rms(edges.iter().flat_map(|e| e.end_deviation_mm).collect()),
        plane_rms_mm: rms(edges.iter().flat_map(|e| e.end_plane_mm).collect()),
        edges,
        skipped,
    })
}

/// The deviation of one triangulated diagonal edge from the true one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeDeviation {
    /// Which diagonal edge (0 to 3).
    pub edge: u8,
    /// How many views saw it through the glass.
    pub views: usize,
    /// How many rays were used.
    pub rays: usize,
    /// The distance of each true end from the triangulated line, in mm.
    pub end_deviation_mm: [f64; 2],
    /// The distance of the triangulated line's points nearest the true ends from the true
    /// diagonal plane, in mm.
    pub end_plane_mm: [f64; 2],
}

/// The result of pass 2.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagonalCheck {
    /// The edges that were triangulated.
    pub edges: Vec<EdgeDeviation>,
    /// The RMS of all the end deviations, in mm.
    pub deviation_rms_mm: f64,
    /// The RMS of all the distances from the true plane, in mm.
    pub plane_rms_mm: f64,
    /// Why some edges were left out.
    pub skipped: Vec<String>,
}
