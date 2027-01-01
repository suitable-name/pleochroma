//! Leader labels: a facet too small to hold its label gets it outside the stone, joined to the
//! facet by a thin [`LineWeight::Leader`] line.
//!
//! The parent module's "Labels" section states the rules; [`place_leader_labels`] applies them.
//! Every search walks rays from a point inside the facet in a fixed order of turns and steps, and
//! every list is kept in a fixed order, so the result is the same from run to run.

use super::{
    LONG_TICK_OUTER, LineWeight, TICK_INNER, VectorLabel, VectorLine, VectorView,
    grid::BoxGrid,
    pieces::{LabelSpot, Piece, TierKey},
    shapes::{Hull, TickRing, distance_to_segment},
    sizes::TextSizes,
};
use crate::diagram2d::{
    PanelLayout,
    geometry::{TextBox, segments_cross},
};
use std::collections::BTreeSet;

/// The gap a leader label keeps to the stone's silhouette and to the index wheel's ticks, in ems
/// of the label.
const LEADER_CLEARANCE_EMS: f32 = 0.15;
/// The gap a leader label keeps to any other text, in ems of the label.
const LEADER_TEXT_GAP_EMS: f32 = 0.2;
/// How far short of its label's box a leader line stops, in ems of the label.
pub(super) const LEADER_END_GAP_EMS: f32 = 0.15;
/// How far a leader label moves out along a ray between two tries in the band, in ems of the
/// label: a fine step, since the band is not much taller than a label.
const BAND_STEP_EMS: f32 = 0.1;
/// How far a leader label moves out along a ray between two tries around the stone, in ems of
/// the label.
const AROUND_STEP_EMS: f32 = 0.25;
/// The most steps tried along one ray, far past any view's diagonal.
const MAX_RAY_STEPS: u16 = 4096;
/// The turn between two directions tried in the band, in degrees.
const BAND_TURN_DEG: f32 = 4.0;
/// How many turns the band tries to each side of the outward direction.
const BAND_TURNS: u16 = 6;
/// The turn between two directions tried around the stone, in degrees.
const AROUND_TURN_DEG: f32 = 10.0;
/// How many turns to each side are tried around the stone first: a quarter turn.
const AROUND_NEAR_TURNS: u16 = 9;
/// How many turns to each side are tried around the stone in all: the whole circle.
const AROUND_TURNS: u16 = 18;

/// A label placed outside its facet, joined to it by a leader line.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LeaderLabel {
    /// The facet the label names.
    pub(super) facet_id: usize,
    /// The facet's tier.
    pub(super) tier: TierKey,
    /// The label, at the smaller label size.
    pub(super) label: VectorLabel,
    /// The leader, from a point inside the facet to just short of the label's box; `None` when
    /// the label covers that point (only on a spot that may sit on the stone).
    pub(super) line: Option<VectorLine>,
}

/// How tidy a leader label's spot must be, from the tidiest to any spot at all.
///
/// Each level relaxes one more rule than the one before. The rules that no level relaxes (the
/// label lies inside the view and overlaps no other text) hold at every level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Strictness {
    /// Clear of the stone and the ticks; the leader crosses no text and no other leader, runs
    /// through no label and passes no other leader's start.
    Clear,
    /// As [`Self::Clear`], but the leader may cross other leaders.
    CrossLeaders,
    /// As [`Self::CrossLeaders`], but the label may sit on the index wheel's ticks.
    OverTicks,
    /// As [`Self::OverTicks`], but the label may sit on the stone.
    OverStone,
    /// As [`Self::OverStone`], but the leader may pass within the clearance of another leader's
    /// start.
    PastStarts,
    /// As [`Self::PastStarts`], but an earlier leader may run through the label.
    OverLeaders,
    /// As [`Self::OverLeaders`], but the leader may cross other text: the last level, where only
    /// the rules that no level relaxes remain.
    Anywhere,
}

/// The rules about where a label's box may lie that a [`Strictness`] keeps: two levels with the
/// same rules look at the same boxes, whatever they ask of the leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BoxRules {
    /// Whether the box keeps clear of the stone.
    off_stone: bool,
    /// Whether the box keeps clear of the wheel's ticks.
    off_ticks: bool,
}

/// Why a search for a leader label found none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Miss {
    /// No box of the search kept the level's box rules: a level with the same box rules finds
    /// none either, however much it relaxes the leader's path.
    NoBox,
    /// Some box was free, but no leader to it kept the level's path rules.
    Path,
}

impl Strictness {
    /// Every level, tidiest first.
    pub(super) const ALL: [Self; 7] = [
        Self::Clear,
        Self::CrossLeaders,
        Self::OverTicks,
        Self::OverStone,
        Self::PastStarts,
        Self::OverLeaders,
        Self::Anywhere,
    ];

    /// Whether the label must keep clear of the index wheel's ticks.
    const fn keeps_off_ticks(self) -> bool {
        matches!(self, Self::Clear | Self::CrossLeaders)
    }

    /// Whether the label must keep clear of the stone.
    const fn keeps_off_stone(self) -> bool {
        matches!(self, Self::Clear | Self::CrossLeaders | Self::OverTicks)
    }

    /// Whether the leader may not cross another leader.
    const fn forbids_crossing_leaders(self) -> bool {
        matches!(self, Self::Clear)
    }

    /// Whether the leader may not pass within the clearance of another leader's start.
    const fn keeps_off_leader_starts(self) -> bool {
        !matches!(self, Self::PastStarts | Self::OverLeaders | Self::Anywhere)
    }

    /// Whether no earlier leader may run through the label.
    const fn keeps_leaders_off_label(self) -> bool {
        !matches!(self, Self::OverLeaders | Self::Anywhere)
    }

    /// Whether the leader may not cross text.
    const fn keeps_leader_off_text(self) -> bool {
        !matches!(self, Self::Anywhere)
    }
}

/// The point `distance` along the unit `direction` from `origin`.
const fn along_ray(origin: (f32, f32), direction: (f32, f32), distance: f32) -> (f32, f32) {
    (
        direction.0.mul_add(distance, origin.0),
        direction.1.mul_add(distance, origin.1),
    )
}

/// `vector` turned by `angle` radians.
fn rotated(vector: (f32, f32), angle: f32) -> (f32, f32) {
    let (sin, cos) = angle.sin_cos();
    (
        cos.mul_add(vector.0, -(sin * vector.1)),
        sin.mul_add(vector.0, cos * vector.1),
    )
}

/// The turns tried from a label's outward direction, in radians: none, then `step_deg` more to
/// each side in turn, `count` steps to each side (a half turn only once).
fn turn_angles(step_deg: f32, count: u16) -> Vec<f32> {
    let mut angles = vec![0.0];
    for step in 1..=count {
        let degrees = f32::from(step) * step_deg;
        angles.push(degrees.to_radians());
        if degrees < 180.0 {
            angles.push((-degrees).to_radians());
        }
    }
    angles
}

/// The fraction of `along` that `reach` is, or infinity when `along` is about zero.
const fn reach_fraction(reach: f32, along: f32) -> f32 {
    if along.abs() > f32::EPSILON {
        reach / along.abs()
    } else {
        f32::INFINITY
    }
}

/// The leader from `anchor` to a label centred on `centre` (`half` its box's half size), stopping
/// `gap` short of the box. `None` when `anchor` lies within that.
fn leader_ends(
    anchor: (f32, f32),
    centre: (f32, f32),
    half: (f32, f32),
    gap: f32,
) -> Option<((f32, f32), (f32, f32))> {
    let toward = (anchor.0 - centre.0, anchor.1 - centre.1);
    let fraction =
        reach_fraction(half.0 + gap, toward.0).min(reach_fraction(half.1 + gap, toward.1));
    if fraction >= 1.0 {
        return None;
    }
    Some((
        anchor,
        (
            fraction.mul_add(toward.0, centre.0),
            fraction.mul_add(toward.1, centre.1),
        ),
    ))
}

/// What a new leader label and its leader must keep clear of.
pub(super) struct Taken {
    /// The box of every text so far: the labels inside their facets, the tooth numbers, the
    /// caption and the leader labels placed before.
    pub(super) grid: BoxGrid,
    /// The ends of every leader line placed before, the start first.
    pub(super) leaders: Vec<((f32, f32), (f32, f32))>,
    /// How many searches for a leader label ran against these boxes (what the tests count).
    #[cfg(test)]
    pub(super) searches: usize,
}

impl Taken {
    /// Nothing taken yet in a `width` x `height` view.
    pub(super) fn new(width: f32, height: f32) -> Self {
        Self {
            grid: BoxGrid::new(width, height),
            leaders: Vec::new(),
            #[cfg(test)]
            searches: 0,
        }
    }

    /// Adds the box of a text.
    pub(super) fn add_box(&mut self, area: TextBox) {
        self.grid.insert(area);
    }

    /// The boxes of the labels of `view` so far and of its caption.
    fn of(view: &VectorView) -> Self {
        let mut taken = Self::new(view.width, view.height);
        for label in &view.labels {
            taken.add_box(TextBox::of_label(label));
        }
        taken.add_box(TextBox::of_label(&view.caption_label));
        taken
    }
}

/// One leader label being placed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Seek {
    /// Where its leader starts, inside the facet.
    pub(super) anchor: (f32, f32),
    /// The unit direction its spot is first looked for in.
    pub(super) outward: (f32, f32),
    /// Half its box's width and height.
    pub(super) half: (f32, f32),
    /// How tidy the spot must be.
    pub(super) strictness: Strictness,
}

/// Where the leader labels of one view may go: the drawing, the stone's hull, the wheel's ticks.
pub(super) struct LeaderSpace {
    /// The drawing's width, in drawing units.
    pub(super) width: f32,
    /// The drawing's height.
    pub(super) height: f32,
    /// The view's centre: the stone's axis, or the middle of its girdle on a side view.
    pub(super) centre: (f32, f32),
    /// The stone's hull.
    pub(super) hull: Hull,
    /// The index wheel's ticks, on the crown and pavilion views only.
    pub(super) ticks: Option<TickRing>,
    /// The leader labels' font size: the smaller label size.
    pub(super) size: f32,
}

impl LeaderSpace {
    /// The space of `view`, its other labels and its wheel already drawn, around `pieces`.
    fn new(view: &VectorView, layout: &PanelLayout, pieces: &[Piece], sizes: TextSizes) -> Self {
        let ticks = if layout.kind.has_index_wheel() {
            Some(TickRing {
                inner: layout.wheel_radius_px * TICK_INNER,
                outer: layout.wheel_radius_px * LONG_TICK_OUTER,
            })
        } else {
            None
        };
        Self {
            width: view.width,
            height: view.height,
            centre: (layout.center_x, layout.center_y),
            hull: Hull::of(pieces),
            ticks,
            size: sizes.shrunk,
        }
    }

    /// The gap a leader label keeps to the stone and the ticks.
    pub(super) const fn clearance(&self) -> f32 {
        self.size * LEADER_CLEARANCE_EMS
    }

    /// The gap a leader label keeps to other text.
    const fn text_gap(&self) -> f32 {
        self.size * LEADER_TEXT_GAP_EMS
    }

    /// How far short of its label's box a leader stops.
    const fn end_gap(&self) -> f32 {
        self.size * LEADER_END_GAP_EMS
    }

    /// How far `point` is from the view's centre.
    fn distance_from_centre(&self, point: (f32, f32)) -> f32 {
        (point.0 - self.centre.0).hypot(point.1 - self.centre.1)
    }

    /// Whether a label centred on `centre` has left the drawing entirely.
    const fn left_view(&self, centre: (f32, f32), half: (f32, f32)) -> bool {
        centre.0 < -half.0
            || centre.0 > self.width + half.0
            || centre.1 < -half.1
            || centre.1 > self.height + half.1
    }

    /// The direction the label of a facet at `anchor` is first looked for in. On a side view
    /// straight up or down from the girdle, on the facet's own side; elsewhere outward from the
    /// centre through the facet (straight up for a facet on the axis).
    fn outward(&self, anchor: (f32, f32)) -> (f32, f32) {
        let away = (anchor.0 - self.centre.0, anchor.1 - self.centre.1);
        if self.ticks.is_none() {
            return if away.1 >= 0.0 {
                (0.0, 1.0)
            } else {
                (0.0, -1.0)
            };
        }
        let length = away.0.hypot(away.1);
        if length > self.size * 1e-3 {
            (away.0 / length, away.1 / length)
        } else {
            (0.0, -1.0)
        }
    }

    /// The leader label of `spot` at `strictness`, its box and its leader added to `taken`;
    /// `None` when no spot that tidy is free.
    pub(super) fn place(
        &self,
        taken: &mut Taken,
        spot: &LabelSpot<'_>,
        strictness: Strictness,
    ) -> Option<LeaderLabel> {
        self.try_place(taken, spot, strictness).ok()
    }

    /// [`Self::place`], saying why it found none: no box kept the level's box rules, or no leader
    /// to a free box kept its path rules.
    pub(super) fn try_place(
        &self,
        taken: &mut Taken,
        spot: &LabelSpot<'_>,
        strictness: Strictness,
    ) -> Result<LeaderLabel, Miss> {
        #[cfg(test)]
        {
            taken.searches += 1;
        }
        let seek = Seek {
            anchor: spot.centre,
            outward: self.outward(spot.centre),
            half: spot.shrunk.half,
            strictness,
        };
        let mut boxed = false;
        let found = self
            .band_spot(taken, seek, &mut boxed)
            .or_else(|| self.around_spot(taken, seek, &mut boxed));
        let Some(centre) = found else {
            return Err(if boxed { Miss::Path } else { Miss::NoBox });
        };
        let line = leader_ends(seek.anchor, centre, seek.half, self.end_gap());
        taken.add_box(TextBox {
            centre,
            half: seek.half,
        });
        taken.leaders.extend(line);
        Ok(LeaderLabel {
            facet_id: spot.facet_id,
            tier: spot.tier.clone(),
            label: spot.shrunk.label(spot.text, centre),
            line: line.map(|(from, to)| VectorLine {
                from,
                to,
                weight: LineWeight::Leader,
            }),
        })
    }

    /// The box rules `strictness` keeps in this space: a wheel's ticks count only where there is
    /// a wheel.
    const fn box_rules(&self, strictness: Strictness) -> BoxRules {
        BoxRules {
            off_stone: strictness.keeps_off_stone(),
            off_ticks: strictness.keeps_off_ticks() && self.ticks.is_some(),
        }
    }

    /// The first free spot of the band between the stone and the wheel's ticks, along the
    /// outward direction or a few turns from it; `None` on a side view and for a label that may
    /// sit on the ticks. `boxed` is set when some box kept the level's box rules.
    fn band_spot(&self, taken: &Taken, seek: Seek, boxed: &mut bool) -> Option<(f32, f32)> {
        let ticks = self.ticks?;
        if !seek.strictness.keeps_off_ticks() {
            return None;
        }
        let limit = ticks.inner - self.clearance();
        let step = self.size * BAND_STEP_EMS;
        for angle in turn_angles(BAND_TURN_DEG, BAND_TURNS) {
            let direction = rotated(seek.outward, angle);
            let start = self.hull.exit_distance(seek.anchor, direction);
            for index in 0..MAX_RAY_STEPS {
                let centre = along_ray(
                    seek.anchor,
                    direction,
                    f32::from(index).mul_add(step, start),
                );
                let area = TextBox {
                    centre,
                    half: seek.half,
                };
                if area.farthest_distance(self.centre) > limit {
                    break;
                }
                if self.is_free_noting(taken, seek, centre, boxed) {
                    return Some(centre);
                }
            }
        }
        None
    }

    /// The free spot nearest the facet around the stone: along the directions within a quarter
    /// turn of the outward one first, then round the rest of the circle. `boxed` is set when some
    /// box kept the level's box rules.
    fn around_spot(&self, taken: &Taken, seek: Seek, boxed: &mut bool) -> Option<(f32, f32)> {
        let near = turn_angles(AROUND_TURN_DEG, AROUND_NEAR_TURNS);
        let all = turn_angles(AROUND_TURN_DEG, AROUND_TURNS);
        self.nearest_spot(taken, seek, &near, boxed)
            .or_else(|| self.nearest_spot(taken, seek, &all[near.len()..], boxed))
    }

    /// The free spot nearest the facet along the turns `angles` from the outward direction: the
    /// first free step of each ray, the nearest of those.
    fn nearest_spot(
        &self,
        taken: &Taken,
        seek: Seek,
        angles: &[f32],
        boxed: &mut bool,
    ) -> Option<(f32, f32)> {
        let step = self.size * AROUND_STEP_EMS;
        let mut best: Option<(f32, (f32, f32))> = None;
        for &angle in angles {
            let direction = rotated(seek.outward, angle);
            let start = if seek.strictness.keeps_off_stone() {
                self.hull.exit_distance(seek.anchor, direction)
            } else {
                0.0
            };
            for index in 0..MAX_RAY_STEPS {
                let distance = f32::from(index).mul_add(step, start);
                if best.is_some_and(|(nearest, _)| distance >= nearest) {
                    break;
                }
                let centre = along_ray(seek.anchor, direction, distance);
                if self.left_view(centre, seek.half) {
                    break;
                }
                if self.is_free_noting(taken, seek, centre, boxed) {
                    best = Some((distance, centre));
                    break;
                }
            }
        }
        best.map(|(_, centre)| centre)
    }

    /// Whether a label centred on `centre` is free at `seek.strictness`.
    #[cfg(test)]
    pub(super) fn is_free(&self, taken: &Taken, seek: Seek, centre: (f32, f32)) -> bool {
        self.is_free_noting(taken, seek, centre, &mut false)
    }

    /// [`Self::is_free`], setting `boxed` when the label's box kept the level's box rules (the
    /// leader's path may still fail).
    fn is_free_noting(
        &self,
        taken: &Taken,
        seek: Seek,
        centre: (f32, f32),
        boxed: &mut bool,
    ) -> bool {
        let Some(padded) = self.free_box(taken, seek, centre) else {
            return false;
        };
        *boxed = true;
        self.leader_is_clear(taken, seek, centre, padded)
    }

    /// The box of a label centred on `centre` grown by the text gap, when the box rules of
    /// `seek.strictness` hold for it; `None` otherwise.
    ///
    /// At every level the label lies inside the view and overlaps no other text. The rest follow
    /// [`Strictness`]: the stone, then the ticks.
    fn free_box(&self, taken: &Taken, seek: Seek, centre: (f32, f32)) -> Option<TextBox> {
        let area = TextBox {
            centre,
            half: seek.half,
        };
        if !area.inside(self.width, self.height) {
            return None;
        }
        let gap = self.clearance();
        if seek.strictness.keeps_off_stone() && !self.hull.clear_of(area, gap) {
            return None;
        }
        if seek.strictness.keeps_off_ticks()
            && !self
                .ticks
                .is_none_or(|ticks| ticks.clear_of(area, self.centre, gap))
        {
            return None;
        }
        let padded = area.grown(self.text_gap());
        (!taken.grid.any_overlap(padded)).then_some(padded)
    }

    /// Whether the leader's path keeps the rules of `seek.strictness`, one per level: no earlier
    /// leader runs through the label (`padded`, its box grown), the leader crosses no text,
    /// passes within the clearance of no other leader's start (so two stacked facets never share
    /// a stem) and, at [`Strictness::Clear`], crosses no other leader.
    fn leader_is_clear(
        &self,
        taken: &Taken,
        seek: Seek,
        centre: (f32, f32),
        padded: TextBox,
    ) -> bool {
        if seek.strictness.keeps_leaders_off_label()
            && taken
                .leaders
                .iter()
                .any(|&(from, to)| padded.crossed_by(from, to))
        {
            return false;
        }
        let Some((from, to)) = leader_ends(seek.anchor, centre, seek.half, self.end_gap()) else {
            return true;
        };
        if seek.strictness.keeps_leader_off_text() && taken.grid.any_crossed_by(from, to) {
            return false;
        }
        let clearance = self.clearance();
        if seek.strictness.keeps_off_leader_starts()
            && taken
                .leaders
                .iter()
                .any(|&(start, _)| distance_to_segment(start, from, to) < clearance)
        {
            return false;
        }
        !seek.strictness.forbids_crossing_leaders()
            || !taken
                .leaders
                .iter()
                .any(|&(start, end)| segments_cross(from, to, start, end))
    }

    /// One leader label for `tier`: at the tidiest [`Strictness`] any of its facets in `waiting`
    /// allows, the earlier facet first, with that facet's index in `waiting`. `None` when no
    /// facet of the tier is waiting or none finds a place at any level.
    ///
    /// A facet whose search finds no box at all under some box rules is not searched again at a
    /// level with the same box rules (the levels after it only relax the leader's path), so a
    /// tier with no room costs one search per facet and set of box rules, not one per level.
    pub(super) fn place_tier(
        &self,
        taken: &mut Taken,
        waiting: &[&LabelSpot<'_>],
        tier: &TierKey,
    ) -> Option<(usize, LeaderLabel)> {
        let own: Vec<usize> = waiting
            .iter()
            .enumerate()
            .filter(|(_, spot)| spot.tier == *tier)
            .map(|(index, _)| index)
            .collect();
        let mut without_box: Vec<Option<BoxRules>> = vec![None; own.len()];
        for strictness in Strictness::ALL {
            let rules = self.box_rules(strictness);
            for (slot, &index) in own.iter().enumerate() {
                if without_box[slot] == Some(rules) {
                    continue;
                }
                match self.try_place(taken, waiting[index], strictness) {
                    Ok(leader) => return Some((index, leader)),
                    Err(Miss::NoBox) => without_box[slot] = Some(rules),
                    Err(Miss::Path) => {}
                }
            }
        }
        None
    }
}

/// The spots of a view's tiers, each tier named by its key, that have no label inside any of
/// their facets (`fitted` is true for a spot whose label went in), in the order of their first
/// spot in `spots`.
pub(super) fn tiers_without_label(spots: &[LabelSpot<'_>], fitted: &[bool]) -> Vec<TierKey> {
    let labelled: BTreeSet<&TierKey> = spots
        .iter()
        .zip(fitted)
        .filter(|&(_, &fits)| fits)
        .map(|(spot, _)| &spot.tier)
        .collect();
    let mut seen: BTreeSet<&TierKey> = BTreeSet::new();
    let mut tiers = Vec::new();
    for spot in spots {
        if !labelled.contains(&spot.tier) && seen.insert(&spot.tier) {
            tiers.push(spot.tier.clone());
        }
    }
    tiers
}

/// Everything [`place_leader_labels`] reads.
pub(super) struct Request<'a, 'b> {
    /// The view, its labels inside facets and its wheel already drawn.
    pub(super) view: &'a VectorView,
    /// The view's layout.
    pub(super) layout: &'a PanelLayout,
    /// The pieces the view draws.
    pub(super) pieces: &'a [Piece],
    /// The label spots, in facet order.
    pub(super) spots: &'a [LabelSpot<'b>],
    /// Per spot, whether its label already went inside its facet.
    pub(super) fitted: &'a [bool],
    /// The view's text sizes.
    pub(super) sizes: TextSizes,
}

/// The leader labels of every spot whose label did not fit inside its facet (`fitted` false),
/// in facet order.
///
/// The facets are served outermost first (farthest from the view's centre), so a facet nearer the
/// centre never lays its leader over the start of one behind it. First every tier without a label
/// inside a facet gets one, tier by tier in the order of its outermost waiting facet, at the
/// tidiest [`Strictness`] that has room. Then each remaining facet gets one where a
/// [`Strictness::Clear`] spot is still free; a facet that finds none ends the extra labels of its
/// tier only, and the other tiers go on. So a view that runs out of room drops the extra labels
/// of tiers that are labelled already, never a tier's only label. A tier that finds no place at
/// any level gets none: the caller finds it among the tiers of the view that are labelled
/// nowhere.
pub(super) fn place_leader_labels(request: &Request<'_, '_>) -> Vec<LeaderLabel> {
    let mut taken = Taken::of(request.view);
    place_with(request, &mut taken)
}

/// [`place_leader_labels`] with every free-spot test answered by a scan of all boxes, the
/// reference the grid must agree with.
#[cfg(test)]
pub(super) fn place_leader_labels_linear(request: &Request<'_, '_>) -> Vec<LeaderLabel> {
    let mut taken = Taken::of(request.view);
    taken.grid.use_linear_scan();
    place_with(request, &mut taken)
}

/// Use the actual search geometry with the original exhaustive collision scan.
#[cfg(test)]
pub(super) fn linear_scene(request: &Request<'_, '_>) -> (LeaderSpace, Taken) {
    let mut taken = Taken::of(request.view);
    taken.grid.use_linear_scan();
    (
        LeaderSpace::new(request.view, request.layout, request.pieces, request.sizes),
        taken,
    )
}

/// [`place_leader_labels`] against the text already `taken`.
fn place_with(request: &Request<'_, '_>, taken: &mut Taken) -> Vec<LeaderLabel> {
    let mut waiting: Vec<&LabelSpot<'_>> = request
        .spots
        .iter()
        .zip(request.fitted)
        .filter(|&(_, &fits)| !fits)
        .map(|(spot, _)| spot)
        .collect();
    let mut placed: Vec<LeaderLabel> = Vec::new();
    // The tiers that get no more labels: none found a place, or an extra facet found none.
    let mut exhausted: BTreeSet<TierKey> = BTreeSet::new();
    if waiting.is_empty() {
        return placed;
    }
    let space = LeaderSpace::new(request.view, request.layout, request.pieces, request.sizes);
    waiting.sort_by(|a, b| {
        space
            .distance_from_centre(b.centre)
            .total_cmp(&space.distance_from_centre(a.centre))
            .then(a.facet_id.cmp(&b.facet_id))
    });
    let without_label: BTreeSet<TierKey> = tiers_without_label(request.spots, request.fitted)
        .into_iter()
        .collect();
    let mut done = vec![false; waiting.len()];
    let mut tiers_seen: BTreeSet<&TierKey> = BTreeSet::new();
    for &spot in &waiting {
        if !without_label.contains(&spot.tier) || !tiers_seen.insert(&spot.tier) {
            continue;
        }
        match space.place_tier(taken, &waiting, &spot.tier) {
            Some((index, leader)) => {
                done[index] = true;
                placed.push(leader);
            }
            None => {
                exhausted.insert(spot.tier.clone());
            }
        }
    }
    for (&spot, &already) in waiting.iter().zip(&done) {
        if already || exhausted.contains(&spot.tier) {
            continue;
        }
        match space.place(taken, spot, Strictness::Clear) {
            Some(leader) => placed.push(leader),
            None => {
                exhausted.insert(spot.tier.clone());
            }
        }
    }
    placed.sort_by_key(|leader| leader.facet_id);
    placed
}
