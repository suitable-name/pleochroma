//! The shared compare session: the two solved sides, the shared orbit camera and its
//! arithmetic, the status line, the traced sample rules, the settle rules and the
//! frame-generation book.
//!
//! Everything here is plain data plus pure functions.

use crate::{
    inclusions::own_family_count,
    material_lookup::{StoneMaterial, design_stone_material},
    solve_policy::gpu_planes,
    structure_card::has_own_structure,
};
use pleochroma::{
    geometry::{GpuFacetPlane, facet_finishes_with_frosted, meet_solver::SolvedTier},
    optics::{
        materials::GemMaterial,
        raytracer::{FacetFinish, camera::FACE_UP_PITCH},
    },
};
use pleochroma_cut_core::Design;
use pleochroma_solid::{
    live_update::{CutLimit, display_geometry},
    mesh_cache::{CachedMesh, MeshCache},
    preview::{
        CameraPose, DEFAULT_MESH_BOUNDING_RADIUS, StoneGeometryBuf,
        camera::{fit_distance_for_radius, orbit_distance_bounds, unroll_drag_delta},
    },
};

mod failures;
pub use failures::{
    SolveFailure, comparison_failed_text, picture_stopped_text, picture_unavailable_text,
};
mod keep;
pub use keep::KEEP_WAITS;
mod status;
pub use status::{
    SLOW_TRACED_SIDE_SECS, TRACED_SPP, pair_refusal, reduced_spp_note, status_text, traced_spp_for,
};

/// Radians of yaw/pitch per logical pixel of drag -- the same rate the main viewports orbit
/// at, so turning the stone here feels the same as turning it there.
pub const ORBIT_RADIANS_PER_PX: f32 = 0.008;

/// Orbit distance per logical pixel of wheel delta -- the main viewports' own rate.
pub const ZOOM_PER_WHEEL_PX: f32 = 0.002;

/// Which feature opened the compare window.
///
/// Deliberately carries nothing that could commit an edit: "Keep after" always goes back
/// through the originating feature's own Apply handler, never through anything stored here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOrigin {
    /// Retarget for material's pending proposal.
    Retarget,
    /// Optimize's pending (not yet applied) result.
    Optimize,
    /// The held design snapshot against the current design -- view only.
    Snapshot,
    /// Any two of the current design and its saved variants (the History tab's Variants
    /// view) -- view only.
    Variants,
}

impl CompareOrigin {
    /// Whether this origin has anything to keep or discard. A snapshot or variants
    /// comparison only ever looks: opening a variant is its own button on the list.
    #[must_use]
    pub const fn offers_keep(self) -> bool {
        !matches!(self, Self::Snapshot | Self::Variants)
    }
}

/// Which renderer the compare window currently shows, as its renderer index names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    /// Flat grey solid raster -- instant, the default.
    Solid,
    /// The CPU path tracer at a modest fixed quality.
    Traced,
    /// The deterministic ray tracer at its fixed AA tap count.
    Ray,
}

impl Renderer {
    /// Maps the known indices explicitly; 0 and every unknown value are Solid.
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Traced,
            2 => Self::Ray,
            _ => Self::Solid,
        }
    }

    /// Whether this renderer traces rays (`Traced` or `Ray`).
    #[must_use]
    pub const fn is_traced(self) -> bool {
        matches!(self, Self::Traced | Self::Ray)
    }
}

/// Where the traced render for the current view stands, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TracedProgress {
    /// Waiting for the pose to settle (the 250 ms debounce after a drag).
    Waiting,
    /// Tracing side `side` of the sides that are there.
    Rendering {
        /// The side being traced right now, 1-based.
        side: u8,
    },
    /// Both sides traced at the current pose.
    Done,
}

/// One side's inputs, gathered on the UI thread before the solve moves off it.
pub struct SideInput {
    /// The design to show on this side.
    pub design: Design,
    /// The header/caption label, e.g. "Current design".
    pub label: String,
    /// The material the traced mode renders this side in and the optical figures are measured
    /// in -- see [`resolve_side_material`].
    pub material: Result<StoneMaterial, String>,
}

/// The material a side is traced and measured as.
///
/// The design's own selection, resolved by [`design_stone_material`] (the one decision the
/// live viewport, Optimize and the sweeps share), so a compared stone traces and scores
/// exactly as it does in the live view. A design that names no material is rated as the
/// built-in its schedule index matches; one that matches nothing, or whose material cannot
/// be traced, is refused rather than shown or scored as a different species.
///
/// # Errors
///
/// The editor's own cutter-facing sentence for the unusable material.
pub fn resolve_side_material(
    design: &Design,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, String> {
    design_stone_material(design, custom).map_err(|problem| problem.sentence())
}

/// `material` sized for the stone `design` makes with `planes`: the rated material the
/// traced picture and the optical figures of a side share, so one absorption serves both.
#[must_use]
pub fn sized_for_design(
    material: &StoneMaterial,
    design: &Design,
    planes: &[GpuFacetPlane],
) -> GemMaterial {
    material.rated(design, planes)
}

/// The material of `design` as the optical figures measure it: the design's own selection
/// resolved against `custom` and sized for the stone `planes`.
///
/// # Errors
///
/// The editor's own cutter-facing sentence for the unusable material.
pub fn resolve_metrics_material(
    design: &Design,
    planes: &[GpuFacetPlane],
    custom: &[GemMaterial],
) -> Result<GemMaterial, String> {
    resolve_side_material(design, custom)
        .map(|material| sized_for_design(&material, design, planes))
}

/// Which of Inclusions, Surface Finish and Play-of-Color `design` has on, in that order:
/// the optical figures ignore them.
#[must_use]
pub fn figures_flags(design: &Design) -> [bool; 3] {
    [
        design.render_effects.inclusion_spec().is_some(),
        design.has_surface(),
        design.render_effects.structure_spec().is_some(),
    ]
}

/// `flags` ([`figures_flags`] order) with a custom material's own physics counted.
///
/// Its own inclusion families count as Inclusions being on, its own structure as Play-of-Color.
#[must_use]
pub const fn with_own_physics(
    flags: [bool; 3],
    own_inclusions: bool,
    own_structure: bool,
) -> [bool; 3] {
    [
        flags[0] || own_inclusions,
        flags[1],
        flags[2] || own_structure,
    ]
}

/// What the optical figures of `design` traced as `material` ignore ([`figures_flags`] order).
///
/// That is what the design has on and what the material carries of its own; `None` is for a
/// side without a usable material.
#[must_use]
pub fn figures_ignored_on(design: &Design, material: Option<&GemMaterial>) -> [bool; 3] {
    with_own_physics(
        figures_flags(design),
        material.is_some_and(|material| own_family_count(material) > 0),
        material.is_some_and(has_own_structure),
    )
}

/// "Figures ignore Inclusions, Surface Finish and Play-of-Color." naming only the ones that
/// are on ([`figures_flags`] order), or `None` while none is.
///
/// The optical figures (Brilliance, Fire, the verdict and the compare numbers) come from a
/// separate analytic tracer that draws none of them.
#[must_use]
pub fn figures_note_text(inclusions: bool, surface: bool, structure: bool) -> Option<String> {
    let names: Vec<&str> = [
        (inclusions, "Inclusions"),
        (surface, "Surface Finish"),
        (structure, "Play-of-Color"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    let list = match names.as_slice() {
        [] => return None,
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    Some(format!("Figures ignore {list}."))
}

/// The finished stone of `design` whose masts are `solved`: the planes the renderers draw,
/// the concave tools cut into them, the frosting the render shows and how many leading planes
/// are the rough's own. The planes are empty when the typed plane conversion refuses the
/// arrangement, as an unsolvable design draws nothing.
fn finished_geometry(design: &Design, solved: &[SolvedTier]) -> StoneGeometryBuf {
    let geometry = display_geometry(design, solved, CutLimit::Finished);
    StoneGeometryBuf {
        planes: gpu_planes(&geometry.planes).unwrap_or_default(),
        tools: geometry.tools,
        placements: geometry.placements,
        frosted: design.frosted_planes_in(solved, &geometry.planes),
        preform_plane_count: design.preform.plane_count(),
    }
}

/// One solved side of the comparison, built once when the window opens.
///
/// Keeps only what rendering needs -- the solved masts, the stone (planes plus concave
/// tools) both renderers draw, and the traced material -- not the `Design` itself.
pub struct CompareSide {
    /// The header/caption label.
    pub label: String,
    /// The side's solved masts, `None` when it does not solve.
    pub solved: Option<Vec<SolvedTier>>,
    /// The solve error, shown in the status line, when `solved` is `None`.
    pub solve_error: Option<String>,
    /// The stone both renderers and the figures use: the half-space planes, preform
    /// planes first (the exact list a solid view submits), and the concave tools cut into
    /// them. Without concave tiers it is bit-identical to the planar stone (`tools` empty).
    /// Empty when the side does not solve.
    pub stone: StoneGeometryBuf,
    /// The design's frosted-girdle flag (`render_effects.girdle_frosted`): with the stone's
    /// authored `frosted` planes it gives the facet finishes the figures are measured on.
    pub girdle_frosted: bool,
    /// How many leading entries of `stone.planes` are the rough's own preform planes
    /// (tinted in the solid view, like the Design picture's Solid view does).
    pub preform_planes: usize,
    /// The material both renderers and the figures use, rated for this side's own girdle
    /// width, axes and planes, or why there is none.
    pub material: Result<GemMaterial, String>,
    /// The solid's bounding radius, `None` when it does not close.
    pub bounding_radius: Option<f64>,
    /// The design has concave tiers but none of them could be placed (an unresolvable
    /// set), so the flat stone is shown and measured instead.
    pub tools_dropped: bool,
    /// Which of Inclusions, Surface Finish and Play-of-Color the design has on or the material
    /// carries of its own: the optical figures ignore them ([`figures_ignored_on`]).
    pub figures_ignored: [bool; 3],
}

impl CompareSide {
    /// Solves `input.design` and derives its stone. Runs off the UI thread: a real design can
    /// take seconds to solve.
    ///
    /// # Panics
    ///
    /// When the solve itself panics; the helper never cancels the build.
    #[cfg(test)]
    #[must_use]
    pub fn build(input: SideInput) -> Self {
        Self::build_until(input, &|| false).expect("a build that is never cancelled finishes")
    }

    /// [`Self::build`] that gives up (`None`) as soon as `cancelled` says so: before the
    /// solve, and between the solve and the derived stone, the mesh and the material sizing.
    /// The solve itself is one call of the solver and runs to its end.
    #[must_use]
    pub fn build_until(input: SideInput, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        if cancelled() {
            return None;
        }
        let preform_planes = input.design.preform.plane_count();
        let solved = input.design.solve();
        if cancelled() {
            return None;
        }
        Some(match solved {
            Ok(solved) => {
                // The same planes `design_to_gpu_planes_from_solved` gives, plus the
                // concave tools and the frosting the render shows.
                let stone = finished_geometry(&input.design, &solved);
                let tools_dropped =
                    !input.design.concave_tiers.is_empty() && stone.tools.is_empty();
                let bounding_radius = MeshCache::default()
                    .get_or_build_geometry(&stone)
                    .map(CachedMesh::bounding_radius);
                // The figures are scored in the absorption the render shows for
                // the design's own girdle width (`StoneMaterial::rated`). The traced picture
                // uses the same rated material, so picture and figures show one absorption.
                let material = input
                    .material
                    .map(|material| sized_for_design(&material, &input.design, &stone.planes));
                let figures_ignored =
                    figures_ignored_on(&input.design, material.as_ref().ok());
                Self {
                    label: input.label,
                    solved: Some(solved),
                    solve_error: None,
                    stone,
                    girdle_frosted: input.design.render_effects.girdle_frosted,
                    preform_planes,
                    material,
                    bounding_radius,
                    tools_dropped,
                    figures_ignored,
                }
            }
            Err(error) => {
                // The side does not solve, so there are no planes to rate on: the material is
                // only its resolution outcome, and nothing is drawn or measured with it.
                let material = input.material.map(|material| material.rendered(0.0));
                let figures_ignored =
                    figures_ignored_on(&input.design, material.as_ref().ok());
                Self {
                    label: input.label,
                    solved: None,
                    solve_error: Some(error.to_string()),
                    stone: StoneGeometryBuf::default(),
                    girdle_frosted: input.design.render_effects.girdle_frosted,
                    preform_planes,
                    material,
                    bounding_radius: None,
                    tools_dropped: false,
                    figures_ignored,
                }
            }
        })
    }

    /// Like [`Self::build_until`] for a design whose `solved` masts are already in hand (a
    /// side solved on the figures Worker): derives the stone, its bounding radius and its
    /// material sized for the design (`material`, resolved by [`resolve_side_material`]).
    /// `None` when `solved` does not hold one mast per tier.
    #[must_use]
    pub fn from_solved(
        design: &Design,
        solved: &[SolvedTier],
        label: String,
        material: Result<StoneMaterial, String>,
    ) -> Option<Self> {
        if solved.len() != design.tiers.len() {
            return None;
        }
        let preform_planes = design.preform.plane_count();
        let stone = finished_geometry(design, solved);
        let tools_dropped = !design.concave_tiers.is_empty() && stone.tools.is_empty();
        let bounding_radius = MeshCache::default()
            .get_or_build_geometry(&stone)
            .map(CachedMesh::bounding_radius);
        let material = material.map(|material| sized_for_design(&material, design, &stone.planes));
        let figures_ignored = figures_ignored_on(design, material.as_ref().ok());
        Some(Self {
            label,
            solved: Some(solved.to_vec()),
            solve_error: None,
            stone,
            girdle_frosted: design.render_effects.girdle_frosted,
            preform_planes,
            material,
            bounding_radius,
            tools_dropped,
            figures_ignored,
        })
    }

    /// A side that did not solve: `error` is the solver's sentence, shown in the status line,
    /// and the stone is empty (nothing is drawn or measured). `material` is resolved as for
    /// [`Self::from_solved`]; the solve error stands in front of a material refusal.
    #[must_use]
    pub fn unsolved(
        design: &Design,
        label: String,
        error: String,
        material: Result<StoneMaterial, String>,
    ) -> Self {
        let material = material.map(|material| material.rendered(0.0));
        let figures_ignored = figures_ignored_on(design, material.as_ref().ok());
        Self {
            label,
            solved: None,
            solve_error: Some(error),
            stone: StoneGeometryBuf::default(),
            girdle_frosted: design.render_effects.girdle_frosted,
            preform_planes: design.preform.plane_count(),
            material,
            bounding_radius: None,
            tools_dropped: false,
            figures_ignored,
        }
    }

    /// Whether this side solved (and so has geometry to draw).
    #[must_use]
    pub const fn is_solved(&self) -> bool {
        self.solved.is_some()
    }

    /// The finish of each facet of this side's stone as the render shows it: the design's
    /// authored frosted facets (`stone.frosted`) and its frosted girdle. Empty for a design
    /// that frosts nothing, which is measured as the polished stone.
    #[must_use]
    pub fn finishes(&self) -> Vec<FacetFinish> {
        facet_finishes_with_frosted(&self.stone.planes, self.girdle_frosted, &self.stone.frosted)
    }
}

impl AsRef<Self> for CompareSide {
    fn as_ref(&self) -> &Self {
        self
    }
}

/// Both sides plus the shared camera.
///
/// `pose` is the ONE pose both sides always
/// render at; `radius` sizes its zoom clamp to the larger of the two solids.
/// A side that does not exist is `None`: it is not solved, measured or drawn.
///
/// `S` is a front end's own side when it carries more than the shared one (its render
/// inputs); it gives the shared [`CompareSide`] through [`AsRef`].
pub struct CompareSession<S = CompareSide> {
    /// The "before" side, `None` when there is none.
    pub before: Option<S>,
    /// The "after" side, `None` when there is none.
    pub after: Option<S>,
    /// Which feature opened the window.
    pub origin: CompareOrigin,
    /// The shared orbit camera.
    pub pose: CameraPose,
    /// The larger bounding radius of the two solids (the default radius when
    /// neither closes).
    pub radius: f64,
}

impl CompareSession {
    /// Solves both sides and clamps `pose` into the new session's own zoom range.
    ///
    /// # Panics
    ///
    /// When a solve itself panics; the helper never cancels the build.
    #[cfg(test)]
    #[must_use]
    pub fn build(
        before: SideInput,
        after: SideInput,
        origin: CompareOrigin,
        pose: CameraPose,
    ) -> Self {
        Self::build_until(before, after, origin, pose, &|| false)
            .expect("a build that is never cancelled finishes")
    }

    /// [`Self::build`] that stops (`None`) once `cancelled` says so: a session a newer
    /// proposal replaced does not solve its second side.
    #[must_use]
    pub fn build_until(
        before: SideInput,
        after: SideInput,
        origin: CompareOrigin,
        pose: CameraPose,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let before = CompareSide::build_until(before, cancelled)?;
        let after = CompareSide::build_until(after, cancelled)?;
        Some(Self::assemble(Some(before), Some(after), origin, pose))
    }
}

impl<S: AsRef<CompareSide>> CompareSession<S> {
    /// The session of the built sides: the zoom radius is the larger of the solids that are
    /// there (the default when none closes) and `pose` is fitted to it ([`fitted_pose`]).
    #[must_use]
    pub fn assemble(
        before: Option<S>,
        after: Option<S>,
        origin: CompareOrigin,
        pose: CameraPose,
    ) -> Self {
        let radius = before
            .iter()
            .chain(&after)
            .filter_map(|side| side.as_ref().bounding_radius)
            .reduce(f64::max)
            .unwrap_or(DEFAULT_MESH_BOUNDING_RADIUS);
        Self {
            before,
            after,
            origin,
            pose: fitted_pose(pose, radius),
            radius,
        }
    }

    /// The shared side of the "before" and the "after" place, `None` for an absent one.
    #[must_use]
    pub fn sides(&self) -> [Option<&CompareSide>; 2] {
        [
            self.before.as_ref().map(AsRef::as_ref),
            self.after.as_ref().map(AsRef::as_ref),
        ]
    }
}

/// The pose a session starts at from `pose` and the session's `radius`.
///
/// The pitch is clamped and the distance pulled out to at least the "Fit" distance of
/// `radius` (the larger of the two sides' bounding radii), then clamped into the zoom
/// range. The incoming pose is the live viewport's, framed for the current design only, so
/// without this a proposal that comes out wider than the original would start clipped; a
/// pose already zoomed further out is kept.
#[must_use]
pub fn fitted_pose(pose: CameraPose, radius: f64) -> CameraPose {
    let (min, max) = orbit_distance_bounds(radius);
    CameraPose {
        roll: pose.roll,
        yaw: pose.yaw,
        pitch: clamp_pitch(pose.pitch),
        distance: pose
            .distance
            .max(fit_distance_for_radius(radius))
            .clamp(min, max),
        pan: pose.pan,
    }
}

/// Whether a traced pair may be started: never while the mouse button is held on the image
/// (an orbit drag in progress).
///
/// The instant solid pair and the difference overlay follow the drag live; the traced pair
/// waits for the release (plus its debounce) or for the last wheel tick.
#[must_use]
pub const fn traced_may_start(drag_held: bool) -> bool {
    !drag_held
}

/// How long the pose must stay still after a drag or wheel tick before a traced pair starts,
/// in milliseconds: orbiting shows the instant solid pair meanwhile.
pub const TRACED_SETTLE_MS: u64 = 250;

/// How long a traced pair waits again for a layout switch's new slot size, in milliseconds.
pub const SIZE_SETTLE_POLL_MS: u64 = 100;

/// How often a traced pair waits for the new slot size after a layout switch before
/// tracing anyway (a layout that kept the old size sends no size push).
pub const MAX_SETTLE_POLLS: u8 = 3;

/// Whether the traced pair must wait once more for the slot size of a layout switch
/// (`size_settling`, with `polls` waits already spent) rather than trace at the old size.
#[must_use]
pub const fn traced_waits_for_layout(size_settling: bool, polls: u8) -> bool {
    size_settling && polls < MAX_SETTLE_POLLS
}

/// Clamps an orbit pitch to straight down/straight up.
///
/// Unlike the main viewport (which wraps over the poles), the compare camera stops at
/// them: two stones turned upside-down past a pole are harder to compare than two held
/// still.
#[must_use]
pub const fn clamp_pitch(pitch: f32) -> f32 {
    pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH)
}

/// Orbits a rolled camera from a screen-space pointer drag.
///
/// Unrolls `(dx, dy)` before applying the main viewports' horizontal-inverted,
/// vertical-positive rule. Compare keeps its pitch clamp at the poles.
#[must_use]
pub fn orbit(pose: CameraPose, dx: f32, dy: f32) -> CameraPose {
    let (dx, dy) = unroll_drag_delta(pose.roll, dx, dy);
    CameraPose {
        roll: pose.roll,
        yaw: dx.mul_add(-ORBIT_RADIANS_PER_PX, pose.yaw),
        pitch: clamp_pitch(dy.mul_add(ORBIT_RADIANS_PER_PX, pose.pitch)),
        distance: pose.distance,
        pan: pose.pan,
    }
}

/// `pose` zoomed by a wheel `delta` (logical pixels), clamped to
/// `orbit_distance_bounds(radius)` -- the main viewports' own clamp, sized to the
/// solids actually shown.
#[must_use]
pub fn zoom(pose: CameraPose, delta: f32, radius: f64) -> CameraPose {
    let (min, max) = orbit_distance_bounds(radius);
    CameraPose {
        distance: delta
            .mul_add(-ZOOM_PER_WHEEL_PX, pose.distance)
            .clamp(min, max),
        ..pose
    }
}

/// The double-click reset: the app's "Front" view (yaw 0, pitch 0 -- the same pose
/// the viewports' own Front pill sets) at the "Fit" distance for `radius`.
#[must_use]
pub fn default_pose(radius: f64) -> CameraPose {
    let (min, max) = orbit_distance_bounds(radius);
    CameraPose {
        roll: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        distance: fit_distance_for_radius(radius).clamp(min, max),
        pan: [0.0, 0.0],
    }
}

/// The split divider's fraction clamped to `[0, 1]`; `NaN` (a zero-width layout
/// divided through) falls back to the centre.
#[must_use]
pub const fn clamp_split_fraction(fraction: f32) -> f32 {
    if fraction.is_nan() {
        0.5
    } else {
        fraction.clamp(0.0, 1.0)
    }
}

/// Which renderer produced a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// A solid raster pair.
    Solid,
    /// A traced pair.
    Traced,
}

/// Request-generation bookkeeping: every view change (pose, size, renderer) bumps
/// the generation, and every render request carries the generation it was issued at.
///
/// A solid pair is shown when it is newer than the pair on screen, even if the view
/// has moved on since it was requested. An orbit drag starts a new generation on
/// every pointer move, and a pair that takes longer to render than the gap between
/// two moves (the Overlay layout rasterizes both sides at full size and builds the
/// difference layer too) would otherwise always arrive stale: the picture froze until
/// the button was released. The one solid worker delivers its pairs in request
/// order, so the picture never steps back.
///
/// A traced pair is shown only for the current view. Within one generation it
/// outranks the solid pair: the solid pair lands first (instantly) and the traced
/// pair replaces it once ready, but a late solid pair for the same view must never
/// paint over a traced one already shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameBook {
    generation: u64,
    /// The generation of the pair on screen, `0` before the first.
    shown: u64,
}

impl FrameBook {
    /// Starts a new view and returns its generation.
    pub const fn bump(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    /// The current view's generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The pair on screen is of the current view.
    #[must_use]
    pub const fn is_current(&self) -> bool {
        self.shown == self.generation
    }

    /// Whether a finished `kind` frame issued at `generation` should be shown, given
    /// the renderer currently selected; records the shown frame's generation.
    pub const fn accept(&mut self, kind: FrameKind, generation: u64, renderer: Renderer) -> bool {
        let wanted = match kind {
            FrameKind::Solid => generation > self.shown && generation <= self.generation,
            FrameKind::Traced => generation == self.generation && renderer.is_traced(),
        };
        if wanted {
            self.shown = generation;
        }
        wanted
    }

    /// Whether the difference layer of a solid report issued at `generation` belongs
    /// on screen: it describes the pair shown (after [`Self::accept`] has seen that
    /// report), which may be a traced pair of the same view. A layer older than the
    /// pair on screen is dropped.
    #[must_use]
    pub const fn overlay_fits(&self, generation: u64) -> bool {
        generation == self.shown
    }
}
