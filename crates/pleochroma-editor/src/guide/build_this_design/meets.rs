//! Choosing which facets a generated tier can meet, in the lesson's cutting order.

use super::{MAX_MEET_TIERS, TierFacts};
use crate::guide::{MeetKind, build_text::mast_text};
use pleochroma::geometry::meet_solver::{
    MeetConstraint, MeetNameResolver, SolveStrategy, SolvedTier, TokenResolution,
};
use pleochroma_cut_core::{Design, MEET_TOLERANCE_FRACTION, PickCorner};
use std::collections::VecDeque;

/// The corners of the stone cut so far, for every tier of the target.
pub(super) struct StoneCorners {
    /// Per tier, the corners it can be cut to on the stone cut before it.
    by_tier: Vec<Vec<PickCorner>>,
    /// How far the depth that puts a tier through a corner may sit from the tier's own depth
    /// for the tier to end on that corner, in design units: the cutting sheet's margin for a
    /// meet, so a step names facets where the sheet would print a meet.
    tolerance: f64,
}

/// The corners each tier can be cut to on the stone cut before it. `None` for a design too
/// large to teach by meets ([`MAX_MEET_TIERS`]) and for a stone that does not close.
pub(super) fn stone_corners(target: &Design, masts: &[f64]) -> Option<StoneCorners> {
    if target.tiers.len() > MAX_MEET_TIERS {
        return None;
    }
    let solved: Vec<SolvedTier> = masts
        .iter()
        .map(|&mast| SolvedTier {
            mast,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        })
        .collect();
    let walk = target.stone_walk(&solved)?;
    Some(StoneCorners {
        by_tier: walk.pick_corners_by_tier(),
        tolerance: MEET_TOLERANCE_FRACTION * walk.cut_meets().size,
    })
}

/// Why a tier states its depth with Meets: Scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ExactReason {
    /// The first tier of its block: the solver needs one anchor per block.
    Anchor,
    /// The tier ends on no corner of the stone cut so far, and the original states no meet the
    /// lesson can follow.
    NoMeetPoint,
    /// The original does not say what the tier meets, or names something the lesson cannot
    /// match, and the stone could not be looked at for a corner.
    NoMeetInfo,
    /// What the original meets is cut later in the lesson.
    MeetsLater,
    /// Meeting it put the tier this many percent away from the original.
    Missed(f64),
    /// Its meet could not be solved: the solver failed on the tier in the lesson's check, so
    /// the tier states its depth directly as well.
    Unplaced,
    /// A tier cut before this one could not be placed by its meet, and the generator had no
    /// solve left to find out whether this one could.
    AfterMissed,
    /// The meets did not reproduce the design reliably.
    Everything,
    /// The design is too large to check meets for.
    TooLarge,
}

/// What a tier's "Meets" setting is in the lesson.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Meets {
    Exact(ExactReason),
    Named(Vec<String>),
    Unspecified,
}

impl Meets {
    pub(super) const fn kind(&self) -> MeetKind {
        match self {
            Self::Exact(_) => MeetKind::ExactScale,
            Self::Named(_) => MeetKind::Named,
            Self::Unspecified => MeetKind::Unspecified,
        }
    }

    pub(super) const fn is_exact(&self) -> bool {
        matches!(self, Self::Exact(_))
    }

    /// The entry of the Meets segment bar (`0` Unspecified vertex, `1` Named facet(s), `2` Exact
    /// scale value) and the text beside it, for a tier at depth `mast`.
    pub(super) fn form_entry(&self, mast: f64) -> (i32, String) {
        match self {
            Self::Unspecified => (0, String::new()),
            Self::Named(names) => (1, names.join(", ")),
            Self::Exact(_) => (2, mast_text(mast)),
        }
    }
}

/// How the lesson states the meets of tier `original`, and what the tier falls back on, in
/// order, when the generator's check finds that it does not come out as the original.
///
/// A tier the original pins to a depth is cut to a corner of the stone cut so far that it
/// ends on ([`corner_meets`]: the corner the file's notes name comes first), then to what the
/// file's notes say it meets, as they list it. A tier with a meet of its own keeps it, with
/// the corners it ends on as its next choices. A tier with none of these states its depth.
///
/// The names in the notes and in a stated meet are resolved by `resolver`, the solver's own
/// [`MeetNameResolver`] for `target`.
pub(super) fn meet_choices(
    target: &Design,
    original: usize,
    facts: &TierFacts,
    position: &[usize],
    resolver: &MeetNameResolver<'_>,
) -> (Meets, VecDeque<Meets>) {
    let tier = &target.tiers[original];
    let stated = |constraint: &MeetConstraint| {
        stated_meets(constraint, original, &facts.names, position, resolver)
    };
    let noted = noted_tiers(tier.imported_meet.as_ref(), original, resolver);
    let corners = corner_meets(original, facts, position, &noted);
    let mut choices: VecDeque<Meets> = VecDeque::new();
    let mut no_meet = if facts.corners.is_some() {
        ExactReason::NoMeetPoint
    } else {
        ExactReason::NoMeetInfo
    };
    match &tier.constraint {
        MeetConstraint::ScaleReference(_) => {
            choices.extend(corners.into_iter().map(Meets::Named));
            if let Some(imported @ (MeetConstraint::MeetExisting | MeetConstraint::MeetNamed(_))) =
                &tier.imported_meet
            {
                match stated(imported) {
                    Meets::Exact(ExactReason::MeetsLater) => no_meet = ExactReason::MeetsLater,
                    Meets::Exact(_) => {}
                    meets => {
                        if !choices.contains(&meets) {
                            choices.push_back(meets);
                        }
                    }
                }
            }
        }
        constraint => {
            match stated(constraint) {
                Meets::Exact(reason) => no_meet = reason,
                meets => choices.push_back(meets),
            }
            for corner in corners.into_iter().map(Meets::Named) {
                if !choices.contains(&corner) {
                    choices.push_back(corner);
                }
            }
        }
    }
    let first = choices.pop_front().unwrap_or(Meets::Exact(no_meet));
    (first, choices)
}

/// The meets that `stated` (a tier's own constraint, or what its file's notes say) asks for,
/// in the lesson's names; an exact depth, with the reason, when the lesson cannot follow it.
fn stated_meets(
    stated: &MeetConstraint,
    this: usize,
    names: &[String],
    position: &[usize],
    resolver: &MeetNameResolver<'_>,
) -> Meets {
    match stated {
        MeetConstraint::MeetExisting => Meets::Unspecified,
        MeetConstraint::MeetNamed(list) => resolve_named(list, this, names, position, resolver)
            .map_or_else(Meets::Exact, Meets::Named),
        MeetConstraint::ScaleReference(_) => Meets::Exact(ExactReason::NoMeetInfo),
    }
}

/// The facets to name for tier `original` when it ends on a corner of the stone cut so far.
///
/// For each such corner, the lesson names of the tiers that form it, in cutting order. The
/// corner to teach comes first; the others are what the tier falls back on.
///
/// The tier ends on a corner when the depth that puts it through the corner is its own depth,
/// within the cutting sheet's margin for a meet. Such a corner is taught only when naming its
/// tiers leads the solver back to it: the solver cuts a tier with named facets to the
/// shallowest corner all of them share, so a corner with a shallower one of the same tiers in
/// front of it cannot be reached by names.
///
/// A facet that runs from one meet point to another ends on both. `noted` are the tiers that
/// the notes of the design's file say this tier meets, in the notes' order, and
/// [`corner_rank`] puts the corner they name first. How close a corner's depth is to the
/// tier's decides nothing: within the margin the difference is rounding, and it would name
/// another corner on another machine.
fn corner_meets(
    original: usize,
    facts: &TierFacts,
    position: &[usize],
    noted: &[usize],
) -> Vec<Vec<String>> {
    let Some(stone) = facts.corners.as_ref() else {
        return Vec::new();
    };
    let Some(corners) = stone.by_tier.get(original) else {
        return Vec::new();
    };
    let mast = facts.masts[original];
    let ends_here = |depth: f64| (depth - mast).abs() <= stone.tolerance;
    let reached_by_names = |tiers: &[usize]| {
        let shallowest = corners
            .iter()
            .filter(|other| tiers.iter().all(|tier| other.tiers.contains(tier)))
            .map(|other| other.mast)
            .fold(f64::NEG_INFINITY, f64::max);
        ends_here(shallowest)
    };
    let mut ending: Vec<&[usize]> = Vec::new();
    for corner in corners {
        let tiers = corner.tiers.as_slice();
        let cut_before = tiers
            .iter()
            .all(|&tier| position[tier] < position[original]);
        if !tiers.is_empty()
            && cut_before
            && ends_here(corner.mast)
            && !ending.contains(&tiers)
            && reached_by_names(tiers)
        {
            ending.push(tiers);
        }
    }
    ending.sort_by_cached_key(|tiers| corner_rank(tiers, position, noted));
    ending
        .into_iter()
        .map(|tiers| {
            tiers
                .iter()
                .map(|&tier| facts.names[tier].clone())
                .collect()
        })
        .collect()
}

/// Where a corner stands among the corners a tier ends on: the smallest is taught first.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CornerRank {
    /// The notes of the design's file do not name every tier of the corner.
    unnoted: bool,
    /// Where the notes name the corner's tiers, in ascending order; empty for a corner they do
    /// not name. Notes that list two corners list the designer's own first.
    noted_at: Vec<usize>,
    /// How many facets the learner has to type.
    facets: usize,
    /// When the corner's tiers are cut, in ascending order.
    cut_at: Vec<usize>,
}

/// The rank of the corner that `tiers` form.
///
/// `position` says when each tier of the design is cut, and `noted` are the tiers that the
/// notes of the design's file name, in the notes' order. A corner whose tiers the notes all
/// name comes before one they do not, the corner of the tiers named first before the others;
/// then the corner with the fewest tiers; then the one whose tiers are cut first. Nothing here
/// reads a depth.
pub(super) fn corner_rank(tiers: &[usize], position: &[usize], noted: &[usize]) -> CornerRank {
    let mut noted_at: Vec<usize> = tiers
        .iter()
        .filter_map(|tier| noted.iter().position(|named| named == tier))
        .collect();
    let unnoted = noted_at.len() != tiers.len();
    if unnoted {
        noted_at.clear();
    } else {
        noted_at.sort_unstable();
    }
    let mut cut_at: Vec<usize> = tiers.iter().map(|&tier| position[tier]).collect();
    cut_at.sort_unstable();
    CornerRank {
        unnoted,
        noted_at,
        facets: tiers.len(),
        cut_at,
    }
}

/// The tiers that the notes of the design's file say tier `this` meets, in the notes' order.
///
/// Notes are resolved as the solver resolves them ([`MeetNameResolver`]): a compound corner
/// spec such as `1-2-G1` names each of its tiers, a bare letter or a plural names the tier
/// the solver gives it, and a token that names no tier (or names a point or prose) adds
/// nothing. Empty when the notes name no facets. The tier's own index is left out: the list
/// only orders the corners the tier ends on ([`corner_rank`]).
pub(super) fn noted_tiers(
    imported: Option<&MeetConstraint>,
    this: usize,
    resolver: &MeetNameResolver<'_>,
) -> Vec<usize> {
    let Some(MeetConstraint::MeetNamed(list)) = imported else {
        return Vec::new();
    };
    let mut noted: Vec<usize> = Vec::new();
    for token in list {
        let found = match resolver.resolve_token(token) {
            TokenResolution::Tiers(indices) | TokenResolution::Partial(indices) => indices,
            TokenResolution::Ignorable | TokenResolution::Unresolved => Vec::new(),
        };
        for index in found {
            if index != this && !noted.contains(&index) {
                noted.push(index);
            }
        }
    }
    noted
}

/// The lesson names of the tiers that `list` names, resolved as the solver resolves them
/// ([`MeetNameResolver`]).
///
/// A name that resolves to no tier is dropped, as the solver drops it. Empty when no name
/// resolves to a tier other than tier `this`; otherwise every named tier must be added
/// before `this`, and the names come in cutting order. Otherwise the tier falls back to an
/// exact depth.
fn resolve_named(
    list: &[String],
    this: usize,
    names: &[String],
    position: &[usize],
    resolver: &MeetNameResolver<'_>,
) -> Result<Vec<String>, ExactReason> {
    let mut refs = resolver.resolve_names(list).refs;
    refs.retain(|&found| found != this);
    if refs.is_empty() {
        return Err(ExactReason::NoMeetInfo);
    }
    if refs.iter().any(|&found| position[found] > position[this]) {
        return Err(ExactReason::MeetsLater);
    }
    refs.sort_by_key(|&found| position[found]);
    Ok(refs.into_iter().map(|found| names[found].clone()).collect())
}
