//! Fill visible pieces and collect their edges, then stroke against the completed panel depth.

use super::{DiagramFrame, DiagramStyle, PanelLayout, PanelScratch, PanelSource};
use crate::{
    diagram2d::{
        fill::{draw_edge, fill_polygon, label_spot, shade},
        layout::panel_shows_block,
    },
    edge_pass::{EdgePass, MarkSource},
    raster::{largest_piece_label_spots_into, ring_normal, screen_centroid},
};
use glam::{DVec3, Vec3};

/// The immutable per-panel context [`fill_panel_facets`] needs.
pub(super) struct PanelRenderCtx<'a> {
    pub(super) source: PanelSource<'a>,
    pub(super) layout: &'a PanelLayout,
    pub(super) style: &'a DiagramStyle,
    pub(super) visible: fn(Vec3) -> bool,
    pub(super) project: fn(DVec3, &PanelLayout) -> (f32, f32, f32),
}

/// The facet fill pass of [`super::draw_panel`]'s "two passes, exactly like
/// `raster::SolidRasterizer::render`" scheme: fills every visible facet, and
/// collects the edge segments/label spots into `scratch` that the later passes
/// ([`draw_panel_edges`]/`draw_panel_labels`) draw on top -- so an edge is
/// depth-tested against the complete panel rather than only the facets drawn before
/// it. The rings are the cache entry's simplified ones, turned (when the view is) as each
/// point is projected.
pub(super) fn fill_panel_facets(
    frame: &mut DiagramFrame,
    ctx: &PanelRenderCtx<'_>,
    scratch: &mut PanelScratch,
) {
    scratch.clear();
    let (cached, turn) = (ctx.source.cached, ctx.source.turn);
    let mesh = &cached.mesh;

    for (cached_index, (facet_id, ring)) in cached.rings.iter().enumerate() {
        let ring_index = cached.ring_source[cached_index];
        // A concave mesh carries one normal per ring (a facet has several pieces and a
        // tool piece is curved); the planar path keeps its per-facet table.
        let normal_f64 = ring_normal(mesh, &cached.facet_normals, ring_index, *facet_id as usize);
        let Some(normal_f64) = normal_f64 else {
            continue;
        };
        let normal = turn.of(normal_f64).as_vec3();
        if !(ctx.visible)(normal) {
            continue;
        }
        if let Some(block) = ctx
            .style
            .tool_facet_block
            .get(*facet_id as usize)
            .copied()
            .flatten()
            && !panel_shows_block(ctx.layout.kind, block)
        {
            continue;
        }
        scratch.screen.clear();
        scratch
            .screen
            .extend(ring.iter().map(|&p| (ctx.project)(turn.of(p), ctx.layout)));

        let color = shade(normal, ctx.style);
        let plane = fill_polygon(
            frame,
            &scratch.screen,
            *facet_id,
            color,
            ctx.style,
            ctx.layout.clip,
        );
        // A polygon with no area has no plane to test its edges against and fills nothing: as
        // in the Solid raster it has no outline.
        if let Some(plane) = plane {
            scratch
                .edge_ranges
                .push((*facet_id, scratch.edge_points.len(), scratch.screen.len()));
            scratch.edge_planes.push(plane);
            scratch.edge_points.extend_from_slice(&scratch.screen);
            if let Some(flags) = &cached.edge_visible {
                scratch
                    .edge_hidden
                    .extend(flags[cached_index].iter().map(|&drawn| !drawn));
            }
        }
        // The centroid is consumed below under `piece_normals`, so it is pushed under it.
        if mesh.piece_normals.is_some() {
            scratch
                .piece_centroids
                .push(screen_centroid(&scratch.screen));
        }

        // The area centroid, not the midpoint of the bounding box (which lies on the
        // hypotenuse of a triangle).
        let (cx, cy, w, h) = label_spot(&scratch.screen);
        scratch.label_spots.push((*facet_id, cx, cy, w, h));
    }
    if mesh.piece_normals.is_some() {
        largest_piece_label_spots_into(
            &scratch.label_spots,
            &scratch.piece_centroids,
            &mut scratch.pieces,
            &mut scratch.collapsed,
        );
        std::mem::swap(&mut scratch.label_spots, &mut scratch.collapsed);
    }
}

/// The edge-draw pass of [`super::draw_panel`]'s "two passes" scheme -- see
/// [`fill_panel_facets`]'s doc comment. Split out purely to keep the draw pass short.
///
/// Draws in [`EdgePass`]'s ordered sub-passes (the Solid raster's own definition) rather than once per facet, and
/// every highlighted sub-pass uses a wider stroke, so a highlighted facet's
/// boundary reads as a clean, intentional outline instead of being
/// half-overpainted by a neighbouring ordinary facet's dark edge. Each facet is classified
/// once into the passes it is outlined in.
pub(super) fn draw_panel_edges(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    style: &DiagramStyle,
    scratch: &mut PanelScratch,
) {
    let marks = MarkSource {
        selected: &style.selected,
        hovered: style.hovered,
        selected_facet: style.selected_facet,
        multi_selected: &style.multi_selected,
        moved: &style.moved,
        provisional: &style.provisional,
    };
    scratch.classes.clear();
    scratch.classes.extend(
        scratch
            .edge_ranges
            .iter()
            .map(|&(facet_id, _, _)| EdgePass::classify(marks.marks_of(facet_id))),
    );

    for pass in EdgePass::ORDER {
        let color = match pass {
            EdgePass::Ordinary => style.edge_color,
            EdgePass::Hovered => style.hover_color,
            EdgePass::Moved => style.moved_color,
            EdgePass::MultiSelected => style.multi_selected_color,
            EdgePass::Selected => style.selected_color,
            EdgePass::SelectedFacet => style.selected_facet_color,
            EdgePass::Provisional => style.provisional_color,
        };
        let width = pass.width();
        let facets = scratch
            .edge_ranges
            .iter()
            .zip(&scratch.edge_planes)
            .zip(&scratch.classes);
        for ((&(_, start, count), &plane), class) in facets {
            if !class.contains(pass) {
                continue;
            }
            let pts = &scratch.edge_points[start..start + count];
            for (i, &a) in pts.iter().enumerate() {
                if scratch.edge_hidden.get(start + i).copied().unwrap_or(false) {
                    continue;
                }
                let b = pts[(i + 1) % count];
                draw_edge(
                    frame,
                    (a.0, a.1),
                    (b.0, b.1),
                    plane,
                    color,
                    layout.clip,
                    width,
                );
            }
        }
    }
}
