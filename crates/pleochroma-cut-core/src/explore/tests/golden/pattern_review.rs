//! Rebuild both reported rock grids and reduce their raw cell observations.

use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        CellState, FinishedStone, PatternCell, PatternFigures, PatternRequest, PatternStack,
        REGION_CENTER, REGION_MID, REGION_OFF_STONE, REGION_RIM, RegionFigures,
        evaluate_pattern_stack_finished,
    },
    optics::materials::GemMaterial,
};
use glam::DVec3;

use crate::explore::PathFigures;

pub(super) fn check(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    figures: &PathFigures,
    label: &str,
) {
    for (shift, actual) in [
        (false, &figures.pattern),
        (true, &figures.pattern_second_grid),
    ] {
        let stack = evaluate_pattern_stack_finished(
            stone,
            material,
            &PatternRequest {
                grid: 64,
                rock_deg: [2.0, 4.0, 6.0],
                rock_axes_deg: [0.0, 90.0],
                half_cell_shift: shift,
            },
            Some(1),
            &|| false,
        )
        .unwrap_or_else(|| panic!("{label}, shift {shift}: the fresh rock stack is unavailable"));
        assert_eq!(stack.grid, 64, "{label}, shift {shift}");
        assert_eq!(stack.region.len(), 4096, "{label}, shift {shift}");
        assert_eq!(stack.poses.len(), 13, "{label}, shift {shift}");
        for pose in &stack.poses {
            assert_eq!(pose.cells.len(), 4096, "{label}, shift {shift}");
        }
        let count = stack.region.iter().filter(|&&id| id != REGION_OFF_STONE).count();
        let expected = PatternFigures {
            center: region(&stack, Some(REGION_CENTER), count),
            mid: region(&stack, Some(REGION_MID), count),
            rim: region(&stack, Some(REGION_RIM), count),
            face: region(&stack, None, count),
        };
        assert_eq!(*actual, expected, "{label}, shift {shift}");
        if !shift {
            assert_eq!(
                figures.dark_pocket_pct.to_bits(),
                pocket(&stack, count).to_bits(),
                "{label}: persistent dark pocket"
            );
        }
    }
}

fn fraction(count: usize, total: usize) -> f64 {
    count as f64 / total as f64
}

fn percent(share: f64) -> f32 {
    f64_to_f32(100.0 * share)
}

fn mean(sum: f64, count: usize) -> f64 {
    if count == 0 { 0.0 } else { sum / count as f64 }
}

fn region(stack: &PatternStack, wanted: Option<u8>, face_count: usize) -> RegionFigures {
    let side = usize::from(stack.grid);
    let belongs: Vec<_> = stack.region.iter().map(|&id| {
        id != REGION_OFF_STONE && wanted.is_none_or(|wanted| wanted == id)
    }).collect();
    let cells: Vec<_> = (0..belongs.len()).filter(|&cell| belongs[cell]).collect();
    assert!(!cells.is_empty(), "the fixture has no cells in region {wanted:?}");
    let pairs: Vec<_> = cells.iter().flat_map(|&cell| {
        [
            (cell % side + 1 < side).then_some(cell + 1),
            (cell + side < belongs.len()).then_some(cell + side),
        ].into_iter().flatten().filter(|&next| belongs[next]).map(move |next| (cell, next))
    }).collect();
    let table = &stack.poses[0].cells;
    let lit = cells.iter().filter(|&&cell| table[cell].state == CellState::Lit).count();
    let observer = cells.iter().filter(|&&cell| table[cell].state == CellState::Observer).count();
    let same = cells.iter().filter(|&&cell| {
        let first = table[cell].state == CellState::Lit;
        stack.poses.iter().skip(1).all(|pose| (pose.cells[cell].state == CellState::Lit) == first)
    }).count();
    let flips: usize = stack.poses.iter().skip(1).map(|pose| {
        cells.iter().filter(|&&cell| transition(table[cell].state, pose.cells[cell].state)).count()
    }).sum();
    let edges: usize = stack.poses.iter().map(|pose| {
        pairs.iter().filter(|&&(a, b)| transition(pose.cells[a].state, pose.cells[b].state)).count()
    }).sum();
    let tags: Vec<_> = table.iter().zip(&belongs).map(|(cell, &inside)| {
        if inside && upward(cell) { cell.path } else { None }
    }).collect();
    let (virtual_facets, _, covered) = components(&tags, side);
    let (zone_pct, zone_evenness) = zones(table, &cells);
    let overhead: f64 = pairs.iter().map(|&(a, b)| {
        let overhead = |cell: usize| f64::from(table[cell].zone[2].clamp(0.0, 1.0));
        (overhead(a) - overhead(b)).abs()
    }).sum();
    RegionFigures {
        lit_pct: percent(fraction(lit, cells.len())),
        observer_pct: percent(fraction(observer, cells.len())),
        dark_pct: percent(fraction(cells.len() - lit - observer, cells.len())),
        zone_pct,
        zone_evenness,
        static_pct: percent(fraction(same, cells.len())),
        flip_pct: percent(fraction(flips, cells.len() * 12)),
        grain_pct: percent(mean(covered as f64, virtual_facets as usize) / face_count as f64),
        edge_pct: percent(mean(edges as f64, pairs.len() * 13)),
        direction_spread_deg: spread(stack, &pairs),
        virtual_facets,
        overhead_contrast: percent(mean(overhead, pairs.len())),
    }
}

fn transition(before: CellState, after: CellState) -> bool {
    !matches!(before, CellState::Miss | CellState::Leak)
        && !matches!(after, CellState::Miss | CellState::Leak)
        && ((before == CellState::Lit) != (after == CellState::Lit))
}

fn upward(cell: &PatternCell) -> bool {
    cell.exit.is_some()
        && matches!(cell.state, CellState::Lit | CellState::Observer | CellState::Unlit)
}

fn zones(table: &[PatternCell], cells: &[usize]) -> ([f32; 3], f32) {
    let exits: Vec<_> = cells.iter().map(|&cell| &table[cell]).filter(|cell| upward(cell)).collect();
    let zones = std::array::from_fn(|zone| {
        let sum = exits.iter().map(|cell| f64::from(cell.zone[zone])).sum();
        percent(mean(sum, exits.len()))
    });
    let mass = cells.iter().map(|&cell| {
        let cell = &table[cell];
        match cell.state {
            CellState::Lit => {
                let [r, g, b] = cell.zone.map(f64::from);
                [r, g, b, (1.0 - r - g - b).max(0.0)]
            }
            CellState::Observer => [0.0, 0.0, 1.0, 0.0],
            _ => [0.0, 0.0, 0.0, 1.0],
        }
    }).fold([0.0; 4], |totals, weights| std::array::from_fn(|i| totals[i] + weights[i]));
    let entropy: f64 = mass.into_iter().map(|weight| weight / cells.len() as f64)
        .filter(|&probability| probability > 0.0)
        .map(|probability| -probability * probability.ln()).sum();
    (zones, f64_to_f32((entropy / 4.0_f64.ln()).clamp(0.0, 1.0)))
}

fn spread(stack: &PatternStack, pairs: &[(usize, usize)]) -> f32 {
    let angles = stack.poses.iter().flat_map(|pose| {
        pairs.iter().filter_map(|&(a, b)| {
            let from = pose.cells[a];
            let to = pose.cells[b];
            if from.state != CellState::Lit || to.state != CellState::Lit {
                return None;
            }
            let a = DVec3::from_array(from.exit?.map(f64::from));
            let b = DVec3::from_array(to.exit?.map(f64::from));
            Some(a.cross(b).length().atan2(a.dot(b)).to_degrees())
        })
    });
    let (sum, samples) = angles.fold((0.0, 0), |(sum, count), angle| (sum + angle, count + 1));
    f64_to_f32(mean(sum, samples))
}

fn components<T: Copy + Eq>(tags: &[Option<T>], side: usize) -> (u32, usize, usize) {
    let mut unvisited = tags.to_vec();
    let mut pending = Vec::new();
    let (mut count, mut longest, mut covered) = (0, 0, 0);
    for seed in 0..unvisited.len() {
        let Some(tag) = unvisited[seed].take() else { continue };
        count += 1;
        pending.push(seed);
        let mut component_len = 0;
        while let Some(cell) = pending.pop() {
            component_len += 1;
            let col = cell % side;
            let neighbors = [
                cell.checked_sub(side),
                cell.checked_sub(1).filter(|_| col > 0),
                (col + 1 < side).then_some(cell + 1),
                (cell + side < tags.len()).then_some(cell + side),
            ];
            for next in neighbors.into_iter().flatten() {
                if unvisited[next] == Some(tag) {
                    unvisited[next] = None;
                    pending.push(next);
                }
            }
        }
        longest = longest.max(component_len);
        covered += component_len;
    }
    (count, longest, covered)
}

fn pocket(stack: &PatternStack, face_count: usize) -> f32 {
    let tags: Vec<_> = stack.region.iter().enumerate().map(|(cell, &region)| {
        (region != REGION_OFF_STONE && stack.poses.iter().filter(|pose| {
            matches!(pose.cells[cell].state, CellState::Unlit | CellState::Lost)
        }).count() >= 10).then_some(())
    }).collect();
    let (_, largest, _) = components(&tags, usize::from(stack.grid));
    percent(fraction(largest, face_count))
}
