//! The rasterizer's render passes: a two-pass fill then edge pipeline and the affine-depth
//! span fill. The camera and depth model is in the parent; the edge stroke is in `edge`.

use super::{
    CachedMesh, FillMode, FrameSizeError, HATCH_PERIOD, SolidRasterizer, SolidStyle,
    edge::EdgeRange,
    geometry::{
        clip_near, fit_inverse_depth_plane, largest_piece_label_spots_into, project_view,
        ring_normal, row_span, screen_bounds, screen_centroid, view_space,
    },
    overlays::TipLabel,
    shading::{blend_toward, shade},
    text_slot::TextSlot,
};
use crate::{
    edge_pass::PassSet,
    mesh_cache::{FacetCountError, MeshParts, PreparedView},
    stroke::{narrow, pixel_span, pixel_span_half_open},
};
use glam::{DVec3, Vec3};
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

/// What one frame's rings share: the camera, the style and the picture size.
struct FrameCtx<'a> {
    camera: &'a Camera,
    style: &'a SolidStyle,
    width: f32,
    height: f32,
}

/// The working buffers of one frame, kept in the rasterizer between frames: nothing in the
/// ring loop or the edge and label passes allocates once they have grown to the frame's size.
#[derive(Debug, Clone, Default)]
pub(super) struct FrameScratch {
    /// The buffers of the ring being drawn.
    ring: RingScratch,
    /// The label spots of the frame's rings.
    labels: LabelSpots,
    /// The edge passes each drawn facet is outlined in, parallel to `edge_ranges`.
    pub(super) classes: Vec<PassSet>,
    /// The shaper and drawer of the frame's texts (facet labels, the orientation marker), with
    /// its caches, created by the first text and kept for as long as the rasterizer lives
    /// (a resize keeps it), so a frame that draws the same texts as the last shapes nothing.
    /// A copy of the scratch starts without one.
    pub(super) text: TextSlot,
    /// The text of the orientation marker's tip, rebuilt only when the gear changes.
    pub(super) tip: TipLabel,
}

impl FrameScratch {
    /// Takes the text slot out, to keep it across a rebuild of the rasterizer.
    pub(super) fn take_text(&mut self) -> TextSlot {
        std::mem::take(&mut self.text)
    }

    /// Puts a slot taken with [`Self::take_text`] back.
    pub(super) fn restore_text(&mut self, text: TextSlot) {
        self.text = text;
    }
}

#[cfg(test)]
impl FrameScratch {
    /// The address and capacity of every buffer kept between frames: what a test compares
    /// before and after a second frame to show that the frame allocated none of them anew.
    pub(super) fn buffer_identities(&self) -> Vec<(usize, usize)> {
        fn of<T>(buffer: &Vec<T>) -> (usize, usize) {
            (buffer.as_ptr().addr(), buffer.capacity())
        }
        vec![
            of(&self.ring.view),
            of(&self.ring.clipped),
            of(&self.ring.screen),
            of(&self.labels.spots),
            of(&self.labels.centroids),
            of(&self.labels.collapsed),
            of(&self.labels.pieces),
            of(&self.classes),
        ]
    }
}

/// Per-ring scratch buffers, reused across the rings of one frame.
#[derive(Debug, Clone, Default)]
struct RingScratch {
    /// The ring's corners in view space.
    view: Vec<Vec3>,
    /// The ring clipped against the near plane, with the stroke flag of each leaving edge.
    clipped: Vec<(Vec3, bool)>,
    /// The clipped ring projected: `(screen_x, screen_y, a)`.
    screen: Vec<(f32, f32, f32)>,
}

/// The label spots of a frame: one per drawn ring, parallel to the screen centroids.
#[derive(Debug, Clone, Default)]
struct LabelSpots {
    /// `(facet_id, x, y, span_x, span_y)`: the screen centroid and bounding-box span.
    spots: Vec<(u32, f32, f32, f32, f32)>,
    /// `(area, x, y)` of the same rings.
    centroids: Vec<(f32, f32, f32)>,
    /// Scratch of the concave collapse: the collapsed spots, swapped into `spots`.
    collapsed: Vec<(u32, f32, f32, f32, f32)>,
    /// Scratch of the concave collapse: `(facet_id, piece_count, best_piece)` per facet.
    pieces: Vec<(u32, usize, usize)>,
}

impl LabelSpots {
    /// Empties the spots for the next frame, keeping the buffers.
    fn clear(&mut self) {
        self.spots.clear();
        self.centroids.clear();
    }

    /// Collapses the per-piece spots of a concave stone to one per facet, see
    /// [`largest_piece_label_spots_into`].
    fn collapse_to_largest_pieces(&mut self) {
        largest_piece_label_spots_into(
            &self.spots,
            &self.centroids,
            &mut self.pieces,
            &mut self.collapsed,
        );
        std::mem::swap(&mut self.spots, &mut self.collapsed);
    }
}

/// One ring of the mesh, ready to draw.
struct RingInput<'a> {
    /// The facet the ring belongs to (a `u32` since the mesh boundary, see [`CachedMesh`]).
    facet_id: u32,
    /// The simplified ring.
    ring: &'a [DVec3],
    /// Per edge of `ring`: drawn as a facet boundary. Empty means every edge is.
    drawn: &'a [bool],
    normal: Vec3,
    /// The one point per facet the flat shade is computed from.
    shade_point: Option<Vec3>,
}

impl SolidRasterizer {
    /// Draws the empty mesh: a background-colored frame of the rasterizer's size, with no stone
    /// to orient. The empty mesh has no facets, so it never meets the facet-count limit; a frame
    /// that could not be built would still be the cleared background.
    pub fn render_empty(&mut self, camera: &Camera, style: &SolidStyle) {
        self.scratch.text.begin_frame();
        let mesh = SolidMesh::default();
        if let Ok(parts) = MeshParts::of(&mesh, 0) {
            self.render_view(parts.view(&mesh), camera, style);
        } else {
            self.clear_frame(style.background);
            self.scratch.labels.clear();
        }
    }

    /// Renders `mesh` as seen by `camera`, styled by `style`, clearing every
    /// buffer first. Same output as [`Self::render_prepared`] on a freshly built
    /// [`CachedMesh`]; a caller that draws one mesh repeatedly keeps the cache.
    ///
    /// # Errors
    ///
    /// [`FacetCountError`] when the mesh has more facets than a facet id (a `u32`) can number;
    /// the frame is then the empty background and nothing of the mesh is drawn.
    pub fn try_render(
        &mut self,
        mesh: &SolidMesh,
        camera: &Camera,
        style: &SolidStyle,
    ) -> Result<(), FacetCountError> {
        self.scratch.text.begin_frame();
        let facet_count = mesh.rings.iter().map(|(id, _)| id + 1).max().unwrap_or(0);
        // The tables are built from the borrow: the mesh is not copied per call.
        match MeshParts::of(mesh, facet_count) {
            Ok(parts) => {
                self.render_view(parts.view(mesh), camera, style);
                Ok(())
            }
            Err(error) => {
                self.clear_frame(style.background);
                self.scratch.labels.clear();
                Err(error)
            }
        }
    }

    /// Clears every buffer to `background` and forgets the edge segments of the last frame.
    fn clear_frame(&mut self, background: [u8; 4]) {
        self.clear(background);
        self.edge_points.clear();
        self.edge_ranges.clear();
        self.edge_hidden.clear();
    }

    /// Renders the rings a [`CachedMesh`] has already simplified, so no facet is
    /// re-simplified per frame (see [`crate::mesh_cache`]).
    ///
    /// Two passes over the rings: back-face-culled, near-plane-clipped, depth-tested,
    /// flat-shaded convex-polygon span fill of every facet, then a 1 px edge pass along the same
    /// rings, run only after every facet is filled so an edge is depth-tested against the
    /// complete surface. The solid is always drawn closed: no face is skipped.
    pub fn render_prepared(&mut self, prepared: &CachedMesh, camera: &Camera, style: &SolidStyle) {
        self.scratch.text.begin_frame();
        self.render_view(prepared.view(), camera, style);
    }

    /// The passes of [`Self::render_prepared`] over the tables of a mesh, however they are held.
    fn render_view(&mut self, view: PreparedView<'_>, camera: &Camera, style: &SolidStyle) {
        self.fill_view(view, camera, style);
        if self.width == 0 || self.height == 0 {
            return;
        }
        let edge_ranges = std::mem::take(&mut self.edge_ranges);
        let edge_points = std::mem::take(&mut self.edge_points);
        let edge_hidden = std::mem::take(&mut self.edge_hidden);
        self.draw_facet_edges(&edge_ranges, &edge_points, &edge_hidden, style);
        self.edge_ranges = edge_ranges;
        self.edge_points = edge_points;
        self.edge_hidden = edge_hidden;
        let spots = std::mem::take(&mut self.scratch.labels.spots);
        self.draw_facet_labels(&spots, style);
        self.scratch.labels.spots = spots;
        // An empty mesh draws a background-colored frame: there is no stone to orient.
        if style.show_orientation_marker && !view.mesh.positions.is_empty() {
            self.draw_orientation_marker(view.marker_radius(), camera, style);
        }
    }

    /// The fill pass of [`Self::render_prepared`]: clears every buffer, then culls, clips,
    /// shades and fills every ring, recording the edge segments and the label spots the
    /// later passes draw. Draws no edge, label or marker.
    #[cfg(test)]
    pub(super) fn fill_rings(
        &mut self,
        prepared: &CachedMesh,
        camera: &Camera,
        style: &SolidStyle,
    ) {
        self.fill_view(prepared.view(), camera, style);
    }

    /// [`Self::fill_rings`] over the tables of a mesh, however they are held.
    fn fill_view(&mut self, prepared: PreparedView<'_>, camera: &Camera, style: &SolidStyle) {
        self.clear_frame(style.background);
        if self.width == 0 || self.height == 0 {
            return;
        }
        let mesh = prepared.mesh;
        let ctx = FrameCtx {
            camera,
            style,
            width: self.width as f32,
            height: self.height as f32,
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.labels.clear();
        for (prepared_index, (facet_id, ring)) in prepared.rings.iter().enumerate() {
            let ring_index = prepared.ring_source[prepared_index];
            let Some(normal) =
                ring_normal(mesh, prepared.facet_normals, ring_index, *facet_id as usize)
            else {
                continue;
            };
            let drawn = prepared
                .edge_visible
                .map_or(&[][..], |flags| flags[prepared_index].as_slice());
            let input = RingInput {
                facet_id: *facet_id,
                ring,
                drawn,
                normal: normal.as_vec3(),
                shade_point: prepared
                    .facet_centroids
                    .get(*facet_id as usize)
                    .copied()
                    .flatten(),
            };
            self.draw_ring(&ctx, &mut scratch.ring, &mut scratch.labels, &input);
        }
        if mesh.piece_normals.is_some() {
            scratch.labels.collapse_to_largest_pieces();
        }
        self.scratch = scratch;
    }

    /// Draws the "Both" view's edge layer from `source`, a rasterizer that has just rendered
    /// the same mesh, camera and style: the depth buffer, the pick buffer and the edge lists
    /// of that frame are reused, so the layer repeats no fill pass.
    ///
    /// Every pixel is `[0, 0, 0, 0]` except the edge pixels and the hatch stripes of flagged
    /// facets (the pixels `source`'s pick buffer shows a flagged facet at), which are opaque.
    /// `source` must still hold its pick buffer ([`Self::take_pick`] empties it): without it
    /// the layer has no hatch.
    ///
    /// # Errors
    ///
    /// [`FrameSizeError`] when `source`'s size is one this rasterizer refuses (it cannot be one
    /// `source` itself was allocated at); the layer is then the empty frame.
    pub(crate) fn draw_edge_layer(
        &mut self,
        source: &Self,
        style: &SolidStyle,
    ) -> Result<(), FrameSizeError> {
        self.resize(source.width, source.height)?;
        self.depth.clear();
        self.depth.extend_from_slice(&source.depth);
        self.color.fill(0);
        self.paint_hatch_stripes(source, style);
        self.draw_facet_edges(
            &source.edge_ranges,
            &source.edge_points,
            &source.edge_hidden,
            style,
        );
        Ok(())
    }

    /// Paints the hatch stripes of the flagged facets `source` shows at each pixel, opaque
    /// in the hatch color: the pixels the fill pass of a flagged facet paints as hatch.
    fn paint_hatch_stripes(&mut self, source: &Self, style: &SolidStyle) {
        let width = self.width as usize;
        if width == 0
            || source.pick.len() != self.depth.len()
            || !style.flagged.iter().any(|&flagged| flagged)
        {
            return;
        }
        let hatch = [
            style.hatch_color[0],
            style.hatch_color[1],
            style.hatch_color[2],
            255,
        ];
        let period = HATCH_PERIOD as usize;
        for (y, row) in source.pick.chunks_exact(width).enumerate() {
            for (x, &tag) in row.iter().enumerate() {
                let Some(facet_id) = tag.checked_sub(1) else {
                    continue;
                };
                let flagged = style
                    .flagged
                    .get(facet_id as usize)
                    .copied()
                    .unwrap_or(false);
                if flagged && (x + y) % (period * 2) < period {
                    let offset = (y * width + x) * 4;
                    self.color[offset..offset + 4].copy_from_slice(&hatch);
                }
            }
        }
    }

    /// Culls, clips, projects, shades and fills one ring, and records its edge segments and its
    /// label spot for the later passes.
    fn draw_ring(
        &mut self,
        ctx: &FrameCtx<'_>,
        scratch: &mut RingScratch,
        labels: &mut LabelSpots,
        input: &RingInput<'_>,
    ) {
        let Some(&first) = input.ring.first() else {
            return;
        };
        // Back-face cull: a facet whose normal points away from the camera can never be the
        // nearest surface (the solid is watertight).
        if input.normal.dot(ctx.camera.origin - first.as_vec3()) <= 0.0 {
            return;
        }
        scratch.view.clear();
        scratch
            .view
            .extend(input.ring.iter().map(|&p| view_space(ctx.camera, p)));
        clip_near(&scratch.view, input.drawn, &mut scratch.clipped);
        if scratch.clipped.len() < 3 {
            return;
        }
        scratch.screen.clear();
        scratch.screen.extend(
            scratch
                .clipped
                .iter()
                .map(|&(view, _)| project_view(ctx.camera, view, ctx.width, ctx.height)),
        );

        let style = ctx.style;
        let facet_index = input.facet_id as usize;
        let base_color = style
            .facet_base_colors
            .get(facet_index)
            .copied()
            .unwrap_or(style.base_color);
        let shade_point = input.shade_point.unwrap_or_else(|| first.as_vec3());
        let mut color = shade(input.normal, shade_point, ctx.camera, style, base_color);
        if style.tint_preform
            && style
                .preform_facets
                .get(facet_index)
                .copied()
                .unwrap_or(false)
        {
            color = blend_toward(color, style.preform_tint_color, 0.5);
        }
        let screen = &scratch.screen;
        let plane = self.fill_convex_polygon(screen, input.facet_id, color, style);
        if let Some(plane) = plane {
            self.edge_ranges.push(EdgeRange {
                facet_id: input.facet_id,
                start: self.edge_points.len(),
                count: screen.len(),
                plane,
            });
            self.edge_points.extend_from_slice(screen);
            self.edge_hidden
                .extend(scratch.clipped.iter().map(|&(_, drawn)| !drawn));
        }

        let centroid = screen_centroid(screen);
        let (min_x, max_x, min_y, max_y) = screen_bounds(screen);
        labels.spots.push((
            input.facet_id,
            centroid.1,
            centroid.2,
            max_x - min_x,
            max_y - min_y,
        ));
        labels.centroids.push(centroid);
    }

    /// Depth-tested scanline span fill of one screen-space convex polygon (see the
    /// module doc comment for why `1 / a` is exact perspective-correct depth).
    /// `verts` are the `(screen_x, screen_y, a)` triples of the facet's clipped, projected
    /// ring, in order. Returns the fitted `1 / a` plane, `None` for a polygon with no area.
    ///
    /// The affine `1 / a` plane is fitted through the vertex triple with the
    /// largest screen area (best-conditioned for a slightly noisy corner). Each scanline's
    /// span is tested half-open on `y` so a vertex on a pixel row is counted once, and pixel
    /// `p` is sampled at the coordinate `p` (see the pixel convention). Winding-agnostic (back
    /// faces already culled in world space).
    ///
    /// In [`FillMode::Opaque`] a covered pixel gets the shaded color; in
    /// [`FillMode::Transparent`] it gets `[0, 0, 0, 0]`, except the stripes of a flagged
    /// facet's hatch, which are opaque in the hatch color. Depth and pick are written either
    /// way, so the edge pass and the hatch of a facet behind are tested against the same
    /// surface in both modes.
    pub(super) fn fill_convex_polygon(
        &mut self,
        verts: &[(f32, f32, f32)],
        facet_id: u32,
        color: [u8; 3],
        style: &SolidStyle,
    ) -> Option<(f32, f32, f32)> {
        let plane = fit_inverse_depth_plane(verts)?;
        let (grad_x, grad_y, plane_c) = plane;
        let (per_col, per_row, offset) = (f64::from(grad_x), f64::from(grad_y), f64::from(plane_c));
        let (_, _, min_y, max_y) = screen_bounds(verts);
        let Some((row_start, row_end)) = pixel_span(min_y, max_y, self.height) else {
            return Some(plane); // The polygon's screen bounds miss the frame entirely.
        };
        let facet_pick = facet_id.saturating_add(1);
        let facet_index = facet_id as usize;

        let flagged = style.flagged.get(facet_index).copied().unwrap_or(false);
        let selected = style.selected.get(facet_index).copied().unwrap_or(false);
        // A 58% blend toward `selected_color`: strong enough to stand out from unselected
        // facets, and it keeps the facet's own lighting visible (unlike the flagged hatch,
        // which replaces the pixel). The tint is not part of the transparent layer: it would
        // change the colors of the traced picture, and the selection already has its outline.
        let fill = if selected {
            blend_toward(color, style.selected_color, 0.58)
        } else {
            color
        };
        let fill_rgba = if style.fill_mode == FillMode::Transparent {
            [0, 0, 0, 0]
        } else {
            [fill[0], fill[1], fill[2], 255]
        };
        let hatch = style.hatch_color;
        let hatch_rgba = flagged.then_some([hatch[0], hatch[1], hatch[2], 255]);

        for py in row_start..=row_end {
            let sy = py as f32;
            let Some((x_left, x_right)) = row_span(verts, sy) else {
                continue;
            };
            // Half-open on `x` like `y`: a pixel centre exactly on a shared edge belongs to
            // the facet to its right, so two facets never both fill it.
            let Some((col_start, col_end)) = pixel_span_half_open(x_left, x_right, self.width)
            else {
                continue;
            };
            let row_base = py as usize * self.width as usize;
            // `1 / a` is affine: the row-invariant part is computed once per row and the value
            // steps by `grad_x` per pixel, instead of two fused multiply-adds per pixel (a
            // library call without hardware FMA). The stepping is in `f64`: summed in `f32`
            // over a 4096 px row it drifts by more than the relative slack the edge test has
            // to this very surface.
            let row_inv = per_row.mul_add(f64::from(sy), offset);
            let mut step_inv_a = per_col.mul_add(f64::from(col_start), row_inv);
            for px in col_start..=col_end {
                let inv_a = narrow(step_inv_a);
                step_inv_a += per_col;
                if inv_a <= 0.0 {
                    continue; // Behind the camera at this pixel -- skip.
                }
                let depth = 1.0 / inv_a;
                let idx = row_base + px as usize;
                if depth < self.depth[idx] {
                    self.depth[idx] = depth;
                    self.pick[idx] = facet_pick;
                    // The stripe is tested only for a flagged facet.
                    let painted = match hatch_rgba {
                        Some(hatched) if (px + py) % (HATCH_PERIOD * 2) < HATCH_PERIOD => hatched,
                        _ => fill_rgba,
                    };
                    self.color[idx * 4..idx * 4 + 4].copy_from_slice(&painted);
                }
            }
        }
        Some(plane)
    }
}
