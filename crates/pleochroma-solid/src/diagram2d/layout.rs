//! Panel visibility predicates, the crown/pavilion/profile orthographic
//! projections, and the fixed pixel layout ([`PanelLayout`]) each panel draws
//! into -- see the parent module's doc comment for the panel conventions this
//! implements.

use super::{NORMAL_EPS, PanelKind};
use crate::{
    mesh_cache::MeshExtent,
    text::{CaptionBand, TextMetrics},
};
use glam::{DVec3, Vec3};
use pleochroma::geometry::{meet_solver::Block, stone_metrics::SolidMesh};

/// Where the index wheel's ticks start, as a fraction of the wheel's radius (the raster and
/// the printed wheel both).
pub const TICK_INNER: f32 = 0.94;
/// Where the index wheel's long ticks end, as a fraction of the wheel's radius.
pub const LONG_TICK_OUTER: f32 = 1.08;
/// Where the tooth numbers are centred, as a fraction of the wheel's radius.
pub const NUMBER_RADIUS: f32 = 1.2;

/// Whether a `panel` may show a concave tool piece whose tier is in `block`: crown and
/// pavilion pieces only on their own panel, every piece on the profile (side elevation)
/// panel, which is depth-tested along `z` and has no crown/pavilion side of its own. The
/// raster panels and the printed views both ask it.
#[must_use]
pub const fn panel_shows_block(panel: PanelKind, block: Block) -> bool {
    matches!(
        (panel, block),
        (PanelKind::Crown, Block::Crown)
            | (PanelKind::Pavilion, Block::Pavilion)
            | (PanelKind::Profile, _)
    )
}

// The world-space `f64` narrowed to the `f32` screen/GPU/camera precision: the one definition
// lives with the stroke code, which narrows its clip parameters the same way.
pub use crate::stroke::narrow;

/// A facet is drawn top-facing (crown) when its normal points enough toward `+Y`
/// to not be considered edge-on. See the parent module's doc comment.
#[must_use]
pub fn crown_visible(normal: Vec3) -> bool {
    normal.y > NORMAL_EPS
}

/// The pavilion panel's mirror of [`crown_visible`].
#[must_use]
pub fn pavilion_visible(normal: Vec3) -> bool {
    normal.y < -NORMAL_EPS
}

/// A facet is in the profile (side elevation) panel when its normal has any horizontal component,
/// i.e. it is not purely crown or pavilion facing.
///
/// A single backface-culled view direction would show only the one facet facing the camera; see the
/// parent module.
#[must_use]
pub fn profile_visible(normal: Vec3) -> bool {
    normal.x.hypot(normal.z) > NORMAL_EPS
}

/// One panel's fixed layout in pixel space, computed once per [`super::try_render_diagram`]
/// call from the mesh's own extent so the drawing always fits regardless of the
/// design's physical scale.
///
/// Public through [`super::DiagramLayout`], so an embedding app can place hit tests
/// and drag handles on the very pixels the panel was drawn into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelLayout {
    /// Which panel this layout describes.
    pub kind: PanelKind,
    /// Horizontal panel centre, in pixels.
    pub center_x: f32,
    /// Vertical panel centre, in pixels.
    pub center_y: f32,
    /// World-units -> pixels scale factor for this panel.
    pub scale: f32,
    /// Radius (px) of the index-wheel tick ring. The profile panel draws no ring.
    pub wheel_radius_px: f32,
    /// Clip rectangle (inclusive) this panel is allowed to paint into, so a
    /// panel's fill/edges/labels never bleed into a neighboring column.
    pub clip: (i32, i32, i32, i32),
    /// The rows of the panel's caption (inclusive pixel rectangle `(left, top, right, bottom)`):
    /// the panel's column, from the top of the caption row ([`caption_y`]) to its bottom. The
    /// caption's ink lies inside it; the same row the drawing pass sets the caption in.
    pub caption: (i32, i32, i32, i32),
}

/// Converts a tooth index's azimuth into a unit screen-space direction
/// `(screen_right, screen_up)` for the index wheel and for the crown/pavilion
/// facet-body projections below -- see the parent module's doc comment for the
/// derivation. `mirrored` is `true` for the pavilion panel.
///
/// The direction is built in `f64` from the `f64` azimuth and narrowed once, as a unit
/// vector, so a wheel position never loses a bit before the trigonometry.
pub fn wheel_direction(phi: f64, mirrored: bool) -> (f32, f32) {
    let (sin_phi, cos_phi) = phi.sin_cos();
    let world_x = cos_phi;
    let world_z = sin_phi;
    let screen_right = if mirrored { -world_z } else { world_z };
    let screen_up = world_x;
    let direction = glam::DVec2::new(screen_right, screen_up).as_vec2();
    (direction.x, direction.y)
}

/// The azimuth, in radians, of `index` (a tooth, or a fractional position between teeth) on a
/// wheel of `teeth` teeth with the schedule's index `offset` in teeth: `2 pi (index + offset) /
/// teeth`.
///
/// The one angle every wheel element uses -- ticks, radials, symmetry guides and the mirror
/// axis -- so none can drift from the facets (`StandardGemCuts::index_to_azimuth`).
#[must_use]
pub fn index_azimuth(index: f64, offset: f64, teeth: u32) -> f64 {
    2.0 * std::f64::consts::PI * (index + offset) / f64::from(teeth.max(1))
}

/// How a tooth is written on the wheel, in the printed views and in the labels: tooth `0`
/// is written as the tooth count (the index lists of the template write it so), every other
/// tooth by its own number.
#[must_use]
pub const fn tooth_number(tooth: u32, gear_teeth: u32) -> u32 {
    if tooth == 0 { gear_teeth } else { tooth }
}

/// Projects a world point to `(screen_x, screen_y, depth)` for the crown panel
/// (looking down `-Y`). `depth` is smaller for a point nearer the camera (larger
/// `y`), matching `raster.rs`'s "smaller depth wins" convention.
pub fn crown_project(p: DVec3, layout: &PanelLayout) -> (f32, f32, f32) {
    let (world_x, world_y, world_z) = (narrow(p.x), narrow(p.y), narrow(p.z));
    let screen_x = world_z.mul_add(layout.scale, layout.center_x);
    let screen_y = (-world_x).mul_add(layout.scale, layout.center_y);
    (screen_x, screen_y, -world_y)
}

/// The pavilion panel's mirror of [`crown_project`] (looking up `+Y`; see the
/// parent module's doc comment for why the horizontal axis flips).
pub fn pavilion_project(p: DVec3, layout: &PanelLayout) -> (f32, f32, f32) {
    let (world_x, world_y, world_z) = (narrow(p.x), narrow(p.y), narrow(p.z));
    let screen_x = (-world_z).mul_add(layout.scale, layout.center_x);
    let screen_y = (-world_x).mul_add(layout.scale, layout.center_y);
    (screen_x, screen_y, world_y)
}

/// The profile (side elevation) panel: `world_x` horizontal, `world_y` vertical, `world_z` as
/// depth (near wins). Facets reach it through [`profile_visible`].
pub fn profile_project(p: DVec3, layout: &PanelLayout) -> (f32, f32, f32) {
    let (world_x, world_y, world_z) = (narrow(p.x), narrow(p.y), narrow(p.z));
    let screen_x = world_x.mul_add(layout.scale, layout.center_x);
    let screen_y = (-world_y).mul_add(layout.scale, layout.center_y);
    (screen_x, screen_y, -world_z)
}

/// Projects a world point with the projection of `layout.kind`: `(screen_x,
/// screen_y, depth)` in the frame's pixel space, exactly as the panel drew it.
#[must_use]
pub fn project_point(p: DVec3, layout: &PanelLayout) -> (f32, f32, f32) {
    match layout.kind {
        PanelKind::Crown => crown_project(p, layout),
        PanelKind::Pavilion => pavilion_project(p, layout),
        PanelKind::Profile => profile_project(p, layout),
    }
}

/// One flat normal per facet, indexed by `facet_id`. Facets absent from the mesh stay `None`.
pub fn facet_normals(mesh: &SolidMesh) -> Vec<Option<DVec3>> {
    crate::raster::facet_normal_table(mesh)
}

/// The world sizes a mesh's panels are scaled and placed by (see [`build_panel_layout`]).
///
/// Shared by [`compute_layout`] and [`compute_single_panel_layout`].
#[derive(Debug, Clone, Copy)]
pub(super) struct MeshRadii {
    /// The farthest the stone reaches from the axis in the crown and pavilion panels.
    xz: f32,
    /// The farthest the stone reaches from the world origin along any of `x` and `y`: the
    /// profile is scaled by it, so it fits wherever its bounding box is placed.
    reach: f32,
    /// The middle of the stone's vertical extent: the world height the profile panel puts
    /// on its centre line.
    mid_y: f32,
}

/// The [`MeshRadii`] of a mesh measured as `extent` (once, with the mesh), as it is seen in
/// the profile panel: `turned` for the mesh turned a quarter turn about `+Y` (the end view,
/// `(x, y, z)` becomes `(z, y, -x)`), whose horizontal reach is the original `|z|`.
pub(super) fn radii_of(extent: &MeshExtent, turned: bool) -> MeshRadii {
    let reach_horizontal = if turned {
        extent.reach_z
    } else {
        extent.reach_x
    };
    let middle = if extent.min_y <= extent.max_y {
        extent.min_y.midpoint(extent.max_y)
    } else {
        0.0
    };
    MeshRadii {
        xz: narrow(extent.radius_xz.max(1e-6)),
        reach: narrow(reach_horizontal.max(extent.reach_y).max(1e-6)),
        mid_y: narrow(middle),
    }
}

/// The column/row geometry every [`PanelLayout`] in a frame shares --
/// [`grid_metrics`] computes it once for `columns` equal-width columns spanning
/// the whole frame (`3` for [`compute_layout`], `1` for
/// [`compute_single_panel_layout`]).
struct GridMetrics {
    width: u32,
    columns: u32,
    col_width: f32,
    panel_box: f32,
    center_y: f32,
    /// The index-wheel tick ring's radius as a fraction of half the panel box.
    wheel_frac: f32,
}

/// A frame at least this tall is a viewport or sheet picture, not a thumbnail.
///
/// Its captions sit under their panel in a row of their own ([`caption_y`], sized by the
/// [`CaptionBand`] of the frame's display scale factor) and the tick ring is smaller so the
/// numbers stay inside the box. Shorter frames keep the thumbnail layout.
pub const LARGE_FRAME_MIN_HEIGHT: u32 = 300;

/// The tick ring's radius fraction in a [`LARGE_FRAME_MIN_HEIGHT`] frame: the tooth numbers
/// (`1.2` times the ring) then end inside the panel box, so neighbouring columns' numbers
/// do not run together ("24" + "24") and none is clipped by the frame edge.
const LARGE_WHEEL_FRAC: f32 = 0.74;

/// The tick ring's radius fraction in a frame shorter than [`LARGE_FRAME_MIN_HEIGHT`].
const SMALL_WHEEL_FRAC: f32 = 0.86;

/// Gap, in pixels, around a [`LARGE_FRAME_MIN_HEIGHT`] frame's captions: between the frame
/// edge and the top of the panels, and between a panel and its caption.
const CAPTION_GAP: f32 = 8.0;

/// The caption's top edge in a frame `frame_height` pixels tall, for a caption row of `band`.
///
/// In a small frame it is [`SMALL_CAPTION_Y`]; in a large one it sits under the panel's picture,
/// but never closer than [`CAPTION_GAP`] to the bottom edge. The caption's baseline lies
/// [`CaptionBand::cap`] below this edge.
///
/// The tooth numbers end `1.2 * wheel_radius_px` from the centre. The bottom edge is clear of
/// the viewport border and toolbar, which overlay the top edge.
pub fn caption_y(layout: &PanelLayout, frame_height: u32, band: CaptionBand) -> f32 {
    if frame_height < LARGE_FRAME_MIN_HEIGHT {
        return SMALL_CAPTION_Y;
    }
    let panel_half = layout.wheel_radius_px / LARGE_WHEEL_FRAC;
    // The captions of a frame sit on one line: under the grid's centre, not under a panel whose
    // picture is shifted (the profile centres its bounding box).
    let grid_center_y = grid_metrics(1, frame_height, 1, band).center_y;
    let under_panel = grid_center_y + panel_half + CAPTION_GAP;
    let lowest = frame_height as f32 - CAPTION_GAP - band.row;
    under_panel.min(lowest).max(0.0)
}

/// The caption's top edge in a frame shorter than [`LARGE_FRAME_MIN_HEIGHT`].
const SMALL_CAPTION_Y: f32 = 2.0;

fn grid_metrics(width: u32, height: u32, columns: u32, band: CaptionBand) -> GridMetrics {
    let (width_f, height_f) = (width as f32, height as f32);
    let col_width = width_f / columns.max(1) as f32;
    if height >= LARGE_FRAME_MIN_HEIGHT {
        // Room for one caption row under the panels, and the same gap above them.
        let top = CAPTION_GAP;
        let bottom = 2.0f32.mul_add(CAPTION_GAP, band.row);
        let avail_height = (height_f - top - bottom).max(1.0);
        return GridMetrics {
            width,
            columns: columns.max(1),
            col_width,
            panel_box: col_width.min(avail_height),
            center_y: top + avail_height / 2.0,
            wheel_frac: LARGE_WHEEL_FRAC,
        };
    }
    // The caption's capitals (never under the floor of the size table) fit above the panels.
    let caption_height = (height_f * 0.06)
        .clamp(10.0, 20.0)
        .max(SMALL_CAPTION_Y + band.cap + 1.0);
    let avail_height = (height_f - caption_height).max(1.0);
    GridMetrics {
        width,
        columns: columns.max(1),
        col_width,
        panel_box: col_width.min(avail_height),
        center_y: caption_height + avail_height / 2.0,
        wheel_frac: SMALL_WHEEL_FRAC,
    }
}

/// The inclusive pixel columns `(first, last)` of column `index` of `columns` equal columns
/// across a frame `width` pixels wide.
///
/// Integer bounds `index * width / columns` and `(index + 1) * width / columns - 1`, so the
/// columns tile the frame: every pixel column belongs to exactly one of them.
fn column_bounds(index: u32, columns: u32, width: u32) -> (i32, i32) {
    let edge = |i: u32| {
        let at = u64::from(i) * u64::from(width) / u64::from(columns.max(1));
        i32::try_from(at).unwrap_or(i32::MAX)
    };
    (edge(index), edge(index + 1) - 1)
}

/// The world size and placement a panel is built from.
#[derive(Debug, Clone, Copy)]
struct PanelWorld {
    /// The world radius the panel scales against.
    radius: f32,
    /// The world height that sits on the panel's centre line (`0` except in the profile).
    mid_y: f32,
    /// The fraction of the panel box's half side the body fills.
    body_frac: f32,
}

/// Builds one panel's [`PanelLayout`] at column `index` within `metrics`' grid.
fn build_panel_layout(
    metrics: &GridMetrics,
    index: u32,
    kind: PanelKind,
    world: PanelWorld,
    height: u32,
    band: CaptionBand,
) -> PanelLayout {
    let center_x = (index as f32).mul_add(metrics.col_width, metrics.col_width / 2.0);
    let wheel_radius_px = metrics.panel_box / 2.0 * metrics.wheel_frac;
    let body_radius_px = metrics.panel_box / 2.0 * world.body_frac;
    let scale = body_radius_px / world.radius.max(1e-6);
    let (left, right) = column_bounds(index, metrics.columns, metrics.width);
    // `profile_project` puts world `y = 0` on the centre line; the shift puts the middle of the
    // stone's height there instead (`mid_y` is `0` for the panels that draw the wheel).
    let center_y = world.mid_y.mul_add(scale, metrics.center_y);
    let mut layout = PanelLayout {
        kind,
        center_x,
        center_y,
        scale,
        wheel_radius_px,
        clip: (left, 0, right, height.cast_signed() - 1),
        caption: (left, 0, right, 0),
    };
    // The one place the caption row is placed: the drawing pass reads the same `caption_y`.
    let top = caption_y(&layout, height, band);
    layout.caption = (
        left,
        crate::stroke::floor_to_i32(top),
        right,
        crate::stroke::ceil_to_i32(top + band.row),
    );
    layout
}

/// Computes the three panels' pixel layout from the mesh's own extent. An empty mesh gets the
/// minimum radius, so a caller needs no special case for "nothing to draw yet".
///
/// `radii` are the mesh's [`MeshRadii`] ([`radii_of`]).
pub(super) fn compute_layout(
    radii: MeshRadii,
    width: u32,
    height: u32,
    band: CaptionBand,
) -> [PanelLayout; 3] {
    let metrics = grid_metrics(width, height, 3, band);
    let build = |index: u32, kind: PanelKind| {
        build_panel_layout(
            &metrics,
            index,
            kind,
            panel_world(radii, kind),
            height,
            band,
        )
    };
    [
        build(0, PanelKind::Crown),
        build(1, PanelKind::Pavilion),
        build(2, PanelKind::Profile),
    ]
}

/// The world size and placement of the `kind` panel of a mesh with `radii`: the crown and
/// pavilion scale by the stone's radius about the axis; the profile scales by its reach and
/// centres its bounding box, for every frame height alike.
const fn panel_world(radii: MeshRadii, kind: PanelKind) -> PanelWorld {
    match kind {
        PanelKind::Crown | PanelKind::Pavilion => PanelWorld {
            radius: radii.xz,
            mid_y: 0.0,
            body_frac: 0.62,
        },
        PanelKind::Profile => PanelWorld {
            radius: radii.reach,
            mid_y: radii.mid_y,
            body_frac: 0.85,
        },
    }
}

/// The single-panel counterpart to [`compute_layout`]: one column spanning the whole frame width,
/// for [`super::try_render_diagram_single_panel`].
///
/// It is computed afresh rather than cropped from [`compute_layout`]: a crop would enlarge the
/// pixels but not the `scale`, so the facet body would stay as small as in the three-column layout.
///
/// The caption row is the one of display scale factor `1` of the fonts `metrics` describe
/// ([`crate::text::Typesetter::metrics`]; the printed views place their drawings in drawing
/// units, not in device pixels).
///
/// The drawing code lays out through [`compute_single_panel_layout_for`]; this form with a
/// whole mesh is the tests' entry.
#[cfg(test)]
pub fn compute_single_panel_layout(
    mesh: &SolidMesh,
    width: u32,
    height: u32,
    kind: PanelKind,
    metrics: TextMetrics,
) -> PanelLayout {
    compute_turned_single_panel_layout(mesh, width, height, kind, metrics, false)
}

/// [`compute_single_panel_layout`] of `mesh` as it is seen `turned` a quarter turn about `+Y`
/// (the end view), without a turned copy of the mesh.
pub(super) fn compute_turned_single_panel_layout(
    mesh: &SolidMesh,
    width: u32,
    height: u32,
    kind: PanelKind,
    metrics: TextMetrics,
    turned: bool,
) -> PanelLayout {
    compute_single_panel_layout_for(
        radii_of(&MeshExtent::of(mesh), turned),
        width,
        height,
        kind,
        metrics.caption_band(1.0),
    )
}

/// [`compute_single_panel_layout`] for a mesh whose [`MeshRadii`] are already known, with the
/// caption row `band`.
pub(super) fn compute_single_panel_layout_for(
    radii: MeshRadii,
    width: u32,
    height: u32,
    kind: PanelKind,
    band: CaptionBand,
) -> PanelLayout {
    let world = panel_world(radii, kind);
    let metrics = grid_metrics(width, height, 1, band);
    build_panel_layout(&metrics, 0, kind, world, height, band)
}
