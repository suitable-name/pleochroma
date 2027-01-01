//! A GemCAD-style 2D faceting diagram: three orthographic panels laid out side by side.
//!
//! Crown, pavilion, and profile, each with a per-pixel facet-picking buffer so the
//! diagram mode reuses the same hover/click/selection plumbing the solid
//! rasterizer already has.
//!
//! Pure Rust, no GUI toolkit types anywhere in this crate -- see [`crate::raster`]'s
//! own doc comment for why that separation matters. The desktop's
//! `gui::solid_preview::to_diagram_pixel_buffer` (`apps/pleochroma-cut`, a
//! different crate) is the only bridge into `slint::SharedPixelBuffer`.
//!
//! # Panel conventions
//!
//! The stone's main axis is world `+Y` (see `facet_map::build`'s candidate-normal
//! construction: a tier's elevation fixes `normal.y`, azimuth splits the rest
//! between `x`/`z`). Three fixed orthographic panels are drawn, none of them tied
//! to the orbit camera (a 2D faceting diagram is not a perspective view of anything):
//!
//! - **Crown**: looking straight down `-Y` from above. Visible facets are those
//!   with `normal.y` above a small edge-on threshold (see [`layout::crown_visible`]).
//! - **Pavilion**: looking straight up `+Y` from below. Visible facets have
//!   `normal.y` below the negated threshold (see [`layout::pavilion_visible`]).
//! - **Profile**: a side elevation. Rather than a single backface-culled view
//!   direction (which would show only the one facet directly facing the camera),
//!   this shows every facet that is not purely crown/pavilion-facing -- any
//!   horizontal component to its normal at all (see [`layout::profile_visible`]) --
//!   projected onto the `(world_x, world_y)` plane with `world_z` as depth (near
//!   wins). A facet edge-on to that projection (e.g. a cube's left/right faces)
//!   degenerates to a zero-area vertical line, which is exactly the silhouette
//!   edge an elevation drawing wants; a facet facing the viewer (e.g. a cube's
//!   front face) fills the panel and hides whatever is behind it. This reads as a
//!   real side elevation of the whole stone, not just its front face.
//!
//! ## Screen mapping and the index wheel's "index 0 at the top" convention
//!
//! [`StandardGemCuts::index_to_azimuth`](pleochroma::geometry::cuts::StandardGemCuts::index_to_azimuth)
//! documents `phi = 2*pi*(index + gear_index_offset) / gear_teeth`, and a
//! facet's own outward horizontal direction is `(cos(phi), sin(phi))` in
//! `(world_x, world_z)` (see `facet_map::build`'s candidate normal construction: at
//! `phi = 0` the horizontal part of the normal is pure `+X`). To put index `0` at
//! the top of the crown panel, this module maps world `+X` to screen "up" and
//! world `+Z` to screen "right": `screen_u (right) = world_z`, `screen_v (up) =
//! world_x`. Under that mapping, increasing `phi` sweeps top -> right -> bottom ->
//! left, i.e. **clockwise** (index 24 of 96 lands at 3 o'clock) -- see
//! [`layout::wheel_direction`] and [`layout::crown_project`].
//!
//! The pavilion panel is a view from the OPPOSITE side of the same horizontal
//! plane (looking up instead of down), which mirrors the horizontal screen axis
//! while keeping "up" (world `+X`) the same -- exactly like looking at a page from
//! behind. So the pavilion panel uses `screen_u = -world_z`, keeping index `0` at
//! the top but sweeping **counter-clockwise** (index 24 lands at 9 o'clock) -- see
//! [`layout::pavilion_project`]. This is not an arbitrary stylistic mirror: a tier at a
//! given index has the IDENTICAL `(world_x, world_z)` horizontal direction whether
//! it is a crown or pavilion tier (only `normal.y`'s sign differs), so mirroring
//! the pavilion's screen axis is what makes an orthographic "view from below"
//! project those same physical points correctly rather than drawing an X-ray
//! view through the stone.
//!
//! The profile panel has no index wheel (a side elevation has no azimuth to mark).
//!
//! The profile looks from world `+Z` towards `-Z`. [`try_render_diagram_end_view`] adds the
//! second side view, from world `-X` towards `+X`, as a separate function (the stone turned
//! a quarter turn about `+Y`, drawn as a profile panel). This keeps [`PanelKind`] at its
//! three variants.
//!
//! ## Line drawings
//!
//! [`render_vector_views`] draws the four sheet views (crown, profile, end, pavilion) as crisp
//! facet outlines with their labels instead of pixels, on the same layout and projection, for
//! the printed cutting-instructions template; [`view_to_svg`] writes one as an SVG.

use crate::raster::{TextStatus, text_slot::TextSlot};
use pleochroma::geometry::meet_solver::Block;

mod fill;
mod geometry;
mod label_plan;
mod labels;
mod layout;
mod legend;
mod render;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_errors;
#[cfg(test)]
mod tests_fill;
#[cfg(test)]
mod tests_labels;
#[cfg(test)]
mod tests_layout;
#[cfg(test)]
mod tests_reuse;
#[cfg(test)]
mod tests_size;
#[cfg(test)]
mod tests_text;
#[cfg(test)]
mod tests_wheel;
mod vector;

pub(crate) use layout::narrow;
pub use layout::{PanelLayout, index_azimuth, project_point, tooth_number};
#[cfg(test)]
pub(crate) use render::test_shims::{
    render_diagram, render_diagram_end_view, render_diagram_end_view_prepared,
    render_diagram_prepared, render_diagram_single_panel, render_diagram_single_panel_prepared,
};
pub use render::{
    DiagramError, render_diagram_prepared_into, render_diagram_single_panel_prepared_into,
    try_render_diagram, try_render_diagram_end_view, try_render_diagram_end_view_prepared,
    try_render_diagram_prepared, try_render_diagram_single_panel,
    try_render_diagram_single_panel_prepared,
};
pub use vector::{
    LineWeight, MIN_PRINT_PT, PrintSettings, VectorLabel, VectorLine, VectorView, VectorViewError,
    render_vector_views, view_to_svg,
};
/// Normal-component threshold below which a facet is treated as edge-on rather
/// than facing/away for a panel's visibility test -- see [`layout::crown_visible`],
/// [`layout::pavilion_visible`], [`layout::profile_visible`].
const NORMAL_EPS: f32 = 1e-3;

/// Screen-space period, in pixels, of the diagonal hatch stripes over a flagged
/// (critical-angle-risk) facet -- the raster's [`crate::raster::HATCH_PERIOD`].
const HATCH_PERIOD: i32 = crate::raster::HATCH_PERIOD.cast_signed();

/// Minimum projected span (either axis, in pixels) for a facet to hold its label
/// directly, drawn by [`labels::draw_panel_labels`]. Set low so most facets of an 8-fold
/// design keep an on-facet label in a ~700 px viewport. Smaller facets get a leader line
/// instead, down to [`LEADER_LINE_MIN_SPAN`].
const MIN_LABEL_SPAN: f32 = 10.0;

/// Below this on-screen span (in either axis) a facet is too small even to anchor
/// a leader line legibly -- a near-zero-area sliver -- so [`labels::draw_panel_labels`]
/// drops its label entirely. Facets between this and [`MIN_LABEL_SPAN`] get a
/// leader line rather than nothing.
const LEADER_LINE_MIN_SPAN: f32 = 2.5;

/// Leader-line length in pixels, radiating from a too-small facet's centroid away
/// from the panel center, with the label drawn at its far end.
const LEADER_LINE_LENGTH: f32 = 22.0;

/// Which of the three fixed panels a pixel (or a facet) belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Crown,
    Pavilion,
    Profile,
}

impl PanelKind {
    const fn tag(self) -> u8 {
        match self {
            Self::Crown => 1,
            Self::Pavilion => 2,
            Self::Profile => 3,
        }
    }

    const fn has_index_wheel(self) -> bool {
        matches!(self, Self::Crown | Self::Pavilion)
    }

    const fn caption(self) -> &'static str {
        match self {
            Self::Crown => "CROWN",
            Self::Pavilion => "PAVILION",
            Self::Profile => "PROFILE",
        }
    }

    /// Whether a facet with outward unit `normal` is drawn on this panel -- the same
    /// predicate the renderer fills with ([`layout::crown_visible`],
    /// [`layout::pavilion_visible`], [`layout::profile_visible`]).
    ///
    /// A facet can be visible on the profile panel as well as on a crown or pavilion
    /// panel. A concave tool piece has one more test the renderer applies (its
    /// block), which a flat facet's normal does not need.
    #[must_use]
    pub fn shows(self, normal: glam::Vec3) -> bool {
        match self {
            Self::Crown => layout::crown_visible(normal),
            Self::Pavilion => layout::pavilion_visible(normal),
            Self::Profile => layout::profile_visible(normal),
        }
    }
}

/// Where every panel of one diagram frame sits in the frame's pixel space, plus the
/// index wheel the crown and pavilion panels draw.
///
/// Carried out of [`try_render_diagram`] / [`try_render_diagram_single_panel`] on
/// [`DiagramFrame::layout`], and from there through the preview frame, so an app can
/// hit-test the panels and place drag handles on the pixels that were drawn. The
/// diagram refits its scale on every replan, so a caller that starts a drag must
/// freeze the numbers it needs at press time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiagramLayout {
    /// The drawn panels: three in the ordinary layout (crown, pavilion, profile), one
    /// in the enlarged-panel layout. Empty for a zero-sized frame.
    pub panels: Vec<PanelLayout>,
    /// `true` when one panel fills the whole frame ([`try_render_diagram_single_panel`]).
    pub enlarged: bool,
    /// The index wheel's tooth count the frame was drawn with; `0` only in the default
    /// layout of a zero-sized frame, which draws no wheel.
    pub gear_teeth: u32,
    /// The index wheel's offset in teeth, exactly as the schedule stores it (see
    /// [`pleochroma_cut_core::design::ScheduleMeta::gear_index_offset`]); a facet's azimuth is
    /// `2 pi (index + offset) / teeth`.
    pub gear_index_offset: f64,
}

impl DiagramLayout {
    /// The layout of `kind`'s panel, `None` when this frame did not draw it (an
    /// enlarged frame draws one panel only).
    #[must_use]
    pub fn panel(&self, kind: PanelKind) -> Option<&PanelLayout> {
        self.panels.iter().find(|panel| panel.kind == kind)
    }

    /// The panel whose clip rectangle contains pixel `(x, y)`, `None` outside every
    /// panel. The clip rectangles tile the frame without overlap, so the answer is unique.
    #[must_use]
    pub fn panel_at(&self, x: f32, y: f32) -> Option<&PanelLayout> {
        self.panels.iter().find(|panel| {
            let (left, top, right, bottom) = panel.clip;
            x >= left as f32 && x < (right + 1) as f32 && y >= top as f32 && y < (bottom + 1) as f32
        })
    }
}

/// What [`try_render_diagram`] needs beyond the mesh: the frame size and the index
/// wheel's tooth count and index offset.
///
/// Mirrors `pleochroma_cut_core::design::tier::ScheduleMeta::gear_teeth_abs`/
/// `gear_index_offset`, kept as plain primitives here so this module stays
/// independent of `pleochroma-cut-core`, matching `mesh_cache`'s own boundary.
#[derive(Debug, Clone, Copy)]
pub struct DiagramConfig {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Number of teeth on the index wheel.
    pub gear_teeth: u32,
    /// Offset in teeth of the index wheel, as stored (see
    /// [`DiagramLayout::gear_index_offset`]).
    pub gear_index_offset: f64,
    /// The schedule's own rotational symmetry order (`ScheduleMeta::
    /// symmetry_order`) -- the symmetry-line overlay draws this many evenly
    /// spaced radial guides on the crown/pavilion panels. `1` (or `0`, treated
    /// the same) draws none: a design with no rotational symmetry has no sector
    /// lines to show.
    pub symmetry_order: u32,
    /// The schedule's own mirror flag (`ScheduleMeta::mirror`) -- when set, the
    /// overlay also draws the mirror axis (through the tick of index 0, which is the
    /// "up" direction on every panel when the index offset is 0) in its own
    /// distinct color.
    pub mirror: bool,
}

/// Everything [`try_render_diagram`] needs beyond the mesh/config to style and label
/// the diagram.
///
/// Mirrors `raster::SolidStyle`'s flagged/selected overlay contract
/// (indexed by `facet_id`, a facet past the end of a vector is unset) so
/// `preview_state` can build both from the very same
/// `facet_map::FacetMap::overlay_flags` call.
#[derive(Debug, Clone)]
pub struct DiagramStyle {
    /// Fill color of an unhighlighted facet (RGB).
    pub base_color: [u8; 3],
    /// Color of facet edges (RGB).
    pub edge_color: [u8; 3],
    /// Color of the hatch pattern overlay (RGB).
    pub hatch_color: [u8; 3],
    /// Matches `raster::SolidStyle::selected_color` / `ui/theme.slint`'s `primary`
    /// -- see that field's doc comment.
    pub selected_color: [u8; 3],
    /// Matches `raster::SolidStyle::hover_color` -- see that field's doc comment.
    pub hover_color: [u8; 3],
    /// Matches `raster::SolidStyle::selected_facet_color` -- see that field's doc
    /// comment.
    pub selected_facet_color: [u8; 3],
    /// Matches `raster::SolidStyle::multi_selected_color` -- see that field's doc
    /// comment.
    pub multi_selected_color: [u8; 3],
    /// Matches `raster::SolidStyle::moved_color` -- the outline of every facet in
    /// [`Self::moved`].
    pub moved_color: [u8; 3],
    /// Background clear color (RGBA8).
    pub background: [u8; 4],
    /// Per-facet flag, indexed by facet id: facet is flagged by the critical-angle overlay.
    pub flagged: Vec<bool>,
    /// Per-facet flag, indexed by facet id: facet belongs to a selected tier.
    pub selected: Vec<bool>,
    /// Facet id -> short on-diagram label (`facet_map::FacetMap::facet_label`,
    /// typically the tier name); empty string suppresses the label.
    pub facet_labels: Vec<String>,
    /// Matches `raster::SolidStyle::hovered` -- see that field's doc comment.
    pub hovered: Option<u32>,
    /// Matches `raster::SolidStyle::selected_facet` -- see that field's doc comment.
    pub selected_facet: Option<u32>,
    /// Matches `raster::SolidStyle::multi_selected` -- see that field's doc comment.
    pub multi_selected: Vec<u32>,
    /// Matches `raster::SolidStyle::moved` -- every facet id of a tier whose mast
    /// moved during the drag in progress. Outlined in [`Self::moved_color`] below
    /// every selection color, so a selected facet keeps its own outline on a shared
    /// edge.
    pub moved: Vec<u32>,
    /// Matches `raster::SolidStyle::provisional` -- every facet id of the provisional
    /// (uncommitted) slice tier, outlined in [`Self::provisional_color`] over every other
    /// outline.
    pub provisional: Vec<u32>,
    /// Outline color of the facets in [`Self::provisional`].
    pub provisional_color: [u8; 3],
    /// Facet id -> index-wheel position (`facet_map::FacetMap::index_on_gear`, exact, so a
    /// fractional index points between two teeth), for the radial-line pass: whenever a facet
    /// on a crown/pavilion panel is selected/hovered/multi-selected, a line is drawn from the
    /// panel centre through this position, over the stone, linking the facet on screen to its
    /// own position on the index wheel. `None` (a facet without an index) and unset (default
    /// empty) entries simply draw no radial.
    pub facet_index_on_gear: Vec<Option<f64>>,
    /// Facet-id pairs to mark with a meet-point dot on the crown/pavilion panels:
    /// `facet_map::FacetMap::meeting_facet_pairs`' output. Resolved to actual
    /// world-space points by [`fill::meet_marker_points`] against the SAME mesh
    /// `render_diagram` is already drawing, since `facet_meets` only names
    /// tiers, not geometry -- see that function's own doc comment.
    pub meet_marker_pairs: Vec<(u32, u32)>,
    /// Marker color for a resolved meet point -- deliberately distinct from
    /// every edge/selection color so it reads as its own kind of annotation
    /// rather than another highlight.
    pub meet_marker_color: [u8; 3],
    /// Radial-guide color for `DiagramConfig::symmetry_order`'s sector lines --
    /// muted, since these are a background reference, not a highlight.
    pub symmetry_line_color: [u8; 3],
    /// Axis color for `DiagramConfig::mirror`'s mirror line -- distinct from
    /// `symmetry_line_color` so a mirrored design's own axis still stands out
    /// among the ordinary sector guides.
    pub mirror_line_color: [u8; 3],
    /// Index-wheel ticks, tooth numbers and the panel captions, drawn on the dark
    /// `background`: a light, muted color, since the dark `edge_color` would vanish there.
    pub wheel_color: [u8; 3],
    /// Facet id -> the block of a concave tool facet's tier (`Some` only for tool
    /// facets, whose ids lie above the plane count; flat facets and out-of-range ids
    /// are `None`). A tool piece is drawn only on the panel of its own block, because a
    /// normal-sign test alone is not a visibility test on a non-convex stone: the
    /// undercut wall of a groove cut into a steep pavilion facet has an upward
    /// normal that the crown panel's predicate would accept.
    pub tool_facet_block: Vec<Option<Block>>,
    /// The display scale factor of the picture: every text is drawn at its size in the table
    /// ([`crate::text::TextRole::logical_size`]) times this factor, never with capitals under
    /// [`crate::text::MIN_CAP_HEIGHT_PX`] pixels high. The label-room thresholds, the leader
    /// line and the caption row grow with it. `1.0` (the default) is a display that has one
    /// device pixel per logical pixel; a value that is not a positive number counts as `1.0`.
    pub display_scale: f32,
}

impl Default for DiagramStyle {
    fn default() -> Self {
        Self {
            base_color: [200, 205, 215],
            edge_color: [30, 32, 38],
            hatch_color: [90, 40, 40],
            selected_color: [59, 130, 246],
            hover_color: [226, 232, 240],
            selected_facet_color: [168, 85, 247],
            multi_selected_color: [56, 189, 248],
            moved_color: [251, 146, 60],
            background: [12, 14, 20, 255],
            flagged: Vec::new(),
            selected: Vec::new(),
            facet_labels: Vec::new(),
            hovered: None,
            selected_facet: None,
            multi_selected: Vec::new(),
            moved: Vec::new(),
            provisional: Vec::new(),
            provisional_color: [74, 222, 128],
            facet_index_on_gear: Vec::new(),
            meet_marker_pairs: Vec::new(),
            meet_marker_color: [250, 250, 250],
            symmetry_line_color: [70, 74, 84],
            mirror_line_color: [45, 212, 191],
            wheel_color: [128, 136, 152],
            tool_facet_block: Vec::new(),
            display_scale: 1.0,
        }
    }
}

/// The three pick buffers of a [`DiagramFrame`], see [`DiagramFrame::into_pick_buffers`].
#[derive(Debug, Clone, Default)]
pub struct DiagramPicks {
    /// `facet_id + 1` per pixel.
    pub facet: crate::pick::PickBuffer,
    /// `tooth + 1` per pixel within an index-wheel tick's hit region.
    pub tooth: crate::pick::PickBuffer,
    /// The panel index plus one per pixel (`1` Crown, `2` Pavilion, `3` Profile).
    pub panel: crate::pick::PickBuffer,
}

/// A finished three-panel 2D faceting diagram: an RGBA8 pixel buffer plus a
/// per-pixel facet-picking buffer.
///
/// Exactly like [`super::raster::SolidRasterizer`] but orthographic and split
/// across three fixed panels instead of one perspective camera view.
#[derive(Debug, Clone)]
pub struct DiagramFrame {
    width: u32,
    height: u32,
    /// Packed RGBA8 pixel data, row-major.
    color: Vec<u8>,
    /// `facet_id + 1` per pixel, `0` meaning background/unpainted -- see
    /// [`Self::pick_at`]. [`Self::into_pick_buffers`] lifts it into the app's `PickBuffer`s.
    pick: Vec<u32>,
    /// `tooth + 1` per pixel within an index-wheel tick's hit region, `0`
    /// elsewhere -- see [`Self::tooth_at`]. A wheel tick is 1px wide, an
    /// unusably small click/hover target, so [`legend::draw_index_wheel`] tags a small
    /// box around each tick's midpoint (and around each tooth number) here rather than
    /// relying on the 1px stroke itself; a pixel belongs to its nearest tick.
    ///
    /// Its `+1`/`0` encoding is bit-for-bit the convention `PickBuffer::facet_at`
    /// reads, so [`Self::into_pick_buffers`] threads it through as one.
    tooth: Vec<u32>,
    /// Where each drawn panel sits in this frame's pixels -- see [`DiagramLayout`].
    pub layout: DiagramLayout,
    /// View-space depth of the closest fill written to each pixel so far, within
    /// that pixel's own panel (panels never share a clip rect, so cross-panel
    /// depth comparisons never happen even though the depth CONVENTION differs
    /// per panel) -- `f32::INFINITY` where unpainted, mirroring
    /// `raster::SolidRasterizer::depth`.
    depth: Vec<f32>,
    /// The shaper of the frame's texts and its caches, kept with the frame so that a frame
    /// drawn into again (a recycled one) shapes nothing that did not change. Empty until the
    /// first draw (and in a copy of the frame); a draw takes the typesetter out while it works
    /// and puts it back.
    text: TextSlot,
    /// The working vectors of a draw, kept with the frame like `text`, so that a frame drawn
    /// into again allocates none of them once they have grown.
    buffers: render::PanelBuffers,
    /// The size the last [`Self::reset`] refused, `None` when it took it: a frame returned by
    /// value for an oversize request is the empty `0 x 0` one, and this says so (see
    /// [`Self::size_refused`]).
    refused: Option<crate::raster::FrameSizeError>,
}

impl Default for DiagramFrame {
    /// An empty `0 x 0` frame: what a pipeline draws into when no frame was handed back.
    fn default() -> Self {
        Self::blank(0, 0, [0; 4])
    }
}

impl DiagramFrame {
    /// A frame of `background`. A size over [`crate::raster::MAX_FRAME_PIXELS`] gives an empty
    /// `0 x 0` frame instead of an allocation of gigabytes.
    fn blank(width: u32, height: u32, background: [u8; 4]) -> Self {
        let mut frame = Self {
            width: 0,
            height: 0,
            color: Vec::new(),
            pick: Vec::new(),
            tooth: Vec::new(),
            layout: DiagramLayout::default(),
            depth: Vec::new(),
            text: TextSlot::default(),
            buffers: render::PanelBuffers::default(),
            refused: None,
        };
        // An oversize request is the empty frame, and the frame itself says so
        // ([`Self::size_refused`]): the entry points that return a frame by value have no
        // other way to report it, the `_into` ones return the error as well.
        frame.reset(width, height, background).unwrap_or_default();
        frame
    }

    /// The size this frame refused, when its last draw was asked for one over
    /// [`crate::raster::MAX_FRAME_PIXELS`] pixels: the frame is then the empty `0 x 0` one and
    /// nothing was drawn. `None` for a frame of the size asked for. A caller that returns a
    /// picture to a person checks it and says why there is none.
    #[must_use]
    pub const fn size_refused(&self) -> Option<crate::raster::FrameSizeError> {
        self.refused
    }

    /// Clears the frame to `background` at `width x height`, keeping the buffers it already
    /// has. A frame reset this way holds exactly what a new blank one does, whatever it held
    /// and whatever size it was before.
    ///
    /// # Errors
    ///
    /// [`crate::raster::FrameSizeError`] for a size over [`crate::raster::MAX_FRAME_PIXELS`]
    /// pixels; the frame is then an empty `0 x 0` one instead of an allocation of gigabytes.
    pub fn reset(
        &mut self,
        width: u32,
        height: u32,
        background: [u8; 4],
    ) -> Result<(), crate::raster::FrameSizeError> {
        let outcome = crate::raster::frame_pixel_count(width, height).map(|_| ());
        let (width, height) = if outcome.is_ok() {
            (width, height)
        } else {
            (0, 0)
        };
        let n = (width as usize) * (height as usize);
        self.width = width;
        self.height = height;
        self.color.clear();
        self.color.resize(n * 4, 0);
        let (pixels, _remainder) = self.color.as_chunks_mut::<4>();
        for px in pixels {
            px.copy_from_slice(&background);
        }
        self.pick.clear();
        self.pick.resize(n, 0);
        self.tooth.clear();
        self.tooth.resize(n, 0);
        self.depth.clear();
        self.depth.resize(n, f32::INFINITY);
        self.layout = DiagramLayout::default();
        self.refused = outcome.err();
        outcome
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

    /// The packed RGBA8 pixel data, row-major (`width * height * 4` bytes).
    #[must_use]
    pub fn color(&self) -> &[u8] {
        &self.color
    }

    /// Consumes the frame into its packed RGBA8 pixel data.
    #[must_use]
    pub fn into_color(self) -> Vec<u8> {
        self.color
    }

    /// Moves the pixel data out and leaves the frame without any (`color()` is empty), for a
    /// caller that keeps the pixels elsewhere and the pick data here. The pick lookups are
    /// unaffected.
    #[must_use]
    pub fn take_color(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.color)
    }

    /// The facet pick data: `facet_id + 1` per pixel, `0` for background (see
    /// [`Self::pick_at`]), row-major, `width * height` long.
    #[must_use]
    pub fn pick(&self) -> &[u32] {
        &self.pick
    }

    /// The index-wheel tooth pick data: `tooth + 1` per pixel within a tick's hit region, `0`
    /// elsewhere (see [`Self::tooth_at`]), row-major, `width * height` long.
    #[must_use]
    pub fn tooth(&self) -> &[u32] {
        &self.tooth
    }

    /// Consumes the frame into the three pick buffers an app keeps for hover and click: the
    /// facet pick, the index-wheel tooth pick and the panel pick, all `width x height` and in
    /// the same `+1`/`0` encoding `PickBuffer::facet_at` reads (a panel lookup yields the
    /// panel index `0`/`1`/`2` that `enlarged_panel` uses).
    ///
    /// # Errors
    ///
    /// [`crate::pick::PickBufferError`] when one of the frame's buffers does not hold exactly
    /// `width * height` entries; no frame this module draws has such a buffer, so the error
    /// names a broken frame instead of handing the app an empty pick buffer.
    pub fn into_pick_buffers(self) -> Result<DiagramPicks, crate::pick::PickBufferError> {
        let panel = self.panel_tags();
        let (width, height) = (self.width, self.height);
        let make = |pick: Vec<u32>| crate::pick::PickBuffer::new(width, height, pick);
        Ok(DiagramPicks {
            panel: make(panel)?,
            tooth: make(self.tooth)?,
            facet: make(self.pick)?,
        })
    }

    /// Same contract as [`super::raster::SolidRasterizer::pick_at`].
    #[must_use]
    pub fn pick_at(&self, x: u32, y: u32) -> Option<u32> {
        let index = crate::stroke::pixel_index(self.width, self.height, x, y)?;
        self.pick.get(index)?.checked_sub(1)
    }

    /// Which panel (crown/pavilion/profile) the pixel `(x, y)` lies in, or `None` outside
    /// the frame. The whole column answers, background included
    /// ([`DiagramLayout::panel_at`]), not only the pixels a facet painted.
    #[must_use]
    pub fn panel_at(&self, x: u32, y: u32) -> Option<PanelKind> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.layout
            .panel_at(x as f32, y as f32)
            .map(|panel| panel.kind)
    }

    /// The whole panel buffer behind [`Self::panel_at`], widened to `u32` so a caller
    /// can wrap it in the same `+1`/`0` pick-buffer type it already keeps for
    /// [`Self::pick`]: `0` for a pixel outside every panel, otherwise the panel's
    /// index plus one (`1` Crown, `2` Pavilion, `3` Profile), so a
    /// `PickBuffer::facet_at` lookup yields the panel index `0`/`1`/`2` that
    /// `enlarged_panel` uses.
    #[must_use]
    pub fn panel_tags(&self) -> Vec<u32> {
        let mut tags = Vec::new();
        self.panel_tags_into(&mut tags);
        tags
    }

    /// [`Self::panel_tags`] into a caller-kept buffer (cleared and resized first), so a
    /// caller that asks every frame allocates once.
    pub fn panel_tags_into(&self, tags: &mut Vec<u32>) {
        tags.clear();
        // The frame's own size, not the pick buffer's length: `idx` indexes by
        // width and height, and a broken frame must reach the typed refusal of
        // `into_pick_buffers`, not an index panic here.
        tags.resize((self.width * self.height) as usize, 0);
        for panel in &self.layout.panels {
            let (left, top, right, bottom) = panel.clip;
            let tag = u32::from(panel.kind.tag());
            for y in top.max(0)..=bottom.min(self.height.cast_signed() - 1) {
                for x in left.max(0)..=right.min(self.width.cast_signed() - 1) {
                    if let Some(idx) = self.idx(x, y) {
                        tags[idx] = tag;
                    }
                }
            }
        }
    }

    /// The index-wheel tooth whose hit region covers pixel `(x, y)`, or `None`
    /// well outside every tick (see [`Self::tooth`]'s own doc comment for the hit
    /// region's size). Exposed so a caller (`gui::solid_preview::
    /// diagram_wiring`) can turn a hover/click over the wheel into "which tooth",
    /// exactly like [`Self::pick_at`] already does for a facet.
    #[must_use]
    pub fn tooth_at(&self, x: u32, y: u32) -> Option<u32> {
        let index = crate::stroke::pixel_index(self.width, self.height, x, y)?;
        self.tooth.get(index)?.checked_sub(1)
    }

    /// How much shaping and rasterizing the frame's text renderer has done in all the draws
    /// into this frame so far. A draw that changes no text leaves both counters where they
    /// were.
    #[must_use]
    pub fn text_stats(&self) -> pleochroma_text::CacheStats {
        self.text.stats()
    }

    /// Sets where the fonts of the draws into this frame come from.
    pub const fn set_font_source(&mut self, source: crate::raster::FontSource) {
        self.text.set_source(source);
    }

    /// What the texts of the last draw into this frame came to: whether the fonts opened (a
    /// frame whose fonts did not open is the empty background, and says why here), and how
    /// many glyphs were left out for being too large to rasterize.
    #[must_use]
    pub fn text_status(&self) -> TextStatus {
        self.text.status()
    }

    const fn idx(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x.cast_unsigned() >= self.width || y.cast_unsigned() >= self.height {
            return None;
        }
        Some((y.cast_unsigned() * self.width + x.cast_unsigned()) as usize)
    }
}
