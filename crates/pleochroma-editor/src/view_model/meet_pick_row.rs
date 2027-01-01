//! The tier form's Meet Point row: what the row says about the corner a tier is cut to.
//!
//! [`meet_pick_row`] reads the design's stored pick of one tier and how it stands after the solve
//! ([`pleochroma_cut_core::StoneWalk::meet_pick_states`]) and returns the state, the chip text and
//! the explanation under the row. A pick is only confirmed by a completed walk.
//! Without one the row can still report a lost facet or a dormant pick.
//! [`meet_pick_row_while_solving`] is the row while the masts on hand are older than the design:
//! it says the solve is running instead of judging the pick by them.
//! [`meet_pick_blocked_text`] words why a tier cannot take a pick at all.
//! [`pick_trouble_note`] gives the sentence for a pick that does not hold; the verdict shows
//! the same sentence in its meet-point reason, so the two cannot disagree.
//! [`met_names_shown`] names the tiers a Meets list resolves to as the tier table shows them:
//! the row and the verdict both name those tiers the display way.
//! [`meet_pick_panel`] gathers the row with the Pick in View button's hints, availability and
//! blocked reason into one plain [`MeetPickPanel`] that a front end pushes onto its tier form.

use super::row_format::format_index_value;
use crate::{
    depth_rule::{DepthSource, depth_source},
    manipulate::meet_pick::{clear_button_tooltip, join_names, pick_button_tooltip},
    retarget::plan::tier_display_names,
    solve_policy::SolvedWalk,
    tier_label::shown_tier_name,
};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetNameResolver, SolvedTier, classify_blocks,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, MeetPickBlock, MeetPickLoss, MeetPickState, TierMeetPick,
};

/// How the tier form shows a tier's meet pick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MeetPickRowState {
    /// The tier has no pick.
    #[default]
    None,
    /// The tier's facets pass through the picked corner, and the corner is on the stone.
    Met,
    /// Every picked facet exists, but a target or the tier's Meets setting overrides the pick.
    Dormant,
    /// The tier still passes through the picked point, but an earlier tier cut the corner away.
    OffStone,
    /// The corner cannot be formed. The tier falls back to its current depth rule.
    Lost,
    /// The design changed after the last solve, and how the pick stands depends on the solve
    /// that is running: the row waits for it ([`meet_pick_row_while_solving`]).
    Solving,
    /// The pick is stored but no usable walk can verify it.
    Unavailable,
}

impl MeetPickRowState {
    /// The code the desktop's meet-pick row carries: `0` none, `1` met,
    /// `2` dormant, `3` off the stone, `4` lost, `5` solving, `6` unavailable.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Met => 1,
            Self::Dormant => 2,
            Self::OffStone => 3,
            Self::Lost => 4,
            Self::Solving => 5,
            Self::Unavailable => 6,
        }
    }
}

/// What the Meet Point row shows for one tier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeetPickRow {
    /// How the pick stands.
    pub state: MeetPickRowState,
    /// The row's chip: what the tier meets now (the corner's tier names as the table shows
    /// them, or who chooses the corner), or why the pick does not hold. Empty for a tier whose Meets setting has no
    /// corner to pick (an explicit scale).
    pub chip: String,
    /// The explanation under the row. Empty for a tier whose Meets setting has no corner to
    /// pick.
    pub note: String,
}

/// The tier's display name at `index`, `""` for a position the list lacks.
fn label_at(display: &[String], index: usize) -> String {
    display.get(index).cloned().unwrap_or_default()
}

/// The display names of the tiers a pick's three facets belong to, in facet order, each once.
fn pick_tier_names(design: &Design, pick: &TierMeetPick, display: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(3);
    for facet in &pick.facets {
        let Some(tier) = design.index_of_tier_id(facet.tier) else {
            continue;
        };
        let name = label_at(display, tier);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The tiers a tier's Meets list names, as the tier table shows them, each once, in the order
/// the list names them.
///
/// Each entry is resolved the way the solver reads the list ([`MeetNameResolver`]) to tier
/// positions, which are shown by their display names from `display`; an entry that resolves to
/// no tier keeps its raw text. Empty for a constraint other than `MeetNamed` and for an
/// `index` the design lacks.
#[must_use]
pub fn met_names_shown(design: &Design, display: &[String], index: usize) -> Vec<String> {
    let Some(tier) = design.tiers.get(index) else {
        return Vec::new();
    };
    let MeetConstraint::MeetNamed(names) = &tier.constraint else {
        return Vec::new();
    };
    let inputs = design.meet_tier_inputs();
    let resolver = MeetNameResolver::new(&inputs);
    let mut shown: Vec<String> = Vec::new();
    let mut push = |name: String| {
        if !shown.contains(&name) {
            shown.push(name);
        }
    };
    for name in names {
        let refs = resolver.resolve_names(std::slice::from_ref(name)).refs;
        if refs.is_empty() {
            push(name.clone());
        } else {
            for tier_index in refs {
                if let Some(label) = display.get(tier_index) {
                    push(label.clone());
                }
            }
        }
    }
    shown
}

/// What a tier falls back to when its picked corner is lost, as the sentence writes it: the
/// tiers its Meets list names by their display names, the solver's shallowest vertex, or its
/// own depth.
fn fallback_text(design: &Design, display: &[String], index: usize) -> String {
    let Some(tier) = design.tiers.get(index) else {
        return "its own depth".to_string();
    };
    match &tier.constraint {
        MeetConstraint::MeetNamed(_) => {
            let names = met_names_shown(design, display, index);
            if names.is_empty() {
                "the shallowest point where its named facets meet".to_string()
            } else {
                format!("the shallowest point of {}", join_names(&names))
            }
        }
        MeetConstraint::MeetExisting => "the shallowest vertex the solver finds".to_string(),
        MeetConstraint::ScaleReference(_) => "its own depth".to_string(),
    }
}

/// Only an explicit walk entry can confirm a meet. If the walk or the entry is
/// missing, the stored references and depth rule may still establish a loss or dormancy.
fn state_of(
    design: &Design,
    states: Option<&[(usize, MeetPickState)]>,
    index: usize,
) -> Option<MeetPickState> {
    states
        .and_then(|entries| entries.iter().find(|&&(tier, _)| tier == index))
        .map(|&(_, state)| state)
        .or_else(|| design.meet_pick_state_of_design(index))
}

/// The first picked facet that does not exist: its tier's display name and index text. A pick
/// facet on the picking tier itself counts as missing, as the corner cannot be formed from it.
fn missing_facet(
    design: &Design,
    index: usize,
    pick: &TierMeetPick,
    display: &[String],
) -> Option<(String, String)> {
    pick.facets.iter().find_map(|facet| {
        let tier = design.index_of_tier_id(facet.tier)?;
        let present = tier != index && design.picked_facet_slot(tier, facet.index).is_some();
        (!present).then(|| (label_at(display, tier), format_index_value(facet.index)))
    })
}

/// The row of a tier without a pick.
fn unpicked_row(tier: &ConstraintTier, label: &str) -> MeetPickRow {
    let (chip, note) = match tier.constraint {
        MeetConstraint::MeetNamed(_) => (
            "Shallowest of the names",
            format!(
                "No corner picked: {label} meets the shallowest point where its named facets meet."
            ),
        ),
        MeetConstraint::MeetExisting => (
            "Chosen by the solver",
            format!("No corner picked: {label} meets the shallowest vertex the solver finds."),
        ),
        MeetConstraint::ScaleReference(_) => {
            return MeetPickRow::default();
        }
    };
    MeetPickRow {
        state: MeetPickRowState::None,
        chip: chip.to_string(),
        note,
    }
}

/// The Meet Point row of tier `index` of `design`, with `solved` the masts of the design's solve.
///
/// A tier without a pick says who chooses its corner. A picked tier says which corner it is cut
/// to, or why the pick does not hold (cut away by an earlier tier, lost with a removed tier or
/// facet or parallel planes, or not in use). An `index` the design lacks gives the empty row.
#[must_use]
pub fn meet_pick_row(design: &Design, solved: &[SolvedTier], index: usize) -> MeetPickRow {
    let walk = design
        .tier_meet_pick(index)
        .filter(|_| !matches!(depth_source(design, index), Some(DepthSource::Target(_))))
        .and_then(|_| SolvedWalk::new(design, solved));
    meet_pick_row_in(design, walk.as_ref(), index)
}

/// [`meet_pick_row`] with the walk over the design's stone given by the caller.
///
/// Missing geometry leaves a pick unverified unless its state follows from the
/// design alone. Use [`meet_pick_rows_in`] for a whole table.
#[must_use]
pub fn meet_pick_row_in(
    design: &Design,
    walk: Option<&SolvedWalk<'_>>,
    index: usize,
) -> MeetPickRow {
    let states = pick_states(design, walk);
    meet_pick_row_from_states(design, states.as_deref(), index)
}

/// How every stored pick stands, read once from `walk` (none when there is no walk or no pick).
fn pick_states(
    design: &Design,
    walk: Option<&SolvedWalk<'_>>,
) -> Option<Vec<(usize, MeetPickState)>> {
    if design.tier_meet_picks.is_empty() {
        return None;
    }
    Some(walk?.for_design(design)?.meet_pick_states())
}

/// The Meet Point rows of every tier of `design`, in tier order. The pick states are read from
/// `walk` once for the whole model and looked up per row.
#[must_use]
pub fn meet_pick_rows_in(design: &Design, walk: Option<&SolvedWalk<'_>>) -> Vec<MeetPickRow> {
    let states = pick_states(design, walk);
    (0..design.tiers.len())
        .map(|index| meet_pick_row_from_states(design, states.as_deref(), index))
        .collect()
}

/// The Meet Point row's sentence for the pick of tier `index` when it does not hold.
///
/// The picked corner is cut away before the tier is cut ([`MeetPickState::OffStone`]) or can
/// no longer be formed ([`MeetPickState::Lost`]). `None` for a standing or dormant pick, for a
/// tier without a pick, and for an `index` the design lacks.
///
/// `states` are the pick states of a completed walk (`StoneWalk::meet_pick_states`), read as
/// [`meet_pick_row_from_states`] reads them. The verdict asks this so its reason and the row
/// give one sentence.
pub(crate) fn pick_trouble_note(
    design: &Design,
    display: &[String],
    states: &[(usize, MeetPickState)],
    index: usize,
) -> Option<String> {
    design.tiers.get(index)?;
    let pick = design.tier_meet_pick(index)?;
    let state = state_of(design, Some(states), index)?;
    pick_trouble_text(design, display, index, pick, state)
}

/// The sentence of `pick_trouble_note` for a state [`state_of`] already found.
///
/// It is the explanation under the row for a picked corner that is cut away before the tier is
/// cut or can no longer be formed. `None` for any other state.
fn pick_trouble_text(
    design: &Design,
    display: &[String],
    index: usize,
    pick: &TierMeetPick,
    state: MeetPickState,
) -> Option<String> {
    match state {
        MeetPickState::OffStone => {
            let label = label_at(display, index);
            Some(format!(
                "The picked corner is cut away before {label} is cut. {label} still passes \
                 through that point, but there is no corner to stop at."
            ))
        }
        MeetPickState::Lost(loss) => Some(lost_pick_note(design, display, index, pick, loss)),
        MeetPickState::Met | MeetPickState::Dormant => None,
    }
}

/// The sentence for a picked corner that can no longer be formed: why, and what the tier meets
/// until the cutter picks again.
fn lost_pick_note(
    design: &Design,
    display: &[String],
    index: usize,
    pick: &TierMeetPick,
    loss: MeetPickLoss,
) -> String {
    let label = label_at(display, index);
    let cause = match loss {
        MeetPickLoss::TierRemoved => "one of its tiers was removed".to_string(),
        MeetPickLoss::FacetRemoved => missing_facet(design, index, pick, display).map_or_else(
            || "one of its facets does not exist any more".to_string(),
            |(name, at)| format!("{name} has no facet at index {at} any more"),
        ),
        MeetPickLoss::PlanesParallel => "its facets no longer meet in one point".to_string(),
    };
    if matches!(depth_source(design, index), Some(DepthSource::Target(_))) {
        return format!(
            "The picked corner of {label} no longer exists: {cause}. A target sets this tier's depth."
        );
    }
    let fallback = fallback_text(design, display, index);
    format!(
        "The picked corner of {label} no longer exists: {cause}. {label} meets {fallback} \
         until you pick again."
    )
}

/// A walk supplies one state per pick. An absent entry leaves geometry unverified.
pub(crate) fn meet_pick_row_from_states(
    design: &Design,
    states: Option<&[(usize, MeetPickState)]>,
    index: usize,
) -> MeetPickRow {
    let Some(tier) = design.tiers.get(index) else {
        return MeetPickRow::default();
    };
    let targeted = matches!(depth_source(design, index), Some(DepthSource::Target(_)));
    if targeted && design.tier_meet_pick(index).is_none() {
        return MeetPickRow::default();
    }
    let display = tier_display_names(design);
    let label = label_at(&display, index);
    let Some(pick) = design.tier_meet_pick(index) else {
        return unpicked_row(tier, &label);
    };
    let Some(state) = state_of(design, states, index) else {
        return MeetPickRow {
            state: MeetPickRowState::Unavailable,
            chip: "Corner not checked".to_string(),
            note:
                "The picked corner needs a solved, closed stone. Check the design and solve again."
                    .to_string(),
        };
    };
    match state {
        MeetPickState::Met => {
            let corner = pick_tier_names(design, pick, &display);
            MeetPickRow {
                state: MeetPickRowState::Met,
                chip: corner.join(" \u{b7} "),
                note: format!(
                    "{label} is cut until it reaches the corner where {} meet. The pick follows \
                     that corner when angles change.",
                    join_names(&corner)
                ),
            }
        }
        MeetPickState::OffStone => MeetPickRow {
            state: MeetPickRowState::OffStone,
            chip: "corner cut away".to_string(),
            note: pick_trouble_text(design, &display, index, pick, MeetPickState::OffStone)
                .unwrap_or_default(),
        },
        MeetPickState::Dormant if targeted => MeetPickRow {
            state: MeetPickRowState::Dormant,
            chip: "not in use".to_string(),
            note:
                "A target sets this tier's depth. Restore its named meets to use the picked corner."
                    .to_string(),
        },
        // Every tier of the corner still exists, so its complete list can be restored.
        MeetPickState::Dormant => MeetPickRow {
            state: MeetPickRowState::Dormant,
            chip: "not in use".to_string(),
            note: format!(
                "The picked corner is not in use: the Meets setting or the names of {label} no \
                 longer include {}. Clear the pick, or restore the names to use it.",
                join_names(&pick_tier_names(design, pick, &display))
            ),
        },
        MeetPickState::Lost(loss) => MeetPickRow {
            state: MeetPickRowState::Lost,
            chip: "corner lost".to_string(),
            note: pick_trouble_text(design, &display, index, pick, MeetPickState::Lost(loss))
                .unwrap_or_default(),
        },
    }
}

/// The chip of a picked tier whose solve has not landed yet ([`meet_pick_row_while_solving`]).
pub const MEET_PICK_SOLVING_CHIP: &str = "Solving...";

/// The Meet Point row while a fresh solve is pending. No walk is built from
/// the caller's previous masts, even if they still match the tier count.
///
/// Whether the tier reaches its picked corner, and whether that corner is still on the stone,
/// can only be read from the masts of the design as it is now. Judged by older masts, a tier
/// just cut to a corner does not pass through it and would read "corner cut away". Such a row
/// therefore says that the solve is running ([`MeetPickRowState::Solving`]) and says nothing
/// about the corner.
///
/// The design alone identifies tiers without a pick, dormant picks and
/// references to removed tiers or facets. Plane intersections await the solve.
#[must_use]
pub fn meet_pick_row_while_solving(
    design: &Design,
    _stale: &[SolvedTier],
    index: usize,
) -> MeetPickRow {
    let row = meet_pick_row_in(design, None, index);
    if row.state != MeetPickRowState::Unavailable {
        return row;
    }
    MeetPickRow {
        state: MeetPickRowState::Solving,
        chip: MEET_PICK_SOLVING_CHIP.to_string(),
        note: "The design is being solved. This row shows how the picked corner stands when \
               the solve is done."
            .to_string(),
    }
}

/// The sentence that says why tier `index` cannot take a pick ([`MeetPickBlock`]).
#[must_use]
pub fn meet_pick_blocked_text(design: &Design, index: usize, block: MeetPickBlock) -> String {
    let label = label_at(&tier_display_names(design), index);
    match block {
        MeetPickBlock::NothingCutBefore => {
            format!("Nothing is cut before {label}, so there is no corner to pick.")
        }
        MeetPickBlock::SoleBlockAnchor => {
            let block = match classify_blocks(&design.meet_tier_inputs()).get(index) {
                Some(Block::Crown) => "crown",
                Some(Block::Pavilion) => "pavilion",
                Some(Block::Girdle) => "girdle",
                None => "block",
            };
            format!(
                "{label} is the only tier that sets the size of the {block}. Give another \
                 {block} tier an exact scale value first."
            )
        }
        MeetPickBlock::SizingTier => {
            format!("{label} sets the stone's size and cannot meet a corner.")
        }
    }
}

/// Everything a tier form's Meet Point row shows: the row's state, chip and note, whether the
/// selected tier can take a pick, why not, and the hints of the row's buttons.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeetPickPanel {
    /// The row's state code: `0` none, `1` met, `2` dormant, `3` off the stone, `4` lost,
    /// `5` solving, `6` unavailable; `0` for the empty panel.
    pub state: i32,
    /// The row's chip ([`MeetPickRow::chip`]).
    pub chip: String,
    /// The explanation under the row ([`MeetPickRow::note`]), or the armed sentence while pick
    /// mode is armed for the tier.
    pub note: String,
    /// Whether the tier can take a pick at all ([`Design::meet_pick_blocked`]).
    pub pick_available: bool,
    /// Why the tier cannot take a pick ([`meet_pick_blocked_text`]); empty when it can.
    pub blocked_reason: String,
    /// The tooltip of the Pick in View button.
    pub button_hint: String,
    /// The tooltip of the Clear button.
    pub clear_hint: String,
}

/// The Meet Point panel of `tier` of `design`, with `masts` the masts of the design's solve and
/// `awaits_solve` whether the masts on hand are older than the design.
///
/// The row is [`meet_pick_row_while_solving`] when `awaits_solve`, else [`meet_pick_row`];
/// `armed_note` replaces the row's note while pick mode is armed for the tier. `None` or a tier
/// the design lacks gives [`MeetPickPanel::default`].
#[must_use]
pub fn meet_pick_panel(
    design: &Design,
    masts: &[SolvedTier],
    tier: Option<usize>,
    awaits_solve: bool,
    armed_note: Option<String>,
) -> MeetPickPanel {
    let Some(index) = tier.filter(|&index| index < design.tiers.len()) else {
        return MeetPickPanel::default();
    };
    let row = if awaits_solve {
        meet_pick_row_while_solving(design, masts, index)
    } else {
        meet_pick_row(design, masts, index)
    };
    let label = shown_tier_name(design, index);
    let blocked = design.meet_pick_blocked(index);
    MeetPickPanel {
        state: row.state.code(),
        chip: row.chip,
        note: armed_note.unwrap_or(row.note),
        pick_available: blocked.is_none(),
        blocked_reason: blocked
            .map_or_default(|block| meet_pick_blocked_text(design, index, block)),
        button_hint: pick_button_tooltip(&label),
        clear_hint: clear_button_tooltip(&label),
    }
}

/// The standard round brilliant with its lower girdle cut to a picked corner, and its solved
/// masts.
///
/// The corner is the one of the girdle and the pavilion mains; the fixture is shared by the
/// Meet Point row tests and the verdict's pick trouble test.
#[cfg(test)]
pub(crate) fn picked_brilliant() -> (Design, Vec<SolvedTier>) {
    const GIRDLE: usize = 4;
    const PAVILION_MAIN: usize = 5;
    const LOWER_GIRDLE: usize = 6;
    let mut session = crate::test_support::brilliant_session();
    let solved = session.design.solve().expect("every tier is pinned");
    let corner = session
        .design
        .pick_corners(&solved, LOWER_GIRDLE)
        .expect("the stone closes")
        .into_iter()
        .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
        .expect("the girdle and the mains form a corner");
    session
        .pick_meet_corner(LOWER_GIRDLE, &corner)
        .expect("the corner can be picked")
        .expect("the first pick makes an edit");
    let solved = session.design.solve().expect("the picked design solves");
    (session.design, solved)
}

#[cfg(test)]
mod tests;
