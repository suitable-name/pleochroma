//! Meet-preserving material Retarget.
//!
//! Shift is a projected preference; all search
//! starts and candidates retain the immutable operation-original network. Optical
//! scoring follows the real authored solve, and no follower/table correction runs
//! after scoring. Results form a bounded shape/optics frontier under hard limits.
//!
//! The module is split by topic: `settings` (what the cutter chose, the estimate, the inputs),
//! `bounds` (angle ranges, floors and the options for the optimizer), `start` (the stones a
//! search starts from), `candidates` (the options a search offers), `run` (the runs and the
//! whole search), `report` (what a search reports), `selection` and `probe`.

mod bounds;
mod candidates;
mod probe;
mod report;
mod run;
mod selection;
mod settings;
mod start;

pub use crate::retarget::plan::{PAVILION_MARGIN_CAP_DEG, pavilion_floor_deg};
pub use bounds::KEEP_LOOK_WEIGHT;
pub use probe::{ProbeOutcome, probe_evaluation};
pub use report::{
    CandidateKind, CandidateNumbers, CandidateRole, Removed, SearchCandidate, SearchError,
    SearchReport, StartPoint,
};
pub use run::run_search;
pub use settings::{
    CANDIDATES_KEPT, DEFAULT_EFFORT_INDEX, DEFAULT_RANGE_INDEX, EFFORT_CHOICES, RANGE_CHOICES_DEG,
    SearchBudget, SearchInputs, SearchSettings, estimate_text, progress_text,
};

#[cfg(test)]
use self::{
    bounds::{
        GuardFractions, angle_bounds, girdle_fraction, guard_fractions, raise_floor,
        search_options, shape_target,
    },
    candidates::{Columns, Ranking, RatedStone, RunContext, delivered_numbers},
    run::{Ran, RunCounter, first_stage, search_from, whole_replaces, whole_stage},
    start::{Start, choose_start, largest_part, look_keeping_start, shift_verdict, whole_start},
};

#[cfg(test)]
mod tests;
