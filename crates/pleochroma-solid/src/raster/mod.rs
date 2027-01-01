//! CPU software rasterizer for a design's [`pleochroma::geometry::stone_metrics::SolidMesh`].
//!
//! Pure Rust with no GUI toolkit types. The only `slint::SharedPixelBuffer` conversion
//! lives in the desktop app (`gui::solid_preview::to_pixel_buffer`), so [`SolidRasterizer`]
//! stays unit-testable.
//!
//! # Camera derivation
//!
//! The solid view must line up pixel-for-pixel with the path tracer, so this module uses
//! [`pleochroma::optics::raytracer::Camera`] directly, built as
//! `Camera::new(yaw, pitch, distance, 42.0)`, rather than a lookalike.
//!
//! `geometry::project` is the exact algebraic inverse of `Camera::generate_ray`'s pixel ->
//! ray mapping. `generate_ray` builds, for pixel `(screen_x, screen_y)` in image
//! `(width, height)`:
//!
//! ```text
//! aspect = width / height
//! u = (screen_x / width - 0.5) * 2 * aspect * fov_tan
//! v = (0.5 - screen_y / height) * 2 * fov_tan
//! dir = forward + right * u + up * v        (before normalize; jitter = 0 here)
//! ```
//!
//! `forward`, `right`, `up` are an orthonormal basis, so with `d = P - origin`:
//!
//! ```text
//! a = d . forward     (view-space depth: distance along the view axis)
//! b = d . right
//! c = d . up
//! ```
//!
//! `P` lies on the ray through `(screen_x, screen_y)` exactly when `b / a = u` and
//! `c / a = v` (for `a > 0`; `a <= 0` means `P` is behind the camera, no pixel).
//! Solving for `screen_x`/`screen_y` gives `geometry::project`'s formula.
//!
//! `a` doubles as the depth-test value: monotonic along the view axis, and,
//! because `u = b / a`, `1 / a` is affine in screen space for a perspective
//! projection -- the quantity real pipelines interpolate for correct hyperbolic
//! depth. [`SolidRasterizer::fill_convex_polygon`] evaluates `1 / a` as an affine
//! function of screen position then inverts, exact for this pinhole model.
//!
//! # Pixel convention
//!
//! One convention for the whole crate, the path tracer's (`Camera::generate_ray` is called
//! with integer pixel coordinates): pixel `p` is centred on the integer coordinate `p`, so the
//! picture spans `-0.5 ..= width - 0.5`. The fill and the pick buffer sample at `p`, edges,
//! label anchors, the marker and text snap with `round()` to the same grid, and the outline
//! lies on the fill it outlines.
//!
//! # Near plane
//!
//! A facet is clipped against the near plane ([`NEAR_CLIP`]) in view space before it is
//! projected (Sutherland-Hodgman). The clipped polygon stays convex and `1 / a` stays affine
//! in screen space, so the depth plane fit is unchanged. A corner behind the camera therefore
//! cuts the facet instead of dropping it, and an edge the clip creates is not a facet edge
//! and is never stroked.
//!
//! # Why facet polygons, not fan triangles
//!
//! `SolidMesh::indices` triangulates every facet as a centroid fan. A bounding-box fill
//! tests roughly the whole facet's box once per fan triangle, an `n`-fold cost for an
//! `n`-gon. The mesh builder also keeps near-coincident ring points from nearly coplanar
//! planes: a 103-tier design has 202 facets but 210 553 ring points. [`simplify_ring`]
//! collapses each ring to its true corners first, so the span fill costs one depth test
//! per covered pixel whatever the ring size.

use super::{diagram2d, mesh_cache::CachedMesh};
use edge::EdgeRange;
use glam::Vec3;
use render::FrameScratch;
pub use text_slot::{FontSource, TextStatus};

mod edge;
mod geometry;
mod overlays;
mod render;
mod ring;
mod shading;
#[cfg(test)]
mod test_shims;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_classify;
#[cfg(test)]
mod tests_clip;
#[cfg(test)]
mod tests_concave;
#[cfg(test)]
mod tests_exact;
#[cfg(test)]
mod tests_fixes;
#[cfg(test)]
mod tests_marker;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_rules;
#[cfg(test)]
mod tests_stepping;
#[cfg(test)]
mod tests_text;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests_timing;
#[cfg(test)]
mod tests_values;
pub(crate) mod text_slot;

pub(crate) use geometry::{
    facet_normal_table, fit_affine_plane, largest_piece_label_spots_into, ring_normal, row_span,
    screen_bounds, screen_centroid,
};
pub use geometry::{project, project_point};
pub(crate) use ring::simplify_ring_scratch;
pub use ring::{simplified_edge_flags, simplify_ring};
pub(crate) use shading::{blend_toward, to_byte};

/// The view-space depth at or below which a world point projects to no pixel.
///
/// A world point projects to no pixel ([`project_point`]) when its view-space depth (`a`) is at
/// or below this: at exactly zero the inverse projection divides by zero. The value only guards
/// that division. A point just in front of the camera still projects to a far away screen
/// position, so the rasterizer never projects a facet that reaches the camera plane: it clips
/// it at [`NEAR_CLIP`] first, and clips every stroked line to the image.
pub const NEAR_EPS: f32 = 1e-4;

/// The near plane, in view-space depth, a facet is clipped against before it is projected.
/// Larger than [`NEAR_EPS`], so a clipped corner projects to a finite, well-conditioned
/// position.
const NEAR_CLIP: f32 = 1e-3;

/// Screen-space period, in pixels, of the diagonal hatch stripes drawn over a
/// [`SolidStyle::flagged`] facet.
pub const HATCH_PERIOD: u32 = 6;

/// The largest frame, in pixels, a [`SolidRasterizer`] accepts: 16384 x 16384. A bigger
/// request is refused ([`SolidRasterizer::try_new`]) instead of allocating gigabytes.
pub const MAX_FRAME_PIXELS: usize = 1 << 28;

/// A frame size [`SolidRasterizer`] refuses: more than [`MAX_FRAME_PIXELS`] pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSizeError {
    /// The requested width in pixels.
    pub width: u32,
    /// The requested height in pixels.
    pub height: u32,
}

impl std::fmt::Display for FrameSizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "a {} x {} frame has more than {MAX_FRAME_PIXELS} pixels",
            self.width, self.height
        )
    }
}

impl std::error::Error for FrameSizeError {}

/// The pixel count of a `width x height` frame.
///
/// # Errors
///
/// [`FrameSizeError`] when the count exceeds [`MAX_FRAME_PIXELS`].
pub fn frame_pixel_count(width: u32, height: u32) -> Result<usize, FrameSizeError> {
    (width as usize)
        .checked_mul(height as usize)
        .filter(|&count| count <= MAX_FRAME_PIXELS)
        .ok_or(FrameSizeError { width, height })
}

/// Minimum on-screen span (either axis), in pixels, for a facet to get its label. A
/// smaller facet's text would not be legible.
const MIN_LABEL_SPAN: f32 = 26.0;

/// How many pixels of depth change an edge pixel may sit behind the fill depth buffer and
/// still draw. An edge pixel is tested against the plane of the facet the edge belongs to,
/// and the pixel centre lies up to a pixel away from the facet's own filled pixels, so the
/// slack is a multiple of the facet's depth step across one pixel. That scales with the
/// facet and the raster, which an absolute world distance cannot.
pub(crate) const EDGE_SLACK_PIXELS: f32 = 1.5;

/// Relative depth slack added to [`EDGE_SLACK_PIXELS`]'s, covering the rounding between the
/// fill pass's and the edge pass's evaluation of the same plane.
pub(crate) const EDGE_SLACK_RELATIVE: f32 = 1e-4;

/// How [`SolidRasterizer::try_render`] writes a facet ring's fill color.
///
/// `Opaque` for the ordinary Solid view, `Transparent` for the layer laid over the
/// path-traced image in the combined views: a pixel of that layer is opaque exactly when it
/// is an edge pixel or a hatch stripe pixel of a [`SolidStyle::flagged`] facet, and every
/// other pixel is `[0, 0, 0, 0]`, so the traced picture shows through between the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillMode {
    #[default]
    Opaque,
    Transparent,
}

/// Everything [`SolidRasterizer::try_render`] needs beyond the mesh and camera.
///
/// `flagged`/`selected` are indexed by `facet_id`; a facet past the end
/// of a vector is treated as unset, so a caller may pass a shorter (or empty) one.
#[derive(Debug, Clone)]
pub struct SolidStyle {
    /// Unlit base color a facet is painted before Lambert/rim shading.
    pub base_color: [u8; 3],
    /// Optional per-facet base unlit color, indexed by `facet_id`. An empty vector
    /// or an index past the end falls back to [`Self::base_color`].
    pub facet_base_colors: Vec<[u8; 3]>,
    /// Ambient term so a facet turned fully away from the key light stays faintly visible.
    pub ambient: f32,
    /// Lambert diffuse coefficient (`ambient + diffuse * N.L`, clamped).
    pub diffuse: f32,
    /// Fresnel-style rim strength keeping near-edge-on facets from going unreadably dark.
    pub rim_strength: f32,
    /// World-space direction the key light shines FROM.
    pub key_light_dir: Vec3,
    /// 1px facet-boundary edge color (drawn over the fill).
    pub edge_color: [u8; 3],
    /// Hatch stripe color for a facet whose id is set in `flagged`
    /// (critical-angle-risk overlay).
    pub hatch_color: [u8; 3],
    /// Edge color for a facet whose id is set in `selected`
    /// (`facet_map::OverlayFlags::selected`).
    /// Matches `ui/theme.slint`'s `primary` (`#3b82f6`).
    pub selected_color: [u8; 3],
    /// Outline color for the single facet named in `hovered`: a light neutral, distinct
    /// from every other overlay so it is not mistaken for a selection.
    pub hover_color: [u8; 3],
    /// Outline color for the single facet named in `selected_facet` --
    /// `ui/theme.slint`'s `accent-purple`, deliberately different from
    /// `selected_color` (a whole tier) so "this exact facet" and "this facet's
    /// tier" read as two different kinds of highlight.
    pub selected_facet_color: [u8; 3],
    /// Outline color for every facet id listed in `multi_selected`: `ui/theme.slint`'s
    /// `accent-cyan`.
    pub multi_selected_color: [u8; 3],
    /// Outline color for every facet id listed in `provisional` (the slice tier not
    /// yet committed to the design) -- a green distinct from every other overlay,
    /// drawn last so it wins every shared edge.
    pub provisional_color: [u8; 3],
    /// Outline color for every facet id listed in `moved` (a tier whose mast moved
    /// because of the drag in progress) -- an orange distinct from every other overlay.
    pub moved_color: [u8; 3],
    /// Buffer-clear color (RGBA8) before each `render` call.
    pub background: [u8; 4],
    /// How facet interiors are filled.
    pub fill_mode: FillMode,
    /// Per-facet flag, indexed by facet id: facet is flagged by the critical-angle overlay.
    pub flagged: Vec<bool>,
    /// Per-facet flag, indexed by facet id: facet belongs to a selected tier.
    pub selected: Vec<bool>,
    /// The one facet under the cursor, or `None`. Set by overlay updates only: a fresh
    /// replan starts with none, and the next mouse move re-establishes it.
    pub hovered: Option<u32>,
    /// The one facet a click identified within its (possibly multi-facet) tier
    /// selection, or `None` -- same update path as `hovered`.
    pub selected_facet: Option<u32>,
    /// Every facet id of a multi-selected tier, updated like `hovered`. A short list
    /// rather than a per-facet table: multi-selections are small, so a linear scan is cheap.
    pub multi_selected: Vec<u32>,
    /// Every facet id of the provisional slice tier -- same update path as
    /// `hovered`, and like it cleared by a fresh replan (a new plan starts with
    /// none; the caller re-sends the overlay).
    pub provisional: Vec<u32>,
    /// Every facet id of a tier whose mast moved during the drag in progress -- same
    /// update path and lifetime as `provisional`.
    pub moved: Vec<u32>,
    /// Facet id -> short on-facet label (`facet_map::FacetMap::facet_label`),
    /// shown directly on the facet in the 3D view. Empty string (or a facet id
    /// past the end) draws nothing; a facet also needs a large enough on-screen
    /// span (see [`MIN_LABEL_SPAN`]) and must still win the depth test at its own
    /// centroid before its label is drawn (never labels an occluded facet).
    pub facet_labels: Vec<String>,
    /// Draws an orientation cue after the ordinary render pass: a tick
    /// toward world `+X` (the same "index 0" direction `diagram2d`'s index wheel
    /// uses) at the girdle plane, labeled "0", plus a CROWN/PAVILION caption --
    /// so a cutter who free-orbited the stone can tell orientation without
    /// switching to Diagram mode. Defaults to `true`.
    pub show_orientation_marker: bool,
    /// Where the CROWN/PAVILION caption of [`Self::show_orientation_marker`] sits:
    /// `None` (the default) at the top-left corner, `Some(inset)` at the bottom-right corner
    /// ([`SolidStyle::viewport`]; only rasters at least 300 px tall, smaller ones keep the
    /// top-left corner). `inset` is the height, in raster pixels, that the viewport's own
    /// controls cover at the bottom edge (the Cut To slider, its margin and a gap): the
    /// caption is drawn wholly above it, and never lower than a default of 36 px per text
    /// scale, so `Some(0)` keeps just that default. The viewports lay a toolbar over the
    /// raster's top edge, which hid or clipped the top-left caption.
    pub orientation_caption_bottom_inset: Option<u32>,
    /// Facet id -> whether the face is one of the rough's own (preform) faces, from the
    /// provenance of the planes (`facet_map::FacetMap::is_preform_facet`). A facet id past the
    /// end is not a preform face; empty (the default) means no preform to distinguish.
    ///
    /// The mesh the facet ids come from files a face that a cut plane shares with a preform
    /// wall under the cut plane's id (`build_solid_mesh_owned`), so a cut facet in a wall is
    /// never reported, tinted or picked as the wall.
    pub preform_facets: Vec<bool>,
    /// The index gear's tooth count, which the orientation marker's reference tick is labelled
    /// with (tooth 0 is written as the tooth count, `diagram2d::tooth_number`). `0` (the
    /// default) means unknown: the tick reads "0".
    pub gear_teeth: u32,
    /// Whether the rough's own faces are tinted. The picture is always the closed solid: at
    /// every stage from the rough to the finished stone the remaining rough faces are part of
    /// its surface, so no face is ever left out. `true` (the default) blends the faces flagged
    /// in [`Self::preform_facets`] toward [`Self::preform_tint_color`], so the rough's own
    /// faces read as distinct from cut facets; `false` draws them like any other surface
    /// (base color, no tint).
    pub tint_preform: bool,
    /// Tint blended into a preform facet's shaded color, so the rough's bounding planes
    /// read as distinct from cut facets.
    pub preform_tint_color: [u8; 3],
    /// Color of the orientation marker ([`Self::show_orientation_marker`]): the tick toward
    /// `+X`, its `0` and the CROWN / PAVILION caption. The high-contrast style sets its own.
    pub marker_color: [u8; 3],
    /// The display scale factor of the picture: the facet labels and the orientation marker are
    /// drawn at their size in the table ([`crate::text::TextRole::logical_size`]) times this
    /// factor, never with capitals under [`crate::text::MIN_CAP_HEIGHT_PX`] pixels high. The
    /// label-room threshold, the marker's margins and the caption's lift grow with it. `1.0`
    /// (the default) is a display with one device pixel per logical pixel; a value that is not a
    /// positive number counts as `1.0`.
    pub display_scale: f32,
}

impl Default for SolidStyle {
    fn default() -> Self {
        Self {
            base_color: [200, 205, 215],
            facet_base_colors: Vec::new(),
            ambient: 0.25,
            diffuse: 0.75,
            rim_strength: 0.18,
            key_light_dir: Vec3::new(0.4, 0.8, 0.5).normalize(),
            edge_color: [30, 32, 38],
            hatch_color: [90, 40, 40],
            selected_color: [59, 130, 246],
            hover_color: [226, 232, 240],
            selected_facet_color: [168, 85, 247],
            multi_selected_color: [56, 189, 248],
            provisional_color: [74, 222, 128],
            moved_color: [251, 146, 60],
            background: [0, 0, 0, 0],
            fill_mode: FillMode::Opaque,
            flagged: Vec::new(),
            selected: Vec::new(),
            hovered: None,
            selected_facet: None,
            multi_selected: Vec::new(),
            provisional: Vec::new(),
            moved: Vec::new(),
            facet_labels: Vec::new(),
            show_orientation_marker: true,
            orientation_caption_bottom_inset: None,
            preform_facets: Vec::new(),
            gear_teeth: 0,
            tint_preform: true,
            preform_tint_color: [80, 90, 140],
            marker_color: [240, 240, 245],
            display_scale: 1.0,
        }
    }
}

impl SolidStyle {
    /// The [`Self::preform_facets`] of a stone whose leading `count` planes are the rough's
    /// own and whose mesh was built with that same `count`
    /// (`stone_metrics::build_solid_mesh_owned`): those `count` ids are preform faces, every
    /// id past them is a cut. For a caller without a `FacetMap`; one with a map reads
    /// `FacetMap::preform_facet_flags` instead.
    #[must_use]
    pub fn leading_preform_flags(count: usize) -> Vec<bool> {
        vec![true; count]
    }

    /// The default style for a raster shown in a viewport or comparison pane (a toolbar
    /// overlays its top edge): the orientation caption sits at the bottom-right corner.
    #[must_use]
    pub fn viewport() -> Self {
        Self {
            orientation_caption_bottom_inset: Some(0),
            ..Self::default()
        }
    }

    /// The high-contrast variant of [`Self::viewport`] for the high-contrast setting: bright
    /// edges, a darker mid-grey face fill with a wider light-to-shade range, and overlay colors
    /// that stay apart from one another. The single selection is magenta, not cyan (cyan is
    /// [`Self::multi_selected_color`]) and not blue, and the exact-facet color is a lighter
    /// purple than the default. The default style's values are unchanged.
    #[must_use]
    pub fn high_contrast() -> Self {
        Self {
            base_color: [150, 158, 175],
            ambient: 0.20,
            diffuse: 0.80,
            rim_strength: 0.25,
            edge_color: [245, 247, 250],
            hatch_color: [255, 90, 90],
            selected_color: [255, 64, 200],
            hover_color: [255, 255, 255],
            selected_facet_color: [200, 150, 255],
            multi_selected_color: [0, 229, 255],
            provisional_color: [0, 255, 100],
            moved_color: [255, 120, 0],
            marker_color: [255, 214, 0],
            ..Self::viewport()
        }
    }
}

/// A flat-shaded, edge-outlined software render of a
/// [`pleochroma::geometry::stone_metrics::SolidMesh`], plus a
/// per-pixel facet-picking buffer. See the module doc comment for the camera model.
#[derive(Debug, Clone)]
pub struct SolidRasterizer {
    width: u32,
    height: u32,
    /// View-space depth (`a`) of the closest surface written to each pixel so far
    /// this frame; `f32::INFINITY` where unpainted. Row-major, `width * height`.
    depth: Vec<f32>,
    /// RGBA8 color buffer, row-major, four `u8`s per pixel.
    color: Vec<u8>,
    /// `facet_id + 1` per pixel, `0` meaning background/unpainted. See [`Self::pick_at`].
    pick: Vec<u32>,
    /// Every visible facet's projected ring, concatenated, kept from the fill
    /// pass for the edge pass (see [`Self::render_prepared`]).
    edge_points: Vec<(f32, f32, f32)>,
    /// One range of `edge_points` per visible facet, with that facet's depth plane.
    edge_ranges: Vec<EdgeRange>,
    /// Parallel to `edge_points`: `true` where the segment leaving that point is not a
    /// facet boundary (a seam inside one facet, or an edge the near-plane clip created)
    /// and is not drawn.
    edge_hidden: Vec<bool>,
    /// The per-frame working buffers (ring, label and facet-classification scratch), kept
    /// between frames so a frame allocates nothing once they have grown to its size.
    scratch: FrameScratch,
}

impl SolidRasterizer {
    /// Allocates a rasterizer for a `width x height` frame. [`Self::try_render`] clears
    /// every buffer at the start of every call, so it can be reused frame to frame.
    ///
    /// # Errors
    ///
    /// [`FrameSizeError`] when the frame would hold more than [`MAX_FRAME_PIXELS`] pixels.
    pub fn try_new(width: u32, height: u32) -> Result<Self, FrameSizeError> {
        let n = frame_pixel_count(width, height)?;
        Ok(Self::allocated(width, height, n))
    }

    /// A `1 x 1` rasterizer: the placeholder a worker holds until its first frame is sized
    /// ([`Self::resize`]). The size is a constant inside [`MAX_FRAME_PIXELS`], checked at compile
    /// time, so there is no refusal to report.
    #[must_use]
    pub fn one_pixel() -> Self {
        const { assert!(1 <= MAX_FRAME_PIXELS) };
        Self::allocated(1, 1, 1)
    }

    /// The rasterizer of `width x height` whose `n` pixels were checked by the caller.
    fn allocated(width: u32, height: u32, n: usize) -> Self {
        Self {
            width,
            height,
            depth: vec![f32::INFINITY; n],
            color: vec![0u8; n * 4],
            pick: vec![0u32; n],
            edge_points: Vec::new(),
            edge_ranges: Vec::new(),
            edge_hidden: Vec::new(),
            scratch: FrameScratch::default(),
        }
    }

    /// The `0 x 0` rasterizer.
    fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            depth: Vec::new(),
            color: Vec::new(),
            pick: Vec::new(),
            edge_points: Vec::new(),
            edge_ranges: Vec::new(),
            edge_hidden: Vec::new(),
            scratch: FrameScratch::default(),
        }
    }

    /// Re-allocates every buffer for a new `width x height`, discarding the previous
    /// frame's contents. A no-op when the size is unchanged.
    ///
    /// # Errors
    ///
    /// [`FrameSizeError`] when the frame would hold more than [`MAX_FRAME_PIXELS`] pixels. The
    /// rasterizer is then an empty `0 x 0` one, which renders nothing.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), FrameSizeError> {
        if width == self.width && height == self.height {
            return Ok(());
        }
        // The shaper and its caches do not depend on the size: they outlive the buffers.
        let text = self.scratch.take_text();
        let outcome = match Self::try_new(width, height) {
            Ok(fresh) => {
                *self = fresh;
                Ok(())
            }
            Err(error) => {
                *self = Self::empty();
                Err(error)
            }
        };
        self.scratch.restore_text(text);
        outcome
    }

    /// How much shaping and rasterizing the frame's texts have cost so far. A frame that draws
    /// the same texts as the last one leaves both counters where they were.
    #[must_use]
    pub fn text_stats(&self) -> pleochroma_text::CacheStats {
        self.scratch.text.stats()
    }

    /// Sets where the fonts of the frames drawn from now on come from (see [`FontSource`]).
    pub const fn set_font_source(&mut self, source: FontSource) {
        self.scratch.text.set_source(source);
    }

    /// What the texts of the last frame (the one [`Self::try_render`] or [`Self::render_prepared`]
    /// drew last) came to: whether the fonts opened, and how many glyphs were left out for being
    /// too large. The frame itself is drawn without the texts it could not draw.
    #[must_use]
    pub fn text_status(&self) -> TextStatus {
        self.scratch.text.status()
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The RGBA8 color buffer, row-major, four bytes per pixel (`width * height * 4` long).
    #[must_use]
    pub fn color(&self) -> &[u8] {
        &self.color
    }

    /// The pick buffer, row-major (`width * height` long): `facet_id + 1` per pixel, `0` for
    /// background. See [`Self::pick_at`].
    #[must_use]
    pub fn pick(&self) -> &[u32] {
        &self.pick
    }

    /// The depth buffer, row-major (`width * height` long): the view-space depth of the
    /// closest surface at each pixel, `f32::INFINITY` where unpainted.
    #[must_use]
    pub fn depth(&self) -> &[f32] {
        &self.depth
    }

    /// Consumes the rasterizer into its RGBA8 color buffer.
    #[must_use]
    pub fn into_color(self) -> Vec<u8> {
        self.color
    }

    /// Consumes the rasterizer into its pick buffer.
    #[must_use]
    pub fn into_pick(self) -> Vec<u32> {
        self.pick
    }

    /// Returns the `facet_id` painted at pixel `(x, y)`, or `None` for
    /// background/out-of-bounds.
    #[must_use]
    pub fn pick_at(&self, x: u32, y: u32) -> Option<u32> {
        let index = crate::stroke::pixel_index(self.width, self.height, x, y)?;
        self.pick.get(index)?.checked_sub(1)
    }

    /// Moves the pick buffer out (`width * height` entries, as [`Self::pick`]) without
    /// copying it; the rasterizer holds none until its next render, which allocates a
    /// cleared one. [`Self::pick`] and [`Self::pick_at`] see no facet in between.
    #[must_use]
    pub fn take_pick(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.pick)
    }

    /// Takes back a pick buffer a caller finished with ([`Self::take_pick`] moved it out), so
    /// the next render clears it in place instead of allocating a new one.
    ///
    /// Adopted only while the rasterizer holds none; otherwise `pick` comes back unchanged.
    #[must_use]
    pub fn restore_pick(&mut self, pick: Vec<u32>) -> Vec<u32> {
        if self.pick.is_empty() && pick.capacity() > 0 {
            self.pick = pick;
            return Vec::new();
        }
        pick
    }

    /// Resets every buffer to background/unpainted.
    fn clear(&mut self, background: [u8; 4]) {
        self.depth.fill(f32::INFINITY);
        // After `take_pick` the buffer is empty: this sizes it again.
        self.pick.clear();
        self.pick.resize(self.depth.len(), 0);
        let (pixels, _remainder) = self.color.as_chunks_mut::<4>();
        for pixel in pixels {
            pixel.copy_from_slice(&background);
        }
    }
}

#[cfg(test)]
mod high_contrast_tests {
    use super::*;

    /// The default style's colors and shading stay byte for byte, so image pins hold.
    #[test]
    fn default_style_values_are_unchanged() {
        let style = SolidStyle::default();
        assert_eq!(style.base_color, [200, 205, 215]);
        assert!((style.ambient - 0.25).abs() < f32::EPSILON);
        assert!((style.diffuse - 0.75).abs() < f32::EPSILON);
        assert!((style.rim_strength - 0.18).abs() < f32::EPSILON);
        assert_eq!(style.edge_color, [30, 32, 38]);
        assert_eq!(style.hatch_color, [90, 40, 40]);
        assert_eq!(style.selected_color, [59, 130, 246]);
        assert_eq!(style.hover_color, [226, 232, 240]);
        assert_eq!(style.selected_facet_color, [168, 85, 247]);
        assert_eq!(style.multi_selected_color, [56, 189, 248]);
        assert_eq!(style.provisional_color, [74, 222, 128]);
        assert_eq!(style.moved_color, [251, 146, 60]);
        assert_eq!(style.preform_tint_color, [80, 90, 140]);
        assert_eq!(style.marker_color, [240, 240, 245]);
        assert!(style.tint_preform);
        assert_eq!(style.orientation_caption_bottom_inset, None);
        assert_eq!(
            SolidStyle::viewport().orientation_caption_bottom_inset,
            Some(0)
        );
    }

    /// The high-contrast style differs, and its single-selection color is distinct from every
    /// other overlay color (cyan is the multi-selection color).
    #[test]
    fn high_contrast_differs_and_keeps_selection_distinct() {
        let default = SolidStyle::viewport();
        let high = SolidStyle::high_contrast();
        assert_ne!(high.edge_color, default.edge_color);
        assert_ne!(high.base_color, default.base_color);
        assert_ne!(high.selected_color, default.selected_color);
        assert_eq!(high.orientation_caption_bottom_inset, Some(0));
        let others = [
            high.hover_color,
            high.selected_facet_color,
            high.multi_selected_color,
            high.provisional_color,
            high.moved_color,
            high.edge_color,
        ];
        assert!(others.iter().all(|&color| color != high.selected_color));
        assert_ne!(high.selected_color, default.multi_selected_color);
    }
}
