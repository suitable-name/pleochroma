//! The rows of a plan and the plan itself: what each row moves by, its angle guard, its
//! margin and risk, and the tiers that follow a relation.

use super::{
    PlanTarget,
    notes::{
        CHECKED_NOTE, CHECKED_NOTE_DEG, FLAT_TIERS_NOTE, STEEP_TIERS_NOTE,
        push_crown_estimate_note, relation_notes,
    },
    tier_display_names,
};
use crate::{
    material_lookup::usable_refractive_index,
    retarget::{CrownShift, RetargetMode, RetargetProposal, RetargetRow, notes_for_valid_indices},
    view_model::row_format::representative_pavilion_angle_of,
};
use pleochroma::geometry::meet_solver::{Block, classify_blocks};
use pleochroma_cut_core::{
    Design, Risk, crown_window_margin_deg, crown_windowing_risk, is_horizontal_angle,
    optics_hints::AngleGuard, optimize::angle_is_variable, tier_margin_deg, windowing_risk,
};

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
    /// An independent angle eligible for Optimize and the risk display. Shift may
    /// leave it unchanged. Only actual deltas enter [`RetargetPlan::moving_angles`].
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

/// What [`super::build_plan`] returns: every listed tier, the target material, the two
/// refractive indices and the notes to show.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetPlan {
    /// One row per crown or pavilion tier (flat and steep ones included), in schedule order.
    pub rows: Vec<PlanRow>,
    /// The resolved target material.
    pub target: PlanTarget,
    /// The design's refractive index before the retarget.
    pub(crate) n_from: f64,
    /// The target's refractive index.
    pub(crate) n_to: f64,
    /// The crown policy the plan was built with.
    pub crown: CrownShift,
    /// The design's pavilion stretch ([`super::pavilion_stretch_at`]) for this move; `1.0`
    /// when there is nothing to stretch.
    pub stretch: f64,
    /// The part of the change of the critical angle the pavilion moves by: `1.0` the whole
    /// change, `0.0` nothing ([`super::shift_part`] for the Shift's own plan). A plan made by
    /// [`Self::with_angles`] keeps the part of the plan it was made from.
    pub part: f64,
    /// Whether the check of this plan holds the pavilion floor: `true` for the Shift's own
    /// plan ([`super::build_shift_plan_from`]), whose promise is that no pavilion facet ends
    /// under its floor ([`super::pavilion_floor_deg`]); `false` for a plan of a given part
    /// ([`super::build_plan_at`]) or independent Optimize angles ([`Self::with_angles`]). See
    /// `check::shift_attempt`.
    pub holds_floor: bool,
    /// Why a Shift preview cannot be applied, including an inconclusive search.
    /// The rows still show the attempted angles and their actual risks.
    pub floor_error: Option<String>,
    /// Plain-English notes: the material move, rows the guard held, the flat tiers, the
    /// tiers at 89.5 degrees or steeper, the tiers that follow a relation.
    pub notes: Vec<String>,
    /// Why the tiers that follow a relation could not follow it once the others had moved
    /// (the result is not a facet angle, or the relations read each other in a loop).
    /// `None` when there are no relations, or they all work out.
    pub relation_error: Option<String>,
}

impl RetargetPlan {
    /// The source refractive index used to plan the geometry.
    #[must_use]
    pub const fn n_from(&self) -> f64 {
        self.n_from
    }

    /// The target refractive index used for angles and margins.
    #[must_use]
    pub const fn n_to(&self) -> f64 {
        self.n_to
    }

    /// Measure every governed facet against its source floor. Passing no candidate
    /// measures the preview. A missing, nonfinite or flipped angle cannot be certified.
    pub(in crate::retarget) fn shortfalls<'a>(
        &'a self,
        checked: Option<&'a Design>,
    ) -> impl Iterator<Item = (usize, f64)> + 'a {
        self.rows.iter().filter_map(move |row| {
            if !self.holds_floor
                || row.block != Block::Pavilion
                || !angle_is_variable(row.old_angle)
                || tier_margin_deg(row.old_angle, self.n_from) < 0.0
            {
                return None;
            }
            let angle = checked.map_or(Some(row.new_angle), |stone| {
                stone.tiers.get(row.tier_index).map(|tier| tier.angle_deg)
            });
            let floor = super::pavilion_floor_deg(row.old_angle, self.n_from, self.n_to);
            let short = match angle {
                Some(angle)
                    if angle.is_finite()
                        && floor.is_finite()
                        && angle.is_sign_negative() == row.old_angle.is_sign_negative() =>
                {
                    floor - angle.abs()
                }
                _ => f64::INFINITY,
            };
            (short > 0.0).then_some((row.tier_index, short))
        })
    }

    /// The largest actual shortfall, named against the original tier list.
    pub(in crate::retarget) fn floor_issue(
        &self,
        design: &Design,
        checked: Option<&Design>,
    ) -> Option<String> {
        let (index, short) = self
            .shortfalls(checked)
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        let name = super::tier_display_name(design, index);
        let stage = if checked.is_some() {
            "checked stone"
        } else {
            "preview"
        };
        if !short.is_finite() {
            return Some(format!(
                "The {stage} has no usable angle for {name} to check against its pavilion floor."
            ));
        }
        let amount = if short < 1e-6 {
            "less than 0.000001".to_owned()
        } else {
            format!("{short:.6}")
        };
        Some(format!(
            "In the {stage}, {name} is {amount}° below its pavilion floor."
        ))
    }

    /// A preview refusal still applies. Report the checked deficit too when the
    /// stone changed, so the preview's numbers cannot be mistaken for its angles.
    pub(in crate::retarget) fn checked_floor_issue(
        &self,
        design: &Design,
        checked: &Design,
    ) -> Option<String> {
        if self.floor_error.is_some() && self.shortfalls(None).eq(self.shortfalls(Some(checked))) {
            return None;
        }
        self.floor_issue(design, Some(checked))
    }

    /// How many independent tiers a search may vary, including those held by Shift.
    #[must_use]
    pub fn moving_count(&self) -> usize {
        self.rows.iter().filter(|row| row.moves).count()
    }

    /// Independent changes at `fraction` of the way to the plan. Omit a step
    /// that rounds back to the original angle, including every row at `0.0`.
    ///
    /// Both ends are inside the allowed range and on the same side of the horizontal, so
    /// every point between them is too.
    #[must_use]
    pub fn moving_angles_at(&self, fraction: f64) -> Vec<(usize, f64)> {
        self.rows
            .iter()
            .filter(|row| row.moves)
            .filter_map(|row| {
                let angle = if fraction == 1.0 {
                    row.new_angle
                } else {
                    (row.new_angle - row.old_angle).mul_add(fraction, row.old_angle)
                };
                (angle.to_bits() != row.old_angle.to_bits()).then_some((row.tier_index, angle))
            })
            .collect()
    }

    /// This plan with the angles in `angles` (`(tier_index, angle)`) in place of the
    /// planned ones, for showing a result that came from somewhere other than the shift
    /// formula (an Optimize candidate).
    ///
    /// A moving row that `angles` does not name keeps its old angle. A tier that follows a
    /// relation starts from its old angle again, so when the relations cannot be satisfied
    /// its row shows the old angle and never a previous plan's. The margins and the risks
    /// are worked out again for the new angles; the notes are rebuilt (the shift guard's
    /// notes do not apply).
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
            if row.follows.is_some() {
                // `complete_rows` gives the follower the angle its relation produces; when
                // the relations fail it keeps this old angle.
                row.new_angle = row.old_angle;
            }
            if row.moves || row.follows.is_some() {
                row.margin_deg = None;
                row.risk = None;
                row.margin_is_estimate = false;
            }
        }
        let blocks = classify_blocks(&design.meet_tier_inputs());
        let relation_error = complete_rows(design, &blocks, &mut rows, self.n_to);
        // The angles do not come from the shift formula, so the crown-follows-pavilion
        // note does not apply: no stretch is passed.
        let mut notes =
            notes_for_valid_indices(RetargetMode::Shift, self.n_from, self.n_to, self.crown, 1.0);
        if rows.iter().any(|row| is_horizontal_angle(row.old_angle)) {
            notes.push(FLAT_TIERS_NOTE.to_string());
        }
        if rows
            .iter()
            .any(|row| !is_horizontal_angle(row.old_angle) && !angle_is_variable(row.old_angle))
        {
            notes.push(STEEP_TIERS_NOTE.to_string());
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
            holds_floor: false,
            floor_error: None,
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
    /// An invalid relation leaves all planned angles in place and reports the error.
    #[must_use]
    pub fn with_checked(&self, design: &Design, checked: &Design) -> Self {
        if let Err(error) = crate::session::check_delivered_relations(checked) {
            let text = crate::edit_error_text::materialize_error_text(checked, &error);
            let mut refused = self.clone();
            refused.relation_error = Some(text.clone());
            refused.notes.push(text);
            return refused;
        }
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
        let blocks = classify_blocks(&design.meet_tier_inputs());
        fill_risks(design, &blocks, &mut rows, self.n_to);
        let mut notes = self.notes.clone();
        let mut floor_error = self.floor_error.clone();
        if let Some(error) = self.checked_floor_issue(design, checked) {
            notes.push(error.clone());
            floor_error.get_or_insert(error);
        } else if moved && floor_error.is_none() {
            notes.push(CHECKED_NOTE.to_string());
        }
        Self {
            rows,
            floor_error,
            notes,
            ..self.clone()
        }
    }

    /// [`Self::with_checked`] for a checked result that arrives as the angles it commits
    /// (`(tier_index, angle)`) instead of as a design: a proposal from the web Worker.
    ///
    /// The stone is `design` with those angles and every follower where its relation puts it.
    #[must_use]
    pub fn with_delivered_angles(&self, design: &Design, angles: &[(usize, f64)]) -> Self {
        let mut delivered = design.clone();
        for &(index, angle) in angles {
            if let Some(tier) = delivered.tiers.get_mut(index) {
                tier.angle_deg = angle;
            }
        }
        // A relation that fails leaves its follower; `with_checked` then says why.
        if let Ok(followers) = crate::session::checked_relations(&delivered) {
            for (index, angle) in followers {
                delivered.tiers[index].angle_deg = angle;
            }
        }
        self.with_checked(design, &delivered)
    }

    /// `true` when the plan gives every row the angle it has, to the last bit: there is no
    /// angle to move (the Shift into a material with a smaller critical angle, see
    /// [`super::shift_part`]), so applying it changes the material and nothing else.
    #[must_use]
    pub fn changes_nothing(&self) -> bool {
        self.rows
            .iter()
            .all(|row| row.new_angle.to_bits() == row.old_angle.to_bits())
    }

    /// The legacy proposal lists eligible rows even when their angles stay
    /// fixed. A refused Shift keeps its notes and supplies no angles to apply.
    #[must_use]
    pub fn proposal(&self) -> RetargetProposal {
        RetargetProposal {
            rows: self
                .rows
                .iter()
                .filter(|row| {
                    row.moves
                        && self.floor_error.is_none()
                        && !(self.holds_floor && self.relation_error.is_some())
                })
                .map(PlanRow::to_legacy)
                .collect(),
            target: self.target.clone(),
            notes: self.notes.clone(),
        }
    }

    /// `(tier_index, new_angle)` for independent angles that change bit for bit.
    #[must_use]
    pub fn moving_angles(&self) -> Vec<(usize, f64)> {
        self.moving_angles_at(1.0)
    }

    /// `true` when there is no independent angle a search may vary.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(|row| !row.moves)
    }
}

/// The margin, risk and whether the margin is the crown estimate, for one row.
///
/// `pavilion_partner_deg` is the representative pavilion angle of the candidate design.
/// `None` for an unusable index, a girdle row or a crown row without a pavilion partner.
#[must_use]
pub fn margin_and_risk(
    block: Block,
    angle_deg: f64,
    n_to: f64,
    pavilion_partner_deg: Option<f64>,
) -> Option<(f64, Risk, bool)> {
    if !usable_refractive_index(n_to) {
        return None;
    }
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
/// `angles` is applied -- the partner a crown row's risk is read against.
///
/// The design is read in place: a later entry for the same tier wins, as it would on a copy.
#[must_use]
pub fn pavilion_partner_after(design: &Design, angles: &[(usize, f64)]) -> Option<f64> {
    let blocks = classify_blocks(&design.meet_tier_inputs());
    representative_pavilion_angle_of(design, &blocks, angles)
}

/// Sets every moving row's margin and risk, against the candidate design's pavilion angle read
/// from `blocks` (the [`classify_blocks`] result for `design`) and the rows' new angles.
fn fill_risks(design: &Design, blocks: &[Block], rows: &mut [PlanRow], n_to: f64) {
    let angles: Vec<(usize, f64)> = rows
        .iter()
        .map(|row| (row.tier_index, row.new_angle))
        .collect();
    let partner = representative_pavilion_angle_of(design, blocks, &angles);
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
/// rows have their new angles. Returns the reason when the relations cannot be satisfied;
/// the followers then keep the angle they came in with, which `build_plan_at` and
/// `with_angles` set to the old angle.
fn follow_relations(design: &Design, rows: &mut [PlanRow]) -> Option<String> {
    if design.tier_relations.is_empty() {
        return None;
    }
    let mut candidate = design.clone();
    for row in rows.iter().filter(|row| row.follows.is_none()) {
        if let Some(tier) = candidate.tiers.get_mut(row.tier_index) {
            tier.angle_deg = row.new_angle;
        }
    }
    match crate::session::checked_relations(&candidate) {
        Ok(updates) => {
            for (index, angle) in updates {
                if let Some(row) = rows.iter_mut().find(|row| row.tier_index == index) {
                    row.new_angle = angle;
                }
            }
            None
        }
        Err(error) => Some(crate::session::relation_message(&error)),
    }
}

/// Works out the followers' angles, then every listed margin and risk. `blocks` is the
/// [`classify_blocks`] result for `design`. Returns what [`follow_relations`] returns.
pub(super) fn complete_rows(
    design: &Design,
    blocks: &[Block],
    rows: &mut [PlanRow],
    n_to: f64,
) -> Option<String> {
    let relation_error = follow_relations(design, rows);
    fill_risks(design, blocks, rows, n_to);
    if relation_error.is_some() {
        // An old angle retained for display says nothing about the failed result.
        for row in rows.iter_mut().filter(|row| row.follows.is_some()) {
            row.margin_deg = None;
            row.risk = None;
            row.margin_is_estimate = false;
        }
    }
    relation_error
}

/// Legacy rows for tiers whose final angles come from somewhere other than the shift
/// formula (the Optimize search).
///
/// `entries` is `(tier_index, block, new_angle)` per tier; each row's `old_angle` is read
/// from `original`, and its risk from the design with every entry's angle applied.
#[must_use]
pub(in crate::retarget) fn legacy_rows(
    original: &Design,
    entries: &[(usize, Block, f64)],
    n_to: f64,
) -> Vec<RetargetRow> {
    let angles: Vec<(usize, f64)> = entries
        .iter()
        .map(|&(index, _, angle)| (index, angle))
        .collect();
    let blocks = classify_blocks(&original.meet_tier_inputs());
    let partner = representative_pavilion_angle_of(original, &blocks, &angles);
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
