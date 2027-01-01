//! Where the facet labels of one panel go: directly on a facet that holds the whole text, else
//! at the end of a leader line.
//!
//! The collision rule is the printed views' (`vector/leaders.rs`): no label box overlaps
//! another label box or crosses a leader line, and no leader crosses another leader or a label.
//! It runs on the same box and segment helpers ([`super::geometry`]). The boxes are those of the
//! shaped runs ([`crate::text::box_at`]): what fits, what a leader avoids and what is drawn are
//! one box. The plan is pure: it reads the frame's fill (the pick buffer) and draws nothing.

use super::{
    DiagramFrame, DiagramStyle, LEADER_LINE_LENGTH, LEADER_LINE_MIN_SPAN, MIN_LABEL_SPAN,
    geometry::{TextBox, segments_cross},
    layout::{LONG_TICK_OUTER, PanelLayout, TICK_INNER},
};
use crate::{
    stroke::{ceil_to_i32, clip_segment, floor_to_i32, round_to_i32},
    text::{TextRole, Typesetter, box_at, centred_pen, drawn_box, has_ink, sane_scale},
};
use pleochroma_text::Run;
use std::sync::Arc;

/// The gap, in pixels, a label keeps to every other label.
const LABEL_GAP: f32 = 1.0;
/// The turns, in degrees from the direction away from the panel centre, a leader tries in turn.
const LEADER_TURNS_DEG: [f32; 12] = [
    0.0, 20.0, -20.0, 40.0, -40.0, 60.0, -60.0, 90.0, -90.0, 135.0, -135.0, 180.0,
];
/// The lengths a leader tries in turn, as multiples of [`LEADER_LINE_LENGTH`] (times the
/// display scale factor).
const LEADER_LENGTHS: [f32; 4] = [1.0, 1.5, 2.0, 3.0];

/// One placed facet label.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LabelPlan {
    /// The facet the label names.
    pub(super) facet_id: u32,
    /// The shaped text.
    pub(super) run: Arc<Run>,
    /// The pen start on the baseline (whole numbers).
    pub(super) pen: (f32, f32),
    /// The leader line, from the facet's label spot to the label's box; `None` for a label
    /// drawn directly on its facet.
    pub(super) leader: Option<((f32, f32), (f32, f32))>,
    /// Whether the text lies mostly on the stone (so it is drawn in the edge color) or on the
    /// background (the wheel color).
    pub(super) on_stone: bool,
}

impl LabelPlan {
    /// The pixel box of the text.
    pub(super) fn area(&self) -> TextBox {
        text_box(box_at(&self.run, self.pen))
    }
}

/// The [`TextBox`] of a `(left, top, right, bottom)` box.
pub(super) fn text_box((left, top, right, bottom): (f32, f32, f32, f32)) -> TextBox {
    let half = ((right - left) / 2.0, (bottom - top) / 2.0);
    TextBox {
        centre: (left + half.0, top + half.1),
        half,
    }
}

/// A facet that wants a label.
struct Spot {
    facet_id: u32,
    /// The text shaped for a label on the facet.
    direct: Arc<Run>,
    /// The text shaped for a label at the end of a leader.
    leader: Arc<Run>,
    centre: (f32, f32),
    span: (f32, f32),
}

/// What lies under the pixels of a box.
struct Under {
    /// Pixels in the box, whether or not they are in the frame.
    total: u32,
    /// Pixels in the box that carry a facet.
    stone: u32,
    /// Pixels in the box that carry the label's own facet.
    own: u32,
}

/// The state of one panel's placement.
struct Placer<'a> {
    frame: &'a DiagramFrame,
    clip: (i32, i32, i32, i32),
    /// The panel's centre, which a leader points away from.
    centre: (f32, f32),
    /// The tick ring a leader label keeps off, as `(inner, outer)` radii about `centre`:
    /// `None` for a panel with no index wheel.
    ring: Option<(f32, f32)>,
    taken: Vec<TextBox>,
    leaders: Vec<((f32, f32), (f32, f32))>,
    plans: Vec<LabelPlan>,
}

/// Places the labels of `spots` (`(facet_id, centre_x, centre_y, width, height)` per facet):
/// first every label that fits wholly on its facet, then a leader label for each remaining
/// facet at least [`LEADER_LINE_MIN_SPAN`] wide.
///
/// `fixed` are the boxes of the panel's other texts (the tooth numbers and the caption): they
/// are obstacles like the labels placed, so no label covers one. A leader label also keeps off
/// the tick ring of the wheel.
///
/// A label is placed only where it fits: text never overhangs its facet, no label overlaps
/// another or a leader, a leader label lies wholly on the stone or wholly off it, and a facet
/// that finds no clear place goes without. A facet that
/// loses the depth test at its label spot, has no label, or has a label that draws no ink
/// gets none. The text is shaped with `text` at the style's display scale factor, never in a
/// smaller size to make it fit.
pub(super) fn plan_labels(
    frame: &DiagramFrame,
    layout: &PanelLayout,
    style: &DiagramStyle,
    spots: &[(u32, f32, f32, f32, f32)],
    fixed: &[TextBox],
    text: &mut Typesetter,
) -> Vec<LabelPlan> {
    // The room a label needs and its leader grow with the display scale factor.
    let scale = sane_scale(style.display_scale);
    let mut placer = Placer {
        frame,
        clip: layout.clip,
        centre: (layout.center_x, layout.center_y),
        ring: layout.kind.has_index_wheel().then_some((
            layout.wheel_radius_px * TICK_INNER,
            layout.wheel_radius_px * LONG_TICK_OUTER,
        )),
        taken: fixed.to_vec(),
        leaders: Vec::new(),
        plans: Vec::new(),
    };
    let mut wanting: Vec<Spot> = Vec::new();
    for &(facet_id, cx, cy, w, h) in spots {
        if w < LEADER_LINE_MIN_SPAN * scale || h < LEADER_LINE_MIN_SPAN * scale {
            continue;
        }
        let Some(label) = style.facet_labels.get(facet_id as usize) else {
            continue;
        };
        let direct = text.shape(label, TextRole::FacetLabel, scale);
        if !has_ink(&direct) {
            continue;
        }
        let Some(idx) = frame.idx(round_to_i32(cx), round_to_i32(cy)) else {
            continue;
        };
        if frame.pick[idx] != pick_of(facet_id) {
            continue; // Occluded at its own spot: another facet won here.
        }
        wanting.push(Spot {
            facet_id,
            direct,
            leader: text.shape(label, TextRole::LeaderLabel, scale),
            centre: (cx, cy),
            span: (w, h),
        });
    }

    let mut leftover: Vec<&Spot> = Vec::new();
    for spot in &wanting {
        let roomy = spot.span.0 >= MIN_LABEL_SPAN * scale && spot.span.1 >= MIN_LABEL_SPAN * scale;
        match roomy.then(|| placer.direct(spot)).flatten() {
            Some(plan) => placer.accept(plan),
            None => leftover.push(spot),
        }
    }
    for spot in leftover {
        if let Some(plan) = placer.leader(spot, scale) {
            placer.accept(plan);
        }
    }
    placer.plans
}

/// The pick value a facet's pixels carry.
const fn pick_of(facet_id: u32) -> u32 {
    facet_id.saturating_add(1)
}

impl Placer<'_> {
    fn accept(&mut self, plan: LabelPlan) {
        self.taken.push(plan.area());
        self.leaders.extend(plan.leader);
        self.plans.push(plan);
    }

    /// What lies under the pixels of `bounds` (`(left, top, right, bottom)`), for a label of
    /// `facet_id`.
    fn under(&self, bounds: (f32, f32, f32, f32), facet_id: u32) -> Under {
        let (left, top) = (floor_to_i32(bounds.0), floor_to_i32(bounds.1));
        let (right, bottom) = (ceil_to_i32(bounds.2), ceil_to_i32(bounds.3));
        let mut under = Under {
            total: 0,
            stone: 0,
            own: 0,
        };
        for y in top..bottom {
            for x in left..right {
                under.total += 1;
                let pick = self.frame.idx(x, y).map_or(0, |idx| self.frame.pick[idx]);
                under.stone += u32::from(pick != 0);
                under.own += u32::from(pick == pick_of(facet_id));
            }
        }
        under
    }

    /// Whether `area` lies inside the panel's clip.
    const fn in_clip(&self, area: TextBox) -> bool {
        let (left, right) = area.x_range();
        let (top, bottom) = area.y_range();
        left >= self.clip.0 as f32
            && top >= self.clip.1 as f32
            && right <= (self.clip.2 + 1) as f32
            && bottom <= (self.clip.3 + 1) as f32
    }

    /// Whether `area` keeps clear of every label placed so far.
    fn clear_of_labels(&self, area: TextBox) -> bool {
        let padded = area.grown(LABEL_GAP);
        !self.taken.iter().any(|&other| padded.overlaps(other))
    }

    /// The label drawn directly on its facet, centred on the label spot: placed only when the
    /// whole box of the shaped text lies on the facet's own pixels.
    fn direct(&self, spot: &Spot) -> Option<LabelPlan> {
        let run = &spot.direct;
        let pen = centred_pen(run, spot.centre.0, spot.centre.1);
        let bounds = box_at(run, pen);
        let area = text_box(bounds);
        if !self.in_clip(area) || !self.clear_of_labels(area) {
            return None;
        }
        let under = self.under(bounds, spot.facet_id);
        (under.own == under.total).then(|| LabelPlan {
            facet_id: spot.facet_id,
            run: Arc::clone(run),
            pen,
            leader: None,
            on_stone: true,
        })
    }

    /// The label at the end of a leader line, away from the panel's centre.
    ///
    /// Candidates turn and lengthen in a fixed order; only a place whose text lies wholly on
    /// the stone or wholly off it is taken (one in one color cannot straddle the silhouette),
    /// so a facet with no such place goes without a label.
    fn leader(&self, spot: &Spot, scale: f32) -> Option<LabelPlan> {
        let reach = scale * LEADER_LINE_LENGTH;
        let away = self.direction_away(spot.centre);
        LEADER_TURNS_DEG.iter().find_map(|&turn| {
            LEADER_LENGTHS.iter().find_map(|&length| {
                let dir = turned(away, turn);
                self.leader_at(spot, (dir, reach * length))
            })
        })
    }

    /// Whether `area` touches the tick ring (the band the ticks and their long ends cover).
    fn on_ring(&self, area: TextBox) -> bool {
        let Some((inner, outer)) = self.ring else {
            return false;
        };
        area.nearest_distance(self.centre) <= outer && area.farthest_distance(self.centre) >= inner
    }

    /// The unit direction from the panel's centre to `point`; straight up for the centre itself.
    fn direction_away(&self, point: (f32, f32)) -> (f32, f32) {
        let (dx, dy) = (point.0 - self.centre.0, point.1 - self.centre.1);
        let length = dx.hypot(dy);
        if length < 1e-3 {
            (0.0, -1.0)
        } else {
            (dx / length, dy / length)
        }
    }

    /// The leader label of `spot` whose box lies `reach` pixels from the spot along `dir`,
    /// `None` when that place is not clear, touches the tick ring or straddles the silhouette.
    fn leader_at(&self, spot: &Spot, (dir, reach): ((f32, f32), f32)) -> Option<LabelPlan> {
        let run = &spot.leader;
        let local = drawn_box(run);
        let half = (local.width() / 2.0, local.height() / 2.0);
        // The box's nearest point, not its centre, is `reach` away, so a wide label turned
        // sideways does not sit on the facet.
        let out = reach + half.0.mul_add(dir.0.abs(), half.1 * dir.1.abs());
        let mid = (
            dir.0.mul_add(out, spot.centre.0),
            dir.1.mul_add(out, spot.centre.1),
        );
        let pen = centred_pen(run, mid.0, mid.1);
        let bounds = box_at(run, pen);
        let area = text_box(bounds);
        if !self.in_clip(area) || !self.clear_of_labels(area) || self.on_ring(area) {
            return None;
        }
        let end = leader_end(spot.centre, area)?;
        let blocked = self
            .taken
            .iter()
            .any(|label| label.crossed_by(spot.centre, end))
            || self.leaders.iter().any(|&(from, to)| {
                segments_cross(spot.centre, end, from, to)
                    || area.grown(LABEL_GAP).crossed_by(from, to)
            });
        if blocked {
            return None;
        }
        let under = self.under(bounds, spot.facet_id);
        if under.stone != 0 && under.stone != under.total {
            return None; // Straddles the silhouette: one color cannot read on both sides.
        }
        Some(LabelPlan {
            facet_id: spot.facet_id,
            run: Arc::clone(run),
            pen,
            leader: Some((spot.centre, end)),
            on_stone: under.stone != 0,
        })
    }
}

/// `direction` turned `degrees` (positive is clockwise in screen axes).
fn turned(direction: (f32, f32), degrees: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (
        direction.0.mul_add(cos, -(direction.1 * sin)),
        direction.0.mul_add(sin, direction.1 * cos),
    )
}

/// Where a leader from `from` to the middle of `area` meets the box (grown by the label gap),
/// where the line stops; `None` when `from` lies inside it.
fn leader_end(from: (f32, f32), area: TextBox) -> Option<(f32, f32)> {
    let grown = area.grown(LABEL_GAP);
    let (left, right) = grown.x_range();
    let (top, bottom) = grown.y_range();
    let to = area.centre;
    let (enter, _) = clip_segment(from, to, (left, top, right, bottom))?;
    if enter <= 0.0 {
        return None;
    }
    Some((
        enter.mul_add(to.0 - from.0, from.0),
        enter.mul_add(to.1 - from.1, from.1),
    ))
}
