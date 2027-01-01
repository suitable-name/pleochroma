//! The drawing half of a redraw: [`render_request`] resolves one [`RedrawRequest`] and
//! rasterizes it, returning a [`RenderedFrame`].
//!
//! The solid image stays in the caller's `rasterizer` (and the "Both" layer in
//! `edges_rasterizer`); the diagram comes back as its own [`DiagramFrame`]. The desktop
//! wraps this to build its preview frame, and the web app pushes the same bytes into its
//! own Slint images. No Slint conversion happens here.

use super::{
    codes::ViewMode,
    request::RedrawRequest,
    resolve::resolve_request_state,
    state::{DiagramMemory, WorkerMemory},
    tables::FacetTables,
    text_status::{
        pick_mismatch_sentence, refused_size, size_refused_sentence, text_sentence,
        with_text_sentence,
    },
    types::{CameraPose, FrameGeometry, PickBuffer, PickBufferError, StoneGeometryBuf},
};
use crate::{
    diagram2d::{self, DiagramConfig, DiagramFrame, DiagramStyle},
    edges_layer::render_edges_layer,
    mesh_cache::{CachedMesh, MeshCache},
    raster::{FontSource, FrameSizeError, SolidRasterizer, SolidStyle},
};
use pleochroma::{
    geometry::meet_solver::SolvedTier,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};
use std::sync::Arc;

/// [`RenderedFrame::mesh_bounding_radius`]'s fallback before any arrangement has
/// ever closed.
///
/// Roughly a standard round brilliant's own half-width, so the very first frame's
/// distance clamp is already in a sensible range rather than `0.0` collapsing it.
pub const DEFAULT_MESH_BOUNDING_RADIUS: f64 = 1.5;

/// One finished redraw -- everything [`render_request`] produces besides the
/// pixels the caller's rasterizers now hold.
pub struct RenderedFrame {
    /// Whether the solid image shows a real (possibly held-over, dimmed) solid;
    /// `false` means a background-colored frame.
    pub has_solid: bool,
    /// A short reason when `!has_solid`, or for a held-over frame the "Preview cannot be
    /// solved: ..." banner or the "... do not close the stone." sentence; empty otherwise.
    pub status: String,
    /// The masts a planned frame solved; `None` for every other request and when nothing
    /// solved. A caller keeps its own cache when this is `None`.
    pub solved: Option<Vec<SolvedTier>>,
    /// Whether the stone drawn is not the current design's result: the solid is held over
    /// from an earlier solve, or the planes do not close and the last closed stone is
    /// drawn in its place. The picture is dimmed then. The rough of an unsolvable design
    /// is not held over.
    pub held_over: bool,
    /// The solid raster's facet pick buffer. Empty in Diagram mode, where no solid is
    /// drawn (a lookup finds no facet).
    pub pick: PickBuffer,
    /// `true` when `edges_rasterizer` holds this frame's combined edges (a mode that draws
    /// edges and a mesh to draw them on).
    pub has_edges: bool,
    /// The diagram (three-panel, or one enlarged panel) of the shown mesh, built only in
    /// the Diagram view and when a mesh exists.
    pub diagram: Option<DiagramFrame>,
    /// The stone (planes plus concave tools) this frame was rendered from. Named
    /// `stone` rather than `geometry` because [`Self::geometry`] is the mesh-derived
    /// [`FrameGeometry`] the manipulation handles use.
    pub stone: Arc<StoneGeometryBuf>,
    /// The facet tables of the MESH drawn (hover texts, owning tiers, labels), valid in
    /// every view mode. A held-over mesh brings its own stone's tables.
    pub tables: Arc<FacetTables>,
    /// The facet numbering of [`Self::tables`] ([`FacetTables::numbering`]): what an app
    /// stamps onto the highlights and outlines it reads from this frame
    /// ([`super::FacetOverlay::numbering`], [`super::Outlines::numbering`]).
    pub numbering: u64,
    /// The design generation this frame reflects.
    pub generation: u64,
    /// The shown solid's bounding radius, or [`DEFAULT_MESH_BOUNDING_RADIUS`].
    pub mesh_bounding_radius: f64,
    /// The geometry of the mesh this frame was actually drawn from (a fresh build, or
    /// the held-over `last_closed` one), with the camera pose and raster size used;
    /// `None` only when no mesh was ever built.
    pub geometry: Option<FrameGeometry>,
}

/// [`FrameGeometry`] for `cached`, drawn at `camera` / `size`.
fn frame_geometry(cached: &CachedMesh, camera: CameraPose, size: (u32, u32)) -> FrameGeometry {
    FrameGeometry {
        corner_points: Arc::clone(&cached.corner_points),
        corner_facets: Arc::clone(&cached.corner_facets),
        facet_centroids: Arc::clone(&cached.facet_centroids),
        bounding_radius: cached.bounding_radius(),
        camera,
        size,
        diagram: None,
        visible_tiers: None,
    }
}

/// The raster camera shared by the solid image, pick buffer and combined edges.
///
/// `None` when the pose's angles or distance do not make a camera: there is no picture to draw.
fn camera_for_pose(pose: CameraPose) -> Option<Camera> {
    Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
        .ok()
        .map(|camera| camera.with_roll(pose.roll).with_pan(pose.pan))
}

/// The Diagram view's diagram of the closed `cached` mesh at `size`: three panels, or the
/// enlarged one. Camera-independent. The style is built from the facet `style` (so the
/// flags and highlights agree with the solid view's) and the `tables` of the mesh.
fn build_diagram(
    cached: &CachedMesh,
    size: (u32, u32),
    inputs: DiagramInputs<'_>,
    style: &SolidStyle,
) -> (DiagramFrame, Option<FrameSizeError>) {
    let DiagramInputs {
        memory: diagram,
        tables,
        scratch: diagram_style,
        copies,
        spare,
        font,
    } = inputs;
    // The style is refilled in place: the buffers of the frame before are reused, so a
    // steady stream of diagram frames allocates none of them. A table is copied only when it
    // differs from what the style holds; the tables of the stone (labels, index positions,
    // meet pairs, tool blocks) are copied only when the frame brings other tables.
    refill(&mut diagram_style.flagged, &style.flagged);
    refill(&mut diagram_style.selected, &style.selected);
    diagram_style.hovered = style.hovered;
    diagram_style.selected_facet = style.selected_facet;
    refill(&mut diagram_style.multi_selected, &style.multi_selected);
    // Like the solid view, the diagram outlines the newest drag followers at draw time.
    refill(&mut diagram_style.moved, &style.moved);
    refill(&mut diagram_style.provisional, &style.provisional);
    diagram_style.provisional_color = style.provisional_color;
    if !copies
        .held
        .as_ref()
        .is_some_and(|held| Arc::ptr_eq(held, tables))
    {
        diagram_style.facet_labels.clone_from(&tables.labels);
        diagram_style
            .facet_index_on_gear
            .clone_from(&tables.facet_index_on_gear);
        diagram_style
            .meet_marker_pairs
            .clone_from(&tables.meet_marker_pairs);
        diagram_style
            .tool_facet_block
            .clone_from(&tables.tool_facet_block);
        copies.held = Some(Arc::clone(tables));
        copies.count += 1;
    }
    // The same display scale factor as the solid view's text (the memory stamped it).
    diagram_style.display_scale = style.display_scale;
    let config = DiagramConfig {
        width: size.0,
        height: size.1,
        gear_teeth: diagram.gear_teeth,
        gear_index_offset: diagram.gear_index_offset,
        symmetry_order: diagram.symmetry_order,
        mirror: diagram.mirror,
    };
    // A frame handed back by the sink is drawn into (reset first, buffers kept); with none
    // there, a fresh one is built.
    let mut frame = spare.unwrap_or_default();
    frame.set_font_source(font);
    // The "enlarge this panel" mode: draw just that one panel filling the
    // whole frame instead of the ordinary three-column layout.
    let drawn = match diagram.enlarged_panel {
        None => diagram2d::render_diagram_prepared_into(&mut frame, cached, &config, diagram_style),
        Some(panel) => diagram2d::render_diagram_single_panel_prepared_into(
            &mut frame,
            cached,
            &config,
            diagram_style,
            panel,
        ),
    };
    // A refused size leaves the empty frame: the caller says why on the status line.
    (frame, drawn.err())
}

/// What the Diagram view draws with besides the facet style: the index wheel, the tables of
/// the mesh, the style buffers it refills every frame and the frame handed back by the sink.
struct DiagramInputs<'a> {
    memory: &'a DiagramMemory,
    tables: &'a Arc<FacetTables>,
    scratch: &'a mut DiagramStyle,
    copies: &'a mut TableCopies,
    spare: Option<DiagramFrame>,
    /// Where the fonts of this frame's texts come from ([`WorkerMemory::font_source`]).
    font: FontSource,
}

/// The tables the diagram style holds copies of, and how often they were copied.
struct TableCopies {
    held: Option<Arc<FacetTables>>,
    count: u64,
}

/// `dst` made equal to `src`, copying only when they differ.
fn refill<T: Clone + PartialEq>(dst: &mut Vec<T>, src: &[T]) {
    if dst.as_slice() != src {
        dst.clear();
        dst.extend_from_slice(src);
    }
}

/// What the layers drawn over one mesh add to the frame.
struct Layers {
    has_edges: bool,
    diagram: Option<DiagramFrame>,
    /// Whether the solid raster ran for this frame (the probe [`WorkerMemory::solid_passes`]
    /// counts).
    solid_pass: bool,
    /// The frame size a raster refused, when one did: nothing was drawn at it, and the
    /// status line says so ([`size_refused_sentence`]).
    refused: Option<FrameSizeError>,
}

/// Draws the layers of `view_mode` over `cached` (or a blank frame when there is no mesh).
///
/// The Solid, Path-Traced and Ray-Traced views draw the solid raster alone (the caller
/// composes the traced image and needs only the pick geometry); the two combined views add
/// the edge layer; the Diagram view draws no solid at all (the solid raster is not touched,
/// and the frame's pick buffer is empty).
fn draw_layers(
    cached: Option<&CachedMesh>,
    view_mode: ViewMode,
    camera: &Camera,
    size: (u32, u32),
    style: &SolidStyle,
    rasters: (&mut SolidRasterizer, &mut SolidRasterizer),
    diagram: DiagramInputs<'_>,
) -> Layers {
    let (rasterizer, edges_rasterizer) = rasters;
    rasterizer.set_font_source(diagram.font);
    edges_rasterizer.set_font_source(diagram.font);
    let mut layers = Layers {
        has_edges: false,
        diagram: None,
        solid_pass: false,
        refused: None,
    };
    if let Some(cached) = cached
        && view_mode.is_diagram()
    {
        let (frame, refused) = build_diagram(cached, size, diagram, style);
        layers.diagram = Some(frame);
        layers.refused = refused;
        return layers;
    }
    layers.solid_pass = true;
    if let Err(error) = rasterizer.resize(size.0, size.1) {
        layers.refused = Some(error);
        return layers;
    }
    let Some(cached) = cached else {
        // Never built a closed solid at all yet: still produce a real, correctly-sized
        // (background-colored) image -- the viewport must never go blank/stale.
        rasterizer.render_empty(camera, style);
        return layers;
    };
    rasterizer.render_prepared(cached, camera, style);
    // Solid combined with either tracer: transparent fill and opaque edges, composited
    // by the caller over its traced image.
    if view_mode.draws_edges() {
        match render_edges_layer(edges_rasterizer, rasterizer, style) {
            Ok(()) => layers.has_edges = true,
            Err(error) => layers.refused = Some(error),
        }
    }
    layers
}

/// The pick buffer of the solid frame `rasterizer` just drew, taken from it. The rasterizer's
/// buffers hold `width * height` entries, so the error is reached only when its pick buffer was
/// already taken: the frame then carries an empty pick buffer and the error says why.
pub(super) fn frame_pick(
    rasterizer: &mut SolidRasterizer,
) -> (PickBuffer, Option<PickBufferError>) {
    let (width, height) = (rasterizer.width(), rasterizer.height());
    match PickBuffer::new(width, height, rasterizer.take_pick()) {
        Ok(pick) => (pick, None),
        Err(error) => (PickBuffer::default(), Some(error)),
    }
}

/// Forgets a replaced document's mesh, stone, facet tables, generation and last closed stone
/// together. An overlay or orbit before the new design's first frame cannot rebuild the
/// previous stone's mesh.
pub fn forget_document(mesh_cache: &mut MeshCache, memory: &mut WorkerMemory) {
    mesh_cache.clear();
    memory.forget_document();
}

/// Renders one request against `mesh_cache`/`rasterizer`/`edges_rasterizer` plus
/// `memory` -- see [`WorkerMemory`]'s doc comment.
///
/// Afterwards `rasterizer.color` holds the solid image (always sized to the request,
/// background-colored when nothing ever closed) and, when [`RenderedFrame::has_edges`],
/// `edges_rasterizer.color` the "Both" layer. A stone that does not close is drawn as the
/// last closed one, dimmed, with that stone's own tables and flags and the same layers.
///
/// Returns `None` when there is nothing to draw: an `UpdateFacetOverlay` before the first
/// real frame or numbered for another stone, a planned frame of a superseded
/// generation (which leaves the memory untouched), or a pose that makes no camera.
pub fn render_request(
    mesh_cache: &mut MeshCache,
    rasterizer: &mut SolidRasterizer,
    edges_rasterizer: &mut SolidRasterizer,
    memory: &mut WorkerMemory,
    request: RedrawRequest,
) -> Option<RenderedFrame> {
    let resolved = resolve_request_state(memory, mesh_cache, request)?;
    // A pose that makes no camera has no picture: nothing is drawn.
    let camera = camera_for_pose(resolved.camera)?;
    // The app-owned outlines (slice tier, drag followers) are read NOW, not taken from
    // the request: a `Planned` request rebuilds the style without them and the gate
    // drops a superseded overlay update -- see `Outlines`.
    let diagram_view = resolved.view_mode.is_diagram();
    // The diagram buffers and the frame handed back are taken out of the memory for the draw
    // (the style below borrows the memory); only the Diagram view takes them, so a frame of
    // another view leaves the spare for the next diagram.
    let mut scratch = std::mem::take(&mut memory.diagram_style);
    let mut copies = TableCopies {
        held: memory.diagram_tables.take(),
        count: memory.diagram_table_copies,
    };
    let spare = if diagram_view {
        memory.spare_diagram.take()
    } else {
        None
    };
    // The pick buffer the sink handed back goes into the rasterizer (a frame that draws no
    // solid leaves it in the memory for the next one).
    let spare_pick = std::mem::take(&mut memory.spare_pick);
    memory.spare_pick = rasterizer.restore_pick(spare_pick);
    let style = memory.display_style(!resolved.closes);
    let tables = memory.drawn_tables(resolved.closes);
    // After the lookup `resolve_request_state` made, the last closed mesh is the stone
    // itself when it closes and the held-over one otherwise.
    let cached = mesh_cache.last_closed();
    let layers = draw_layers(
        cached,
        resolved.view_mode,
        &camera,
        resolved.size,
        &style,
        (&mut *rasterizer, &mut *edges_rasterizer),
        DiagramInputs {
            memory: &memory.diagram,
            tables: &tables,
            scratch: &mut scratch,
            copies: &mut copies,
            spare,
            font: memory.font_source(),
        },
    );
    drop(style);
    memory.diagram_style = scratch;
    memory.diagram_tables = copies.held;
    memory.diagram_table_copies = copies.count;
    memory.solid_passes += u64::from(layers.solid_pass);
    // A raster's refusal, or the diagram frame's own record of the size it refused.
    let refused = refused_size(layers.refused, layers.diagram.as_ref());
    let status = refused.map_or_else(
        || {
            memory.status().map_or_else(
                || {
                    if resolved.closes {
                        String::new()
                    } else {
                        mesh_cache.status_message()
                    }
                },
                str::to_owned,
            )
        },
        size_refused_sentence,
    );
    // The texts the frame could not draw (fonts that did not open, glyphs too large) are said
    // on the same line, not left as a picture that silently lacks its labels.
    let solid_text = layers.solid_pass.then(|| rasterizer.text_status());
    let diagram_text = layers.diagram.as_ref().map(DiagramFrame::text_status);
    let status = with_text_sentence(
        status,
        text_sentence(solid_text.as_ref(), diagram_text.as_ref()),
    );
    // Taken from the rasterizer, not copied: the buffer the sink hands back
    // ([`WorkerMemory::recycle_pick`]) goes into the rasterizer again before the next draw,
    // so a steady stream of Solid frames allocates none. A frame that drew no solid has no
    // pick buffer to take. A buffer that does not match its size is said on the status line.
    let (pick, pick_error) = if layers.diagram.is_some() {
        (PickBuffer::default(), None)
    } else {
        frame_pick(rasterizer)
    };
    let status = with_text_sentence(status, pick_error.map(pick_mismatch_sentence));
    // The Diagram view's panel layout rides on the same geometry value, so the sink
    // stores both together and a handle never pairs a layout with a stale mesh. The `Arc` of
    // the frame before is kept while the layout is the same, so a frame of the same stone
    // shares it.
    let diagram_layout = layers
        .diagram
        .as_ref()
        .map(|drawn| memory.shared_layout(&drawn.layout));
    let geometry = cached.map(|shown| FrameGeometry {
        diagram: diagram_layout,
        visible_tiers: memory.drawn_visible_tiers(resolved.closes),
        ..frame_geometry(shown, resolved.camera, resolved.size)
    });
    let mesh_bounding_radius = geometry
        .as_ref()
        .map_or(DEFAULT_MESH_BOUNDING_RADIUS, |shown| shown.bounding_radius);
    Some(RenderedFrame {
        has_solid: cached.is_some(),
        status,
        solved: resolved.solved,
        held_over: memory.is_dimmed() || !resolved.closes,
        pick,
        has_edges: layers.has_edges,
        diagram: layers.diagram,
        stone: resolved.stone,
        numbering: tables.numbering(),
        tables,
        generation: resolved.generation,
        mesh_bounding_radius,
        geometry,
    })
}
