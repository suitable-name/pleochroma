//! What each cell of a traced view adds to the zones, for the comparator of the figure golden,
//! which compares the blended zone shares cell by cell. Behind `figure-cell-probe`, which only
//! dev-dependencies turn on.

use super::{
    super::ledger::{AppearanceSink, Head, Leaf, LeafPaths, LedgerSink, Sky, cell_is_finite, zone_shares_of},
    PoseTrace,
};
use glam::Vec3;

/// Keeps the zone shares of every cell, in row order.
struct Cells {
    eye: Vec3,
    cells: Vec<Option<[f32; 5]>>,
}

impl LedgerSink for Cells {
    fn cell(
        &mut self,
        _i: u16,
        _j: u16,
        leaves: &[Leaf],
        _paths: &[LeafPaths],
        _facets: &[u16],
        unresolved: f32,
    ) {
        // A cell that is no sample is on the stone and has no number.
        self.cells.push(Some(if cell_is_finite(leaves, unresolved) {
            zone_shares_of(leaves, unresolved, self.eye)
        } else {
            [f32::NAN; 5]
        }));
    }

    fn miss(&mut self, _i: u16, _j: u16) {
        self.cells.push(None);
    }
}

/// The exact hit mask and raw appearance counts of one traced pose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigurePoseProbe {
    /// Every grid cell in row order, true if its ray met the stone.
    pub mask: Vec<bool>,
    /// Lit, window, extinct and extinct-by-head cell counts; the last is a subset of extinct.
    pub classes: [u32; 4],
}

impl PoseTrace {
    /// Reads the kept trace without tracing material or geometry again.
    #[must_use]
    pub fn figure_probe(&self, sky: &Sky, head: Head) -> Option<FigurePoseProbe> {
        let ledger = &self.traced.as_ref().ok()?.ledger;
        let mut appearance = AppearanceSink::new(ledger.eye, sky.clone(), head);
        ledger.replay(&mut appearance);
        let counts = appearance.finish().counts;
        Some(FigurePoseProbe {
            mask: ledger.cells.iter().map(|cell| cell.on_stone).collect(),
            classes: [counts.lit, counts.window, counts.extinct, counts.extinct_by_head],
        })
    }

    /// What every cell of the view adds to the zones red, green, blue, leak and lost, row by
    /// row; `None` off the stone, not a number for a cell that is no sample. `None` as a whole
    /// for a request that was not traced. The shares of the view are the mean of its samples.
    #[must_use]
    pub fn zone_cells(&self) -> Option<Vec<Option<[f32; 5]>>> {
        let ledger = &self.traced.as_ref().ok()?.ledger;
        let mut sink = Cells {
            eye: ledger.eye,
            cells: Vec::with_capacity(ledger.cells.len()),
        };
        ledger.replay(&mut sink);
        Some(sink.cells)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        super::{evaluate::MetricsWanted, finished::FinishedStone, ledger::test_stones::plate},
        sum_pose_figures, trace_pose_set,
    };
    use crate::{
        color::metrics::{Head, STANDARD_HEAD_DEG, Sky},
        geometry::tool::StoneGeometry,
        optics::raytracer::camera::FACE_UP_PITCH,
    };
    use std::f32::consts::FRAC_PI_4;

    /// Table-up on a Plate the main leaf of every cell leaves down through the
    /// bottom facet, so every cell on the stone adds all of it to leak, and there are as many
    /// cells as the figures count. The Plate is square and fills the view at yaw 0, so it is seen
    /// at 45 degrees, where the corners of the view are off the stone. Fails when a cell off the
    /// stone gets shares, a cell on the stone none, or the shares are not those of the main leaf.
    #[test]
    fn a_plate_leaks_in_every_cell_on_the_stone() {
        let stone = plate(1.54);
        let trace = trace_pose_set(
            FinishedStone::polished(StoneGeometry::planes_only(&stone.planes)),
            &stone.material,
            (FRAC_PI_4, FACE_UP_PITCH),
            12,
            MetricsWanted::CONSUMED_ONLY,
        );
        let cells = trace.zone_cells().expect("the plate is traced");
        assert_eq!(cells.len(), 144);
        let on_stone: Vec<[f32; 5]> = cells.iter().flatten().copied().collect();
        assert!(
            !on_stone.is_empty() && on_stone.len() < 144,
            "{}",
            on_stone.len()
        );
        for shares in &on_stone {
            assert_eq!(*shares, [0.0, 0.0, 0.0, 1.0, 0.0]);
        }
        let sky = Sky::standard();
        let head = Head::soft(STANDARD_HEAD_DEG);
        let observed = sum_pose_figures(&trace, &sky, head);
        assert_eq!(observed.d_line.coverage.expected_samples, on_stone.len());
        let probe = trace.figure_probe(&sky, head).expect("the plate has a mask and counts");
        assert!(probe.mask.iter().copied().eq(cells.iter().map(Option::is_some)));
        assert_eq!(probe.classes, [0, u32::try_from(on_stone.len()).expect("12 by 12"), 0, 0]);
    }
}
