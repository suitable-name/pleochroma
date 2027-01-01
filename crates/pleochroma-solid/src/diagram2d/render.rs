//! The top-level diagram render entry points and one panel's whole draw pass:
//! caption, index wheel, facet fill/edges, labels -- see the parent module's doc
//! comment for the panel conventions this implements.
//!
//! Every entry point has a form that takes the [`CachedMesh`] of the mesh (`*_prepared`): it
//! draws from the simplified rings, the facet normals, the extent and the meet-point
//! markers the cache keeps, so nothing of the mesh is measured, simplified or copied per
//! frame. The forms that take a bare [`SolidMesh`] build the cache entry first.

mod passes;
use passes::{PanelRenderCtx, draw_panel_edges, fill_panel_facets};

use super::{
    DiagramConfig, DiagramFrame, DiagramLayout, DiagramStyle, PanelKind,
    fill::{DepthPlane, draw_meet_marker, marker_slack, meet_marker_points},
    geometry::TextBox,
    label_plan::text_box,
    labels::{draw_panel_labels, draw_run},
    layout::{
        PanelLayout, caption_y, compute_layout, compute_single_panel_layout_for, crown_project,
        crown_visible, pavilion_project, pavilion_visible, profile_project, profile_visible,
        radii_of,
    },
    legend::{
        WheelNumber, draw_index_wheel, draw_selected_index_radials, draw_symmetry_and_mirror_lines,
        keep_inside, wheel_numbers,
    },
};
use crate::{
    edge_pass::PassSet,
    mesh_cache::{CachedMesh, FacetCountError},
    raster::FrameSizeError,
    text::{TextRole, Typesetter, box_at, centred_pen, drawn_box, sane_scale},
};
use glam::{DVec3, Vec3};
use pleochroma::geometry::stone_metrics::SolidMesh;
use std::sync::Arc;

/// How the mesh is seen: as stored, or turned a quarter turn about world `+Y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    /// The mesh as stored.
    None,
    /// `(x, y, z)` becomes `(z, y, -x)`: the end view's turn, applied to the points and
    /// normals in the projection instead of to a copy of the mesh.
    Quarter,
}

impl Turn {
    /// `p` as seen under this turn.
    pub(super) const fn of(self, p: DVec3) -> DVec3 {
        match self {
            Self::None => p,
            Self::Quarter => quarter_turn(p),
        }
    }
}

/// `p` rotated a quarter turn about world `+Y`, so that world `-X` becomes `+Z`
/// (`(x, y, z)` becomes `(z, y, -x)`, a proper rotation).
const fn quarter_turn(p: DVec3) -> DVec3 {
    DVec3::new(p.z, p.y, -p.x)
}

#[cfg(test)]
pub(super) mod test_shims;

/// Why a diagram was not drawn: the mesh or the frame size is one the renderer refuses. Nothing
/// is drawn then; there is no blank frame standing in for the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagramError {
    /// The mesh has more facets than a facet id can number.
    FacetCount(FacetCountError),
    /// The frame size is over [`crate::raster::MAX_FRAME_PIXELS`] pixels.
    FrameSize(FrameSizeError),
}

impl std::fmt::Display for DiagramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FacetCount(error) => error.fmt(f),
            Self::FrameSize(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DiagramError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FacetCount(error) => Some(error),
            Self::FrameSize(error) => Some(error),
        }
    }
}

impl From<FacetCountError> for DiagramError {
    fn from(error: FacetCountError) -> Self {
        Self::FacetCount(error)
    }
}

impl From<FrameSizeError> for DiagramError {
    fn from(error: FrameSizeError) -> Self {
        Self::FrameSize(error)
    }
}

/// The cache entry of a bare `mesh`, for the entry points that take no cache. A mesh with more
/// facets than an id can number has none: the entry points return the error.
fn cached_of(mesh: &SolidMesh) -> Result<CachedMesh, FacetCountError> {
    CachedMesh::from_mesh(mesh.clone())
}

/// Renders `mesh` into a three-panel [`DiagramFrame`] per the parent module's doc
/// comment.
///
/// Never panics on an empty mesh (draws background only, per-panel captions and
/// index wheels still appear). A caller that draws one mesh repeatedly keeps its
/// [`CachedMesh`] and calls [`try_render_diagram_prepared`].
///
/// # Errors
///
/// [`DiagramError::FacetCount`] when the mesh has more facets than a facet id can number,
/// [`DiagramError::FrameSize`] for a size over the limit; nothing is drawn.
pub fn try_render_diagram(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> Result<DiagramFrame, DiagramError> {
    Ok(try_render_diagram_prepared(
        &cached_of(mesh)?,
        config,
        style,
    )?)
}

/// [`try_render_diagram`] for a mesh whose [`CachedMesh`] the caller keeps.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit; nothing is drawn.
pub fn try_render_diagram_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> Result<DiagramFrame, FrameSizeError> {
    let mut frame = DiagramFrame::blank(config.width, config.height, style.background);
    render_diagram_prepared_into(&mut frame, cached, config, style)?;
    Ok(frame)
}

/// [`try_render_diagram_prepared`] into a reused `frame`.
///
/// The frame is reset first ([`DiagramFrame::reset`]): the result is the frame
/// [`try_render_diagram_prepared`] returns, whatever `frame` held and whatever size it was.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit; `frame` is then the empty
/// `0 x 0` frame and nothing is drawn.
pub fn render_diagram_prepared_into(
    frame: &mut DiagramFrame,
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> Result<(), FrameSizeError> {
    frame.reset(config.width, config.height, style.background)?;
    if frame.width() == 0 || frame.height() == 0 {
        return Ok(());
    }
    // The texts are measured before anything is placed: the caption row is the font's. A frame
    // whose fonts did not open stays the empty background, with the reason in its status.
    frame.text.begin_frame();
    let Some(text) = frame.text.take() else {
        return Ok(());
    };
    let band = text.metrics().caption_band(style.display_scale);
    let layouts = compute_layout(
        radii_of(&cached.extent, false),
        config.width,
        config.height,
        band,
    );
    let wheel = WheelConfig::of(config);
    frame.layout = DiagramLayout {
        panels: layouts.to_vec(),
        enlarged: false,
        gear_teeth: wheel.gear_teeth,
        gear_index_offset: wheel.gear_index_offset,
    };
    // Resolved once (and kept with the mesh), panel-agnostic -- `draw_panel` below only needs
    // to filter by which side of the girdle a point falls on, not recompute it.
    let marker_points = marker_points_of(cached, style);
    let mut scratch = PanelScratch::take_from(frame, text);
    for layout in &layouts {
        let job = PanelJob {
            source: PanelSource {
                cached,
                turn: Turn::None,
            },
            layout,
            caption: layout.kind.caption(),
            wheel,
            style,
            marker_points: &marker_points,
        };
        draw_panel(frame, &job, &mut scratch);
    }
    scratch.give_back(frame);
    Ok(())
}

/// The "enlarge this panel" mode: renders `mesh` as a SINGLE panel filling the
/// whole frame.
///
/// Everything else matches [`try_render_diagram`]'s three-column layout: the same style, passes
/// and pick, panel and tooth buffers. Both functions draw through [`draw_panel`], so the
/// hover and click wiring in `gui::solid_preview::diagram_wiring` works on either frame.
///
/// # Errors
///
/// [`DiagramError::FacetCount`] when the mesh has more facets than a facet id can number,
/// [`DiagramError::FrameSize`] for a size over the limit; nothing is drawn.
pub fn try_render_diagram_single_panel(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    panel: PanelKind,
) -> Result<DiagramFrame, DiagramError> {
    Ok(try_render_diagram_single_panel_prepared(
        &cached_of(mesh)?,
        config,
        style,
        panel,
    )?)
}

/// [`try_render_diagram_single_panel`] for a mesh whose [`CachedMesh`] the caller keeps.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit; nothing is drawn.
pub fn try_render_diagram_single_panel_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    panel: PanelKind,
) -> Result<DiagramFrame, FrameSizeError> {
    let mut frame = DiagramFrame::blank(config.width, config.height, style.background);
    render_diagram_single_panel_prepared_into(&mut frame, cached, config, style, panel)?;
    Ok(frame)
}

/// [`try_render_diagram_single_panel_prepared`] into `frame`, which is reset first
/// ([`DiagramFrame::reset`]) so its buffers are reused.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit; `frame` is then the empty
/// `0 x 0` frame and nothing is drawn.
pub fn render_diagram_single_panel_prepared_into(
    frame: &mut DiagramFrame,
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    panel: PanelKind,
) -> Result<(), FrameSizeError> {
    let view = SingleView {
        panel,
        caption: panel.caption(),
        turn: Turn::None,
    };
    render_single_into(frame, cached, config, style, &view)
}

/// The stone's end view as a single panel filling the frame: the profile panel drawn for
/// `mesh` turned a quarter turn about the stone's axis (world `+Y`).
///
/// The profile panel ([`try_render_diagram_single_panel`] with [`PanelKind::Profile`]) looks from
/// world `+Z` towards `-Z`. This view looks from world `-X` towards `+X`, so the two side
/// views of a printed sheet show the stone from two directions a quarter turn apart. The
/// frame carries the caption `END`. Facet ids are unchanged, so picking and labels agree
/// with the other panels.
///
/// This is not a [`PanelKind`] variant, so matches on `PanelKind` are unchanged.
///
/// # Errors
///
/// [`DiagramError::FacetCount`] when the mesh has more facets than a facet id can number,
/// [`DiagramError::FrameSize`] for a size over the limit; nothing is drawn.
pub fn try_render_diagram_end_view(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> Result<DiagramFrame, DiagramError> {
    Ok(try_render_diagram_end_view_prepared(
        &cached_of(mesh)?,
        config,
        style,
    )?)
}

/// [`try_render_diagram_end_view`] for a mesh whose [`CachedMesh`] the caller keeps. The quarter
/// turn is applied in the projection: the mesh is not copied.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit; nothing is drawn.
pub fn try_render_diagram_end_view_prepared(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
) -> Result<DiagramFrame, FrameSizeError> {
    render_single(
        cached,
        config,
        style,
        &SingleView {
            panel: PanelKind::Profile,
            caption: "END",
            turn: Turn::Quarter,
        },
    )
}

/// `mesh` rotated a quarter turn about world `+Y`, so that world `-X` becomes `+Z`
/// (`(x, y, z)` becomes `(z, y, -x)`, a proper rotation).
///
/// Used by the line-drawing end view (`vector.rs`), so it sees the same stone as the pixel end
/// view, which turns in the projection instead ([`Turn`]). Only the tests that compare the
/// two ways of turning use it now.
#[cfg(test)]
pub fn turned_quarter(mesh: &SolidMesh) -> SolidMesh {
    SolidMesh {
        positions: mesh.positions.iter().map(|&p| quarter_turn(p)).collect(),
        normals: mesh.normals.iter().map(|&n| quarter_turn(n)).collect(),
        facet_id: mesh.facet_id.clone(),
        indices: mesh.indices.clone(),
        rings: mesh
            .rings
            .iter()
            .map(|(id, ring)| (*id, ring.iter().map(|&p| quarter_turn(p)).collect()))
            .collect(),
        piece_normals: mesh
            .piece_normals
            .as_ref()
            .map(|pieces| pieces.iter().map(|&n| quarter_turn(n)).collect()),
        edge_visible: mesh.edge_visible.clone(),
    }
}

/// What a single-panel frame shows: the panel, its caption and the turn of the mesh.
pub(super) struct SingleView<'a> {
    /// The panel's projection and visibility rule.
    pub(super) panel: PanelKind,
    /// The caption under the panel.
    pub(super) caption: &'a str,
    /// How the mesh is turned before it is projected.
    pub(super) turn: Turn,
}

/// The body of [`try_render_diagram_single_panel_prepared`] with the caption and turn passed in.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit.
pub(super) fn render_single(
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    view: &SingleView<'_>,
) -> Result<DiagramFrame, FrameSizeError> {
    let mut frame = DiagramFrame::blank(config.width, config.height, style.background);
    render_single_into(&mut frame, cached, config, style, view)?;
    Ok(frame)
}

/// [`render_single`] into `frame`, which is reset first.
///
/// # Errors
///
/// [`FrameSizeError`] when the size of `config` is over the limit.
pub(super) fn render_single_into(
    frame: &mut DiagramFrame,
    cached: &CachedMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    view: &SingleView<'_>,
) -> Result<(), FrameSizeError> {
    frame.reset(config.width, config.height, style.background)?;
    if frame.width() == 0 || frame.height() == 0 {
        return Ok(());
    }
    frame.text.begin_frame();
    let Some(text) = frame.text.take() else {
        return Ok(());
    };
    let layout = compute_single_panel_layout_for(
        radii_of(&cached.extent, view.turn == Turn::Quarter),
        config.width,
        config.height,
        view.panel,
        text.metrics().caption_band(style.display_scale),
    );
    let wheel = WheelConfig::of(config);
    frame.layout = DiagramLayout {
        panels: vec![layout],
        enlarged: true,
        gear_teeth: wheel.gear_teeth,
        gear_index_offset: wheel.gear_index_offset,
    };
    let marker_points = marker_points_of(cached, style);
    let mut scratch = PanelScratch::take_from(frame, text);
    let job = PanelJob {
        source: PanelSource {
            cached,
            turn: view.turn,
        },
        layout: &layout,
        caption: view.caption,
        wheel,
        style,
        marker_points: &marker_points,
    };
    draw_panel(frame, &job, &mut scratch);
    scratch.give_back(frame);
    Ok(())
}

/// The meet-point markers of `style`'s pairs on `cached`'s mesh, resolved once and kept with
/// the cache entry while the pairs stay the same.
fn marker_points_of(cached: &CachedMesh, style: &DiagramStyle) -> Arc<[DVec3]> {
    cached.marker_points_with(&style.meet_marker_pairs, || {
        meet_marker_points(
            &cached.mesh,
            &style.meet_marker_pairs,
            mesh_diagonal(&cached.mesh) * 1e-4,
        )
    })
}

/// The mesh's bounding-box diagonal in world units. [`meet_marker_points`]'s vertex
/// tolerance is a fraction of it, as the ring simplification's merge tolerance is. `1e-6` for
/// an empty mesh, so a zero tolerance never matches everything.
fn mesh_diagonal(mesh: &SolidMesh) -> f64 {
    let Some(&first) = mesh.positions.first() else {
        return 1e-6;
    };
    let (mut lo, mut hi) = (first, first);
    for &p in &mesh.positions {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (hi - lo).length().max(1e-6)
}

/// Index-wheel and symmetry parameters for one panel draw, bundled to keep
/// [`draw_panel`]'s parameter list short.
#[derive(Debug, Clone, Copy)]
pub struct WheelConfig {
    /// Number of teeth on the index gear.
    pub gear_teeth: u32,
    /// Offset in teeth of the index wheel (see [`DiagramLayout::gear_index_offset`]).
    pub gear_index_offset: f64,
    /// Rotational symmetry order of the schedule.
    pub symmetry_order: u32,
    /// Whether the schedule carries mirror symmetry.
    pub mirror: bool,
}

impl WheelConfig {
    /// The wheel parameters of `config`; at least one tooth.
    fn of(config: &DiagramConfig) -> Self {
        Self {
            gear_teeth: config.gear_teeth.max(1),
            gear_index_offset: config.gear_index_offset,
            symmetry_order: config.symmetry_order,
            mirror: config.mirror,
        }
    }
}

/// The mesh a panel draws: the cache entry and the turn it is seen under.
#[derive(Clone, Copy)]
struct PanelSource<'a> {
    cached: &'a CachedMesh,
    turn: Turn,
}

/// Everything one panel's draw pass reads, bundled so [`draw_panel`] takes one argument.
struct PanelJob<'a> {
    source: PanelSource<'a>,
    layout: &'a PanelLayout,
    caption: &'a str,
    wheel: WheelConfig,
    style: &'a DiagramStyle,
    marker_points: &'a [DVec3],
}

/// The working vectors of a diagram draw, kept with the [`DiagramFrame`] between draws, so a
/// frame drawn into again allocates none of them once they have grown.
#[derive(Debug, Clone, Default)]
pub(super) struct PanelBuffers {
    screen: Vec<(f32, f32, f32)>,
    edge_points: Vec<(f32, f32, f32)>,
    edge_ranges: Vec<(u32, usize, usize)>,
    edge_planes: Vec<DepthPlane>,
    edge_hidden: Vec<bool>,
    label_spots: Vec<(u32, f32, f32, f32, f32)>,
    piece_centroids: Vec<(f32, f32, f32)>,
    collapsed: Vec<(u32, f32, f32, f32, f32)>,
    pieces: Vec<(u32, usize, usize)>,
    classes: Vec<PassSet>,
    fixed: Vec<TextBox>,
}

#[cfg(test)]
impl PanelBuffers {
    /// The address and capacity of every vector: what a test compares before and after a
    /// second draw to show that the draw allocated none of them anew.
    pub(super) fn identities(&self) -> Vec<(usize, usize)> {
        fn of<T>(buffer: &Vec<T>) -> (usize, usize) {
            (buffer.as_ptr().addr(), buffer.capacity())
        }
        vec![
            of(&self.screen),
            of(&self.edge_points),
            of(&self.edge_ranges),
            of(&self.edge_planes),
            of(&self.edge_hidden),
            of(&self.label_spots),
            of(&self.piece_centroids),
            of(&self.collapsed),
            of(&self.pieces),
            of(&self.classes),
            of(&self.fixed),
        ]
    }
}

/// The working buffers of a diagram draw, shared by its panels: nothing in the per-ring
/// loop or the edge and label passes allocates once they have grown. The shaper of the texts
/// and the vectors are the frame's own ([`DiagramFrame`]'s `text` and `buffers`), lent to the
/// draw for its duration.
struct PanelScratch {
    /// The shaper and drawer of every text of the draw.
    text: Typesetter,
    /// The ring being drawn, projected.
    screen: Vec<(f32, f32, f32)>,
    /// Every drawn facet's projected ring, concatenated.
    edge_points: Vec<(f32, f32, f32)>,
    /// Each drawn facet's `(facet_id, start, count)` range into `edge_points`.
    edge_ranges: Vec<(u32, usize, usize)>,
    /// Each drawn facet's depth plane, parallel to `edge_ranges`: what its edges are tested
    /// against.
    edge_planes: Vec<DepthPlane>,
    /// Parallel to the edge points: segment not drawn (concave seams only).
    edge_hidden: Vec<bool>,
    /// Each drawn ring's `(facet_id, cx, cy, w, h)` label spot.
    label_spots: Vec<(u32, f32, f32, f32, f32)>,
    /// `(area, x, y)` of the same rings, for the concave collapse.
    piece_centroids: Vec<(f32, f32, f32)>,
    /// Scratch of the concave collapse: the collapsed spots, swapped into `label_spots`.
    collapsed: Vec<(u32, f32, f32, f32, f32)>,
    /// Scratch of the concave collapse: `(facet_id, piece_count, best_piece)` per facet.
    pieces: Vec<(u32, usize, usize)>,
    /// The edge passes each drawn facet is outlined in, parallel to `edge_ranges`.
    classes: Vec<PassSet>,
    /// The boxes of the panel's other texts (caption, tooth numbers) the labels keep clear of.
    fixed: Vec<TextBox>,
}

impl PanelScratch {
    /// The shaper `text` (taken from `frame`) and the vectors of `frame`, taken out for the
    /// draw.
    fn take_from(frame: &mut DiagramFrame, text: Typesetter) -> Self {
        let buffers = std::mem::take(&mut frame.buffers);
        Self {
            text,
            screen: buffers.screen,
            edge_points: buffers.edge_points,
            edge_ranges: buffers.edge_ranges,
            edge_planes: buffers.edge_planes,
            edge_hidden: buffers.edge_hidden,
            label_spots: buffers.label_spots,
            piece_centroids: buffers.piece_centroids,
            collapsed: buffers.collapsed,
            pieces: buffers.pieces,
            classes: buffers.classes,
            fixed: buffers.fixed,
        }
    }

    /// Hands the shaper and the vectors back to `frame`.
    fn give_back(self, frame: &mut DiagramFrame) {
        frame.text.put(self.text);
        frame.buffers = PanelBuffers {
            screen: self.screen,
            edge_points: self.edge_points,
            edge_ranges: self.edge_ranges,
            edge_planes: self.edge_planes,
            edge_hidden: self.edge_hidden,
            label_spots: self.label_spots,
            piece_centroids: self.piece_centroids,
            collapsed: self.collapsed,
            pieces: self.pieces,
            classes: self.classes,
            fixed: self.fixed,
        };
    }

    /// Empties the per-panel lists for the next panel, keeping the buffers.
    fn clear(&mut self) {
        self.edge_points.clear();
        self.edge_ranges.clear();
        self.edge_planes.clear();
        self.edge_hidden.clear();
        self.label_spots.clear();
        self.piece_centroids.clear();
    }
}

/// Fills `scratch.fixed` with the boxes of the texts the facet labels keep clear of: the
/// caption and, on a panel with an index wheel, the tooth numbers.
fn collect_fixed_texts(
    scratch: &mut PanelScratch,
    (layout, wheel, scale): (&PanelLayout, WheelConfig, f32),
    caption: TextBox,
) {
    scratch.fixed.clear();
    scratch.fixed.push(caption);
    if layout.kind.has_index_wheel() {
        let numbers = wheel_numbers(
            layout,
            wheel.gear_teeth,
            wheel.gear_index_offset,
            (scale, &mut scratch.text),
        );
        scratch.fixed.extend(numbers.iter().map(WheelNumber::area));
    }
}

/// One panel's whole draw pass: caption, index wheel, facet fill/edges, labels --
/// split out of the entry points purely to keep them short; see the
/// parent module's doc comment for the panel conventions this implements.
fn draw_panel(frame: &mut DiagramFrame, job: &PanelJob<'_>, scratch: &mut PanelScratch) {
    let (layout, style, wheel) = (job.layout, job.style, job.wheel);
    // Set at the display scale factor under the panel in a viewport-sized frame
    // (`layout::caption_y`), pulled back inside the panel's own column at every height, so a
    // long caption never runs into the next one.
    let scale = sane_scale(style.display_scale);
    let caption = scratch
        .text
        .shape(job.caption, TextRole::PanelCaption, scale);
    let band = scratch.text.metrics().caption_band(scale);
    let top = caption_y(layout, frame.height, band);
    let local = drawn_box(&caption);
    let pen = (
        keep_inside(
            centred_pen(&caption, layout.center_x, 0.0).0,
            layout.clip.0,
            layout.clip.2,
            (local.left, local.right),
        ),
        (top + band.cap).round(),
    );
    draw_run(
        frame,
        &mut scratch.text,
        &caption,
        pen,
        style.wheel_color,
        Some(layout.clip),
    );

    if layout.kind.has_index_wheel() {
        draw_symmetry_and_mirror_lines(frame, layout, wheel, style);
        draw_index_wheel(
            frame,
            layout,
            wheel.gear_teeth,
            wheel.gear_index_offset,
            style.wheel_color,
            (scale, &mut scratch.text),
        );
    }

    collect_fixed_texts(
        scratch,
        (layout, wheel, scale),
        text_box(box_at(&caption, pen)),
    );

    let visible: fn(Vec3) -> bool = match layout.kind {
        PanelKind::Crown => crown_visible,
        PanelKind::Pavilion => pavilion_visible,
        PanelKind::Profile => profile_visible,
    };
    let project: fn(DVec3, &PanelLayout) -> (f32, f32, f32) = match layout.kind {
        PanelKind::Crown => crown_project,
        PanelKind::Pavilion => pavilion_project,
        PanelKind::Profile => profile_project,
    };

    let fill_ctx = PanelRenderCtx {
        source: job.source,
        layout,
        style,
        visible,
        project,
    };
    fill_panel_facets(frame, &fill_ctx, scratch);
    draw_panel_edges(frame, layout, style, scratch);
    draw_panel_labels(
        frame,
        layout,
        style,
        &scratch.label_spots,
        &scratch.fixed,
        &mut scratch.text,
    );

    if layout.kind.has_index_wheel() {
        draw_selected_index_radials(
            frame,
            layout,
            wheel.gear_teeth,
            wheel.gear_index_offset,
            style,
            &scratch.edge_ranges,
        );
    }

    draw_panel_markers(frame, job.marker_points, &fill_ctx);
}

/// Only the crown and pavilion show meet markers, each on its own side.
/// The marker points come from the cached `DiagramStyle::meet_marker_pairs`.
fn draw_panel_markers(frame: &mut DiagramFrame, markers: &[DVec3], ctx: &PanelRenderCtx<'_>) {
    let (layout, style, project) = (ctx.layout, ctx.style, ctx.project);
    let on_this_panel: fn(f64) -> bool = match layout.kind {
        PanelKind::Crown => |y| y >= 0.0,
        PanelKind::Pavilion => |y| y <= 0.0,
        PanelKind::Profile => |_| false,
    };
    for &point in markers {
        if !on_this_panel(point.y) {
            continue;
        }
        let screen = project(point, layout);
        let slack = marker_slack(layout.scale);
        draw_meet_marker(frame, screen, slack, style.meet_marker_color, layout.clip);
    }
}
