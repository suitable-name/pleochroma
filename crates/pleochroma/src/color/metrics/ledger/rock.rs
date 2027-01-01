//! The rock of a stone: a central view, the same view turned a few degrees four ways, and
//! how the lightness of a spot changes between the five.
//!
//! The rock is a motion of the stone in front of a viewer and a light that both stay where
//! they are. So the direction of every leaf of a turned view is turned back by the turn of
//! that view before a light is read, and the eye is that of the central view. All five views
//! trace the cells of the central one, so a cell is one spot of the stone in each of them.
//!
//! The five ledgers of a view of 48 x 48 cells, about 1,770 of them on the stone with five
//! leaves each, are about 2 MB; a birefringent stone needs up to twice that. They are kept
//! only by a caller that sums them again under another light.

use glam::{DMat3, DVec3, Vec3};

use super::{
    super::prepared::PreparedEval,
    CellSquare, Head, Leaf, LeafLight, Ledger, PoseFrame, Sky,
    appearance::{CellBudget, cell_budget, cell_lightness},
    budget::LeafSource,
    convergence::trace_stack_shifted,
    pose::{PoseTraceError, square_ledger, square_ledger_cancellable},
    record::cell_is_finite,
};
use crate::cast::f64_to_f32;

/// The views of a stack: the central one and the four turned ones.
const VIEWS: usize = 5;

/// The four turned views of a rock, in the order `+r`, `-r`, `+u`, `-u`.
#[derive(Debug)]
pub(in crate::color::metrics) struct RockTurns {
    ledgers: [Ledger; 4],
    /// The turn that takes the central view into each view of [`Self::ledgers`].
    rotations: [DMat3; 4],
}

/// What the figures of a rock are summed from.
pub(in crate::color::metrics) struct RockStack<'a> {
    /// The ledger of the central view.
    pub(in crate::color::metrics) center: &'a Ledger,
    /// The turned views of the same cells.
    pub(in crate::color::metrics) turns: &'a RockTurns,
}

/// The lightness of every cell in every view of a stack, under one light.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::color::metrics) struct RockLightness {
    /// Per view, the central one first, the lightness of each cell in row order; `None` off
    /// the stone and for a cell whose leaves or light are not finite.
    poses: [Vec<Option<f32>>; VIEWS],
    /// Whether the cell is on the stone in all five views.
    common: Vec<bool>,
}

impl RockLightness {
    /// The five values of every cell that is on the stone and has a value in all five views.
    fn sample_values(&self) -> impl Iterator<Item = [f32; VIEWS]> + '_ {
        self.common
            .iter()
            .enumerate()
            .filter(|&(_, &common)| common)
            .filter_map(|(cell, _)| {
                let mut values = [0.0; VIEWS];
                for (value, pose) in values.iter_mut().zip(&self.poses) {
                    *value = (*pose.get(cell)?)?;
                }
                Some(values)
            })
    }

    /// The cells on the stone in all five views, and those of them with a value in all five:
    /// the cells the figures are a mean of.
    #[cfg(test)]
    pub(in crate::color::metrics) fn counts(&self) -> (u32, u32) {
        let common = self.common.iter().filter(|&&common| common).count();
        let count = |cells| u32::try_from(cells).unwrap_or(u32::MAX);
        (count(common), count(self.sample_values().count()))
    }
}

/// The frames of the four views turned by `rock_deg` from `center` about its own `right` and
/// `up` axes, in the order `+r`, `-r`, `+u`, `-u`, and the turns that make them.
///
/// A turn is right-handed about its axis. No component of a frame is a negative zero.
fn turned_frames(center: PoseFrame, rock_deg: f32) -> ([PoseFrame; 4], [DMat3; 4]) {
    let angle = f64::from(rock_deg).to_radians();
    let up = -center.down;
    let rotations = [
        (center.right, angle),
        (center.right, -angle),
        (up, angle),
        (up, -angle),
    ]
    .map(|(axis, turn)| DMat3::from_axis_angle(axis, turn));
    // Adding zero turns -0.0 into +0.0 and changes no other value.
    let turn = |rotation: DMat3, axis: DVec3| rotation * axis + DVec3::ZERO;
    // The axis of a turn stays as it is; only the other two are turned.
    let about_right = |rotation| PoseFrame {
        right: center.right,
        down: turn(rotation, center.down),
        forward: turn(rotation, center.forward),
    };
    let about_up = |rotation| PoseFrame {
        right: turn(rotation, center.right),
        down: center.down,
        forward: turn(rotation, center.forward),
    };
    let [plus_right, minus_right, plus_up, minus_up] = rotations;
    let frames = [
        about_right(plus_right),
        about_right(minus_right),
        about_up(plus_up),
        about_up(minus_up),
    ];
    (frames, rotations)
}

/// Traces the four views turned by `rock_deg` from the view whose ledger is `center`; that
/// view is not traced again.
///
/// `center` must be the ledger of one view of this stone: its view, grid and half side place
/// the four views and their cells.
#[cfg(test)]
fn trace_rock_turns(
    eval: &PreparedEval<'_>,
    center: &Ledger,
    rock_deg: f32,
    threads: Option<usize>,
) -> Result<RockTurns, PoseTraceError> {
    trace_rock_turns_while(eval, center, rock_deg, threads, None)
        .map(|turns| turns.expect("an uncancellable rock trace runs to completion"))
}

/// Traces each turned view on the center's unshifted square, with optional cancellation.
pub(in crate::color::metrics) fn trace_rock_turns_while(
    eval: &PreparedEval<'_>,
    center: &Ledger,
    rock_deg: f32,
    threads: Option<usize>,
    cancelled: Option<&(dyn Fn() -> bool + Sync)>,
) -> Result<Option<RockTurns>, PoseTraceError> {
    let pose = center.center_frame();
    let (frames, rotations) = turned_frames(pose, rock_deg);
    let square = CellSquare {
        center: pose,
        grid: center.grid,
        half: center.half,
        half_cell_shift: false,
    };
    let trace = |frame| {
        cancelled.map_or_else(
            || square_ledger(eval, square, frame, threads, false).map(Some),
            |stop| square_ledger_cancellable(eval, square, frame, threads, false, stop),
        )
    };
    let mut ledgers = [None, None, None, None];
    for (place, frame) in ledgers.iter_mut().zip(frames) {
        *place = trace(frame)?;
        if place.is_none() {
            return Ok(None);
        }
    }
    let ledgers = ledgers.map(|ledger| ledger.expect("each turned view finished"));
    Ok(Some(RockTurns { ledgers, rotations }))
}

/// The central ledger and the turned views of a rock on the grid shifted by half a cell, for
/// the comparison of the two grids.
///
/// All five views come from one [`trace_stack_shifted`], so a stack cannot mix the grids.
pub(in crate::color::metrics) fn trace_rock_stack_shifted(
    eval: &PreparedEval<'_>,
    pose: PoseFrame,
    rock_deg: f32,
    grid: u16,
    threads: Option<usize>,
) -> Result<(Ledger, RockTurns), PoseTraceError> {
    let (frames, rotations) = turned_frames(pose, rock_deg);
    let [center, first, second, third, fourth] =
        trace_stack_shifted(eval, pose, &frames, grid, threads, false)?;
    let ledgers = [first, second, third, fourth];
    Ok((center, RockTurns { ledgers, rotations }))
}

/// A light that reads a leaf of one view as the central view's eye and light see it.
pub(super) struct TurnedBack<'l, F> {
    /// The turn from the view back into the central view.
    pub(super) back: DMat3,
    /// The light the eye gets from a turned-back direction and facet flag.
    pub(super) light: &'l F,
}

impl<F: Fn(Vec3, bool) -> f32> LeafSource for TurnedBack<'_, F> {
    fn light_of(&self, leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        let dir = (self.back * leaf.dir.as_dvec3()).as_vec3();
        let light = (self.light)(dir, leaf.down_facing);
        LeafLight {
            open: light,
            seen: light,
        }
    }

    fn splits_into_shares(&self) -> bool {
        false
    }

    fn at_most_one(&self) -> bool {
        false
    }
}

/// The lightness of every cell of one view under `source`, by the function Contrast reads.
fn view_lightness(ledger: &Ledger, source: &impl LeafSource) -> Vec<Option<f32>> {
    ledger
        .cells
        .iter()
        .map(|cell| {
            if !cell.on_stone {
                return None;
            }
            let leaves = ledger.leaves_of(cell);
            // The source carries the eye and the head itself.
            let budget = cell_budget(
                leaves,
                cell.unresolved,
                source,
                ledger.eye,
                ledger.eye,
                Head::none(),
            );
            budget_lightness(leaves, cell.unresolved, &budget)
        })
        .collect()
}

/// The lightness of the cell that holds `leaves` and whose light is `budget`; `None` when its
/// leaves, its unresolved share or its light are not all finite.
pub(super) fn budget_lightness(
    leaves: &[Leaf],
    unresolved: f32,
    budget: &CellBudget,
) -> Option<f32> {
    (cell_is_finite(leaves, unresolved) && budget.b.is_finite()).then(|| cell_lightness(budget.b))
}

/// [`rock_lightness`] under any light: `light` gives the light the eye of the central view
/// gets from a leaf, from its turned-back direction and the flag of a facet of the back.
///
/// It is what a lighting that is no [`Sky`] is read through.
pub(in crate::color::metrics) fn rock_lightness_by(
    stack: &RockStack<'_>,
    light: impl Fn(Vec3, bool) -> f32,
) -> RockLightness {
    let [first, second, third, fourth] = &stack.turns.ledgers;
    // A rotation is undone by its transpose.
    let [a, b, c, d] = stack.turns.rotations.map(|turn| turn.transpose());
    let views = [
        (stack.center, DMat3::IDENTITY),
        (first, a),
        (second, b),
        (third, c),
        (fourth, d),
    ];
    let poses = views.map(|(ledger, back)| {
        view_lightness(
            ledger,
            &TurnedBack {
                back,
                light: &light,
            },
        )
    });
    let common = (0..stack.center.cells.len())
        .map(|at| {
            views
                .iter()
                .all(|(ledger, _)| ledger.cells.get(at).is_some_and(|cell| cell.on_stone))
        })
        .collect();
    RockLightness { poses, common }
}

/// The lightness of every cell of the five views of `stack` under `sky` with the head `head`,
/// seen by the eye of the central view.
pub(in crate::color::metrics) fn rock_lightness(
    stack: &RockStack<'_>,
    sky: &Sky,
    head: Head,
) -> RockLightness {
    let eye = stack.center.eye;
    rock_lightness_by(stack, |dir, down_facing| {
        sky.light_toward(dir, down_facing, eye, eye, head).seen
    })
}

/// Scintillation, 0 to 100: the mean swing in lightness, largest value less smallest, of the
/// cells that have a value in all five views.
///
/// `None` without such a cell, which is no figure of zero.
pub(in crate::color::metrics) fn scintillation_pct(lightness: &RockLightness) -> Option<f32> {
    let (sum, cells) = lightness
        .sample_values()
        .fold((0.0_f64, 0_u32), |(sum, cells), values| {
            let (low, high) = values
                .into_iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
                    (low.min(value), high.max(value))
                });
            (sum + (f64::from(high) - f64::from(low)), cells + 1)
        });
    (cells > 0).then(|| f64_to_f32(100.0 * sum / f64::from(cells)))
}

/// The rock difference, 0 to 100: how differently a spot looks from two opposite views of the
/// rock, half the difference in lightness of `+r` and `-r` plus half that of `+u` and `-u`,
/// as the mean over the cells [`scintillation_pct`] is a mean of. The central view decides
/// only which cells count.
///
/// `None` without such a cell, which is no figure of zero.
pub(in crate::color::metrics) fn rock_difference(lightness: &RockLightness) -> Option<f32> {
    let (sum, cells) = lightness.sample_values().fold(
        (0.0_f64, 0_u32),
        |(sum, cells), [_, plus_right, minus_right, plus_up, minus_up]| {
            let right = (f64::from(plus_right) - f64::from(minus_right)).abs();
            let up = (f64::from(plus_up) - f64::from(minus_up)).abs();
            (sum + f64::midpoint(right, up), cells + 1)
        },
    );
    (cells > 0).then(|| f64_to_f32(100.0 * sum / f64::from(cells)))
}

#[cfg(test)]
mod tests;
