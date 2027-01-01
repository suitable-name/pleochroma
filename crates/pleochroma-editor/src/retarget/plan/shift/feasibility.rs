//! Joint feasibility along the one-dimensional Shift. Each interval encloses every
//! possible angle in it. A single impossible floor or invalid relation rules it out.
//! Subdivide the rest in order, even when both ends fail or the whole change works.

use super::{
    Block, CrownShift, Design, FLOOR_SLACK_DEG, pavilion_stretch_at_with_blocks, shift_angle_at,
};
use crate::session::{checked_relations, relation_message, valid_relation_magnitude};
use pleochroma_cut_core::{
    design::{Expr, snap_noise},
    is_horizontal_angle,
};

/// Repeated references can make the interval bounds loose. Bound work on a slider tick.
/// Exhausting the budget leaves the earliest part unknown and must block Apply.
const MAX_INTERVALS: usize = 4096;
const UNCERTAIN: &str = "The Shift could not establish the first change that satisfies all pavilion floors and relations.";
const INFEASIBLE: &str = "No part of the Shift satisfies all pavilion floors and tier relations within the angle limits.";

/// Closed bounds on finite values from the same rounded operations as `Expr::eval`.
/// The extrema of each binary operation are at corners, except across a division by
/// zero. A larger enclosure is safe since only an empty intersection rules out a part.
#[derive(Clone, Copy)]
struct Span {
    low: f64,
    high: f64,
}

impl Span {
    const fn between(a: f64, b: f64) -> Self {
        Self {
            low: a.min(b),
            high: a.max(b),
        }
    }

    fn combine(self, other: Self, op: fn(f64, f64) -> f64) -> Option<Self> {
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for a in [self.low, self.high] {
            for b in [other.low, other.high] {
                let value = op(a, b);
                low = low.min(value);
                high = high.max(value);
            }
        }
        // Overflow invalidates that value, but there may be finite values in between.
        low = low.max(f64::MIN);
        high = high.min(f64::MAX);
        (low <= high).then_some(Self { low, high })
    }

    fn evaluate(expr: &Expr<usize>, angles: &[Self]) -> Option<Self> {
        let read = |operand: &Expr<usize>| Self::evaluate(operand, angles);
        match expr {
            Expr::Number(n) => Some(Self::between(*n, *n)),
            Expr::Ref(index) => Some(angles[*index]),
            Expr::Neg(inner) => {
                let value = read(inner)?;
                Some(Self::between(-value.high, -value.low))
            }
            Expr::Add(a, b) => read(a)?.combine(read(b)?, |x, y| x + y),
            Expr::Sub(a, b) => read(a)?.combine(read(b)?, |x, y| x - y),
            Expr::Mul(a, b) => read(a)?.combine(read(b)?, |x, y| x * y),
            Expr::Div(a, b) => {
                let numerator = read(a)?;
                let divisor = read(b)?;
                if divisor.low == 0.0 && divisor.high == 0.0 {
                    None
                } else if divisor.low <= 0.0 && divisor.high >= 0.0 {
                    Some(Self::between(f64::MIN, f64::MAX))
                } else {
                    numerator.combine(divisor, |x, y| x / y)
                }
            }
        }
    }

    /// The evaluator snaps only a tiny band around each grid point to that point,
    /// preserving order. Once delivered, a driven tier must still be a legal
    /// relation target. Exclude both the horizontal and girdle tolerances.
    fn relation_angle(self) -> Option<Self> {
        let low = snap_noise(self.low).max(0.0);
        let high = snap_noise(self.high).min(90.0);
        if high <= 0.0 || is_horizontal_angle(high) || (low > 0.0 && !valid_relation_magnitude(low))
        {
            return None;
        }
        Some(Self { low, high })
    }
}

/// Positions in the editor evaluator's dependency order, including relations that
/// set no floor themselves. They still have to work, and may drive other relations.
struct Shift<'a> {
    design: &'a Design,
    blocks: &'a [Block],
    indices: (f64, f64),
    crown: CrownShift,
    floors: &'a [(usize, f64)],
    relations: Vec<(usize, Expr<usize>)>,
}

pub(super) fn first_part(
    design: &Design,
    blocks: &[Block],
    indices: (f64, f64),
    crown: CrownShift,
    floors: &[(usize, f64)],
    rising: bool,
) -> Result<f64, String> {
    let source = checked_relations(design).map_err(|error| {
        format!(
            "The Shift cannot verify the pavilion floors with the current relations. {}",
            relation_message(&error)
        )
    })?;
    if source.len() != design.tier_relations.len() {
        return Err(UNCERTAIN.to_owned());
    }
    let mut relations = Vec::with_capacity(source.len());
    for (index, _) in source {
        let relation = design.tier_relation(index).ok_or(UNCERTAIN)?;
        let expr = relation.angle.clone().try_map_refs(&mut |id| {
            design
                .index_of_tier_id(id)
                .filter(|&position| position < design.tiers.len())
                .ok_or(UNCERTAIN)
        })?;
        relations.push((index, expr));
    }
    let shift = Shift {
        design,
        blocks,
        indices,
        crown,
        floors,
        relations,
    };
    if !rising {
        return shift.verify(0.0, 0.0);
    }
    if shift.possible(0.0, 0.0, 0.5 * FLOOR_SLACK_DEG) {
        return shift.verify(0.0, 0.5 * FLOOR_SLACK_DEG);
    }
    // Try the rounding cushion first, then the actual safety constraint. A small or
    // even single-point intersection can hold the floors without room for a cushion.
    for slack in [FLOOR_SLACK_DEG, 0.0] {
        if slack == 0.0 && shift.possible(0.0, 0.0, slack) {
            return shift.verify(0.0, slack);
        }
        if let Some(part) = shift.first_interior(slack)? {
            return shift.verify(part, slack);
        }
        if shift.possible(1.0, 1.0, slack) {
            return shift.verify(1.0, slack);
        }
    }
    Err(INFEASIBLE.to_owned())
}

impl Shift<'_> {
    /// Nonnegative floats have the same ordering as their bit patterns. Splitting
    /// that inclusive integer range visits every representable part unless its
    /// interval was ruled out. Each descent has at most 62 splits even near zero.
    /// Test zero and one separately since `part_way` uses exact endpoints there.
    fn first_interior(&self, slack: f64) -> Result<Option<f64>, String> {
        let mut pending = vec![(0.0_f64.to_bits() + 1, 1.0_f64.to_bits() - 1)];
        for _ in 0..MAX_INTERVALS {
            let Some((low, high)) = pending.pop() else {
                return Ok(None);
            };
            let part = f64::from_bits(low);
            if !self.possible(part, f64::from_bits(high), slack) {
                continue;
            }
            if low == high {
                return Ok(Some(part));
            }
            let middle = low.midpoint(high);
            pending.push((middle + 1, high));
            pending.push((low, middle));
        }
        Err(UNCERTAIN.to_owned())
    }

    fn stretch(&self, part: f64) -> f64 {
        let (from, to) = self.indices;
        pavilion_stretch_at_with_blocks(self.design, self.blocks, from, to, part)
    }

    fn angle(&self, index: usize, part: f64, stretch: f64) -> f64 {
        shift_angle_at(
            self.design.tiers[index].angle_deg,
            self.blocks[index],
            self.indices,
            self.crown,
            stretch,
            part,
        )
        .angle_deg
    }

    /// Independent movers are affine in the part, with a sign-preserving clamp.
    /// Following the pavilion instead composes the clamped representative slope
    /// with tan, positive scaling and atan, all increasing below vertical. Include
    /// both sides of the special stretch == 1 branch which returns the old angle
    /// without a trig round trip. Driven angles are replaced in dependency order.
    fn possible(&self, low: f64, high: f64, slack: f64) -> bool {
        let start = self.stretch(low);
        let end = self.stretch(high);
        let mut angles: Vec<_> = (0..self.design.tiers.len())
            .map(|index| {
                let first = self.angle(index, low, start).abs();
                let last = self.angle(index, high, end).abs();
                let mut span = Span::between(first, last);
                if self.blocks[index] == Block::Crown
                    && self.crown.follow_pavilion
                    && !self.crown.scale_by_ratio
                    && start == 1.0
                    && end > 1.0
                {
                    let adjacent = self.angle(index, high, 1.0_f64.next_up()).abs();
                    span.low = span.low.min(adjacent);
                    span.high = span.high.max(adjacent);
                }
                span
            })
            .collect();
        for (index, expr) in &self.relations {
            let Some(angle) = Span::evaluate(expr, &angles).and_then(Span::relation_angle) else {
                return false;
            };
            angles[*index] = angle;
        }
        self.floors
            .iter()
            .all(|&(index, floor)| angles[index].high >= floor + slack)
    }

    /// An interval can exclude a part. Only the editor evaluator can accept one.
    fn verify(&self, part: f64, slack: f64) -> Result<f64, String> {
        let mut candidate = self.design.clone();
        let stretch = self.stretch(part);
        for (index, tier) in candidate.tiers.iter_mut().enumerate() {
            if !self.design.is_tier_driven(index) {
                tier.angle_deg = self.angle(index, part, stretch);
            }
        }
        let updates = checked_relations(&candidate)
            .map_err(|error| format!("{UNCERTAIN} {}", relation_message(&error)))?;
        for (index, angle) in updates {
            candidate.tiers[index].angle_deg = angle;
        }
        crate::session::check_delivered_relations(&candidate).map_err(|error| {
            let detail = crate::edit_error_text::materialize_error_text(&candidate, &error);
            format!("{UNCERTAIN} {detail}")
        })?;
        for &(index, floor) in self.floors {
            let angle = candidate.tiers[index].angle_deg;
            if !angle.is_finite()
                || angle.is_sign_negative() != self.design.tiers[index].angle_deg.is_sign_negative()
                || angle.abs() < floor + slack
            {
                return Err(UNCERTAIN.to_owned());
            }
        }
        Ok(part)
    }
}
