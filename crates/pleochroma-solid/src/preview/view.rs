//! Small pure helpers a Solid/Diagram view needs around the pipeline.
//!
//! The raster size for a view, pointer-to-pixel hit testing through `image-fit: contain`,
//! the "which panel was double-clicked" toggle, keyboard selection stepping, the
//! multi-selection overlay, and which tiers an edit touched (so a caller without
//! per-edit bookkeeping can still name the dirty set for a replan).

use super::{
    codes::{ViewMode, ViewSerial},
    request::PlanJob,
    types::CameraPose,
};
use crate::{
    diagram2d::PanelKind,
    live_update::PlanBasis,
    stroke::{floor_to_i32, round_to_i32},
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use std::{collections::BTreeSet, sync::Arc};

/// `value` rounded to a pixel count: saturating, and `0` for a negative value or NaN.
fn rounded_edge(value: f32) -> u32 {
    u32::try_from(round_to_i32(value)).unwrap_or(0)
}

/// The caps [`raster_size_for_view`] applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RasterLimits {
    /// The largest device pixel ratio honoured (a quadratic cost multiplier).
    pub max_device_pixel_ratio: f32,
    /// The smallest raster edge, in pixels (a view can report zero while laying out).
    pub min_edge: u32,
    /// The largest raster edge, in pixels.
    pub max_edge: u32,
}

/// The raster size for a view of `logical_width x logical_height` logical pixels.
///
/// On a display with `scale_factor`: the device-pixel size (the ratio clamped to
/// `1.0..=limits.max_device_pixel_ratio`), scaled down UNIFORMLY when its longer
/// edge exceeds `limits.max_edge` (so the raster keeps the view's aspect and
/// fills it under `image-fit: contain`), then each edge raised to at least
/// `limits.min_edge`.
///
/// A negative size counts as zero. `None` when the size or the scale factor is not finite
/// (a view that has not laid out yet can report NaN): there is no raster to size, and
/// reading it as zero would draw a minimum-sized frame of a view that has no size.
#[must_use]
pub fn raster_size_for_view(
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
    limits: RasterLimits,
) -> Option<(u32, u32)> {
    if !(logical_width.is_finite() && logical_height.is_finite() && scale_factor.is_finite()) {
        return None;
    }
    let ratio = scale_factor.clamp(1.0, limits.max_device_pixel_ratio.max(1.0));
    let width = logical_width.max(0.0) * ratio;
    let height = logical_height.max(0.0) * ratio;
    let longest = width.max(height);
    let max_edge = limits.max_edge.max(limits.min_edge).max(1);
    let shrink = if longest > max_edge as f32 {
        max_edge as f32 / longest
    } else {
        1.0
    };
    let clamp = |edge: f32| rounded_edge(edge * shrink).clamp(limits.min_edge, max_edge);
    Some((clamp(width), clamp(height)))
}

/// The narrowest aspect (width over height) the Solid view is drawn at: a view narrower than
/// this gets a raster of this aspect (see [`with_min_aspect`]) and is letterboxed.
///
/// The one definition: every app that sizes a Solid raster passes this to
/// [`with_min_aspect`], and the camera's default fit distance is framed for it.
pub const SOLID_MIN_ASPECT: f32 = 1.6;

/// `size` with its height reduced until the raster is at least `min_aspect` (width over
/// height) wide; the width is kept and the height is never reduced below `min_edge`.
///
/// The Solid view's camera has a fixed VERTICAL field of view, so a view narrower than the
/// aspect the default pose was framed for (the desktop's 800 x 600) crops the stone's sides
/// out of the raster itself. Drawing a raster of that minimum aspect and letting
/// `image-fit: contain` letterbox it in the view (bars above and below) keeps the whole
/// stone visible in a narrow view; a view already wide enough is returned unchanged.
#[must_use]
pub fn with_min_aspect(size: (u32, u32), min_aspect: f32, min_edge: u32) -> (u32, u32) {
    let (width, height) = size;
    if min_aspect <= 0.0 || (width as f32) >= (height as f32) * min_aspect {
        return size;
    }
    let reduced = rounded_edge(width as f32 / min_aspect).max(min_edge);
    (width, reduced.min(height))
}

/// The raster size for the Diagram view: [`raster_size_for_view`], scaled UP uniformly
/// until its width reaches `min_width`, then capped at `limits.max_edge`.
///
/// The diagram draws its facet labels in a 1-pixel-per-glyph bitmap font and decides what
/// fits from the facets' size in raster pixels, so a small raster (a narrow view beside a
/// dock) makes the labels of neighbouring facets pile on each other. The desktop's
/// diagram is drawn at a window-sized raster; a caller with a smaller view asks for a
/// raster of that size instead and lets `image-fit: contain` scale it down (the wheel
/// zoom then shows the labels at full size). The view's aspect is kept. `None` for a
/// non-finite size, like [`raster_size_for_view`].
#[must_use]
pub fn diagram_raster_size(
    logical_width: f32,
    logical_height: f32,
    scale_factor: f32,
    limits: RasterLimits,
    min_width: u32,
) -> Option<(u32, u32)> {
    let (width, height) =
        raster_size_for_view(logical_width, logical_height, scale_factor, limits)?;
    if width >= min_width {
        return Some((width, height));
    }
    let grow = min_width as f32 / width.max(1) as f32;
    let max_edge = limits.max_edge.max(limits.min_edge).max(1);
    let longest = width.max(height) as f32 * grow;
    let shrink = if longest > max_edge as f32 {
        max_edge as f32 / longest
    } else {
        1.0
    };
    let fit =
        |edge: u32| rounded_edge(edge as f32 * grow * shrink).clamp(limits.min_edge, max_edge);
    Some((fit(width), fit(height)))
}

/// Where an image lands in a view under `image-fit: contain`.
///
/// The image is scaled uniformly to fit and centred: this is the view-space offset of
/// its top-left corner and the uniform scale from image pixels to logical view units.
///
/// This is the pointer <-> pick-frame mapping of the web's Solid view: the raster is
/// sized to the view's aspect but rounded and capped, so it may be letterboxed by a few
/// logical units (or by bars when the caps bite), and a pointer position must be mapped
/// through exactly the transform the `Image` draws with. [`Self::to_image`] is the
/// pointer -> pick-frame direction (float, not clamped, so a drag that leaves the image
/// keeps travelling), [`Self::to_view`] the way back that places the drag handles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainFit {
    /// Logical x of the image's left edge.
    pub offset_x: f32,
    /// Logical y of the image's top edge.
    pub offset_y: f32,
    /// Logical units per image pixel.
    pub scale: f32,
}

impl ContainFit {
    /// The image position (fractional pixels, origin at the image's top-left corner)
    /// under the logical view position `(x, y)`. Not clamped to the image: a point in a
    /// letterbox bar maps outside `0..width`.
    #[must_use]
    pub fn to_image(self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.offset_x) / self.scale,
            (y - self.offset_y) / self.scale,
        )
    }

    /// The logical view position an image position `(px, py)` is drawn at: the exact
    /// inverse of [`Self::to_image`].
    #[must_use]
    pub const fn to_view(self, px: f32, py: f32) -> (f32, f32) {
        (
            px.mul_add(self.scale, self.offset_x),
            py.mul_add(self.scale, self.offset_y),
        )
    }

    /// A length in logical view units expressed in image pixels (a grab radius that
    /// stays the same size on screen however the raster is scaled).
    #[must_use]
    pub fn length_to_image(self, logical: f32) -> f32 {
        logical / self.scale
    }
}

/// The `image-fit: contain` placement of an `image_width x image_height` image in a
/// `view_width x view_height` view (logical units); `None` for an empty view or image.
#[must_use]
pub fn contain_fit(
    view_width: f32,
    view_height: f32,
    image_width: u32,
    image_height: u32,
) -> Option<ContainFit> {
    if view_width <= 0.0 || view_height <= 0.0 || image_width == 0 || image_height == 0 {
        return None;
    }
    let (image_w, image_h) = (image_width as f32, image_height as f32);
    let scale = (view_width / image_w).min(view_height / image_h);
    Some(ContainFit {
        offset_x: image_w.mul_add(-scale, view_width) * 0.5,
        offset_y: image_h.mul_add(-scale, view_height) * 0.5,
        scale,
    })
}

/// The image pixel under a pointer at `(x, y)` (logical, relative to the view).
///
/// Applies when an `image_width x image_height` image is shown in a
/// `view_width x view_height` view with `image-fit: contain` (scaled uniformly to
/// fit, centred).
///
/// `None` outside the drawn image or for an empty view/image.
#[must_use]
pub fn contain_pixel(
    x: f32,
    y: f32,
    view_width: f32,
    view_height: f32,
    image_width: u32,
    image_height: u32,
) -> Option<(u32, u32)> {
    let fit = contain_fit(view_width, view_height, image_width, image_height)?;
    let (image_w, image_h) = (image_width as f32, image_height as f32);
    let (px, py) = fit.to_image(x, y);
    let (px, py) = (px.floor(), py.floor());
    if !(px >= 0.0 && py >= 0.0 && px < image_w && py < image_h) {
        return None;
    }
    Some((
        u32::try_from(floor_to_i32(px)).ok()?,
        u32::try_from(floor_to_i32(py)).ok()?,
    ))
}

/// The UI index (`0` Crown, `1` Pavilion, `2` Profile) of a diagram panel, the
/// inverse of [`super::panel_kind_from_index`].
#[must_use]
pub const fn panel_index(panel: PanelKind) -> i32 {
    match panel {
        PanelKind::Crown => 0,
        PanelKind::Pavilion => 1,
        PanelKind::Profile => 2,
    }
}

/// A double click on the diagram: the next enlarged panel.
///
/// From the three-panel layout (`current` is `None`) it enlarges the `clicked` panel
/// (from `DiagramFrame::panel_at`), staying at three panels when the click missed every
/// panel. From an enlarged panel it always goes back to three panels (`None`). A caller
/// that holds the UI's raw index reads it with [`super::panel_kind_from_index`] and writes the
/// result back with [`panel_index_or_none`].
#[must_use]
pub const fn toggle_enlarged_panel(
    current: Option<PanelKind>,
    clicked: Option<PanelKind>,
) -> Option<PanelKind> {
    if current.is_some() {
        return None;
    }
    clicked
}

/// The UI index of an enlarged panel: [`panel_index`] of the panel, `-1` for the
/// three-panel layout.
#[must_use]
pub const fn panel_index_or_none(panel: Option<PanelKind>) -> i32 {
    match panel {
        Some(panel) => panel_index(panel),
        None => -1,
    }
}

/// Up/Down/PageUp/PageDown in the view: the desktop's `step_selection` rule.
///
/// Nothing selected starts from the top (`delta >= 0`) or the bottom; otherwise
/// the selection moves by `delta`, clamped to the tier list. No tiers: unchanged.
#[must_use]
pub fn step_selection(current: Option<usize>, delta: i32, tier_count: usize) -> Option<usize> {
    if tier_count == 0 {
        return current;
    }
    let last = tier_count - 1;
    let Some(current) = current else {
        return Some(if delta >= 0 { 0 } else { last });
    };
    let moved = i64::try_from(current.min(last)).unwrap_or(i64::MAX) + i64::from(delta);
    Some(usize::try_from(moved.max(0)).unwrap_or(0).min(last))
}

/// Every facet id owned by a tier of `tiers` (tier-table positions): the multi-selection
/// highlight ([`super::FacetOverlay::multi_selected`]).
///
/// `tables` are the frame's facet tables. A concave tier follows the `flat_tier_count` flat
/// tiers in the tier table (position `flat_tier_count + index`), and its tool facets
/// belong to it, so a selected concave tier outlines its grooves too.
#[must_use]
pub fn facets_of_tiers(
    tables: &super::FacetTables,
    flat_tier_count: usize,
    tiers: &BTreeSet<usize>,
) -> Vec<u32> {
    if tiers.is_empty() {
        return Vec::new();
    }
    tables
        .facet_tier
        .iter()
        .zip(&tables.facet_concave_tier)
        .enumerate()
        .filter(|(_, (flat, concave))| {
            flat.is_some_and(|tier| tiers.contains(&tier))
                || concave.is_some_and(|tier| tiers.contains(&(flat_tier_count + tier)))
        })
        .filter_map(|(id, _)| u32::try_from(id).ok())
        .collect()
}

/// The tiers an edit from `previous` to `current` touched, for a replan against `previous`'s
/// masts.
///
/// These are every index whose tier differs. Two tiers that differ only in the
/// sign of a zero angle (the table and the culet) differ. When an input of the solve
/// outside the tier list differs as well (a tier target, the girdle width, the
/// preform, a cheater offset, a corner pick or a concave tier, see
/// `Design::solve_inputs_match_outside_tiers`), every tier is dirty: the edit can move any
/// mast. The dirty set names the edit; it does not make the solve cheaper, because
/// `Design::resolve_dirty` solves every tier.
///
/// An empty set means the two designs solve alike (`Design::solves_like`): the masts of
/// `previous` are the masts of `current`.
///
/// `None` when only a full solve is valid -- the tier count changed (an add/remove,
/// which `Design::resolve_dirty` cannot take), or the gear, index offset (compared by
/// its bits, so any change however small and a signed zero count), symmetry or mirror
/// changed (the desktop forces a full solve for those).
#[must_use]
pub fn dirty_tiers(previous: &Design, current: &Design) -> Option<BTreeSet<usize>> {
    let index_offset_changed =
        previous.meta.gear_index_offset.to_bits() != current.meta.gear_index_offset.to_bits();
    if previous.tiers.len() != current.tiers.len()
        || previous.meta.gear_teeth != current.meta.gear_teeth
        || index_offset_changed
        || previous.meta.symmetry_order != current.meta.symmetry_order
        || previous.meta.mirror != current.meta.mirror
    {
        return None;
    }
    if !previous.solve_inputs_match_outside_tiers(current) {
        return Some((0..current.tiers.len()).collect());
    }
    Some(
        previous
            .tiers
            .iter()
            .zip(&current.tiers)
            .enumerate()
            .filter(|(_, (before, after))| before != after)
            .map(|(index, _)| index)
            .collect(),
    )
}

/// Whether `design` plans with no solver call at all.
///
/// Every tier is a
/// `MeetConstraint::ScaleReference` and the design holds no tier target, so its masts are
/// read straight off the tiers and a full solve costs nothing whatever the design's size.
/// A design with a target is not: its target tier holds a placeholder mast that only a
/// solve resolves. This is `live_update::is_pinned`.
#[must_use]
pub fn plans_without_solver(design: &Design) -> bool {
    crate::live_update::is_pinned(design)
}

/// What a replan starts from -- see [`replan_basis`].
#[derive(Debug, Clone)]
pub enum ReplanBasis {
    /// These masts are the solve of this very design: nothing is solved, the planes are
    /// drawn from them as they are.
    Current {
        /// Masts aligned with the current design's tiers.
        masts: Vec<SolvedTier>,
    },
    /// Plan against these masts, with `dirty` naming the edit. The planner always solves,
    /// also with an empty set (an edit outside the tiers moves masts too).
    Chain {
        /// Masts aligned with the current design's tiers.
        last_solved: Vec<SolvedTier>,
        /// The tiers to re-solve.
        dirty: BTreeSet<usize>,
    },
    /// No aligned masts: only a full `Design::solve()` can plan this design.
    FullSolve,
}

impl ReplanBasis {
    /// The masts the basis holds, `None` for [`Self::FullSolve`].
    #[must_use]
    pub fn masts(&self) -> Option<&[SolvedTier]> {
        self.as_plan_basis().masts()
    }

    /// This basis as the planner takes it.
    #[must_use]
    pub fn as_plan_basis(&self) -> PlanBasis<'_> {
        match self {
            Self::Current { masts } => PlanBasis::Current(masts),
            Self::Chain { last_solved, dirty } => PlanBasis::Chain {
                previous: last_solved,
                dirty,
            },
            Self::FullSolve => PlanBasis::FullSolve,
        }
    }
}

/// Chooses a replan's starting point for `design`.
///
/// That is the current design's own solve (`current_solve`) as
/// [`ReplanBasis::Current`]; else the masts it was previously planned from (`cached`: the
/// earlier design and its masts) with [`dirty_tiers`] as the dirty set, or
/// [`ReplanBasis::Current`] when that set is empty (the two designs solve alike); else
/// [`ReplanBasis::FullSolve`].
#[must_use]
pub fn replan_basis(
    design: &Design,
    current_solve: Option<&[SolvedTier]>,
    cached: Option<(&Design, &[SolvedTier])>,
) -> ReplanBasis {
    if let Some(solved) = current_solve.filter(|solved| solved.len() == design.tiers.len()) {
        return ReplanBasis::Current {
            masts: solved.to_vec(),
        };
    }
    if let Some((previous, masts)) = cached
        && masts.len() == design.tiers.len()
        && let Some(dirty) = dirty_tiers(previous, design)
    {
        return if dirty.is_empty() {
            ReplanBasis::Current {
                masts: masts.to_vec(),
            }
        } else {
            ReplanBasis::Chain {
                last_solved: masts.to_vec(),
                dirty,
            }
        };
    }
    ReplanBasis::FullSolve
}

/// The UI-side inputs of one replan: the design snapshot and generation, the
/// [`ReplanBasis`], the camera and raster size, and the view's settings.
pub struct ReplanInputs<'a> {
    /// The design to plan (shared with the planned frame, never deep-cloned).
    pub design: Arc<Design>,
    /// The design generation this replan describes.
    pub generation: u64,
    /// What to plan from -- see [`replan_basis`].
    pub basis: ReplanBasis,
    /// The orbit camera.
    pub camera: CameraPose,
    /// The raster size in pixels.
    pub size: (u32, u32),
    /// The tier selected in the tier list.
    pub selected_tier: Option<usize>,
    /// Custom materials the design's material name may refer to.
    pub custom_materials: &'a [GemMaterial],
    /// What the picture shows.
    pub view_mode: ViewMode,
    /// The "Tint preform faces" switch: whether the faces of the rough that are still on
    /// the stone are tinted.
    pub tint_preform: bool,
    /// The enlarged diagram panel, `None` for three panels.
    pub enlarged_panel: Option<PanelKind>,
    /// The "Cut" slider: `Some(k)` draws the stone after the first `k` cutting steps
    /// (`0` being the rough), `None` the finished stone.
    pub cut_steps: Option<usize>,
}

/// Builds the [`PlanJob`] for `inputs` the way the desktop's
/// `submit_preview_replan_for` does.
///
/// `n_d` comes from `Design::effective_refractive_index_with` (custom materials included),
/// the [`ReplanBasis`] rides on the job as it is ([`ReplanBasis::Current`] is the masts of
/// this design, no solve). The job is stamped with a new [`ViewSerial`]: it asks for its
/// camera, size and view mode now.
#[must_use]
pub fn plan_job(inputs: ReplanInputs<'_>) -> PlanJob {
    let n_d = inputs
        .design
        .effective_refractive_index_with(inputs.custom_materials);
    PlanJob {
        design: inputs.design,
        basis: inputs.basis,
        camera: inputs.camera,
        size: inputs.size,
        selected_tier: inputs.selected_tier,
        n_d,
        view_mode: inputs.view_mode,
        view_serial: ViewSerial::next(),
        generation: inputs.generation,
        tint_preform: inputs.tint_preform,
        enlarged_panel: inputs.enlarged_panel,
        cut_steps: inputs.cut_steps,
    }
}

#[cfg(test)]
mod cut_steps_tests {
    use super::{
        RasterLimits, ReplanBasis, ReplanInputs, diagram_raster_size, facets_of_tiers, plan_job,
        raster_size_for_view,
    };
    use crate::preview::{CameraPose, FacetTables, ViewMode};
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    use std::{collections::BTreeSet, sync::Arc};

    fn design() -> Arc<Design> {
        Arc::new(Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta {
                gear_teeth: 96,
                symmetry_order: 8,
                refractive_index: 1.54,
                ..ScheduleMeta::default()
            },
            vec![ConstraintTier {
                angle_deg: 0.0,
                name: "Table".to_string(),
                indices: Vec::new(),
                constraint: MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            }],
        ))
    }

    fn inputs(design: &Arc<Design>, cut_steps: Option<usize>) -> ReplanInputs<'static> {
        ReplanInputs {
            design: Arc::clone(design),
            generation: 7,
            basis: ReplanBasis::FullSolve,
            camera: CameraPose {
                roll: 0.0,
                pan: [0.0, 0.0],
                yaw: 0.6,
                pitch: 0.45,
                distance: 2.4,
            },
            size: (160, 120),
            selected_tier: Some(0),
            custom_materials: &[],
            view_mode: ViewMode::Solid,
            tint_preform: true,
            enlarged_panel: None,
            cut_steps,
        }
    }

    /// No slider is the finished stone; a step count is carried as it is, the rough
    /// (`Some(0)`) included, and every job gets a newer view serial (the
    /// slider was once smuggled in as the integer `-2` and read as no cutoff).
    #[test]
    fn the_slider_is_an_option_and_every_job_is_stamped_with_a_newer_view() {
        let design = design();
        let plain = plan_job(inputs(&design, None));
        assert_eq!(plain.cut_steps, None);
        assert_eq!(plain.cut_limit(), crate::live_update::CutLimit::Finished);
        let rough = plan_job(inputs(&design, Some(0)));
        assert_eq!(rough.cut_limit(), crate::live_update::CutLimit::Steps(0));
        let three = plan_job(inputs(&design, Some(3)));
        assert_eq!(three.cut_limit(), crate::live_update::CutLimit::Steps(3));
        assert!(plain.view_serial < rough.view_serial);
        assert!(rough.view_serial < three.view_serial);
    }

    fn limits() -> RasterLimits {
        RasterLimits {
            max_device_pixel_ratio: 2.0,
            min_edge: 16,
            max_edge: 1024,
        }
    }

    /// A non-finite size is refused, not turned into a minimum-sized raster.
    #[test]
    fn a_non_finite_view_size_has_no_raster_size() {
        assert_eq!(
            raster_size_for_view(400.0, 300.0, 1.0, limits()),
            Some((400, 300))
        );
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(raster_size_for_view(bad, 300.0, 1.0, limits()), None);
            assert_eq!(raster_size_for_view(400.0, bad, 1.0, limits()), None);
            assert_eq!(raster_size_for_view(400.0, 300.0, bad, limits()), None);
            assert_eq!(diagram_raster_size(bad, 300.0, 1.0, limits(), 800), None);
        }
        // A negative size is a view that has not laid out: the smallest raster.
        assert_eq!(
            raster_size_for_view(-5.0, 300.0, 1.0, limits()),
            Some((16, 300))
        );
    }

    /// The multi-selection covers the facets of a selected concave tier (its tool facets
    /// belong to it), at the position after the flat tiers. A table-only
    /// helper would never name them.
    #[test]
    fn a_selected_concave_tier_outlines_its_tool_facets() {
        let fixture = Design::concave_fixture();
        let solved = fixture.solve().expect("the fixture solves");
        let (tools, placements) = crate::live_update::display_tools(
            &fixture,
            &solved,
            crate::live_update::CutLimit::Finished,
        );
        assert_ne!(tools.len(), 0, "the fixture has tools");
        let masts = pleochroma_cut_core::AlignedMasts::new(&fixture, &solved).expect("aligned");
        let map = crate::facet_map::FacetMap::from_design_cut(&fixture, &masts, &placements, None);
        let tables = FacetTables::from_map(&map, &fixture, 1.5);
        let flat = fixture.tiers.len();
        let concave: BTreeSet<usize> = [flat].into();
        let ids = facets_of_tiers(&tables, flat, &concave);
        assert!(!ids.is_empty(), "the first concave tier owns tool facets");
        assert!(ids.iter().all(|&id| {
            tables.facet_concave_tier[id as usize] == Some(0)
                && tables.facet_tier[id as usize].is_none()
        }));
        let first_flat: BTreeSet<usize> = [0].into();
        let flat_ids = facets_of_tiers(&tables, flat, &first_flat);
        assert!(flat_ids.iter().all(|id| !ids.contains(id)));
        assert_eq!(facets_of_tiers(&tables, flat, &BTreeSet::new()).len(), 0);
    }
}
