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
//!    of the points agree on is tried as well (`consensus_plane`), and the better of the two
//!    is the candidate: a stone with flat faces shows the other half of itself in its faces near
//!    the rim, which adds color steps that belong to no boundary. Those stray points lie in
//!    lines of their own, so a plane counts there only when it also divides the surface points
//!    of the two clusters about as well as the best plane tried. A boundary sample whose ray
//!    cannot be followed (it runs along an edge of the mesh) is tried a thousandth of a pixel
//!    to each side ([`back_project_sample`]).
//!
//! # Limits (also in the manual)
//!
//! The surface-entry rule is exact for a boundary seen edge-on (a plane that contains the viewing
//! direction) and biased otherwise: the color step in the photo is where rays cross the boundary
//! INSIDE the stone, which the entry point does not know. The points of different views then
//! disagree and the fit residual shows it; the suggestion is a starting point for the manual
//! marking, not a result. Candidates with a large residual get a small score.
//!
//! Transmittance images of a stone with flat faces are no evidence of zones. Each face bends the
//! backlight differently, so the images show regions of different brightness that follow the
//! faces, and the clustering cannot tell them from color: an unzoned hexagonal prism is offered
//! six zones (`tests/zoning_validation/suggestion.rs`). The residual maps of a fit do not have
//! this, because the fit's model traces the same faces. The application therefore suggests only
//! from residual maps, with the fit's verdict as [`SuggestOptions::structure_evidence`];
//! transmittance views are for model images and for boundaries that are known to be there.

use std::collections::BTreeMap;

use glam::{DVec2, DVec3};
use pleochroma::optics::zoning::ZoneShape;

use super::{
    candidates::{BoundaryPoint, candidate_score, candidates},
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

/// How far a boundary sample is moved when its ray cannot be followed, as a part of a working
/// pixel ([`back_project_sample`]).
const SAMPLE_NUDGE_PIXELS: f64 = 1e-3;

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
    /// What a color fit says about the stone, when there is one: whether its residual is
    /// structured enough to ask whether the stone is zoned (`suggest_zoning` of the fit).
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
            let (offset_x, offset_y) = (gx * v.grid.scale, gy * v.grid.scale);
            DVec2::new(v.grid.origin[0] + offset_x, v.grid.origin[1] + offset_y)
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
    let (lo, hi) = scene.mesh().bounds();
    let centre = scene.alignment().to_rig(lo.midpoint(hi));
    let mut sum = 0.0;
    let mut count = 0_usize;
    for v in views {
        let Some(pose) = scene.rig().views.get(v.view) else {
            continue;
        };
        let mm_per_px = match pose.projection {
            Projection::Orthographic { px_per_mm } => 1.0 / px_per_mm,
            Projection::Pinhole { focal_px } => (centre - pose.position_vec()).length() / focal_px,
        };
        let view_mm = v.grid.scale * mm_per_px;
        sum += view_mm;
        count += 1;
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// The surface points of every cluster: where the rays of its pixels enter the stone. They
/// orient the shapes, and `consensus_plane` asks of a plane that it divides them.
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
    let (lo, hi) = scene.mesh().bounds();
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
