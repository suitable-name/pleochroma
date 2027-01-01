//! The routes of the reading steps, named by `harness_lessons::reading`.

use super::{materials, planner, preferences, stone, table::Run};
use crate::harness_lessons::reading::ReadingRoute;

/// The route that works `route`.
#[must_use]
pub const fn reading_route(route: ReadingRoute) -> Run {
    match route {
        ReadingRoute::FacetingMachine => preferences::faceting_machine,
        ReadingRoute::GroundAndBack => materials::ground_and_back,
        ReadingRoute::TurnAndReseed => stone::turn_and_reseed,
        ReadingRoute::ReadDoubling => stone::read_doubling,
        ReadingRoute::CompareAxisTurns => stone::compare_axis_turns,
        ReadingRoute::ShowSecondAxisNote => stone::show_second_axis_note,
        ReadingRoute::ReadRule => planner::read_the_rule,
        ReadingRoute::ShowAllFigures => planner::show_all_figures,
    }
}
