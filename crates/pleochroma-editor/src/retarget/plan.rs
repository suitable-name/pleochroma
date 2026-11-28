//! The cheap, synchronous half of a retarget: which tiers move, where to, and what risk
//! the new angle carries in the target material.
//!
//! Nothing here solves the design, so the dialog can rebuild a [`RetargetPlan`] on every
//! slider tick. Everything that needs a solved stone (are the facets still valid, which
//! masts keep the girdle in place) is in [`super::check`].
//!
//! # How far the Shift goes
//!
//! The Shift moves the pavilion only as far as safety asks ([`shift_part`]). The change of
//! the critical angle is what every pavilion angle would move by to keep its margin exactly;
//! the Shift makes the smallest part of that change which leaves every pavilion facet at or
//! over its floor ([`pavilion_floor_deg`]): the target's critical angle plus the facet's own
//! margin, at most 2 degrees of it. A facet that read Safe stays Safe, one with less margin
//! keeps the margin it has, and no facet gets flatter. So a move to a material with a smaller
//! critical angle changes no angle at all ([`RetargetPlan::changes_nothing`]): every margin
//! only grows. Brilliance is the search's work, not the Shift's.
//!
//! That is the plan. The check that follows ([`super::check`]) puts the stone back on its
//! meets and can leave a facet a little short of its planned angle (in the census of
//! 2026-11-27 the deciding facet ended under its floor in 36 of 92 library rows, by 0.003
//! degrees in the median). So the check of a Shift plan ([`RetargetPlan::holds_floor`]) asks
//! again, for that much more, until the checked stone holds the floor, and a front end shows
//! the checked angles ([`RetargetPlan::with_checked`]).
//!
//! The whole change is [`build_plan`] (the Shift before 2026-11-27, and the arithmetic a part
//! is taken of); the Shift a front end shows is [`build_shift_plan`]. The measurement behind
//! the rule: over the first 200 library designs and five materials the whole change was the
//! least often valid of five sizes and cost the most brilliance against the unchanged design
//! (a median of 29 points for a critical angle that falls by 8 degrees or more).
//!
//! # What moves and what does not
//!
//! - A crown or pavilion tier at a real slope moves by the Shift's part of the critical-angle
//!   change (pavilion) or by [`CrownShift`]'s policy (crown): by default every crown angle
//!   follows the pavilion's vertical stretch ([`pavilion_stretch_at`]), so the stone keeps its
//!   silhouette and its table size. A shifted angle never crosses the horizontal,
//!   never gets flatter than [`MIN_RETARGET_ANGLE_DEG`] and never gets steeper than
//!   [`MAX_RETARGET_ANGLE_DEG`]; a row held at one of those limits says so.
//! - A flat tier (the table at `+0.0`, the culet at `-0.0`, any other horizontal plane) is
//!   listed so the cutter sees it stays put, but it is never moved: the angle of a flat
//!   plane has no critical-angle meaning, and shifting it would flip the table onto the
//!   pavilion side.
//! - Girdle tiers are not listed at all: they are structural, not optical.
//! - A tier whose angle follows a relation (`P2 = P1 - 2`) is listed too, but it is never
//!   shifted on its own: it moves with the tiers it reads. Its row carries the relation
//!   text in [`PlanRow::follows`], shows the angle the relation gives once the other rows
//!   have moved, and stays out of the proposal (the editor session works the relation out
//!   again when the retarget is applied, in the same undo step).
//!
//! # Risk
//!
//! A pavilion row reads the table-up critical-angle margin. A crown row reads the
//! crown-window estimate against the representative pavilion angle of the CANDIDATE
//! design (the one with every row's new angle in it), the same policy the tier table
//! uses. Flat rows carry no risk, and neither does a crown row of a design that has no
//! pavilion to measure it against.

use super::{
    CrownShift, RetargetMode, RetargetProposal, RetargetRow, build_notes,
    search::{PAVILION_MARGIN_CAP_DEG, pavilion_floor_deg},
};
use crate::view_model::row_format::representative_crown_and_pavilion_angles_deg;
use pleochroma::{
    geometry::meet_solver::{Block, classify_blocks},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, ResolvedMaterial, Risk, critical_angle_deg, crown_window_margin_deg,
    crown_windowing_risk, is_horizontal_angle,
    optics_hints::{
        AngleGuard, MAX_RETARGET_ANGLE_DEG, MIN_RETARGET_ANGLE_DEG, guard_retargeted_angle_deg,
    },
    retarget_angle_deg, tier_margin_deg, windowing_risk,
};

/// The note shown when the plan lists flat tiers.
const FLAT_TIERS_NOTE: &str =
    "Flat facets (the table and the culet) keep their angle: a retarget never tilts them.";

/// The note shown when a crown row carries the crown-window estimate (marked "est."): what
/// the estimate does and does not look at, in plain words.
const CROWN_ESTIMATE_NOTE: &str = "Crown margins marked est. are rough estimates. Each follows one ray down through the crown facet and onto the main pavilion facet on the same side of the stone, and nothing else, so read it as a guide, not a measurement.";

/// The smallest difference between a planned and a checked angle that [`RetargetPlan::with_checked`]
/// mentions in a note, in degrees: half the last digit the table shows.
const CHECKED_NOTE_DEG: f64 = 0.005;

/// The note of [`RetargetPlan::with_checked`] when the check turned a facet visibly.
const CHECKED_NOTE: &str = "The check puts the stone back on its meets, which turns some facets a little: the table shows the angles Apply commits.";

/// One tier's shifted angle, before and after the guard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShiftedAngle {
    /// The shift formula's own result, before the guard.
    pub raw_deg: f64,
    /// The angle the plan uses: `raw_deg` after [`guard_retargeted_angle_deg`].
    pub angle_deg: f64,
    /// What the guard did.
    pub guard: AngleGuard,
}

impl ShiftedAngle {
    /// A tier that is not shifted at all.
    const fn held(angle_deg: f64) -> Self {
        Self {
            raw_deg: angle_deg,
            angle_deg,
            guard: AngleGuard::Within,
        }
    }
}

/// A part of the whole critical-angle change this close to all of it is all of it.
const WHOLE_PART_SLACK: f64 = 1e-12;

/// How far over its floor the Shift puts the facet that decides its part, in degrees.
///
/// A billionth of a degree: no reading shows it, and it is far more than the rounding of the
/// arithmetic, which could otherwise leave that facet a hair under its floor, where a margin
/// shown as `2.00` reads Marginal. A facet that is already at least half of it over its floor
/// asks for no move, so the stone an earlier Shift made is left alone.
const FLOOR_SLACK_DEG: f64 = 1e-9;

/// The part of the whole critical-angle change the Shift makes, from `0.0` (no angle moves) to
/// `1.0` (every pavilion angle moves by the whole change).
///
/// It is the smallest part that puts every pavilion facet the Shift moves on its own (a real
/// slope, no relation to follow) over its floor ([`pavilion_floor_deg`], and
/// [`FLOOR_SLACK_DEG`] more). A facet with at least [`PAVILION_MARGIN_CAP_DEG`] of margin needs
/// the pavilion to move until it has that much again; a facet with less (or one that windows
/// already) needs the whole change, which keeps the margin it has. The shallowest facet decides.
///
/// `0.0` when the critical angle does not rise (every margin only grows) and for a design
/// without such a facet. Pure arithmetic: nothing is solved.
#[must_use]
pub fn shift_part(design: &Design, n_from: f64, n_to: f64) -> f64 {
    let turn = critical_angle_deg(n_to) - critical_angle_deg(n_from);
    if turn.is_nan() || turn <= 0.0 {
        return 0.0;
    }
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let mut part = 0.0_f64;
    for (index, tier) in design.tiers.iter().enumerate() {
        if blocks[index] != Block::Pavilion
            || is_horizontal_angle(tier.angle_deg)
            || design.relation_text(index).is_some()
        {
            continue;
        }
        // How far the facet is under its floor (negative: over it). Not a number: no claim.
        let short = pavilion_floor_deg(tier.angle_deg, n_from, n_to) - tier.angle_deg.abs();
        if short > -0.5 * FLOOR_SLACK_DEG {
            part = part.max((short + FLOOR_SLACK_DEG) / turn);
        }
    }
    if part >= 1.0 - WHOLE_PART_SLACK {
        1.0
    } else {
        part.max(0.0)
    }
}

/// `part` of the way from `old` to `whole`: exactly `whole` at a part of 1 and `old` at 0.
fn part_way(old: f64, whole: f64, part: f64) -> f64 {
    if part.to_bits() == 1.0_f64.to_bits() {
        whole
    } else if part <= 0.0 {
        old
    } else {
        (whole - old).mul_add(part, old)
    }
}

/// The pavilion's vertical stretch `s = tan(|P'|) / tan(|P|)` for the whole change of the
/// critical angle: [`pavilion_stretch_at`] at a part of 1.
#[must_use]
pub fn pavilion_stretch(design: &Design, n_from: f64, n_to: f64) -> f64 {
    pavilion_stretch_at(design, n_from, n_to, 1.0)
}

/// The pavilion's vertical stretch `s = tan(|P'|) / tan(|P|)`.
///
/// `P` is the design's representative pavilion angle (the main tier, else the steepest) and
/// `P'` the angle `part` of the critical-angle change gives it after the guard. A pavilion
/// turning about its girdle edge reaches `s` times as deep, so a crown that scales its tangents
/// by the same `s` keeps the stone's silhouette (see [`CrownShift`]).
///
/// `1.0` when the design has no pavilion, when the pavilion does not move (a part of 0, the
/// two indices are the same, or `P'` is bitwise `P`), or when `tan(|P|)` is not a finite
/// positive number. Pure arithmetic: nothing is solved.
#[must_use]
pub fn pavilion_stretch_at(design: &Design, n_from: f64, n_to: f64, part: f64) -> f64 {
    let Some(magnitude) = representative_crown_and_pavilion_angles_deg(design).1 else {
        return 1.0;
    };
    // `critical + (theta - critical)` need not give `theta` back to the last bit, so the
    // same-index case is told apart by the indices themselves.
    if n_from.to_bits() == n_to.to_bits() || part <= 0.0 {
        return 1.0;
    }
    let raw = part_way(
        -magnitude,
        retarget_angle_deg(-magnitude, n_from, n_to),
        part,
    );
    let (guarded, _) = guard_retargeted_angle_deg(-magnitude, raw);
    if guarded.abs().to_bits() == magnitude.to_bits() {
        return 1.0;
    }
    let before = magnitude.to_radians().tan();
    let after = guarded.abs().to_radians().tan();
    let stretch = after / before;
    if before.is_finite() && before > 0.0 && stretch.is_finite() && stretch > 0.0 {
        stretch
    } else {
        1.0
    }
}

/// The crown counterpart to the pavilion critical-angle shift -- see [`CrownShift`].
///
/// `stretch` is [`pavilion_stretch_at`] for the same `part`; only the follow-the-pavilion rule
/// reads it, and it holds the part already. The other two rules go `part` of their way.
fn raw_crown_angle(
    old_angle: f64,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
    part: f64,
) -> f64 {
    if crown.scale_by_ratio {
        part_way(
            old_angle,
            old_angle * critical_angle_deg(n_to) / critical_angle_deg(n_from),
            part,
        )
    } else if crown.follow_pavilion {
        // Nothing to stretch: hand the angle back as it was, not through `atan(tan(..))`.
        if stretch.to_bits() == 1.0_f64.to_bits() {
            return old_angle;
        }
        // Keep the side the way `retarget_angle_deg` does: `-0.0` is a pavilion marker.
        let sign = if old_angle.is_sign_negative() {
            -1.0
        } else {
            1.0
        };
        sign * (stretch * old_angle.abs().to_radians().tan())
            .atan()
            .to_degrees()
    } else {
        part_way(
            old_angle,
            crown.fraction.mul_add(
                critical_angle_deg(n_to) - critical_angle_deg(n_from),
                old_angle,
            ),
            part,
        )
    }
}

/// The shifted angle for one tier of `block` at the whole change of the critical angle:
/// [`shift_angle_at`] at a part of 1. `stretch` is the design's [`pavilion_stretch`] (pass
/// `1.0` for none).
#[must_use]
pub fn shift_angle(
    old_angle: f64,
    block: Block,
    n_from: f64,
    n_to: f64,
    crown: CrownShift,
    stretch: f64,
) -> ShiftedAngle {
    shift_angle_at(old_angle, block, (n_from, n_to), crown, stretch, 1.0)
}

/// The shifted angle for one tier of `block` at `part` of the change of the critical angle
/// (`indices` is `(n_from, n_to)`).
///
/// Girdle tiers and flat tiers come back unchanged: neither is ever shifted. At a part of 0
/// nothing is: the angle comes back as it is, without the guard. `stretch` is the design's
/// [`pavilion_stretch_at`] for the same part (pass `1.0` for none).
#[must_use]
pub fn shift_angle_at(
    old_angle: f64,
    block: Block,
    indices: (f64, f64),
    crown: CrownShift,
    stretch: f64,
    part: f64,
) -> ShiftedAngle {
    let (n_from, n_to) = indices;
    if block == Block::Girdle || is_horizontal_angle(old_angle) || part <= 0.0 {
        return ShiftedAngle::held(old_angle);
    }
    let raw_deg = if block == Block::Pavilion {
        part_way(old_angle, retarget_angle_deg(old_angle, n_from, n_to), part)
    } else {
        raw_crown_angle(old_angle, n_from, n_to, crown, stretch, part)
    };
    let (angle_deg, guard) = guard_retargeted_angle_deg(old_angle, raw_deg);
    ShiftedAngle {
        raw_deg,
        angle_deg,
        guard,
    }
}

/// One listed tier of a [`RetargetPlan`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    /// This tier's position in `design.tiers`.
    pub tier_index: usize,
    /// The tier's block (never `Block::Girdle`).
    pub block: Block,
    /// The tier's name.
    pub name: String,
    /// The tier's angle when the plan was built.
    pub old_angle: f64,
    /// The planned angle (equal to `old_angle` for a flat tier).
    pub new_angle: f64,
    /// `false` for a flat tier: listed, never moved.
    pub moves: bool,
    /// What the angle guard did to this row's shifted angle.
    pub guard: AngleGuard,
    /// The row's margin in the target material, when it has one: the critical-angle
    /// margin for a pavilion row, the crown-window estimate for a crown row.
    pub margin_deg: Option<f64>,
    /// The risk band of `margin_deg`.
    pub risk: Option<Risk>,
    /// `true` when `margin_deg` is the crown-window estimate rather than the plain
    /// critical-angle margin.
    pub margin_is_estimate: bool,
    /// The relation this tier's angle follows (`P1 - 2`), when it follows one. Such a row
    /// never `moves` on its own; `new_angle` is the angle the relation gives.
    pub follows: Option<String>,
}

impl PlanRow {
    /// The row as a [`RetargetRow`], the type the web app and the Optimize path use.
    ///
    /// A row with no margin (a crown row of a design with no pavilion) reads `0.0` and
    /// [`Risk::Safe`] there: that type has no way to say "not applicable".
    #[must_use]
    pub fn to_legacy(&self) -> RetargetRow {
        RetargetRow {
            tier_index: self.tier_index,
            block: self.block,
            name: self.name.clone(),
            old_angle: self.old_angle,
            new_angle: self.new_angle,
            margin_deg: self.margin_deg.unwrap_or(0.0),
            risk: self.risk.unwrap_or(Risk::Safe),
        }
    }
}

/// What [`build_plan`] returns: every listed tier, the target material, the two
/// refractive indices and the notes to show.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetPlan {
    /// One row per crown or pavilion tier (flat ones included), in schedule order.
    pub rows: Vec<PlanRow>,
    /// The resolved target material.
    pub target: ResolvedMaterial,
    /// The design's refractive index before the retarget.
    pub n_from: f64,
    /// The target's refractive index.
    pub n_to: f64,
    /// The crown policy the plan was built with.
    pub crown: CrownShift,
    /// The design's pavilion stretch ([`pavilion_stretch_at`]) for this move; `1.0` when
    /// there is nothing to stretch.
    pub stretch: f64,
    /// The part of the change of the critical angle the pavilion moves by: `1.0` the whole
    /// change, `0.0` nothing ([`shift_part`] for the Shift's own plan). A plan made by
    /// [`Self::with_angles`] keeps the part of the plan it was made from.
    pub part: f64,
    /// Whether the check of this plan holds the pavilion floor: `true` for the Shift's own
    /// plan ([`build_shift_plan_from`]), whose promise is that no pavilion facet ends under its
    /// floor ([`pavilion_floor_deg`]); `false` for a plan of a given part ([`build_plan_at`]),
    /// which the census measures as it is. See `check::shift_attempt`.
    pub holds_floor: bool,
    /// Plain-English notes: the material move, rows the guard held, the flat tiers, the
    /// tiers that follow a relation.
    pub notes: Vec<String>,
    /// Why the tiers that follow a relation could not follow it once the others had moved
    /// (the result is not a facet angle, or the relations read each other in a loop).
    /// `None` when there are no relations, or they all work out.
    pub relation_error: Option<String>,
}

impl RetargetPlan {
    /// How many rows move on their own (the tiers a search may vary).
    #[must_use]
    pub fn moving_count(&self) -> usize {
        self.rows.iter().filter(|row| row.moves).count()
    }

    /// `(tier_index, angle)` of every moving row at `fraction` of the way from its old
    /// angle to its planned one (`0.0` is the design as it is, `1.0` the plan).
    ///
    /// Both ends are inside the allowed range and on the same side of the horizontal, so
    /// every point between them is too.
    #[must_use]
    pub fn moving_angles_at(&self, fraction: f64) -> Vec<(usize, f64)> {
        self.rows
            .iter()
            .filter(|row| row.moves)
            .map(|row| {
                (
                    row.tier_index,
                    (row.new_angle - row.old_angle).mul_add(fraction, row.old_angle),
                )
            })
            .collect()
    }

    /// This plan with the angles in `angles` (`(tier_index, angle)`) in place of the
    /// planned ones, for showing a result that came from somewhere other than the shift
    /// formula (an Optimize candidate).
    ///
    /// A moving row that `angles` does not name keeps its old angle. The tiers that follow
    /// a relation, the margins and the risks are worked out again for the new angles; the
    /// notes are rebuilt (the shift guard's notes do not apply).
    #[must_use]
    pub fn with_angles(&self, design: &Design, angles: &[(usize, f64)]) -> Self {
        let mut rows = self.rows.clone();
        for row in &mut rows {
            if row.moves {
                row.new_angle = angles
                    .iter()
                    .find(|&&(index, _)| index == row.tier_index)
                    .map_or(row.old_angle, |&(_, angle)| angle);
                row.guard = AngleGuard::Within;
            }
            if row.moves || row.follows.is_some() {
                row.margin_deg = None;
                row.risk = None;
                row.margin_is_estimate = false;
            }
        }
        let relation_error = complete_rows(design, &mut rows, self.n_to);
        // The angles do not come from the shift formula, so the crown-follows-pavilion
        // note does not apply: no stretch is passed.
        let mut notes = build_notes(RetargetMode::Shift, self.n_from, self.n_to, self.crown, 1.0);
        if rows.iter().any(|row| !row.moves && row.follows.is_none()) {
            notes.push(FLAT_TIERS_NOTE.to_string());
        }
        push_crown_estimate_note(&mut notes, &rows);
        notes.extend(relation_notes(
            &rows,
            &tier_display_names(design),
            relation_error.as_deref(),
        ));
        Self {
            rows,
            target: self.target.clone(),
            n_from: self.n_from,
            n_to: self.n_to,
            crown: self.crown,
            stretch: self.stretch,
            part: self.part,
            holds_floor: self.holds_floor,
            notes,
            relation_error,
        }
    }

    /// This plan with the angles of the checked stone `checked` in place of the planned ones:
    /// the rows a front end shows once the check has run, so they read what Apply commits.
    ///
    /// The check puts the stone back on its meets and may turn a facet a little away from its
    /// planned angle. Every moving row and every row that follows a relation takes its tier's
    /// angle in `checked`, and its margin and risk are worked out again; the guard marks and the
    /// notes stay, and a note says so when a row moved by more than the table shows
    /// ([`CHECKED_NOTE_DEG`]). A row whose tier `checked` does not have keeps its planned angle.
    #[must_use]
    pub fn with_checked(&self, design: &Design, checked: &Design) -> Self {
        let mut rows = self.rows.clone();
        let mut moved = false;
        for row in &mut rows {
            if !(row.moves || row.follows.is_some()) {
                continue;
            }
            let Some(tier) = checked.tiers.get(row.tier_index) else {
                continue;
            };
            moved |= (tier.angle_deg - row.new_angle).abs() >= CHECKED_NOTE_DEG;
            row.new_angle = tier.angle_deg;
        }
        fill_risks(design, &mut rows, self.n_to);
        let mut notes = self.notes.clone();
        if moved {
            notes.push(CHECKED_NOTE.to_string());
        }
        Self {
            rows,
            notes,
            ..self.clone()
        }
    }

    /// `true` when the plan gives every row the angle it has, to the last bit: there is no
    /// angle to move (the Shift into a material with a smaller critical angle, see
    /// [`shift_part`]), so applying it changes the material and nothing else.
    #[must_use]
    pub fn changes_nothing(&self) -> bool {
        self.rows
            .iter()
            .all(|row| row.new_angle.to_bits() == row.old_angle.to_bits())
    }

    /// The rows that actually move, as a [`RetargetProposal`].
    #[must_use]
    pub fn proposal(&self) -> RetargetProposal {
        RetargetProposal {
            rows: self
                .rows
                .iter()
                .filter(|row| row.moves)
                .map(PlanRow::to_legacy)
                .collect(),
            target: self.target.clone(),
            notes: self.notes.clone(),
        }
    }

    /// `(tier_index, new_angle)` of every row that moves.
    #[must_use]
    pub fn moving_angles(&self) -> Vec<(usize, f64)> {
        self.rows
            .iter()
            .filter(|row| row.moves)
            .map(|row| (row.tier_index, row.new_angle))
            .collect()
    }

    /// `true` when no row moves, so there is nothing to apply.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(|row| !row.moves)
    }
}

/// The margin, risk and whether the margin is the crown estimate, for one row.
///
/// `pavilion_partner_deg` is the representative pavilion angle of the candidate design.
/// `None` for a girdle row, and for a crown row when there is no pavilion partner.
#[must_use]
pub fn margin_and_risk(
    block: Block,
    angle_deg: f64,
    n_to: f64,
    pavilion_partner_deg: Option<f64>,
) -> Option<(f64, Risk, bool)> {
    match block {
        Block::Pavilion => Some((
            tier_margin_deg(angle_deg, n_to),
            windowing_risk(angle_deg, n_to),
            false,
        )),
        Block::Crown => pavilion_partner_deg.map(|partner| {
            (
                crown_window_margin_deg(partner, angle_deg, n_to),
                crown_windowing_risk(partner, angle_deg, n_to),
                true,
            )
        }),
        Block::Girdle => None,
    }
}

/// The representative pavilion angle of `design` once every `(tier_index, angle)` of
/// `angles` is applied to a copy of it -- the partner a crown row's risk is read against.
#[must_use]
pub fn pavilion_partner_after(design: &Design, angles: &[(usize, f64)]) -> Option<f64> {
    let mut candidate = design.clone();
    for &(index, angle) in angles {
        if let Some(tier) = candidate.tiers.get_mut(index) {
            tier.angle_deg = angle;
        }
    }
    representative_crown_and_pavilion_angles_deg(&candidate).1
}

/// Sets every moving row's margin and risk, against the candidate design's pavilion.
fn fill_risks(design: &Design, rows: &mut [PlanRow], n_to: f64) {
    let angles: Vec<(usize, f64)> = rows
        .iter()
        .map(|row| (row.tier_index, row.new_angle))
        .collect();
    let partner = pavilion_partner_after(design, &angles);
    for row in rows
        .iter_mut()
        .filter(|row| row.moves || row.follows.is_some())
    {
        if let Some((margin, risk, estimate)) =
            margin_and_risk(row.block, row.new_angle, n_to, partner)
        {
            row.margin_deg = Some(margin);
            row.risk = Some(risk);
            row.margin_is_estimate = estimate;
        }
    }
}

/// Gives every row that follows a relation the angle its relation produces once the other
/// rows have their new angles. Returns the reason when the relations cannot be satisfied
/// (the followers then keep their old angle).
fn follow_relations(design: &Design, rows: &mut [PlanRow]) -> Option<String> {
    if rows.iter().all(|row| row.follows.is_none()) {
        return None;
    }
    let mut candidate = design.clone();
    for row in rows.iter().filter(|row| row.follows.is_none()) {
        if let Some(tier) = candidate.tiers.get_mut(row.tier_index) {
            tier.angle_deg = row.new_angle;
        }
    }
    match candidate.evaluate_relations() {
        Ok(updates) => {
            for (index, angle) in updates {
                if let Some(row) = rows.iter_mut().find(|row| row.tier_index == index) {
                    row.new_angle = angle;
                }
            }
            None
        }
        Err(error) => Some(error.to_string()),
    }
}

/// Works out the followers' angles, then every listed margin and risk. Returns what
/// [`follow_relations`] returns.
fn complete_rows(design: &Design, rows: &mut [PlanRow], n_to: f64) -> Option<String> {
    let relation_error = follow_relations(design, rows);
    fill_risks(design, rows, n_to);
    relation_error
}

/// The name a person reads for every tier of `design`, in schedule order.
///
/// The tier's own name, or its standard code (`P1`, `C2`, `T`) when the name is empty or an
/// old-style label (`1`, `A`). The same rule as the tier table's NAME column.
#[must_use]
pub fn tier_display_names(design: &Design) -> Vec<String> {
    let labels = pleochroma_cut_core::compute_tier_labels(&design.tiers);
    design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            if tier.name.trim().is_empty() || pleochroma_cut_core::is_legacy_123_abc(&tier.name) {
                labels
                    .get(index)
                    .map_or_else(|| tier.name.clone(), |label| label.code.clone())
            } else {
                tier.name.clone()
            }
        })
        .collect()
}

/// The name a person reads for tier `index` of `design` ([`tier_display_names`]), or
/// [`Design::relation_label`] (`tier 7`) when there is no such tier.
#[must_use]
pub fn tier_display_name(design: &Design, index: usize) -> String {
    tier_display_names(design)
        .into_iter()
        .nth(index)
        .unwrap_or_else(|| design.relation_label(index))
}

/// The notes about tiers that follow a relation: one line per follower, and the reason
/// when the relations cannot be satisfied. `names` is [`tier_display_names`].
fn relation_notes(rows: &[PlanRow], names: &[String], relation_error: Option<&str>) -> Vec<String> {
    let mut notes: Vec<String> = rows
        .iter()
        .filter_map(|row| {
            row.follows.as_ref().map(|relation| {
                let name = names.get(row.tier_index).unwrap_or(&row.name);
                format!("{name} follows {relation}, so it moves with the tiers it reads.")
            })
        })
        .collect();
    if let Some(error) = relation_error {
        notes.push(format!(
            "A tier that follows a relation cannot follow it after this change: {}",
            error.trim_end_matches('.')
        ));
    }
    notes
}

/// Adds [`CROWN_ESTIMATE_NOTE`] when any row's margin is the crown-window estimate.
fn push_crown_estimate_note(notes: &mut Vec<String>, rows: &[PlanRow]) {
    if rows.iter().any(|row| row.margin_is_estimate) {
        notes.push(CROWN_ESTIMATE_NOTE.to_string());
    }
}

/// The note that explains why a row was held at a limit, if it was. The held angle is
/// written as a magnitude, like every angle a person reads.
fn guard_note(name: &str, old_angle: f64, shifted: &ShiftedAngle) -> Option<String> {
    let held = shifted.angle_deg.abs();
    match shifted.guard {
        AngleGuard::Within => None,
        AngleGuard::HeldAtMinimum => {
            let sign = if old_angle.is_sign_negative() {
                -1.0
            } else {
                1.0
            };
            if shifted.raw_deg * sign <= 0.0 {
                Some(format!(
                    "{name}: the shift would tilt it past the horizontal, so it is held at {held:.2}\u{b0}."
                ))
            } else {
                Some(format!(
                    "{name}: the shift would make it flatter than {MIN_RETARGET_ANGLE_DEG:.0}\u{b0}, so it is held at {held:.2}\u{b0}."
                ))
            }
        }
        AngleGuard::HeldAtMaximum => Some(format!(
            "{name}: the shift would make it steeper than {MAX_RETARGET_ANGLE_DEG:.1}\u{b0}, so it is held at {held:.2}\u{b0}."
        )),
    }
}

/// [`build_plan`] with the "from" index already resolved.
#[must_use]
pub fn build_plan_from(
    design: &Design,
    n_from: f64,
    target: &ResolvedMaterial,
    crown: CrownShift,
) -> RetargetPlan {
    build_plan_at(design, n_from, target, crown, 1.0)
}

/// What the Shift's part note says: how far the pavilion moves, and why no further.
///
/// `turn` is the change of the critical angle in degrees, `part` the Shift's part of it
/// ([`shift_part`]). The sentences are the same in every front end, so they name no button.
fn part_note(part: f64, turn: f64) -> String {
    if part <= 0.0 {
        let why = if turn > 0.0 {
            format!(
                "every pavilion facet stays at least {PAVILION_MARGIN_CAP_DEG:.0} degrees over the new critical angle"
            )
        } else if turn < 0.0 {
            "the critical angle gets smaller, so every pavilion facet has more margin than it had"
                .to_string()
        } else {
            "the critical angle stays where it is".to_string()
        };
        format!(
            "No angle has to move: {why}. The Shift changes the material only; Optimize looks for more brilliance."
        )
    } else if part.to_bits() == 1.0_f64.to_bits() {
        format!(
            "The pavilion moves by the whole {turn:.2} degrees the critical angle moves: one of its facets has less than {PAVILION_MARGIN_CAP_DEG:.0} degrees of margin and keeps exactly what it has."
        )
    } else {
        format!(
            "The pavilion moves by {:.2} of the {turn:.2} degrees the critical angle moves: as far as its shallowest facet needs to stay {PAVILION_MARGIN_CAP_DEG:.0} degrees over the new critical angle, and no further.",
            part * turn
        )
    }
}

/// [`build_shift_plan`] with the "from" index already resolved.
#[must_use]
pub fn build_shift_plan_from(
    design: &Design,
    n_from: f64,
    target: &ResolvedMaterial,
    crown: CrownShift,
) -> RetargetPlan {
    let part = shift_part(design, n_from, target.n_d);
    let mut plan = build_plan_at(design, n_from, target, crown, part);
    plan.holds_floor = true;
    let turn = critical_angle_deg(target.n_d) - critical_angle_deg(n_from);
    // Right after the line that names the two indices, before the notes on single rows.
    let at = plan.notes.len().min(1);
    plan.notes.insert(at, part_note(part, turn));
    plan
}

/// Builds the plan of the Shift for `design` against `target`: the plan a front end shows and
/// applies.
///
/// The pavilion moves only as far as safety asks ([`shift_part`]), which is no angle at all
/// when the critical angle gets smaller. The "from" index resolves through
/// [`Design::effective_refractive_index_with`] against `custom_materials`, exactly as
/// [`super::build_proposal`] does.
#[must_use]
pub fn build_shift_plan(
    design: &Design,
    target: &ResolvedMaterial,
    crown: CrownShift,
    custom_materials: &[GemMaterial],
) -> RetargetPlan {
    build_shift_plan_from(
        design,
        design.effective_refractive_index_with(custom_materials),
        target,
        crown,
    )
}

/// The plan that moves every pavilion angle by `part` of the change of the critical angle
/// (`0.0` none, `1.0` all of it) and the crown by its policy for that part, with the "from"
/// index already resolved.
///
/// [`build_shift_plan_from`] gives it the part the design needs; [`build_plan_from`] the whole
/// change; the census's `--shift-part` any part, to measure what a size does.
#[must_use]
pub fn build_plan_at(
    design: &Design,
    n_from: f64,
    target: &ResolvedMaterial,
    crown: CrownShift,
    part: f64,
) -> RetargetPlan {
    let n_to = target.n_d;
    let blocks = classify_blocks(&design.meet_tier_inputs());
    let stretch = pavilion_stretch_at(design, n_from, n_to, part);
    let mut notes = build_notes(RetargetMode::Shift, n_from, n_to, crown, stretch);
    let names = tier_display_names(design);
    let mut rows = Vec::new();
    let mut any_flat = false;
    for (index, tier) in design.tiers.iter().enumerate() {
        let block = blocks[index];
        if block == Block::Girdle {
            continue;
        }
        let follows = design.relation_text(index);
        let flat = is_horizontal_angle(tier.angle_deg);
        // A tier that follows a relation is never shifted on its own.
        let shifted = if follows.is_some() {
            ShiftedAngle::held(tier.angle_deg)
        } else {
            shift_angle_at(tier.angle_deg, block, (n_from, n_to), crown, stretch, part)
        };
        any_flat |= flat;
        if follows.is_none()
            && let Some(note) = guard_note(&names[index], tier.angle_deg, &shifted)
        {
            notes.push(note);
        }
        rows.push(PlanRow {
            tier_index: index,
            block,
            name: tier.name.clone(),
            old_angle: tier.angle_deg,
            new_angle: shifted.angle_deg,
            moves: follows.is_none() && !flat,
            guard: shifted.guard,
            margin_deg: None,
            risk: None,
            margin_is_estimate: false,
            follows,
        });
    }
    if any_flat {
        notes.push(FLAT_TIERS_NOTE.to_string());
    }
    let relation_error = complete_rows(design, &mut rows, n_to);
    push_crown_estimate_note(&mut notes, &rows);
    notes.extend(relation_notes(&rows, &names, relation_error.as_deref()));
    RetargetPlan {
        rows,
        target: target.clone(),
        n_from,
        n_to,
        crown,
        stretch,
        part,
        holds_floor: false,
        notes,
        relation_error,
    }
}

/// Builds the plan that moves the pavilion of `design` by the WHOLE change of the critical
/// angle against `target`.
///
/// Every pavilion facet keeps its margin exactly. It is the arithmetic the Shift takes a part
/// of; the Shift itself is [`build_shift_plan`]. The "from" index resolves through
/// [`Design::effective_refractive_index_with`] against `custom_materials`, exactly as
/// [`super::build_proposal`] does.
#[must_use]
pub fn build_plan(
    design: &Design,
    target: &ResolvedMaterial,
    crown: CrownShift,
    custom_materials: &[GemMaterial],
) -> RetargetPlan {
    build_plan_from(
        design,
        design.effective_refractive_index_with(custom_materials),
        target,
        crown,
    )
}

/// Legacy rows for tiers whose final angles come from somewhere other than the shift
/// formula (the Optimize search).
///
/// `entries` is `(tier_index, block, new_angle)` per tier; each row's `old_angle` is read
/// from `original`, and its risk from the design with every entry's angle applied.
#[must_use]
pub fn legacy_rows(
    original: &Design,
    entries: &[(usize, Block, f64)],
    n_to: f64,
) -> Vec<RetargetRow> {
    let angles: Vec<(usize, f64)> = entries
        .iter()
        .map(|&(index, _, angle)| (index, angle))
        .collect();
    let partner = pavilion_partner_after(original, &angles);
    entries
        .iter()
        .map(|&(index, block, new_angle)| {
            let (margin, risk, _) = margin_and_risk(block, new_angle, n_to, partner).unwrap_or((
                0.0,
                Risk::Safe,
                false,
            ));
            RetargetRow {
                tier_index: index,
                block,
                name: original.tiers[index].name.clone(),
                old_angle: original.tiers[index].angle_deg,
                new_angle,
                margin_deg: margin,
                risk,
            }
        })
        .collect()
}

#[cfg(test)]
mod guard_note_tests {
    use super::*;

    fn shifted(raw_deg: f64, angle_deg: f64, guard: AngleGuard) -> ShiftedAngle {
        ShiftedAngle {
            raw_deg,
            angle_deg,
            guard,
        }
    }

    #[test]
    fn a_pavilion_row_held_at_the_steep_limit_reads_the_held_angle_as_positive() {
        let note = guard_note(
            "P1",
            -88.0,
            &shifted(-92.0, -MAX_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMaximum),
        );
        assert_eq!(
            note.as_deref(),
            Some(
                "P1: the shift would make it steeper than 89.5\u{b0}, so it is held at 89.50\u{b0}."
            )
        );
    }

    #[test]
    fn a_pavilion_row_held_at_the_flat_limit_reads_the_held_angle_as_positive() {
        // Stored as -3 degrees, the raw shift stays on the same side but is flatter than 1.
        let flatter = guard_note(
            "P1",
            -3.0,
            &shifted(-0.5, -MIN_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMinimum),
        );
        assert_eq!(
            flatter.as_deref(),
            Some("P1: the shift would make it flatter than 1\u{b0}, so it is held at 1.00\u{b0}.")
        );
        // The raw shift crosses to the other side of the horizontal.
        let crossed = guard_note(
            "P1",
            -3.0,
            &shifted(0.4, -MIN_RETARGET_ANGLE_DEG, AngleGuard::HeldAtMinimum),
        );
        assert_eq!(
            crossed.as_deref(),
            Some("P1: the shift would tilt it past the horizontal, so it is held at 1.00\u{b0}.")
        );
    }

    #[test]
    fn a_row_within_the_limits_has_no_note() {
        assert_eq!(guard_note("P1", -40.0, &ShiftedAngle::held(-40.0)), None);
    }

    #[test]
    fn display_names_turn_old_style_names_into_codes_and_keep_descriptive_ones() {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

        let tier = |name: &str, angle_deg: f64| ConstraintTier {
            angle_deg,
            name: name.to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        };
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::default(),
            vec![
                tier("Pavilion Main", -41.0),
                tier("1", -38.0),
                tier("", 32.0),
            ],
        );
        let names = tier_display_names(&design);
        let labels = pleochroma_cut_core::compute_tier_labels(&design.tiers);
        assert_eq!(names[0], "Pavilion Main", "a descriptive name stays");
        assert_eq!(
            names[1], labels[1].code,
            "an old-style name becomes the code"
        );
        assert_eq!(names[2], labels[2].code, "an empty name becomes the code");
        assert!(
            names[1].starts_with('P') && names[2].starts_with('C'),
            "{names:?}"
        );
    }
}
