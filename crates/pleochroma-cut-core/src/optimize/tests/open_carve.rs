//! A concave design whose carve does not close: the stone the concave tools leave is open or
//! empty, so the flat figures would stand in for it (the carve gate refuses such a candidate when
//! the start's carve closed).

use super::super::candidate::ScoredStone;
use crate::design::Design;
use pleochroma::geometry::stone_metrics::measure_solid;

/// The concave fixture with its tools enlarged and pushed in until the carve stops closing,
/// found by trying a fixed grid (deterministic: the first grid point whose carve is open).
/// The flat shell is the fixture's own, so every flat check still passes.
///
/// # Panics
/// When no grid point opens the carve; the test using it then needs another grid.
pub(in crate::optimize) fn open_carve_design() -> Design {
    for diameter in [0.25, 2.0, 10.0] {
        for depth in [0.03, 0.5, 2.0, 10.0] {
            let mut design = Design::concave_fixture();
            for tier in &mut design.concave_tiers {
                tier.diameter_ratio = diameter;
                tier.displacement[2] = depth;
            }
            let Ok(solved) = design.solve() else {
                continue;
            };
            let planes = design.planes_from_solved(&solved);
            let flat = measure_solid(&planes);
            let stone = ScoredStone::of(&design, &solved, &planes);
            if flat.is_some() && !stone.yield_metrics_checked(&planes, flat.as_ref()).1 {
                return design;
            }
        }
    }
    panic!("no grid point of open_carve_design opens the fixture's carve");
}
