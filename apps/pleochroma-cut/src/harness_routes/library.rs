//! The library: importing a design, searching, filtering, sorting, picking and opening.

mod filters;
mod open;
pub mod query;

pub use filters::put_filters_back;
pub(super) use open::open_adoptable_design;
pub use open::{open_row, open_saved_design, select_row};

use super::table::{Route, event, goal};
use pleochroma_editor::guide::viewing_events::{
    DESIGN_REPLACED, LIBRARY_DESIGN_SELECTED, LIBRARY_IMPORTED, LIBRARY_RANGE_SET,
    LIBRARY_SEARCH_CLEARED, LIBRARY_SEARCHED, LIBRARY_SHAPE_OR_GEAR_CHOSEN, LIBRARY_SORTED,
};

/// The label of the check of the step that waits for an imported design with meets to adopt.
const ADOPT_ALL_CHECK: &str = "Adopt All would switch two or more tiers";

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(LIBRARY_IMPORTED, open::import),
    event(LIBRARY_SEARCHED, filters::search),
    event(LIBRARY_SEARCH_CLEARED, filters::clear_search),
    event(LIBRARY_DESIGN_SELECTED, open::select_design),
    event(LIBRARY_SHAPE_OR_GEAR_CHOSEN, filters::shape),
    event(LIBRARY_RANGE_SET, filters::range),
    event(LIBRARY_SORTED, filters::sort),
    event(DESIGN_REPLACED, open::replace_design),
    goal(ADOPT_ALL_CHECK, open::open_adoptable_design),
];
