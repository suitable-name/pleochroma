//! The recipe a step's goal implies on its own ([`default_perform`]).

use super::{
    super::{
        EMPTY_START_PREFORM, NEW_DESIGN_CREATED, UiFact,
        goal::{Goal, MeetKind},
        solving_events::{SNAPSHOT_TAKEN, SOLVE_REQUESTED},
        valid_view_mode,
        viewing_events::{
            CONTEXT_HELP_OPENED, HELP_OPENED, SHORTCUTS_OPENED, SLICE_STARTED, SNAP_TOGGLED,
        },
    },
    CMD_SNAPSHOT, CMD_SOLVE, Perform, TierEntry,
    resolve::index_text,
};
use pleochroma_cut_core::{FreshDesignSpec, MaterialSelection};

/// The palette command that does what raises UI event `name`, when one does it and nothing
/// else needs to happen first.
fn event_command(name: &str) -> Option<&'static str> {
    match name {
        SOLVE_REQUESTED => Some(CMD_SOLVE),
        SNAPSHOT_TAKEN => Some(CMD_SNAPSHOT),
        SHORTCUTS_OPENED => Some("help.shortcuts"),
        HELP_OPENED => Some("help.manual"),
        CONTEXT_HELP_OPENED => Some("help.context"),
        SNAP_TOGGLED => Some("view.snap"),
        SLICE_STARTED => Some("view.slice"),
        _ => None,
    }
}

/// The fresh-design recipe for a goal that states the gear, the symmetry and the mirror.
fn fresh_design(gear_teeth: u32, symmetry_order: u32, mirror: bool) -> Option<Perform> {
    Some(Perform::NewDesign {
        template_index: 0,
        spec: Box::new(FreshDesignSpec {
            gear_teeth: i32::try_from(gear_teeth).ok()?,
            symmetry_order,
            mirror,
            material: MaterialSelection::none(),
            preform: EMPTY_START_PREFORM,
        }),
    })
}

/// The parts of the default recipe for `goal`, or `None` when the goal does not say enough.
fn default_parts(goal: &Goal) -> Option<Vec<Perform>> {
    match goal {
        Goal::Manual
        | Goal::TierExists(_)
        | Goal::TierCountAtLeast(_)
        | Goal::DesignRebuilt { .. }
        | Goal::YieldApplied
        | Goal::Check { .. }
        | Goal::Any(_) => None,
        Goal::GearIndexOffset(offset) => Some(vec![Perform::GearIndexOffset(format!("{offset}"))]),
        Goal::CheaterOffset { tier, offset_deg } => Some(vec![Perform::CheaterOffset {
            tier: tier.clone(),
            text: format!("{offset_deg}"),
        }]),
        Goal::ConcaveTierMatches { tier, .. } => Some(vec![Perform::AddConcaveTier(tier.clone())]),
        Goal::Event(name) => event_command(name).map(|id| vec![Perform::command(id)]),
        Goal::TierMatches {
            name,
            angle_deg,
            indices,
            constraint_kind,
            ..
        } => {
            // Only the Meets kinds that need no further text can be derived; a named facet,
            // an exact scale value or a target needs a recipe of its own. A culet keeps its
            // minus zero, which is what puts it on the pavilion side.
            let angle = if *angle_deg == 0.0 && angle_deg.is_sign_negative() {
                "-0".to_owned()
            } else {
                angle_deg.abs().to_string()
            };
            let mut entry = TierEntry::of(name).angle(&angle);
            match constraint_kind {
                None => {}
                Some(MeetKind::Unspecified) => entry = entry.meets(0, ""),
                Some(MeetKind::Named | MeetKind::ExactScale | MeetKind::Target) => return None,
            }
            if let Some(list) = indices {
                entry = entry.indices(&index_text(list));
            }
            Some(vec![Perform::Tier(entry)])
        }
        Goal::Material(name) => Some(vec![Perform::Material(name.clone())]),
        Goal::SolvedClosed => Some(vec![Perform::solve()]),
        Goal::ViewMode(mode) => valid_view_mode(*mode).then(|| vec![Perform::ViewMode(*mode)]),
        Goal::InspectorTab(tab) => Some(vec![Perform::InspectorTab(*tab)]),
        Goal::Ui(fact) => match fact {
            UiFact::HistoryView(view) => Some(vec![Perform::HistoryView(*view)]),
            UiFact::OptimizeView(view) => Some(vec![Perform::OptimizeView(*view)]),
            _ => None,
        },
        Goal::FreshDesign {
            gear_teeth,
            symmetry_order,
            mirror,
        } => fresh_design(*gear_teeth, *symmetry_order, *mirror).map(|design| vec![design]),
        Goal::All(goals) => {
            let mut parts: Vec<Perform> = Vec::new();
            let mut events: Vec<&str> = Vec::new();
            for goal in goals {
                if let Goal::Event(name) = goal {
                    events.push(name);
                } else {
                    parts.extend(default_parts(goal)?);
                }
            }
            // An event the other parts raise by themselves needs nothing of its own; any other
            // event is an action of its own.
            for name in events {
                let raised_by_parts = (name == NEW_DESIGN_CREATED
                    && parts
                        .iter()
                        .any(|part| matches!(part, Perform::NewDesign { .. })))
                    || event_command(name).is_some_and(|id| {
                        parts
                            .iter()
                            .any(|part| matches!(part, Perform::Command(known) if known == id))
                    });
                if !raised_by_parts {
                    parts.extend(default_parts(&Goal::Event(name.to_owned()))?);
                }
            }
            Some(parts)
        }
    }
}

/// The recipe the step's own goal implies, or `None` when the goal does not say enough to
/// derive one (a Check goal, an exact Meets value, a dialog's outcome).
#[must_use]
pub fn default_perform(goal: &Goal) -> Option<Perform> {
    let mut parts = default_parts(goal)?;
    match parts.len() {
        0 => None,
        1 => parts.pop(),
        _ => Some(Perform::Sequence(parts)),
    }
}
