//! The edge-highlight passes, facet-label stamping, and the orientation-marker
//! overlay drawn after the base fill/edge pass.

use super::{
    MIN_LABEL_SPAN, SolidRasterizer, SolidStyle, diagram2d,
    edge::{EdgeDepth, EdgeRange},
    geometry::project,
    shading::label_text_color,
};
use crate::{
    edge_pass::{EdgePass, MarkSource},
    stroke::{pixel_index, round_to_i32},
    text::{TextRole, centred_pen, drawn_box, has_ink, sane_scale},
};
use glam::DVec3;
use pleochroma::optics::raytracer::Camera;
use pleochroma_text::Run;
use std::fmt::Write;

/// The smallest raster height, in pixels, whose orientation caption may move to the
/// bottom-right corner ([`SolidStyle::orientation_caption_bottom_inset`]).
const BOTTOM_CAPTION_MIN_HEIGHT: u32 = 300;

/// The default clearance of the bottom caption above the raster's bottom edge, in raster
/// pixels per unit of text scale: the caption never sits lower than this, whatever inset
/// [`SolidStyle::orientation_caption_bottom_inset`] asks for.
const BOTTOM_CAPTION_LIFT: f32 = 36.0;

impl SolidRasterizer {
    /// Draws every visible facet's boundary in [`EdgePass`]'s ordered passes --
    /// ordinary facets first, then hover/moved/multi-select/tier-select/single-facet-
    /// select/provisional, each pass only overpainting a facet already drawn by an
    /// earlier one -- so a shared edge between an ordinary facet and a highlighted
    /// one always ends up in the highlighted color, never the other way around.
    /// Drawing edges once per facet in plain mesh-ring order instead would let
    /// whichever of a shared edge's two owning facets happens to be visited LAST
    /// silently overpaint the other's color (`draw_edge`'s depth test admits a
    /// coincident edge from either side) -- on roughly half of a highlighted
    /// facet's boundary the neighbour's plain dark edge would win, making the
    /// highlight look like a rendering glitch rather than a selection. Every
    /// highlighted pass also draws with a wider stroke (see [`EdgePass`]'s match
    /// arms below) so it reads clearly even where it doesn't win the fight.
    ///
    /// `edge_hidden` is parallel to `edge_points` (or empty): `true` skips the
    /// segment leaving that point -- see [`super::SolidRasterizer`]'s field.
    pub(super) fn draw_facet_edges(
        &mut self,
        edge_ranges: &[EdgeRange],
        edge_points: &[(f32, f32, f32)],
        edge_hidden: &[bool],
        style: &SolidStyle,
    ) {
        let marks = MarkSource {
            selected: &style.selected,
            hovered: style.hovered,
            selected_facet: style.selected_facet,
            multi_selected: &style.multi_selected,
            moved: &style.moved,
            provisional: &style.provisional,
        };

        // Each facet is classified once into the passes it is outlined in; the passes then
        // run in order over the facets of their class.
        let mut classes = std::mem::take(&mut self.scratch.classes);
        classes.clear();
        classes.extend(
            edge_ranges
                .iter()
                .map(|range| EdgePass::classify(marks.marks_of(range.facet_id))),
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
            for (range, class) in edge_ranges.iter().zip(&classes) {
                if !class.contains(pass) {
                    continue;
                }
                let (start, count) = (range.start, range.count);
                let pts = &edge_points[start..start + count];
                for (i, &a) in pts.iter().enumerate() {
                    // A seam inside one facet (concave path only; the flags are
                    // empty on the planar one) is skipped before it is drawn.
                    if edge_hidden.get(start + i).copied().unwrap_or(false) {
                        continue;
                    }
                    let b = pts[(i + 1) % count];
                    self.draw_edge(
                        (a.0, a.1),
                        (b.0, b.1),
                        color,
                        width,
                        EdgeDepth::Plane(range.plane),
                    );
                }
            }
        }
        self.scratch.classes = classes;
    }

    /// Stamps each visible facet's label (`style.facet_labels`, from
    /// `facet_map::FacetMap::facet_label`) at its screen centroid, shaped at the style's display
    /// scale factor. Skips facets smaller than [`MIN_LABEL_SPAN`] (times the factor), facets
    /// whose span is smaller than the box of the shaped text (the text never overhangs its
    /// facet, and is never drawn smaller to fit), and facets that lose the depth test at their
    /// own centroid, so a label never lands on top of a nearer facet.
    pub(super) fn draw_facet_labels(
        &mut self,
        label_spots: &[(u32, f32, f32, f32, f32)],
        style: &SolidStyle,
    ) {
        let scale = sane_scale(style.display_scale);
        for &(facet_id, cx, cy, w, h) in label_spots {
            if w < MIN_LABEL_SPAN * scale || h < MIN_LABEL_SPAN * scale {
                continue;
            }
            let Some(label) = style.facet_labels.get(facet_id as usize) else {
                continue;
            };
            if label.is_empty() {
                continue;
            }
            let (px, py) = (round_to_i32(cx), round_to_i32(cy));
            let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py)) else {
                continue;
            };
            let Some(idx) = pixel_index(self.width, self.height, px, py) else {
                continue; // Off the picture.
            };
            if self.pick[idx] != facet_id.saturating_add(1) {
                continue; // Occluded at its own centroid -- another facet won here.
            }
            // The label color follows the fill under it, so a facet turned away from the
            // light (dark) still gets a legible label.
            let o = idx * 4;
            let fill = [self.color[o], self.color[o + 1], self.color[o + 2]];
            let text_color = label_text_color(fill, style.edge_color);
            let Some(text) = self.scratch.text.get() else {
                return; // The fonts did not open: no label (see `text_status`).
            };
            let run = text.shape(label, TextRole::FacetLabel, scale);
            let local = drawn_box(&run);
            if !has_ink(&run) || local.width() > w || local.height() > h {
                continue; // No ink, or wider than its facet: no label.
            }
            let pen = centred_pen(&run, cx, cy);
            text.draw(
                &run,
                &mut self.color,
                (self.width, self.height),
                pen,
                text_color,
                None,
            );
        }
    }

    /// Draws the orientation cue directly into the finished color buffer,
    /// after every facet/edge -- an overlay, not a lit surface, so it is never
    /// depth-tested against the mesh (it would otherwise vanish behind whatever
    /// facet happens to be nearest at that screen point). See
    /// [`SolidStyle::show_orientation_marker`]'s own doc comment for what it
    /// draws and why.
    pub(super) fn draw_orientation_marker(
        &mut self,
        radius: f64,
        camera: &Camera,
        style: &SolidStyle,
    ) {
        let caption_inset = style.orientation_caption_bottom_inset;
        if self.width == 0 || self.height == 0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        // `radius` is the world radius of the mesh's horizontal extent, measured once when
        // the mesh was built ([`CachedMesh::marker_radius`]).
        let marker_color = style.marker_color;
        let origin = DVec3::new(0.0, 0.0, 0.0);
        let tip = DVec3::new(radius * 1.25, 0.0, 0.0);
        // The caption goes bottom-right when the viewport's toolbar covers the top edge, and
        // is left out when it would not fit. Shorter rasters have no toolbar over them and
        // keep the top-left caption.
        let caption_inset = caption_inset.filter(|_| self.height >= BOTTOM_CAPTION_MIN_HEIGHT);
        // The texts, the margin that keeps the caption off the rounded corner and the caption's
        // lift all follow the display scale factor of the picture.
        let scale = sane_scale(style.display_scale);
        if let (Some(from), Some(to)) = (project(camera, origin, w, h), project(camera, tip, w, h))
        {
            self.draw_edge(
                (from.0, from.1),
                (to.0, to.1),
                marker_color,
                2,
                EdgeDepth::Always,
            );
            // The tip number sits above the end of the reference line.
            let scratch = &mut self.scratch;
            let run = scratch
                .text
                .get()
                .map(|text| text.shape(scratch.tip.text(style), TextRole::MarkerTip, scale));
            if let Some(run) = run {
                let pen = (
                    centred_pen(&run, to.0, 0.0).0,
                    scale.mul_add(-3.0, to.1).round(),
                );
                self.draw_run(&run, pen, marker_color);
            }
        }
        let Some(run) = self
            .scratch
            .text
            .get()
            .map(|text| text.shape(orientation_caption(camera), TextRole::SideCaption, scale))
        else {
            return;
        };
        let margin = 8.0 * scale;
        let pen = if let Some(covered) = caption_inset {
            // Bottom-right, lifted above the viewport's bottom row: the bottom-left corner
            // holds the gestures button and the status line, and the Cut To slider covers
            // the bottom edge, so a caption drawn there was clipped or doubled up. The
            // app says how many raster pixels the controls cover (`caption_inset`, which
            // follows the window's scale factor); the lift is whichever is larger of that
            // and the default.
            let lift = (covered as f32).max(BOTTOM_CAPTION_LIFT * scale);
            // The whole box of the text (every pixel the draw can change) lies above the
            // covered rows and inside the margin.
            let local = drawn_box(&run);
            let pen = (
                (w - margin - local.right).floor(),
                (h - lift - local.bottom).floor(),
            );
            if pen.1 + local.top < 0.0 || pen.0 + local.left < 0.0 {
                return;
            }
            pen
        } else {
            (
                (margin - run.ink.left).round(),
                (margin + run.cap_height).round(),
            )
        };
        self.draw_run(&run, pen, marker_color);
    }

    /// Draws `run` with its pen start at `pen`, over the whole picture.
    fn draw_run(&mut self, run: &Run, pen: (f32, f32), color: [u8; 3]) {
        if let Some(text) = self.scratch.text.get() {
            text.draw(
                run,
                &mut self.color,
                (self.width, self.height),
                pen,
                color,
                None,
            );
        }
    }
}

/// The label of the marker's reference tick (index 0): spelled like the index wheel's own tooth
/// 0, as the tooth count (`96` on a 96 gear), and `0` when the style does not know the gear.
///
/// Kept in the frame's scratch and written again only when the gear changes, so a frame with
/// the marker on builds no string.
#[derive(Debug, Clone, Default)]
pub(super) struct TipLabel {
    /// The gear the text was written for; `None` before the first frame.
    teeth: Option<u32>,
    text: String,
}

impl TipLabel {
    /// The label for `style`'s gear.
    pub(super) fn text(&mut self, style: &SolidStyle) -> &str {
        if self.teeth != Some(style.gear_teeth) {
            self.text.clear();
            if style.gear_teeth == 0 {
                self.text.push('0');
            } else {
                let _ = write!(
                    self.text,
                    "{}",
                    diagram2d::tooth_number(0, style.gear_teeth)
                );
            }
            self.teeth = Some(style.gear_teeth);
        }
        &self.text
    }
}

/// The caption of the orientation marker: `CROWN` when the camera looks down onto the crown
/// (or level), `PAVILION` when it looks up from below.
///
/// Decided from the view direction, which a pan does not change. `Camera::with_pan` moves the
/// eye sideways and up, so the sign of the eye's height above the girdle plane (`y = 0`, the
/// crown/pavilion split of the facet normals; see `facet_map/build.rs`) flips under a small pan
/// while the camera still looks at the same side of the stone.
pub(super) fn orientation_caption(camera: &Camera) -> &'static str {
    if camera.forward.y <= 0.0 {
        "CROWN"
    } else {
        "PAVILION"
    }
}
