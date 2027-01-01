//! The figures of a pattern stack, per region and for the whole face.
//!
//! Every figure is a pure function of the [`PatternStack`]: no tracing, no clock, no thread. The
//! region of a cell is the one the stack recorded from table-up; "on the stone" means a region
//! other than `0`. A cell that is [`CellState::Leak`] is never lit and never a flash: it adds
//! nothing to `flip_pct`, `edge_pct` or the spread, while
//! it stays in the shares and in the denominators.

use serde::{Deserialize, Serialize};

use super::{
    ledger::separation_deg,
    pattern::{
        CellState, PatternCell, PatternPose, PatternStack, REGION_CENTER, REGION_MID,
        REGION_OFF_STONE, REGION_RIM, narrow,
    },
};

/// The figures of one region (or of the whole face).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RegionFigures {
    /// Share of on-stone cells in state `Lit` at table-up, in percent.
    pub lit_pct: f32,
    /// Share in state `Observer` at table-up, in percent.
    pub observer_pct: f32,
    /// Share of every other state (`Unlit`, `Leak`, `Lost`) at table-up, in percent.
    pub dark_pct: f32,
    /// Mean red, green and blue zone weights over the cells with an upward exit (a `Lit`,
    /// `Observer` or `Unlit` cell with a main leaf), in percent.
    pub zone_pct: [f32; 3],
    /// Entropy of the high, low, overhead-or-observer and dark shares over `ln 4`, 0 to 1.
    pub zone_evenness: f32,
    /// Share of cells whose lit or not-lit state is the same in every pose, in percent.
    pub static_pct: f32,
    /// Mean over the rock poses of the share of cells whose lit state differs from table-up.
    pub flip_pct: f32,
    /// Mean area of a virtual facet at table-up, as a percentage of the face area.
    pub grain_pct: f32,
    /// Mean over the poses of the share of neighbouring cell pairs with a different lit state.
    pub edge_pct: f32,
    /// Mean angle, in degrees, between the exit directions of neighbouring `Lit` cells.
    pub direction_spread_deg: f32,
    /// Count of connected same-path groups at table-up (detector S4).
    pub virtual_facets: u32,
    /// Mean neighbour difference of the overhead-zone weight at table-up, 0 to 100 (S7).
    pub overhead_contrast: f32,
}

/// The figures of the three regions and of the whole face.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PatternFigures {
    /// The center third of the radius.
    pub center: RegionFigures,
    /// The middle third.
    pub mid: RegionFigures,
    /// The outer third.
    pub rim: RegionFigures,
    /// Every on-stone cell.
    pub face: RegionFigures,
}

/// The on-stone cells of one selection and the neighbour pairs inside it.
struct Members<'a> {
    stack: &'a PatternStack,
    side: usize,
    /// Per cell: on the stone and in the selected region.
    member: Vec<bool>,
    /// How many cells are members.
    count: usize,
    /// How many cells are on the stone at all (the face area).
    face_count: usize,
    /// Every pair of right or lower neighbours that are both members.
    pairs: Vec<(usize, usize)>,
}

impl<'a> Members<'a> {
    fn new(stack: &'a PatternStack, wanted: impl Fn(u8) -> bool) -> Self {
        let side = usize::from(stack.grid);
        let member: Vec<bool> = stack
            .region
            .iter()
            .map(|&region| region != REGION_OFF_STONE && wanted(region))
            .collect();
        let pairs = neighbour_pairs(side)
            .filter(|&(first, second)| member[first] && member[second])
            .collect();
        Self {
            stack,
            side,
            count: member.iter().filter(|&&flag| flag).count(),
            face_count: stack
                .region
                .iter()
                .filter(|&&region| region != REGION_OFF_STONE)
                .count(),
            member,
            pairs,
        }
    }

    /// The member cells in row-major order.
    fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.member
            .iter()
            .enumerate()
            .filter_map(|(index, &flag)| flag.then_some(index))
    }

    /// The table-up pose.
    fn table_up(&self) -> &'a PatternPose {
        &self.stack.poses[0]
    }
}

/// Every pair of a cell and its right or lower neighbour on a `side` x `side` grid.
fn neighbour_pairs(side: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..side).flat_map(move |row| {
        (0..side).flat_map(move |col| {
            let index = row * side + col;
            let right = (col + 1 < side).then_some((index, index + 1));
            let down = (row + 1 < side).then_some((index, index + side));
            right.into_iter().chain(down)
        })
    })
}

/// The four neighbours of a cell that lie on the grid.
fn neighbours(index: usize, side: usize) -> impl Iterator<Item = usize> {
    let (row, col) = (index / side, index % side);
    [
        index.checked_sub(1).filter(|_| col > 0),
        (col + 1 < side).then_some(index + 1),
        index.checked_sub(side),
        (row + 1 < side).then_some(index + side),
    ]
    .into_iter()
    .flatten()
}

/// Whether a cell counts as lit (`Some(true)`), as not lit (`Some(false)`), or as neither.
///
/// A window (`Leak`) and a miss are neither, so they never make a flash or an edge.
const fn lit_class(state: CellState) -> Option<bool> {
    match state {
        CellState::Lit => Some(true),
        CellState::Observer | CellState::Unlit | CellState::Lost => Some(false),
        CellState::Leak | CellState::Miss => None,
    }
}

/// Whether a cell has an upward exit: a main leaf, and a class that is neither a window nor
/// lost. A dark cell can have none, when no light comes back through the stone.
const fn has_upward_exit(cell: &PatternCell) -> bool {
    cell.exit.is_some()
        && matches!(
            cell.state,
            CellState::Lit | CellState::Observer | CellState::Unlit
        )
}

/// `count / of` as `f64`, 0 when `of` is 0.
fn rate(count: usize, of: usize) -> f64 {
    if of == 0 {
        0.0
    } else {
        count as f64 / of as f64
    }
}

/// A share in 0 to 1 as a percentage in `f32`.
fn percent(share: f64) -> f32 {
    narrow(share * 100.0)
}

/// Whether every pose has exactly the cells the grid and the region list have, and every region
/// code is a known one.
fn stack_is_consistent(stack: &PatternStack) -> bool {
    let cells = usize::from(stack.grid) * usize::from(stack.grid);
    !stack.poses.is_empty()
        && stack.region.len() == cells
        && stack.region.iter().all(|&region| region <= REGION_RIM)
        && stack.poses.iter().all(|pose| pose.cells.len() == cells)
}

/// The figures of `stack`; all zero when the stack is empty or does not fit its grid.
#[must_use]
pub fn pattern_figures(stack: &PatternStack) -> PatternFigures {
    if !stack_is_consistent(stack) {
        return PatternFigures::default();
    }
    PatternFigures {
        center: region_figures(stack, |region| region == REGION_CENTER),
        mid: region_figures(stack, |region| region == REGION_MID),
        rim: region_figures(stack, |region| region == REGION_RIM),
        face: region_figures(stack, |_| true),
    }
}

/// The figures of the cells of the regions `wanted` accepts.
fn region_figures(stack: &PatternStack, wanted: impl Fn(u8) -> bool) -> RegionFigures {
    let members = Members::new(stack, wanted);
    if members.count == 0 {
        return RegionFigures::default();
    }
    let (lit_pct, observer_pct, dark_pct) = state_shares(&members);
    let (zone_pct, zone_evenness) = zone_figures(&members);
    let (virtual_facets, grain_pct) = grain_figures(&members);
    RegionFigures {
        lit_pct,
        observer_pct,
        dark_pct,
        zone_pct,
        zone_evenness,
        static_pct: static_pct(&members),
        flip_pct: flip_pct(&members),
        grain_pct,
        edge_pct: edge_pct(&members),
        direction_spread_deg: direction_spread_deg(&members),
        virtual_facets,
        overhead_contrast: overhead_contrast(&members),
    }
}

/// The Lit, Observer and Dark shares at table-up, in percent; they sum to 100.
fn state_shares(members: &Members<'_>) -> (f32, f32, f32) {
    let table_up = members.table_up();
    let mut lit = 0;
    let mut observer = 0;
    for index in members.indices() {
        match table_up.cells[index].state {
            CellState::Lit => lit += 1,
            CellState::Observer => observer += 1,
            _ => {}
        }
    }
    let dark = members.count - lit - observer;
    (
        percent(rate(lit, members.count)),
        percent(rate(observer, members.count)),
        percent(rate(dark, members.count)),
    )
}

/// The mean zone weights over the cells with an upward exit, and the evenness of the light mix.
///
/// The mix has four classes: high light (red), low light (green), overhead or the viewer's own
/// reflection (blue, and every `Observer` cell), and dark (the rest of a cell's weight, and every
/// cell without a lit upward exit).
fn zone_figures(members: &Members<'_>) -> ([f32; 3], f32) {
    let table_up = members.table_up();
    let mut zone_sum = [0.0_f64; 3];
    let mut upward = 0;
    let mut classes = [0.0_f64; 4];
    for index in members.indices() {
        let cell = &table_up.cells[index];
        if has_upward_exit(cell) {
            upward += 1;
            for (sum, weight) in zone_sum.iter_mut().zip(cell.zone) {
                *sum += f64::from(weight);
            }
        }
        match cell.state {
            CellState::Lit => {
                let [high, low, overhead] = cell.zone.map(f64::from);
                classes[0] += high;
                classes[1] += low;
                classes[2] += overhead;
                classes[3] += (1.0 - high - low - overhead).max(0.0);
            }
            CellState::Observer => classes[2] += 1.0,
            _ => classes[3] += 1.0,
        }
    }
    let zone_pct = zone_sum.map(|sum| percent(rate_of(sum, upward)));
    let total = members.count as f64;
    let entropy: f64 = classes
        .iter()
        .map(|&class| class / total)
        .filter(|&share| share > 0.0)
        .map(|share| -share * share.ln())
        .sum();
    let evenness = (entropy / 4.0_f64.ln()).clamp(0.0, 1.0);
    (zone_pct, narrow(evenness))
}

/// `sum / count`, 0 when `count` is 0.
fn rate_of(sum: f64, count: usize) -> f64 {
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// The share of cells whose lit state is the same in every pose, in percent.
fn static_pct(members: &Members<'_>) -> f32 {
    let poses = &members.stack.poses;
    let same = members
        .indices()
        .filter(|&index| {
            let first = poses[0].cells[index].state == CellState::Lit;
            poses
                .iter()
                .all(|pose| (pose.cells[index].state == CellState::Lit) == first)
        })
        .count();
    percent(rate(same, members.count))
}

/// The mean over the rock poses of the share of cells whose lit state differs from table-up.
///
/// A cell that is a window at table-up or at the rock pose is no flash.
fn flip_pct(members: &Members<'_>) -> f32 {
    let table_up = members.table_up();
    let rock = &members.stack.poses[1..];
    if rock.is_empty() {
        return 0.0;
    }
    let mut total = 0.0_f64;
    for pose in rock {
        let flips = members
            .indices()
            .filter(|&index| {
                matches!(
                    (
                        lit_class(table_up.cells[index].state),
                        lit_class(pose.cells[index].state),
                    ),
                    (Some(before), Some(now)) if before != now
                )
            })
            .count();
        total += rate(flips, members.count);
    }
    percent(total / rock.len() as f64)
}

/// The mean over the poses of the share of neighbouring member pairs with a different lit state.
///
/// A pair with a window or a miss in it is no edge.
fn edge_pct(members: &Members<'_>) -> f32 {
    let poses = &members.stack.poses;
    let mut total = 0.0_f64;
    for pose in poses {
        let edges = members
            .pairs
            .iter()
            .filter(|&&(first, second)| {
                matches!(
                    (
                        lit_class(pose.cells[first].state),
                        lit_class(pose.cells[second].state),
                    ),
                    (Some(left), Some(right)) if left != right
                )
            })
            .count();
        total += rate(edges, members.pairs.len());
    }
    percent(total / poses.len() as f64)
}

/// The mean angle between the exit directions of neighbouring `Lit` member cells, over every pair
/// of every pose, in degrees.
fn direction_spread_deg(members: &Members<'_>) -> f32 {
    let mut sum = 0.0_f64;
    let mut pairs = 0_usize;
    for pose in &members.stack.poses {
        for &(first, second) in &members.pairs {
            let (a, b) = (&pose.cells[first], &pose.cells[second]);
            if a.state == CellState::Lit
                && b.state == CellState::Lit
                && let (Some(from), Some(to)) = (a.exit, b.exit)
            {
                sum += separation_deg(from.into(), to.into());
                pairs += 1;
            }
        }
    }
    narrow(rate_of(sum, pairs))
}

/// The count of virtual facets at table-up and their mean area as a percentage of the face.
///
/// A virtual facet is a 4-connected group of member cells with an upward exit and the same path.
/// A cell without a path signature belongs to none.
fn grain_figures(members: &Members<'_>) -> (u32, f32) {
    let table_up = members.table_up();
    let mut seen = vec![false; members.member.len()];
    let mut groups = 0_u32;
    let mut covered = 0_usize;
    let mut open = Vec::new();
    for start in members.indices() {
        if seen[start] || !has_upward_exit(&table_up.cells[start]) {
            continue;
        }
        let Some(path) = table_up.cells[start].path else {
            continue;
        };
        groups += 1;
        seen[start] = true;
        open.push(start);
        while let Some(index) = open.pop() {
            covered += 1;
            for next in neighbours(index, members.side) {
                let cell = &table_up.cells[next];
                if members.member[next]
                    && !seen[next]
                    && has_upward_exit(cell)
                    && cell.path == Some(path)
                {
                    seen[next] = true;
                    open.push(next);
                }
            }
        }
    }
    if groups == 0 {
        return (0, 0.0);
    }
    let mean_area = covered as f64 / f64::from(groups);
    (groups, percent(mean_area / members.face_count as f64))
}

/// The mean difference of the overhead-zone weight of neighbouring member cells at table-up,
/// times 100 (the scale of the Contrast figure).
fn overhead_contrast(members: &Members<'_>) -> f32 {
    let table_up = members.table_up();
    let sum: f64 = members
        .pairs
        .iter()
        .map(|&(first, second)| {
            let a = f64::from(table_up.cells[first].zone[2].clamp(0.0, 1.0));
            let b = f64::from(table_up.cells[second].zone[2].clamp(0.0, 1.0));
            (a - b).abs()
        })
        .sum();
    percent(rate_of(sum, members.pairs.len()))
}

/// The size of the largest 4-connected group of `true` cells on a `side` x `side` grid.
fn largest_group(mask: &[bool], side: usize) -> usize {
    let mut seen = vec![false; mask.len()];
    let mut best = 0;
    let mut open = Vec::new();
    for start in 0..mask.len() {
        if seen[start] || !mask[start] {
            continue;
        }
        seen[start] = true;
        open.push(start);
        let mut group_size = 0;
        while let Some(index) = open.pop() {
            group_size += 1;
            for next in neighbours(index, side) {
                if mask[next] && !seen[next] {
                    seen[next] = true;
                    open.push(next);
                }
            }
        }
        best = best.max(group_size);
    }
    best
}

/// Largest connected group of cells that are `Unlit` or `Lost` in at least `min_poses` poses,
/// as a share of the face in percent (detector S6).
///
/// A window (`Leak`) is not dark here. A stack that does not fit its grid, or has no on-stone cell,
/// gives 0. A `min_poses` of 0 counts as 1: a cell that is dark in no pose is never a pocket.
#[must_use]
pub fn dark_pocket_pct(stack: &PatternStack, min_poses: usize) -> f32 {
    if !stack_is_consistent(stack) {
        return 0.0;
    }
    let min_poses = min_poses.max(1);
    let face = stack
        .region
        .iter()
        .filter(|&&region| region != REGION_OFF_STONE)
        .count();
    if face == 0 {
        return 0.0;
    }
    let mask: Vec<bool> = stack
        .region
        .iter()
        .enumerate()
        .map(|(index, &region)| {
            let dark_poses = stack
                .poses
                .iter()
                .filter(|pose| {
                    matches!(pose.cells[index].state, CellState::Unlit | CellState::Lost)
                })
                .count();
            region != REGION_OFF_STONE && dark_poses >= min_poses
        })
        .collect();
    percent(rate(largest_group(&mask, usize::from(stack.grid)), face))
}
