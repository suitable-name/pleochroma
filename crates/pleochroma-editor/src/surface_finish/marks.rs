//! The Show Surface Finish overlay's marks: a dot on every facet with a surface finish,
//! tinted by its grade, and a short scratch tick on polished facets.

use glam::Vec3;
use pleochroma::{
    geometry::meet_solver::SolvedTier,
    optics::raytracer::{
        Camera,
        surface::{FacetSurface, FacetingMachine, SurfaceKind, sweep::scratch_direction},
    },
};
use pleochroma_cut_core::{AlignedMasts, Design};

use crate::manipulate::{ScreenSize, project};

/// Half the length of a scratch tick, as a fraction of the stone's bounding radius.
pub const TICK_HALF_LENGTH: f32 = 0.07;

/// A scratch ratio above this has a direction worth drawing.
const MIN_DIRECTIONAL_ANISOTROPY: f32 = 1.001;

/// One mark in model space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceMark {
    /// The facet's centroid.
    pub centre: Vec3,
    /// The two ends of the scratch tick; `None` for a facet whose finish is round.
    pub tick: Option<(Vec3, Vec3)>,
    /// The mark's tint as red, green and blue bytes.
    pub tint: [u8; 3],
}

/// The tint of a finish: polishes run from teal (mirror) through green and yellow to amber
/// (pre-polish); ground finishes run from orange to ruby as they get rougher.
#[must_use]
pub fn surface_tint(word: FacetSurface) -> [u8; 3] {
    match word.kind() {
        SurfaceKind::Ideal => [130, 130, 130],
        SurfaceKind::Polished => match word.rq_nm() {
            rq if rq <= 1.5 => [64, 201, 176],
            rq if rq <= 4.0 => [110, 200, 110],
            rq if rq <= 12.0 => [225, 200, 80],
            _ => [235, 140, 60],
        },
        SurfaceKind::Frosted | SurfaceKind::Ground => {
            if word.ground_alpha() < 0.4 {
                [225, 100, 80]
            } else {
                [200, 60, 90]
            }
        }
    }
}

/// The marks of the `(centroid, outward normal, finish)` facets that face a camera at `eye`.
/// An ideal finish gets no mark.
#[must_use]
pub fn surface_marks(
    facets: &[(Vec3, Vec3, FacetSurface)],
    machine: &FacetingMachine,
    eye: Vec3,
    half_length: f32,
) -> Vec<SurfaceMark> {
    facets
        .iter()
        .filter(|(centre, normal, word)| !word.is_ideal() && normal.dot(eye - *centre) > 0.0)
        .map(|&(centre, normal, word)| {
            let directional = word.kind() == SurfaceKind::Polished
                && word.anisotropy() > MIN_DIRECTIONAL_ANISOTROPY;
            let tick = directional.then(|| {
                let angle = word
                    .custom_angle_deg()
                    .unwrap_or_else(|| machine.nominal_angle_deg());
                let along = scratch_direction(normal, angle) * half_length;
                (centre - along, centre + along)
            });
            SurfaceMark {
                centre,
                tick,
                tint: surface_tint(word),
            }
        })
        .collect()
}

/// The `(outward normal, finish)` of every facet plane of `design`, by facet id.
///
/// Taken from the masts the design was solved with; it depends on the design and its solve, not
/// on a camera, so a caller may keep it across frames. `None` when the design has no surface
/// finish or when `masts` does not fit the design's tiers.
#[must_use]
pub fn facet_finishes(design: &Design, masts: &[SolvedTier]) -> Option<Vec<(Vec3, FacetSurface)>> {
    if !design.has_surface() {
        return None;
    }
    let masts = AlignedMasts::try_new(design, masts).ok()?;
    let words = design.facet_surfaces_from_solved(masts.as_slice());
    let planes = design.planes_from_aligned(&masts);
    Some(
        words
            .iter()
            .zip(&planes)
            .map(|(&word, &(normal, _))| (normal.as_vec3(), word))
            .collect(),
    )
}

/// The `(centroid, outward normal, finish)` of every facet of `finishes` that has a centroid in
/// the frame's `centroids` (both indexed by facet id). `None` when no facet has one.
#[must_use]
pub fn facets_in_frame(
    finishes: &[(Vec3, FacetSurface)],
    centroids: &[Option<Vec3>],
) -> Option<Vec<(Vec3, Vec3, FacetSurface)>> {
    let facets: Vec<(Vec3, Vec3, FacetSurface)> = finishes
        .iter()
        .enumerate()
        .filter_map(|(id, &(normal, word))| {
            let centre = centroids.get(id).copied().flatten()?;
            Some((centre, normal, word))
        })
        .collect();
    (!facets.is_empty()).then_some(facets)
}

/// The `(centroid, outward normal, finish)` of every facet plane of `design` that has a centroid:
/// [`facet_finishes`] joined with the frame's centroids by [`facets_in_frame`].
#[must_use]
pub fn surface_facets(
    design: &Design,
    masts: &[SolvedTier],
    centroids: &[Option<Vec3>],
) -> Option<Vec<(Vec3, Vec3, FacetSurface)>> {
    facets_in_frame(&facet_finishes(design, masts)?, centroids)
}

/// One mark placed in a frame: its projected centre, its projected tick ends and its tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedMark {
    /// The projected centre of the mark.
    pub centre: (f32, f32),
    /// The start of the scratch tick, or the centre for a round finish.
    pub from: (f32, f32),
    /// The end of the scratch tick, or the centre for a round finish.
    pub to: (f32, f32),
    /// The mark's tint as red, green and blue bytes.
    pub tint: [u8; 3],
}

/// The marks projected into the frame `size` by `camera`. A mark whose centre or either tick end
/// does not project is dropped; a round finish is drawn as a dot at its centre.
#[must_use]
pub fn place_marks(marks: &[SurfaceMark], camera: &Camera, size: ScreenSize) -> Vec<PlacedMark> {
    marks
        .iter()
        .filter_map(|mark| {
            let centre = project(camera, mark.centre, size)?;
            let (from, to) = match mark.tick {
                Some((a, b)) => {
                    let a = project(camera, a, size)?;
                    let b = project(camera, b, size)?;
                    ((a.x, a.y), (b.x, b.y))
                }
                None => ((centre.x, centre.y), (centre.x, centre.y)),
            };
            Some(PlacedMark {
                centre: (centre.x, centre.y),
                from,
                to,
                tint: mark.tint,
            })
        })
        .collect()
}
