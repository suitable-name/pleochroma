//! Zone suggestions from the residual of a fit or from the transmittance images.
//!
//! Assistance only: the result is a list of candidate shapes with scores, never applied to
//! anything.
//!
//! # Pipeline (deterministic)
//!
//! 1. **Segmentation** ([`segment_views`]). The valid pixels of all views are pooled and
//!    clustered by k-means: transmittance images in CIELAB (linear camera RGB read as linear sRGB,
//!    D65), residual maps on the whitened channel vector. The seeds are quantiles of the pixels
//!    sorted by `L` (first channel); Lloyd iterations run in pixel order. With `k` unset, the
//!    counts from `k_min` to `k_max` are tried, each only when the rule needs it. The first count
//!    is kept that explains all but 5 % of the variance, or whose inertia the next count does not
//!    reduce below the `elbow` fraction (else the largest count). A count of 1 means the images
//!    show no structure: nothing is suggested. Clusters are numbered by the first channel of their
//!    centre, ascending (label 0 is the darkest in Lab).
//! 2. **Smoothing.** Iterated conditional modes with a Potts prior, a fixed number of raster
//!    sweeps: each pixel takes the label that minimises `|x - mu|^2 / (2 sigma^2) + beta * (number
//!    of 4-neighbours with another label)`.
//! 3. **Back-projection.** Between two 4-neighbouring pixels with different labels lies a
//!    boundary sample (the midpoint of their shared edge). Its camera ray is traced into the
//!    stone with `locate::trace_pixel`; the candidate 3D point is where the ray enters the surface
//!    ([`BackProjection::SurfaceEntry`]) or the middle of its first interior leg
//!    ([`BackProjection::LegMidpoint`]).
//! 4. **Fitting.** The points of each pair of labels are fitted with a half space, a cylinder
//!    and prisms ([`fit_half_space`] and friends), once, then again without the points farther
//!    from the fit than `max(2.5 tol, 2 rms)`. The zone is the side of the boundary where the
//!    label with the smaller number lies (the darker cluster of a Lab segmentation); the
//!    orientation is taken from the traced surface points of that label. With surface-entry
//!    points, a candidate whose boundary surface is tangent to the mesh surface at most of its
//!    inliers is dropped: it only follows the stone's skin and divides nothing inside.
//!    When the half space through all the points fits worse than the tolerance, the plane most
//!    of the points agree on is tried as well ([`consensus_plane`]), and the better of the two
//!    is the candidate: a stone with flat faces shows the other half of itself in its faces near
//!    the rim, which adds colour steps that belong to no boundary. Those stray points lie in
//!    lines of their own, so a plane counts there only when it also divides the surface points
//!    of the two clusters about as well as the best plane tried. A boundary sample whose ray
//!    cannot be followed (it runs along an edge of the mesh) is tried a thousandth of a pixel
//!    to each side ([`back_project_sample`]).
//!
//! # Limits (also in the manual)
//!
//! The surface-entry rule is exact for a boundary seen edge-on (a plane that contains the viewing
//! direction) and biased otherwise: the colour step in the photo is where rays cross the boundary
//! INSIDE the stone, which the entry point does not know. The points of different views then
//! disagree and the fit residual shows it; the suggestion is a starting point for the manual
//! marking, not a result. Candidates with a large residual get a small score.
//!
//! Transmittance images of a stone with flat faces are no evidence of zones. Each face bends the
//! backlight differently, so the images show regions of different brightness that follow the
//! faces, and the clustering cannot tell them from colour: an unzoned hexagonal prism is offered
//! six zones (`tests/zoning_validation/suggestion.rs`). The residual maps of a fit do not have
//! this, because the fit's model traces the same faces. The application therefore suggests only
//! from residual maps, with the fit's verdict as [`SuggestOptions::structure_evidence`];
//! transmittance views are for model images and for boundaries that are known to be there.

use std::collections::BTreeMap;

use glam::{DVec2, DVec3};
use pleochroma::optics::zoning::ZoneShape;

use super::{
    fit::{
        BoundaryPoints, FittedZoneShape, RadialRole, ZoneFitError, fit_cylinder, fit_half_space,
        fit_prism,
    },
    geometry::{axis_reference, polygon_normals},
    segment::segment_views,
};
use crate::rough_plan::{
    colour_fit::{
        forward::ViewPrediction,
        solve::{ObservedView, ResidualMap},
    },
    locate::{Projection, Scene, trace_pixel},
    photometry::WorkingGrid,
};

/// The label of a pixel that is not used.
pub const NO_LABEL: u8 = u8::MAX;

/// The cosine of the angle below which the normal of a boundary surface and the normal of the
/// mesh surface at the same point count as the same direction.
const SKIN_COSINE: f64 = 0.95;

/// The share of a candidate's inlier points that must lie where its surface is tangent to the
/// mesh surface for the candidate to count as the stone's skin.
const SKIN_SHARE: f64 = 0.5;

/// The most boundary points whose triples [`consensus_plane`] tries as planes: 32 points are
/// 4960 planes.
const CONSENSUS_SAMPLE: usize = 32;

/// How far a boundary sample is moved when its ray cannot be followed, as a part of a working
/// pixel ([`back_project_sample`]).
const SAMPLE_NUDGE_PIXELS: f64 = 1e-3;

/// The slack of [`consensus_plane`]'s dividing rule: one surface point in this many.
///
/// A plane is compared by its boundary points only when it puts at most that share more of the
/// clusters' surface points on the wrong side than the best plane does (at least one point).
const DIVIDE_SLACK_DIVISOR: usize = 50;

/// What the pixel values of a [`SuggestView`] mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestKind {
    /// Linear camera RGB relative to the empty rig (clustered in CIELAB).
    Transmittance,
    /// Whitened residuals (clustered as plain 3-vectors).
    Residual,
}

/// One view's image on its working grid.
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestView {
    /// The rig view index.
    pub view: usize,
    /// The working grid.
    pub grid: WorkingGrid,
    /// The values, row-major (`grid.width * grid.height`).
    pub values: Vec<[f32; 3]>,
    /// Whether a pixel is used.
    pub valid: Vec<bool>,
    /// What the values are.
    pub kind: SuggestKind,
}

impl SuggestView {
    /// The predicted transmittance of a forward evaluation (synthetic data or a model image).
    #[must_use]
    pub fn from_prediction(prediction: &ViewPrediction) -> Self {
        Self {
            view: prediction.view,
            grid: prediction.grid,
            values: prediction.rgb.clone(),
            valid: prediction.valid.clone(),
            kind: SuggestKind::Transmittance,
        }
    }

    /// A photo's transmittance image; pixels with a non-finite value or variance are unused.
    #[must_use]
    pub fn from_observed(grid: WorkingGrid, observed: &ObservedView) -> Self {
        let valid = observed
            .values
            .iter()
            .zip(&observed.variance)
            .map(|(v, s)| v.iter().chain(s.iter()).all(|x| x.is_finite()))
            .collect();
        Self {
            view: observed.view,
            grid,
            values: observed.values.clone(),
            valid,
            kind: SuggestKind::Transmittance,
        }
    }

    /// The whitened residual map of a fit.
    #[must_use]
    pub fn from_residual(grid: WorkingGrid, map: &ResidualMap) -> Self {
        Self {
            view: map.view,
            grid,
            values: map.whitened.clone(),
            valid: map.valid.clone(),
            kind: SuggestKind::Residual,
        }
    }
}

/// How a boundary pixel becomes a 3D point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackProjection {
    /// The point where the camera ray meets the stone's surface.
    SurfaceEntry,
    /// The middle of the first stretch of the refracted ray inside the stone.
    LegMidpoint,
}

/// Settings of the suggestion. The defaults are described in the module docs.
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestOptions {
    /// The fewest clusters tried (default 1: the images may show no structure).
    pub k_min: usize,
    /// The most clusters tried (default 4).
    pub k_max: usize,
    /// A fixed number of clusters (overrides the range).
    pub k: Option<usize>,
    /// The elbow ratio of the cluster-count rule (default 0.7).
    pub elbow: f64,
    /// Lloyd iterations (default 50).
    pub kmeans_iterations: usize,
    /// The weight `beta` of the smoothness prior (default 1.5).
    pub smoothness: f64,
    /// Smoothing sweeps (default 8).
    pub icm_sweeps: usize,
    /// The fewest boundary points a pair of clusters needs (default 12).
    pub min_boundary_points: usize,
    /// The most boundary samples per cluster pair and view that are traced (default 150).
    pub max_points_per_pair_view: usize,
    /// The most pixels per view traced to orient the shapes (default 300).
    pub label_samples_per_view: usize,
    /// How boundary pixels become points (default the surface entry).
    pub back_projection: BackProjection,
    /// The fit tolerance as a fraction of the mesh size (default 0.01); at least half a working
    /// pixel in mm is used.
    pub fit_tolerance_fraction: f64,
    /// The crystal axis, to fix the axis of the cylinders and prisms.
    pub c_axis: Option<DVec3>,
    /// Try cylinders (default true).
    pub try_cylinder: bool,
    /// The side counts of the prisms tried (default 3 and 6).
    pub prism_sides: Vec<u32>,
    /// Suggestions scoring below this are dropped (default 0.15).
    pub min_score: f64,
    /// The most suggestions returned (default 6).
    pub max_suggestions: usize,
    /// What a colour fit says about the stone, when there is one: whether its residual is
    /// structured enough to ask whether the stone is zoned (`ColourFit::suggest_zoning`).
    /// `Some(false)` gives no suggestions; `None` (default) assumes nothing.
    pub structure_evidence: Option<bool>,
}

impl Default for SuggestOptions {
    fn default() -> Self {
        Self {
            k_min: 1,
            k_max: 4,
            k: None,
            elbow: 0.7,
            kmeans_iterations: 50,
            smoothness: 1.5,
            icm_sweeps: 8,
            min_boundary_points: 12,
            max_points_per_pair_view: 150,
            label_samples_per_view: 300,
            back_projection: BackProjection::SurfaceEntry,
            fit_tolerance_fraction: 0.01,
            c_axis: None,
            try_cylinder: true,
            prism_sides: vec![3, 6],
            min_score: 0.15,
            max_suggestions: 6,
            structure_evidence: None,
        }
    }
}

/// Why no suggestion could be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuggestError {
    /// There are not enough valid pixels.
    NoPixels,
    /// The views do not all hold the same kind of image.
    MixedKinds,
    /// The values or the validity of this view do not match its grid.
    BadView(usize),
    /// A setting is out of range.
    BadOptions(&'static str),
}

impl std::fmt::Display for SuggestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoPixels => write!(f, "there are not enough usable pixels to segment"),
            Self::MixedKinds => write!(f, "the views mix transmittance images and residual maps"),
            Self::BadView(v) => write!(f, "view {} does not match its working grid", v + 1),
            Self::BadOptions(what) => write!(f, "invalid setting: {what}"),
        }
    }
}

impl std::error::Error for SuggestError {}

/// The labels of one view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewLabels {
    /// The rig view index.
    pub view: usize,
    /// Working pixels across.
    pub width: usize,
    /// Working pixels down.
    pub height: usize,
    /// The cluster of every pixel, [`NO_LABEL`] for unused pixels.
    pub labels: Vec<u8>,
}

/// The segmentation of the views.
#[derive(Debug, Clone, PartialEq)]
pub struct Segmentation {
    /// The number of clusters kept (non-empty after smoothing).
    pub k: usize,
    /// The centre of every cluster in the clustering space (CIELAB for transmittance images).
    pub centres: Vec<[f64; 3]>,
    /// The inertia of every cluster count that was run, as `(k, inertia)`, in the order run.
    pub inertia: Vec<(usize, f64)>,
    /// The labels of every view, in the order of the input.
    pub views: Vec<ViewLabels>,
}

/// One suggested zone shape. Never applied automatically.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneSuggestion {
    /// The shape in the mesh frame (use with an identity zone frame).
    pub shape: ZoneShape,
    /// The score in `0..=1`: inlier fraction, times `1 / (1 + (rms / tolerance)^2)`, times a
    /// preference for simpler shapes (half space 1, cylinder 0.9, prism 0.85).
    pub score: f64,
    /// The number of views that contributed at least 3 inlier boundary points.
    pub views_supporting: usize,
    /// The residual RMS of the inliers, mm.
    pub rms_mm: f64,
    /// The inlier boundary points.
    pub boundary_points: usize,
    /// The two clusters whose boundary this is, smaller number first.
    pub labels: [u8; 2],
    /// The cluster the zone is made of (the smaller label).
    pub target_label: u8,
    /// The centre of that cluster in the clustering space.
    pub target_centre: [f64; 3],
}

/// The segmentation and the suggestions.
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestReport {
    /// The segmentation.
    pub segmentation: Segmentation,
    /// The suggestions, best first.
    pub suggestions: Vec<ZoneSuggestion>,
}

/// One boundary sample between two clusters.
struct Sample {
    slot: usize,
    position: DVec2,
}

/// The boundary samples of every pair of clusters, in raster order per view (horizontal pairs of
/// a view first, then vertical ones).
fn boundary_samples(
    views: &[SuggestView],
    segmentation: &Segmentation,
) -> BTreeMap<(u8, u8), Vec<Sample>> {
    let mut out: BTreeMap<(u8, u8), Vec<Sample>> = BTreeMap::new();
    for (slot, (v, vl)) in views.iter().zip(&segmentation.views).enumerate() {
        let (w, h) = (vl.width, vl.height);
        let at = |x: usize, y: usize| vl.labels[y * w + x];
        let place = |gx: f64, gy: f64| {
            DVec2::new(
                v.grid.origin[0] + gx * v.grid.scale,
                v.grid.origin[1] + gy * v.grid.scale,
            )
        };
        for y in 0..h {
            for x in 0..w.saturating_sub(1) {
                let (a, b) = (at(x, y), at(x + 1, y));
                if a != NO_LABEL && b != NO_LABEL && a != b {
                    out.entry((a.min(b), a.max(b))).or_default().push(Sample {
                        slot,
                        position: place(x as f64 + 1.0, y as f64 + 0.5),
                    });
                }
            }
        }
        for y in 0..h.saturating_sub(1) {
            for x in 0..w {
                let (a, b) = (at(x, y), at(x, y + 1));
                if a != NO_LABEL && b != NO_LABEL && a != b {
                    out.entry((a.min(b), a.max(b))).or_default().push(Sample {
                        slot,
                        position: place(x as f64 + 0.5, y as f64 + 1.0),
                    });
                }
            }
        }
    }
    out
}

/// A back-projected point with the outward normal of the mesh where the camera ray entered.
struct Projected {
    point: DVec3,
    normal: DVec3,
}

fn back_project(
    scene: &Scene<'_>,
    view: usize,
    position: DVec2,
    mode: BackProjection,
) -> Option<Projected> {
    let path = trace_pixel(scene, view, position, 0).ok()?;
    let point = match mode {
        BackProjection::SurfaceEntry => path.entry,
        BackProjection::LegMidpoint => path.legs.first().map(|l| l.from.midpoint(l.to))?,
    };
    Some(Projected {
        point,
        normal: path.entry_normal,
    })
}

/// [`back_project`] for a boundary sample of `view`.
///
/// A sample sits on the edge between two working pixels, and its ray can run exactly along an
/// edge of the mesh (a boundary in a plane of symmetry of the stone does). The ray query may
/// then find no triangle on either side of that edge, and the sample is lost with the piece of
/// the boundary it stands for. A sample whose ray cannot be followed is therefore tried a
/// thousandth of a working pixel to the right, to the left, below and above, in that order:
/// far less than the fit's tolerance, and enough to leave the edge.
fn back_project_sample(
    scene: &Scene<'_>,
    view: &SuggestView,
    position: DVec2,
    mode: BackProjection,
) -> Option<Projected> {
    let step = SAMPLE_NUDGE_PIXELS * view.grid.scale;
    [DVec2::ZERO, DVec2::X, DVec2::NEG_X, DVec2::Y, DVec2::NEG_Y]
        .into_iter()
        .find_map(|offset| back_project(scene, view.view, position + offset * step, mode))
}

/// The mean size of a working pixel at the stone, mm.
fn working_pixel_mm(scene: &Scene<'_>, views: &[SuggestView]) -> f64 {
    let (lo, hi) = scene.mesh.bounds();
    let centre = scene.alignment.to_rig(lo.midpoint(hi));
    let mut sum = 0.0;
    let mut count = 0_usize;
    for v in views {
        let Some(pose) = scene.rig.views.get(v.view) else {
            continue;
        };
        let mm_per_px = match pose.projection {
            Projection::Orthographic { px_per_mm } => 1.0 / px_per_mm,
            Projection::Pinhole { focal_px } => (centre - pose.position_vec()).length() / focal_px,
        };
        sum += v.grid.scale * mm_per_px;
        count += 1;
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// A boundary point of one view, with the mesh normal where its ray entered.
pub(super) struct BoundaryPoint {
    pub(super) point: DVec3,
    pub(super) view: usize,
    pub(super) normal: DVec3,
}

/// A fit and which input points it kept.
struct Trimmed {
    fitted: FittedZoneShape,
    kept: Vec<bool>,
}

type FitCall<'a> = dyn Fn(&BoundaryPoints) -> Result<FittedZoneShape, ZoneFitError> + 'a;

/// Fits, drops the points farther than `max(2.5 tol, 2 rms)` and fits again once.
fn fit_trimmed(points: &[BoundaryPoint], tol: f64, fit: &FitCall<'_>) -> Option<Trimmed> {
    let all = BoundaryPoints::from_points(points.iter().map(|p| p.point).collect());
    let first = fit(&all).ok()?;
    let threshold = (2.5 * tol).max(2.0 * first.rms_mm);
    let kept: Vec<bool> = first
        .per_point_residual
        .iter()
        .map(|r| r.abs() <= threshold)
        .collect();
    let count = kept.iter().filter(|k| **k).count();
    if count == points.len() || count < 6 {
        return Some(Trimmed {
            fitted: first,
            kept,
        });
    }
    let reduced = BoundaryPoints::from_points(
        points
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|(p, _)| p.point)
            .collect(),
    );
    let second = fit(&reduced).ok()?;
    Some(Trimmed {
        fitted: second,
        kept,
    })
}

/// How many of the surface points of two clusters the plane `normal . p = offset` puts on the
/// side of their own cluster, for the better of the two ways round.
fn divides(normal: DVec3, offset: f64, sides: (&[DVec3], &[DVec3])) -> usize {
    let above = |points: &[DVec3]| points.iter().filter(|p| normal.dot(**p) > offset).count();
    let (first, second) = (above(sides.0), above(sides.1));
    let one_way = first + (sides.1.len() - second);
    let other_way = (sides.0.len() - first) + second;
    one_way.max(other_way)
}

/// The half space fitted to the plane that most of `points` agree on, among the planes that
/// divide the two clusters, with those points as the ones it keeps.
///
/// A boundary seen from several sides gives points in one plane. Colour steps that belong to
/// no boundary (a stone with flat faces shows its other half in the faces near its rim) add
/// points elsewhere, and a least-squares plane through all of them follows neither. Every plane
/// through three of at most [`CONSENSUS_SAMPLE`] points, taken evenly from the list, is tried
/// in a fixed order.
///
/// The stray points of such faces lie in lines of their own, and a plane through one of those
/// lines and a part of the boundary can hold nearly as many points as the boundary's plane, or
/// more. It does not divide the stone the way the two clusters do, though. So a plane counts
/// only when at least `least` points lie within `tol` of it and it puts the surface points of
/// the clusters (`sides`, [`cluster_surface_points`]) on their own sides about as well as the
/// best plane tried ([`divides`], within one point in [`DIVIDE_SLACK_DIVISOR`]); of those the
/// one with the most points wins, the first of equals, so the same points give the same plane.
/// Without surface points every plane divides equally well and the count alone decides.
/// `fit` then fits the half space to the points of the winner alone.
///
/// `None` when fewer than `least` points agree on any plane (or fewer than 3), when all of them
/// agree on the winner (the plain fit is that plane), or when the fit fails.
fn consensus_plane(
    points: &[BoundaryPoint],
    sides: (&[DVec3], &[DVec3]),
    tol: f64,
    least: usize,
    fit: &FitCall<'_>,
) -> Option<Trimmed> {
    let step = points.len().div_ceil(CONSENSUS_SAMPLE).max(1);
    let sample: Vec<DVec3> = points.iter().step_by(step).map(|p| p.point).collect();
    let within =
        |normal: DVec3, offset: f64, p: &BoundaryPoint| (normal.dot(p.point) - offset).abs() <= tol;
    let least = least.max(3);
    // Every plane enough points agree on: its points, how many surface points it puts on their
    // own side, and the plane.
    let mut planes: Vec<(usize, usize, DVec3, f64)> = Vec::new();
    for (i, first) in sample.iter().enumerate() {
        for (j, second) in sample.iter().enumerate().skip(i + 1) {
            for third in &sample[j + 1..] {
                let Some(normal) = (*second - *first).cross(*third - *first).try_normalize() else {
                    continue;
                };
                let offset = normal.dot(*first);
                let count = points.iter().filter(|&p| within(normal, offset, p)).count();
                if count >= least {
                    planes.push((count, divides(normal, offset, sides), normal, offset));
                }
            }
        }
    }
    let best_divide = planes.iter().map(|plane| plane.1).max()?;
    let slack = ((sides.0.len() + sides.1.len()) / DIVIDE_SLACK_DIVISOR).max(1);
    let mut best: Option<(usize, DVec3, f64)> = None;
    for &(count, divide, normal, offset) in &planes {
        if divide + slack >= best_divide && best.is_none_or(|(most, _, _)| count > most) {
            best = Some((count, normal, offset));
        }
    }
    let (count, normal, offset) = best?;
    if count == points.len() {
        return None;
    }
    let kept: Vec<bool> = points.iter().map(|p| within(normal, offset, p)).collect();
    let agreed = BoundaryPoints::from_points(
        points
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|(p, _)| p.point)
            .collect(),
    );
    let fitted = fit(&agreed).ok()?;
    Some(Trimmed { fitted, kept })
}

/// The score of a candidate that kept the points flagged in `kept` (one flag for every boundary
/// point): see [`ZoneSuggestion::score`].
fn candidate_score(kept: &[bool], rms: f64, tol: f64, prior: f64) -> f64 {
    let inliers = kept.iter().filter(|k| **k).count();
    let inlier_fraction = inliers as f64 / kept.len() as f64;
    inlier_fraction / (1.0 + (rms / tol).powi(2)) * prior
}

/// The half space of a pair of clusters: its shape, the residual RMS of the points it keeps
/// (mm) and which points those are.
///
/// It is the half space through all the points, fitted and trimmed once ([`fit_trimmed`]). When
/// that plane fits worse than `tol`, the plane most of the points agree on is fitted as well
/// ([`consensus_plane`], which needs `least` points and reads the surface points of the two
/// clusters, `sides`), and the one with the better score is returned. `toward` is a point on the
/// zone's side of the boundary.
pub(super) fn half_space_candidate(
    points: &[BoundaryPoint],
    toward: Option<DVec3>,
    sides: (&[DVec3], &[DVec3]),
    tol: f64,
    least: usize,
) -> Option<(ZoneShape, f64, Vec<bool>)> {
    let half_space = |bp: &BoundaryPoints| fit_half_space(bp, toward);
    let plain = fit_trimmed(points, tol, &half_space);
    let agreed = if plain.as_ref().is_some_and(|t| t.fitted.rms_mm <= tol) {
        None
    } else {
        consensus_plane(points, sides, tol, least, &half_space)
    };
    let score = |t: &Trimmed| candidate_score(&t.kept, t.fitted.rms_mm, tol, 1.0);
    let chosen = match (plain, agreed) {
        (Some(all), Some(most)) => Some(if score(&most) > score(&all) {
            most
        } else {
            all
        }),
        (all, most) => all.or(most),
    };
    chosen.map(|t| (t.fitted.shape, t.fitted.rms_mm, t.kept))
}

fn mean_point(points: &[DVec3]) -> Option<DVec3> {
    if points.is_empty() {
        return None;
    }
    let mut sum = DVec3::ZERO;
    for p in points {
        sum += *p;
    }
    Some(sum / points.len() as f64)
}

/// The mean distance of `points` from the axis of a cylinder or prism, if `shape` is one.
fn mean_axis_distance(shape: &ZoneShape, points: &[DVec3]) -> Option<(f64, f64)> {
    let (axis_point, axis_dir, radius) = match shape {
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_out,
            ..
        }
        | ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            r_out,
            ..
        } => (*axis_point, *axis_dir, *r_out),
        _ => return None,
    };
    if points.is_empty() {
        return None;
    }
    let mean = points
        .iter()
        .map(|p| {
            let q = *p - axis_point;
            (q - axis_dir * q.dot(axis_dir)).length()
        })
        .sum::<f64>()
        / points.len() as f64;
    Some((mean, radius))
}

/// The unit normal of the boundary surface of `shape` through `p`, for the shapes a suggestion
/// can have.
fn boundary_normal(shape: &ZoneShape, p: DVec3) -> Option<DVec3> {
    match shape {
        ZoneShape::HalfSpace { normal, .. } => Some(*normal),
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            ..
        } => {
            let q = p - *axis_point;
            (q - *axis_dir * q.dot(*axis_dir)).try_normalize()
        }
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            n_sides,
            phase,
            ..
        } => {
            let q = p - *axis_point;
            let across = q - *axis_dir * q.dot(*axis_dir);
            let (u, v) = axis_reference(*axis_dir);
            polygon_normals(*n_sides, *phase, u, v)
                .into_iter()
                .max_by(|a, b| across.dot(*a).total_cmp(&across.dot(*b)))
        }
        _ => None,
    }
}

/// Whether the boundary surface of `shape` is tangent to the mesh surface at most of the points
/// it kept: the boundary then follows the stone's skin instead of dividing the inside.
pub(super) fn lies_in_skin(shape: &ZoneShape, points: &[BoundaryPoint], kept: &[bool]) -> bool {
    let mut inliers = 0_usize;
    let mut tangent = 0_usize;
    for (p, keep) in points.iter().zip(kept) {
        if !*keep {
            continue;
        }
        inliers += 1;
        if boundary_normal(shape, p.point).is_some_and(|n| n.dot(p.normal).abs() >= SKIN_COSINE) {
            tangent += 1;
        }
    }
    inliers > 0 && tangent as f64 > SKIN_SHARE * inliers as f64
}

struct Candidate {
    shape: ZoneShape,
    rms: f64,
    kept: Vec<bool>,
    prior: f64,
}

/// The candidate shapes of one pair of clusters. `surface` holds the surface points of the two
/// clusters, the target's first.
fn candidates(
    points: &[BoundaryPoint],
    surface: (&[DVec3], &[DVec3]),
    mesh_scale: f64,
    tol: f64,
    options: &SuggestOptions,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    let target_points = surface.0;
    let toward = mean_point(target_points);
    if let Some((shape, rms, kept)) =
        half_space_candidate(points, toward, surface, tol, options.min_boundary_points)
    {
        out.push(Candidate {
            shape,
            rms,
            kept,
            prior: 1.0,
        });
    }
    let radial = |sides: Option<u32>, prior: f64, out: &mut Vec<Candidate>| {
        let fit_with = |role: RadialRole| {
            move |bp: &BoundaryPoints| {
                sides.map_or_else(
                    || fit_cylinder(bp, options.c_axis, role),
                    |n| fit_prism(bp, n, options.c_axis, role),
                )
            }
        };
        let all = BoundaryPoints::from_points(points.iter().map(|p| p.point).collect());
        let Ok(first) = fit_with(RadialRole::Core)(&all) else {
            return;
        };
        let Some((mean_distance, radius)) = mean_axis_distance(&first.shape, target_points) else {
            return;
        };
        if !(radius.is_finite() && radius < 20.0 * mesh_scale) {
            return;
        }
        let role = if mean_distance <= radius {
            RadialRole::Core
        } else {
            RadialRole::Beyond {
                r_out: radius + 2.0 * mesh_scale,
            }
        };
        let fit = fit_with(role);
        if let Some(t) = fit_trimmed(points, tol, &fit) {
            out.push(Candidate {
                shape: t.fitted.shape,
                rms: t.fitted.rms_mm,
                kept: t.kept,
                prior,
            });
        }
    };
    if options.try_cylinder {
        radial(None, 0.9, &mut out);
    }
    for &n in &options.prism_sides {
        radial(Some(n), 0.85, &mut out);
    }
    // Surface-entry points lie on the mesh by construction, so a boundary that is tangent to the
    // mesh there only describes the skin. (A leg midpoint lies inside the stone: no such test.)
    if options.back_projection == BackProjection::SurfaceEntry {
        out.retain(|c| !lies_in_skin(&c.shape, points, &c.kept));
    }
    out
}

/// The surface points of every cluster: where the rays of its pixels enter the stone. They
/// orient the shapes, and [`consensus_plane`] asks of a plane that it divides them.
fn cluster_surface_points(
    scene: &Scene<'_>,
    views: &[SuggestView],
    segmentation: &Segmentation,
    options: &SuggestOptions,
) -> Vec<Vec<DVec3>> {
    let mut cluster_points: Vec<Vec<DVec3>> = vec![Vec::new(); segmentation.centres.len()];
    for (v, vl) in views.iter().zip(&segmentation.views) {
        let used: Vec<usize> = (0..vl.labels.len())
            .filter(|&p| vl.labels[p] != NO_LABEL)
            .collect();
        let step = used
            .len()
            .div_ceil(options.label_samples_per_view.max(1))
            .max(1);
        for &p in used.iter().step_by(step) {
            let centre = v.grid.centre(p % vl.width, p / vl.width);
            if let Some(projected) = back_project(scene, v.view, centre, options.back_projection) {
                cluster_points[usize::from(vl.labels[p])].push(projected.point);
            }
        }
    }
    cluster_points
}

/// The boundary points of one pair of clusters, view by view.
fn pair_points(
    scene: &Scene<'_>,
    views: &[SuggestView],
    samples: &[Sample],
    options: &SuggestOptions,
) -> Vec<BoundaryPoint> {
    let mut points = Vec::new();
    for (slot, view) in views.iter().enumerate() {
        let own: Vec<&Sample> = samples.iter().filter(|s| s.slot == slot).collect();
        let step = own
            .len()
            .div_ceil(options.max_points_per_pair_view.max(1))
            .max(1);
        for s in own.into_iter().step_by(step) {
            if let Some(projected) =
                back_project_sample(scene, view, s.position, options.back_projection)
            {
                points.push(BoundaryPoint {
                    point: projected.point,
                    view: view.view,
                    normal: projected.normal,
                });
            }
        }
    }
    points
}

/// Suggests zone shapes from the segmentation's cluster boundaries (module docs, steps 3 and 4).
fn suggestions_from(
    scene: &Scene<'_>,
    views: &[SuggestView],
    segmentation: &Segmentation,
    options: &SuggestOptions,
) -> Vec<ZoneSuggestion> {
    let (lo, hi) = scene.mesh.bounds();
    let mesh_scale = (hi - lo).length();
    let tol = (options.fit_tolerance_fraction * mesh_scale)
        .max(0.5 * working_pixel_mm(scene, views))
        .max(1e-9);
    let cluster_points = cluster_surface_points(scene, views, segmentation, options);

    let mut out = Vec::new();
    for ((a, b), samples) in boundary_samples(views, segmentation) {
        let points = pair_points(scene, views, &samples, options);
        if points.len() < options.min_boundary_points {
            continue;
        }
        let target = a;
        let surface = (
            cluster_points[usize::from(target)].as_slice(),
            cluster_points[usize::from(b)].as_slice(),
        );
        for candidate in candidates(&points, surface, mesh_scale, tol, options) {
            let inliers = candidate.kept.iter().filter(|k| **k).count();
            let score = candidate_score(&candidate.kept, candidate.rms, tol, candidate.prior);
            if !score.is_finite() || score < options.min_score {
                continue;
            }
            let mut per_view: BTreeMap<usize, usize> = BTreeMap::new();
            for (p, kept) in points.iter().zip(&candidate.kept) {
                if *kept {
                    *per_view.entry(p.view).or_default() += 1;
                }
            }
            out.push(ZoneSuggestion {
                shape: candidate.shape,
                score,
                views_supporting: per_view.values().filter(|c| **c >= 3).count(),
                rms_mm: candidate.rms,
                boundary_points: inliers,
                labels: [a, b],
                target_label: target,
                target_centre: segmentation.centres[usize::from(target)],
            });
        }
    }
    out.sort_by(|x, y| y.score.total_cmp(&x.score));
    out.truncate(options.max_suggestions);
    out
}

/// Segments the views and suggests zone shapes from the boundaries between the clusters.
///
/// Returns the segmentation (for an overlay of the regions) and the candidate shapes, best
/// first; the list is empty when the images show no structure (one cluster), when
/// [`SuggestOptions::structure_evidence`] is `Some(false)`, or when no boundary could be traced.
/// The shapes are in the mesh frame.
///
/// # Errors
///
/// [`SuggestError`] for bad settings, views that do not match their grids, mixed image kinds,
/// or fewer valid pixels than clusters.
pub fn suggest_zones(
    scene: &Scene<'_>,
    views: &[SuggestView],
    options: &SuggestOptions,
) -> Result<SuggestReport, SuggestError> {
    let segmentation = segment_views(views, options)?;
    let suggestions = if segmentation.k >= 2 && options.structure_evidence != Some(false) {
        suggestions_from(scene, views, &segmentation, options)
    } else {
        Vec::new()
    };
    Ok(SuggestReport {
        segmentation,
        suggestions,
    })
}
