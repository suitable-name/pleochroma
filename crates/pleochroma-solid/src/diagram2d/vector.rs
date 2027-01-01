//! The four printed sheet views as line drawings: crisp black facet outlines with their tier
//! labels, for the cutting-instructions template of the HTML and PDF sheets.
//!
//! Each view uses the layout of its raster twin ([`super::try_render_diagram_single_panel`] and
//! [`super::try_render_diagram_end_view`]): the same [`super::layout::compute_single_panel_layout`],
//! projected with [`super::layout::project_point`]. A vector view of `width` x `height` drawing units lines up with
//! the raster frame of `width` x `height` pixels: same centre, scale and index-wheel ring.
//!
//! # Hidden lines
//!
//! The views are orthographic and a faceted stone is convex, so a facet is drawn exactly when its
//! normal points toward the viewer (`+Y` for the crown, `-Y` for the pavilion, `+Z` for the
//! profile and `-X` for the end view, which is the stone turned a quarter turn). An edge
//! two drawn facets share is an [`LineWeight::Edge`]. An edge of only one drawn facet
//! borders a facet turned away, so it is on the silhouette and drawn as
//! [`LineWeight::Outline`]. Corners are matched in the
//! drawing's own coordinates within a small tolerance, so the two copies of a shared edge are
//! found even when their end points differ in the last bits; an edge that one piece repeats
//! (a sliver) counts once.
//!
//! A concave design keeps the raster's rules for its tool pieces: a crown or pavilion piece is
//! drawn only on the view of its own block, and a seam between two pieces of one curved facet is
//! not drawn, unless only one of the two pieces is drawn: then the seam is drawn at edge weight.
//! A non-convex stone can still show an edge that a facet in front of it would hide; the
//! raster's depth test has no line-drawing twin here.
//!
//! # Text on paper
//!
//! The sizes of every text are defined in points on paper. The view is told the scale of its
//! placement ([`PrintSettings::points_per_unit`]) and sets no text below [`MIN_PRINT_PT`]: a
//! label that does not fit its facet at that size becomes a leader label, never a smaller one.
//! The tiers that find no place in any view are listed in [`VectorView::unlabelled`].
//!
//! Every text is measured by shaping it with `pleochroma-text`, the font the sheet draws it with:
//! a label's box is as wide as the shaped run and as tall as its ink, and each [`VectorLabel`]
//! carries its string, weight, advance and baseline, so the sheet draws exactly what was
//! measured. One measurer serves all four views of a call.
//!
//! # Labels
//!
//! The crown and pavilion views label every drawn facet ([`DiagramStyle::facet_labels`]): the
//! label marks the position of each facet on the wheel. The profile and end views label a tier
//! once, on its facet with the largest visible area in the view, and give no label to a facet
//! that is a hairline there (its screen box is narrower than one edge stroke); a tier that has
//! only hairlines in a side view is labelled in another view. Tiers are told apart by the ids in
//! [`PrintSettings::facet_tiers`], not by their label text.
//!
//! The label sits at the centroid of the facet's largest drawn piece when its box fits inside
//! that piece, first at the full size, then (crown and pavilion only) smaller (a corner repeated
//! where an edge is seen end-on does not count against the fit; a piece whose corners collapse
//! into fewer than three holds no label). A facet too small to hold it gets a leader label
//! instead: the smaller label outside the stone, joined by a thin [`LineWeight::Leader`] line to
//! a point inside the facet.
//!
//! - **Where.** On the crown and pavilion views a leader label goes into the free band between
//!   the stone's silhouette and the index wheel's ticks, outward from the view's centre through
//!   the facet, or a few degrees to either side of that. On the profile and end views, and where
//!   the band has no room, it goes to the free spot nearest the facet around the stone. The
//!   directions within a quarter turn of the outward one are tried first; on a side view
//!   "outward" is straight up or down from the girdle, on the facet's own side.
//! - **Clear.** A leader label overlaps no other label, tooth number or the caption, stays inside
//!   the view and keeps clear of the stone and the ticks. Its leader crosses no text and no other
//!   leader, runs through no label and passes no other leader's start.
//! - **Every tier.** The facets that carry one tier are served outermost first. A tier without a
//!   label inside any of its facets gets one leader label before any other facet gets one, with
//!   the rules above relaxed one at a time until it has one: its leader may cross other leaders,
//!   then the label may sit on the ticks, then on the stone, then the leader may pass another
//!   leader's start, then an earlier leader may run through the label, then the leader may cross
//!   text (the label still lies inside the view and overlaps no text). Only then do the
//!   remaining facets get a leader label, each where a clear spot is still free; a facet that
//!   finds none ends the extra labels of its tier, not those of the other tiers. When space runs
//!   out, a tier that already has a label loses its extra labels; a tier with none that finds no
//!   place at any level is reported, never printed smaller or on top of other text.
//!
//! The placement is deterministic: the facets are taken in a fixed order and the tiers in the
//! order of their outermost facet, and no hash-map order decides anything.
//!
//! The crown and pavilion views keep the index wheel: one [`LineWeight::Tick`] per tooth and the
//! tooth numbers at every long tick, tooth 0 written as the gear's tooth count, as the template's
//! index lists write it.

mod grid;
mod leaders;
mod pieces;
mod shapes;
mod sizes;

#[cfg(test)]
use self::leaders::LeaderLabel;
pub use self::sizes::MIN_PRINT_PT;
use self::{
    leaders::{Request, place_leader_labels},
    pieces::{
        Piece, TierKey, facing_pieces, label_spots, one_per_tier, push_facet_lines,
        push_inside_labels,
    },
    sizes::{Measurer, TextSizes},
};
use super::{
    DiagramConfig, DiagramStyle, PanelKind,
    layout::{
        LARGE_FRAME_MIN_HEIGHT, LONG_TICK_OUTER, NUMBER_RADIUS, PanelLayout, TICK_INNER,
        compute_turned_single_panel_layout, index_azimuth, tooth_number, wheel_direction,
    },
    legend::{is_major_tick, tick_stride},
    render::Turn,
};
use crate::{diagram2d::geometry::TextBox, text::TextMetrics};
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_text::{FAMILY, Weight};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
};

/// How far a facet's screen box must reach, in edge strokes, to be more than a hairline in a
/// side view: a facet whose shorter box side is below this gets no label and no leader start.
const HAIRLINE_EDGE_STROKES: f32 = 1.0;
/// Two projected corners closer than this fraction of the view's longer side are one corner.
const CORNER_TOLERANCE: f32 = 1e-4;

/// One of the four sheet views as a line drawing, in drawing units (`y` grows downward, as on a
/// page or in SVG).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorView {
    /// The drawing's width, in drawing units (the raster twin's pixels).
    pub width: f32,
    /// The drawing's height, in drawing units.
    pub height: f32,
    /// How many points on paper one drawing unit is where the view is placed
    /// ([`PrintSettings::points_per_unit`]).
    pub points_per_unit: f32,
    /// `CROWN`, `PROFILE`, `END` or `PAVILION`.
    pub caption: String,
    /// The caption as a measured text: centred under the drawing in a view at least
    /// [`LARGE_FRAME_MIN_HEIGHT`] tall (the band the layout keeps free there), else centred in
    /// the band above it, as the raster twin places its caption.
    pub caption_label: VectorLabel,
    /// Every line, in a deterministic order: facet edges first, then the index wheel's ticks,
    /// then the leader lines in facet order.
    pub lines: Vec<VectorLine>,
    /// Every text but the caption, each centred on its point: the facet labels inside their
    /// facets, then the tooth numbers, then the leader labels in facet order.
    pub labels: Vec<VectorLabel>,
    /// The label text of every tier that has a facet in this view but is labelled in none of the
    /// four views, in tier order. Empty when every tier is labelled somewhere.
    pub unlabelled: Vec<String>,
}

/// One straight line of a [`VectorView`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorLine {
    /// Start point, in drawing units.
    pub from: (f32, f32),
    /// End point, in drawing units.
    pub to: (f32, f32),
    /// How heavy the line is drawn ([`VectorView::stroke_width`]).
    pub weight: LineWeight,
}

/// How heavy a [`VectorLine`] is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineWeight {
    /// The stone's silhouette: an edge between a drawn facet and one turned away.
    Outline,
    /// An edge between two drawn facets.
    Edge,
    /// An index-wheel tick.
    Tick,
    /// A leader line from a small facet to its label outside the stone.
    ///
    /// The thinnest line, so it never reads as a facet edge.
    Leader,
}

/// A piece of text of a [`VectorView`], centred on `(x, y)`, with the measures of its shaped run.
///
/// The sheet draws exactly what was measured: `text` in the `pleochroma-text` face of `weight`
/// ([`pleochroma_text::FAMILY`]) at `size`, the pen starting `advance / 2` left of `x` on the
/// baseline `baseline_drop` below `y`. The box of `box_width` x `box_height` centred on
/// `(x, y)` holds the ink of the text; it is what the facet fit and the label placement use.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorLabel {
    /// The text (a tier code, a tooth number, a caption).
    pub text: String,
    /// The weight of the family the text is set in.
    pub weight: Weight,
    /// Horizontal centre, in drawing units.
    pub x: f32,
    /// Vertical centre, in drawing units (`y` down).
    pub y: f32,
    /// Font size (the em), in drawing units.
    pub size: f32,
    /// The width of the shaped run, in drawing units: where the text ends relative to its pen
    /// start, kerning included.
    pub advance: f32,
    /// How far below `y` the baseline sits, in drawing units: half the font's cap height, so
    /// capitals and digits are centred on the label's point.
    pub baseline_drop: f32,
    /// The width of the label's box, in drawing units: at least `advance`.
    pub box_width: f32,
    /// The height of the label's box, in drawing units.
    pub box_height: f32,
}

impl VectorView {
    /// The stroke width of `weight` in drawing units: a fixed fraction of the view's shorter
    /// side, so a view scaled into a page cell keeps its proportions.
    #[must_use]
    pub fn stroke_width(&self, weight: LineWeight) -> f32 {
        let base = self.width.min(self.height);
        match weight {
            LineWeight::Outline => base * 0.0055,
            LineWeight::Edge => base * 0.0028,
            LineWeight::Tick => base * 0.0022,
            LineWeight::Leader => base * 0.0018,
        }
    }

    /// The size of `label` on paper, in points.
    #[must_use]
    pub fn size_pt(&self, label: &VectorLabel) -> f32 {
        label.size * self.points_per_unit
    }
}

/// Why [`render_vector_views`] drew nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorViewError {
    /// The frame has no area, or the mesh no facet.
    NothingToDraw,
    /// The scale of the placement is not a positive, finite number of points per unit.
    BadScale,
    /// A coordinate of the drawing is not finite (a corner of the mesh is NaN or infinite).
    NotFinite,
    /// The font that measures the text could not be opened (the compiled-in files are checked by
    /// the tests of `pleochroma-text`, so this is not expected).
    Text,
}

impl fmt::Display for VectorViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NothingToDraw => "the frame has no area or the mesh no facet",
            Self::BadScale => "the scale of the placement is not a positive finite number",
            Self::NotFinite => "a coordinate of the drawing is not finite",
            Self::Text => "the font that measures the text could not be opened",
        })
    }
}

impl std::error::Error for VectorViewError {}

/// What the printed views need to know about their placement and their tiers.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintSettings {
    /// How many points on paper one drawing unit is where the views are placed. Every text is set
    /// in points and never below [`MIN_PRINT_PT`].
    pub points_per_unit: f32,
    /// The tier of each facet, indexed by facet id. A facet it does not name stands for its own
    /// label text.
    pub facet_tiers: Vec<Option<usize>>,
}

impl PrintSettings {
    /// Settings for views placed at `points_per_unit`, without tier ids.
    #[must_use]
    pub const fn new(points_per_unit: f32) -> Self {
        Self {
            points_per_unit,
            facet_tiers: Vec::new(),
        }
    }
}

/// The four sheet views of `mesh` as line drawings, in the template's grid order.
///
/// The order is the crown (seen from world `+Y`), the profile (from `+Z`), the end view
/// (from `-X`, the stone turned a quarter turn) and the pavilion (from `-Y`).
///
/// Each view is `config.width` x `config.height` drawing units and is laid out as its raster
/// twin of that many pixels. `style` supplies the facet labels and the concave tool blocks
/// (`facet_labels`, `tool_facet_block`); every other field of it is ignored: its colors (the
/// `*_color` fields and `background`, since a line drawing is black on white), its overlay
/// fields (`flagged`, `selected`, `hovered`, `selected_facet`, `multi_selected`,
/// `moved`, `provisional`, `facet_index_on_gear`, `meet_marker_pairs`) and its
/// `display_scale`: the printed text size comes from `print`. `config` supplies the size and the
/// index wheel's teeth and offset; its `symmetry_order` and `mirror` draw no guides here.
/// `print` supplies the scale of the placement and the tier of every facet.
///
/// # Errors
///
/// [`VectorViewError::NothingToDraw`] for a zero-sized `config` or a mesh with no facets,
/// [`VectorViewError::BadScale`] for a scale that is not positive and finite, and
/// [`VectorViewError::NotFinite`] when a coordinate of the drawing is not finite, and
/// [`VectorViewError::Text`] when the font that measures the text cannot be opened.
pub fn render_vector_views(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    print: &PrintSettings,
) -> Result<[VectorView; 4], VectorViewError> {
    if config.width == 0 || config.height == 0 || mesh.rings.is_empty() {
        return Err(VectorViewError::NothingToDraw);
    }
    if !(print.points_per_unit.is_finite() && print.points_per_unit > 0.0) {
        return Err(VectorViewError::BadScale);
    }
    let inputs = Inputs::new(config, style, print)?;
    let drawn = [
        draw_view(mesh, &inputs, PanelKind::Crown, "CROWN")?,
        draw_view(mesh, &inputs, PanelKind::Profile, "PROFILE")?,
        draw_seen(mesh, &inputs, PanelKind::Profile, Turn::Quarter, "END")?,
        draw_view(mesh, &inputs, PanelKind::Pavilion, "PAVILION")?,
    ];
    Ok(finish_views(drawn))
}

/// The views of `drawn`, each with the tiers that are visible in it and labelled in none of the
/// four.
fn finish_views(drawn: [Drawn; 4]) -> [VectorView; 4] {
    let labelled: BTreeSet<TierKey> = drawn
        .iter()
        .flat_map(|view| view.labelled.iter().cloned())
        .collect();
    drawn.map(|mut one| {
        one.view.unlabelled = one
            .visible
            .iter()
            .filter(|(tier, _)| !labelled.contains(*tier))
            .map(|(_, text)| text.clone())
            .collect();
        one.view
    })
}

/// `view` as a standalone SVG document: black lines and text on a white ground, the view's own
/// drawing units as the `viewBox`, so the picture scales to whatever box it is placed in.
///
/// The lines of one weight are one `<path>`, the leaders first so every other line is drawn over
/// them; every label and the caption is a `<text>` centred on its point, in the family of
/// `pleochroma-text` and the weight it was measured in. Deterministic: two decimals per number,
/// nothing else varies.
#[must_use]
pub fn view_to_svg(view: &VectorView) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" role=\"img\" \
         aria-label=\"{}\" font-family=\"{FAMILY}, sans-serif\">\
         <rect width=\"{}\" height=\"{}\" fill=\"#ffffff\"/>",
        number(view.width),
        number(view.height),
        xml_escape(&view.caption),
        number(view.width),
        number(view.height),
    );
    for weight in [
        LineWeight::Leader,
        LineWeight::Tick,
        LineWeight::Edge,
        LineWeight::Outline,
    ] {
        let mut path = String::new();
        for line in view.lines.iter().filter(|line| line.weight == weight) {
            let _ = write!(
                path,
                "M{} {}L{} {}",
                number(line.from.0),
                number(line.from.1),
                number(line.to.0),
                number(line.to.1)
            );
        }
        if !path.is_empty() {
            let _ = write!(
                out,
                "<path d=\"{path}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"{}\" \
                 stroke-linecap=\"round\"/>",
                number(view.stroke_width(weight))
            );
        }
    }
    for label in view
        .labels
        .iter()
        .chain(std::iter::once(&view.caption_label))
    {
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" font-weight=\"{}\" \
             text-anchor=\"middle\" fill=\"#000000\">{}</text>",
            number(label.x),
            number(label.y + label.baseline_drop),
            number(label.size),
            label.weight.class(),
            xml_escape(&label.text)
        );
    }
    out.push_str("</svg>");
    out
}

/// A number of an SVG, written straight into the output: two decimals, and a value that rounds
/// to zero is a plain `0.00`.
struct Number(f32);

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.abs() < 0.005 {
            f.write_str("0.00")
        } else {
            write!(f, "{:.2}", self.0)
        }
    }
}

/// `value` as an SVG number.
const fn number(value: f32) -> Number {
    Number(value)
}

/// `text` safe inside SVG text and attribute values.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The index gear a view's wheel is drawn for.
#[derive(Debug, Clone, Copy)]
struct Wheel {
    /// Number of teeth, never `0`.
    teeth: u32,
    /// The schedule's index offset, in teeth.
    index_offset: f64,
}

/// What every view of one call shares.
struct Inputs<'a> {
    config: &'a DiagramConfig,
    style: &'a DiagramStyle,
    print: &'a PrintSettings,
    wheel: Wheel,
    /// The measurer of every text of the call: one per call, so a view that draws many labels
    /// shapes each text once per size.
    text: RefCell<Measurer>,
    /// The proportions of that measurer's fonts, for the layout's caption row.
    metrics: TextMetrics,
}

impl<'a> Inputs<'a> {
    /// The inputs of one call.
    fn new(
        config: &'a DiagramConfig,
        style: &'a DiagramStyle,
        print: &'a PrintSettings,
    ) -> Result<Self, VectorViewError> {
        let mut measurer = Measurer::new()?;
        let metrics = measurer.metrics()?;
        Ok(Self {
            config,
            style,
            print,
            wheel: Wheel {
                teeth: config.gear_teeth.max(1),
                index_offset: config.gear_index_offset,
            },
            text: RefCell::new(measurer),
            metrics,
        })
    }
}

/// The caption of a `width` x `height` view, set at `size`: centred under the drawing in a view
/// at least [`LARGE_FRAME_MIN_HEIGHT`] tall, else in the band above it.
fn caption_label(
    caption: &str,
    (width, height): (f32, f32),
    size: f32,
    measurer: &mut Measurer,
) -> VectorLabel {
    let y = if height >= LARGE_FRAME_MIN_HEIGHT as f32 {
        size.mul_add(-0.75, height)
    } else {
        (height * 0.06).clamp(10.0, 20.0) / 2.0
    };
    measurer
        .measure(caption, size)
        .label(caption, (width / 2.0, y))
}

/// One view as drawn, with what the cross-view check of the tiers needs.
struct Drawn {
    /// The drawing; its `unlabelled` list is filled in once all four views are known.
    view: VectorView,
    /// Its leader labels, each with its facet (what the tests check them against).
    #[cfg(test)]
    leaders: Vec<LeaderLabel>,
    /// Every tier with a labelled facet in the view, with its label text, hairline facets
    /// included.
    visible: BTreeMap<TierKey, String>,
    /// The tiers that got a label in this view, inside a facet or by a leader.
    labelled: BTreeSet<TierKey>,
}

/// One view of `mesh`: the facet lines and labels of the pieces facing the viewer, then the
/// wheel, then the leader labels of the facets too small for their label.
fn draw_view(
    mesh: &SolidMesh,
    inputs: &Inputs<'_>,
    kind: PanelKind,
    caption: &str,
) -> Result<Drawn, VectorViewError> {
    draw_seen(mesh, inputs, kind, Turn::None, caption)
}

/// [`draw_view`] of `mesh` as seen under `turn`: the end view is the profile panel under a
/// quarter turn, drawn without a turned copy of the mesh.
fn draw_seen(
    mesh: &SolidMesh,
    inputs: &Inputs<'_>,
    kind: PanelKind,
    turn: Turn,
    caption: &str,
) -> Result<Drawn, VectorViewError> {
    let layout = compute_turned_single_panel_layout(
        mesh,
        inputs.config.width,
        inputs.config.height,
        kind,
        inputs.metrics,
        turn == Turn::Quarter,
    );
    let pieces = facing_pieces(mesh, &layout, inputs.style, turn);
    assemble(inputs, &layout, &pieces, caption)
}

/// Whether every number of `layout` and of the corners of `pieces` is finite.
fn all_finite(layout: &PanelLayout, pieces: &[Piece]) -> bool {
    [
        layout.center_x,
        layout.center_y,
        layout.scale,
        layout.wheel_radius_px,
    ]
    .into_iter()
    .all(f32::is_finite)
        && pieces
            .iter()
            .flat_map(|piece| piece.points.iter())
            .all(|&(x, y)| x.is_finite() && y.is_finite())
}

/// The drawing of `pieces` under `layout`: lines, labels, wheel and leader labels.
fn assemble(
    inputs: &Inputs<'_>,
    layout: &PanelLayout,
    pieces: &[Piece],
    caption: &str,
) -> Result<Drawn, VectorViewError> {
    if !all_finite(layout, pieces) {
        return Err(VectorViewError::NotFinite);
    }
    let (width, height) = (inputs.config.width as f32, inputs.config.height as f32);
    let points_per_unit = inputs.print.points_per_unit;
    let sizes = TextSizes::new(width, height, points_per_unit);
    let mut measurer = inputs.text.borrow_mut();
    let mut view = VectorView {
        width,
        height,
        points_per_unit,
        caption: caption.to_string(),
        caption_label: caption_label(caption, (width, height), sizes.caption, &mut measurer),
        lines: Vec::new(),
        labels: Vec::new(),
        unlabelled: Vec::new(),
    };
    let side_view = !layout.kind.has_index_wheel();
    push_facet_lines(&mut view, pieces);
    let all_spots = label_spots(
        pieces,
        inputs.style,
        &inputs.print.facet_tiers,
        corner_tolerance(&view),
        &mut measurer,
        sizes,
    );
    let mut visible: BTreeMap<TierKey, String> = BTreeMap::new();
    for spot in &all_spots {
        visible
            .entry(spot.tier.clone())
            .or_insert_with(|| spot.text.to_string());
    }
    let spots = if side_view {
        let hairline = view.stroke_width(LineWeight::Edge) * HAIRLINE_EDGE_STROKES;
        one_per_tier(all_spots, hairline)
    } else {
        all_spots
    };
    let fitted = push_inside_labels(&mut view, pieces, &spots, side_view);
    if layout.kind.has_index_wheel() {
        push_index_wheel(&mut view, layout, inputs.wheel, sizes.tooth, &mut measurer);
    }
    drop(measurer);
    let leaders = place_leader_labels(&Request {
        view: &view,
        layout,
        pieces,
        spots: &spots,
        fitted: &fitted,
        sizes,
    });
    for leader in &leaders {
        view.lines.extend(leader.line);
        view.labels.push(leader.label.clone());
    }
    let labelled: BTreeSet<TierKey> = spots
        .iter()
        .zip(&fitted)
        .filter(|&(_, &fits)| fits)
        .map(|(spot, _)| spot.tier.clone())
        .chain(leaders.iter().map(|leader| leader.tier.clone()))
        .collect();
    Ok(Drawn {
        view,
        #[cfg(test)]
        leaders,
        visible,
        labelled,
    })
}

/// The distance, in drawing units, within which two projected corners of `view` are one corner.
const fn corner_tolerance(view: &VectorView) -> f32 {
    view.width.max(view.height) * CORNER_TOLERANCE
}

/// The index wheel of a crown or pavilion view, as the raster draws it (`legend.rs`): a tick per
/// tooth (every k-th past the raster's cap), a longer tick every 8th (every 4th up to 64 teeth)
/// with its tooth number, tooth 0 written as the tooth count. The numbers are set at `size`.
fn push_index_wheel(
    view: &mut VectorView,
    layout: &PanelLayout,
    wheel: Wheel,
    size: f32,
    measurer: &mut Measurer,
) {
    let mirrored = matches!(layout.kind, PanelKind::Pavilion);
    let radius = layout.wheel_radius_px;
    let inner = radius * TICK_INNER;
    let label_radius = radius * NUMBER_RADIUS;
    let stride = tick_stride(wheel.teeth);
    let mut numbers: Vec<TextBox> = Vec::new();
    for tooth in (0..wheel.teeth).step_by(stride as usize) {
        let phi = index_azimuth(f64::from(tooth), wheel.index_offset, wheel.teeth);
        let (right, up) = wheel_direction(phi, mirrored);
        let major = is_major_tick(tooth, stride, wheel.teeth);
        let outer = if major {
            radius * LONG_TICK_OUTER
        } else {
            radius
        };
        let at = |r: f32| {
            (
                right.mul_add(r, layout.center_x),
                up.mul_add(-r, layout.center_y),
            )
        };
        view.lines.push(VectorLine {
            from: at(inner),
            to: at(outer),
            weight: LineWeight::Tick,
        });
        if major {
            let text = tooth_number(tooth, wheel.teeth).to_string();
            let (x, y) = at(label_radius);
            // Kept inside the view, as the raster keeps its numbers inside the panel.
            let measure = measurer.measure(&text, size);
            let (half_width, half_height) = measure.half;
            let label = measure.label(
                &text,
                (
                    x.min(view.width - half_width).max(half_width),
                    y.min(view.height - half_height).max(half_height),
                ),
            );
            // The number of tooth 0 is always printed; a later number whose box would
            // overlap one already placed is left out (its tick stays), as on the raster wheel.
            let area = TextBox::of_label(&label);
            let clear = !numbers.iter().any(|&other| other.overlaps(area));
            if tooth == 0 || clear {
                numbers.push(area.grown(size * 0.1));
                view.labels.push(label);
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_budget;
#[cfg(test)]
mod tests_concave;
#[cfg(test)]
mod tests_grid;
#[cfg(test)]
mod tests_ladder;
#[cfg(test)]
mod tests_pin_data;
#[cfg(test)]
mod tests_pins;
#[cfg(test)]
mod tests_print;
#[cfg(test)]
mod tests_regress;
#[cfg(test)]
mod tests_rules;
#[cfg(test)]
mod tests_svg;
#[cfg(test)]
mod tests_template;
#[cfg(test)]
mod tests_text;
#[cfg(test)]
mod tests_turn;
