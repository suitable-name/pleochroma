//! The figures a trial made from a path carries.

use crate::trials::RunFigures;
use pleochroma_cut_core::explore::PathFigures;

/// The figures of a trial made from `path`, read against `open`: the base of the first level.
#[must_use]
pub fn figures_against_open(path: &PathFigures, open: &PathFigures) -> RunFigures {
    RunFigures {
        path: path.clone(),
        base: open.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::measured_figures, figures_against_open};

    #[test]
    fn figures_are_read_against_the_open_design() {
        let mut path = measured_figures();
        path.table_up.brilliance_pct = 85.0;
        let mut open = measured_figures();
        open.table_up.brilliance_pct = 70.0;

        let run = figures_against_open(&path, &open);
        assert!((run.path.table_up.brilliance_pct - 85.0).abs() < 1e-6);
        assert!((run.base.table_up.brilliance_pct - 70.0).abs() < 1e-6);

        let before = figures_against_open(&open, &open);
        assert!((before.path.table_up.brilliance_pct - 70.0).abs() < 1e-6);
        assert!((before.base.table_up.brilliance_pct - 70.0).abs() < 1e-6);
    }
}
