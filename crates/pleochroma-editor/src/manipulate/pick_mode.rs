//! Pick mode for the meet point, shared by the desktop and the browser.
//!
//! It decides which tier can be armed, the rings of each landed frame, the lit ring
//! and its outline, accepting a ring and leaving the mode again.
//!
//! # Life of the mode
//!
//! [`PickMode::arm`] accepts a tier that can take a pick and remembers the Cut slider value
//! the caller parks the slider on ([`parked_cutoff`]): the stone the tier is cut from. Every
//! landed frame hands the frame's rings to [`PickMode::set_rings`]; the pointer or the arrow
//! keys light one of them ([`PickMode::light`], [`PickMode::step`]), which decides the hint
//! ([`PickMode::hint`]) and the facets to outline ([`PickMode::outline`]). Accepting a ring
//! ([`PickMode::choose`], judged against the [`PickWorld`] as it is now; [`PickSession::accept`]
//! adds the cached corner) either leaves the mode or cuts the tier to the corner;
//! [`after_pick`] says what the outcome of that edit does to the mode. [`pending_exit`] names
//! every other reason the mode ends ([`PickExit`]), and [`restored_cutoff`] says whether the
//! slider goes back afterwards. While the mode is off, [`resting_rings`] keeps the selected
//! tier's own ring on screen.
//!
//! # The row stamp
//!
//! An edit publishes the Meet Point row at once, while the masts on hand are still those of
//! the solve before it. [`PickRowStamp`] records which masts the row was last worked out from
//! and whether it was waiting for a newer solve ([`row_awaits_solve`]): a landed frame notes
//! its generation ([`PickRowStamp::note_landed`]) and the row publishes again when
//! [`PickRowStamp::due`] says so.
//!
//! # The corner cache
//!
//! [`PickCornerCache`] keeps the corners of one tier of one design generation and one solved
//! masts generation ([`PickCornerCache::corners`]), so a landed frame only projects them.
//!
//! Plain values only: no window, no thread, no clock (wasm).

use super::{
    meet_pick::{
        PickRing, PickRingKind, accessible_ring, hint_armed, hint_none_visible, hint_ring,
        join_names, step_ring, toast_picked,
    },
    provisional::tier_step,
};
use crate::{
    tier_label::shown_tier_names,
    view_model::meet_pick_row::{meet_pick_blocked_text, met_names_shown},
};
use pleochroma_cut_core::{Design, PickCorner};
use pleochroma_solid::cut_position::CutPosition;
use std::rc::Rc;

/// Why pick mode ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickExit {
    /// Escape, Cancel, the pill, `M` or the command.
    Cancel,
    /// A corner was picked.
    Picked,
    /// Another tier was selected, or the selection was cleared.
    Selection,
    /// The rings are not on screen: a picture without the Solid layer, the Diagram, or a
    /// picture of another design.
    OtherView,
    /// The design changed from elsewhere (an edit, Undo, Redo).
    Edited,
    /// Another design replaced this one.
    Replaced,
    /// The Cut slider was moved by hand.
    SliderMoved,
    /// The Slice tool was switched on.
    Slice,
}

impl PickExit {
    /// Whether the Cut slider goes back to where it stood before the mode. A new design starts
    /// uncut, and a slider the user moved stays where the user put it.
    #[must_use]
    pub const fn restores_cut(self) -> bool {
        !matches!(self, Self::Replaced | Self::SliderMoved)
    }
}

/// What pick mode remembers from the moment it was armed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickArmed {
    /// The tier being cut to a corner.
    pub tier: usize,
    /// The design generation at arming; an edit moves it.
    pub generation: u64,
    /// The design epoch at arming; a replacement of the design moves it.
    pub epoch: u64,
    /// The Cut slider value the mode parked the slider on.
    pub parked: i32,
}

/// What the world looks like now, for [`pending_exit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickWorld {
    /// Whether the rings are not on screen: a picture without the Solid layer, the Diagram,
    /// or a picture of another design.
    pub other_view: bool,
    /// The selected tier, if any.
    pub selected: Option<usize>,
    /// The design generation.
    pub generation: u64,
    /// The design epoch.
    pub epoch: u64,
    /// The Cut slider value.
    pub cutoff: i32,
}

impl PickArmed {
    /// The world as [`pending_exit`] judges it against this arming.
    ///
    /// A design that replaced this one clears the selection, so while the epoch has moved
    /// the armed tier counts as selected and the exit reads [`PickExit::Replaced`] (which
    /// keeps the Cut slider as it is), not a plain [`PickExit::Selection`] that would put
    /// the previous design's saved slider value back.
    #[must_use]
    pub const fn world(
        &self,
        other_view: bool,
        selected: Option<usize>,
        generation: u64,
        epoch: u64,
        cutoff: i32,
    ) -> PickWorld {
        PickWorld {
            other_view,
            selected: if epoch == self.epoch {
                selected
            } else {
                Some(self.tier)
            },
            generation,
            epoch,
            cutoff,
        }
    }
}

/// Why the mode must end now, `None` while it can go on. Checked in the order a user would
/// notice them.
#[must_use]
pub fn pending_exit(armed: &PickArmed, now: &PickWorld) -> Option<PickExit> {
    if now.other_view {
        Some(PickExit::OtherView)
    } else if now.selected != Some(armed.tier) {
        Some(PickExit::Selection)
    } else if now.epoch != armed.epoch {
        Some(PickExit::Replaced)
    } else if now.generation != armed.generation {
        Some(PickExit::Edited)
    } else if now.cutoff != armed.parked {
        Some(PickExit::SliderMoved)
    } else {
        None
    }
}

/// The Cut slider value that draws the stone `tier` is cut from: every cutting step before the
/// tier's own. `None` when the design has no flat tier there.
#[must_use]
pub fn parked_cutoff(design: &Design, tier: usize) -> Option<i32> {
    let step = tier_step(design, tier)?;
    Some(CutPosition::from_steps(step, design.preview_step_count()).to_model())
}

/// The slider value to put back when `exit` ends the mode: the saved one, unless the exit keeps
/// the slider where it is or somebody moved it off the parked value.
#[must_use]
pub fn restored_cutoff(exit: PickExit, current: i32, parked: i32, saved: i32) -> Option<i32> {
    (exit.restores_cut() && current == parked && current != saved).then_some(saved)
}

/// The sentence in the Meet Point row while the mode is armed. `corners` is how many corners
/// the tier can be cut to, once known.
#[must_use]
pub fn armed_note(names: &[String], corners: Option<usize>) -> String {
    let lead = "Click a ringed corner in the view.";
    let Some(count) = corners else {
        return lead.to_owned();
    };
    let plural = if count == 1 { "corner" } else { "corners" };
    match names {
        [] => lead.to_owned(),
        [only] => format!("{lead} {only} has {count} {plural}; the pick says which one."),
        _ => format!(
            "{lead} {} meet in {count} {plural}; the pick says which one.",
            join_names(names)
        ),
    }
}

/// Whether the Meet Point row has to wait for a solve before it can say how a pick stands.
///
/// `design` is the design's generation, `masts` the generation the cached masts were solved for
/// and `landed` the generation of the last frame that landed. The row waits while the design is
/// newer than its masts and no frame of the design has landed yet. A frame of the design that
/// brought no masts is a solve that failed: no other masts are coming, so the row is worked out
/// from the ones on hand.
#[must_use]
pub fn row_awaits_solve(design: u64, masts: Option<u64>, landed: Option<u64>) -> bool {
    masts != Some(design) && landed != Some(design)
}

/// The masts the Meet Point row was last worked out from, its waiting flag and the last
/// landed frame.
#[derive(Debug, Default)]
pub struct PickRowStamp {
    /// The generation of the solved masts the row was last worked out from, `None` before the
    /// first solve. A frame that lands with other masts publishes the row again.
    masts: Option<u64>,
    /// Whether the row was last published as waiting for a solve.
    awaits: bool,
    /// The generation of the last frame of the committed design that landed, `None` before
    /// the first one.
    landed: Option<u64>,
}

impl PickRowStamp {
    /// Nothing worked out and no frame landed yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            masts: None,
            awaits: false,
            landed: None,
        }
    }

    /// Notes that a frame of the committed design stamped `generation` has landed.
    pub const fn note_landed(&mut self, generation: u64) {
        self.landed = Some(generation);
    }

    /// Whether the row publishes again: the solved masts are not the ones it was last worked
    /// out from, or the row no longer waits (or now has to wait) for a solve.
    #[must_use]
    pub fn due(&self, design: u64, masts: Option<u64>) -> bool {
        masts != self.masts || row_awaits_solve(design, masts, self.landed) != self.awaits
    }

    /// Records that the row of `design` is worked out from `masts`, and returns whether it
    /// waits for that solve ([`row_awaits_solve`]).
    #[must_use]
    pub fn stamp(&mut self, design: u64, masts: Option<u64>) -> bool {
        self.masts = masts;
        self.awaits = row_awaits_solve(design, masts, self.landed);
        self.awaits
    }
}

/// The corners of the stone cut before one tier, valid for one tier, one design generation
/// and one set of solved masts.
#[derive(Debug, Default)]
pub struct PickCornerCache {
    /// The tier, the design generation, the solved masts generation and the corners computed
    /// for them; `None` before the first computation.
    cached: Option<(usize, u64, u64, Rc<Vec<PickCorner>>)>,
}

impl PickCornerCache {
    /// An empty cache.
    #[must_use]
    pub const fn new() -> Self {
        Self { cached: None }
    }

    /// The corners `compute` gives for `tier` of the design generation `design_generation`
    /// and the solved masts generation `solved_generation`, computed once per key and shared
    /// afterwards. A computation that gives `None` caches an empty list.
    #[must_use]
    pub fn corners(
        &mut self,
        tier: usize,
        design_generation: u64,
        solved_generation: u64,
        compute: impl FnOnce() -> Option<Vec<PickCorner>>,
    ) -> Rc<Vec<PickCorner>> {
        if let Some((cached_tier, design, solved, corners)) = &self.cached
            && *cached_tier == tier
            && *design == design_generation
            && *solved == solved_generation
        {
            return Rc::clone(corners);
        }
        let corners = Rc::new(compute().unwrap_or_default());
        self.cached = Some((
            tier,
            design_generation,
            solved_generation,
            Rc::clone(&corners),
        ));
        corners
    }

    /// The corner at `index` of the cached corners when they were computed for `tier` of the
    /// design generation `design_generation`.
    #[must_use]
    pub fn corner(&self, tier: usize, design_generation: u64, index: usize) -> Option<PickCorner> {
        let (cached_tier, design, _, corners) = self.cached.as_ref()?;
        if *cached_tier != tier || *design != design_generation {
            return None;
        }
        corners.get(index).cloned()
    }
}

/// An armed pick mode.
#[derive(Debug)]
pub struct PickMode {
    /// What the mode remembers from arming.
    armed: PickArmed,
    /// The Cut slider value before the mode parked it.
    saved_cutoff: i32,
    /// The tier names of the design, by tier index (the names the tier table shows).
    names: Vec<String>,
    /// The Meets names of the tier, for the row's sentence.
    meet_names: Vec<String>,
    /// How many corners the tier can be cut to, once computed.
    corner_count: Option<usize>,
    /// The rings of the last frame, in keyboard order.
    rings: Vec<PickRing>,
    /// The corner (index into the cached corners) the pointer or keyboard is on.
    lit_corner: Option<usize>,
}

impl PickMode {
    /// Arms pick mode for `tier` of `design`, remembering the design's `generation` and
    /// `epoch` at arming and the Cut slider value `saved_cutoff` the slider goes back to.
    ///
    /// # Errors
    ///
    /// `Err(None)` when the design has no flat tier at `tier` or nothing is cut before it
    /// ([`parked_cutoff`]); `Err(Some(reason))` when the tier cannot take a pick at all, with
    /// the sentence that says why ([`meet_pick_blocked_text`]).
    pub fn arm(
        design: &Design,
        tier: usize,
        generation: u64,
        epoch: u64,
        saved_cutoff: i32,
    ) -> Result<Self, Option<String>> {
        if tier >= design.tiers.len() {
            return Err(None);
        }
        // A blocked tier always says why, also one with nothing to park the slider on.
        if let Some(block) = design.meet_pick_blocked(tier) {
            return Err(Some(meet_pick_blocked_text(design, tier, block)));
        }
        let Some(parked) = parked_cutoff(design, tier) else {
            return Err(None);
        };
        let names = shown_tier_names(design);
        let meet_names = met_names_shown(design, &names, tier);
        Ok(Self {
            armed: PickArmed {
                tier,
                generation,
                epoch,
                parked,
            },
            saved_cutoff,
            names,
            meet_names,
            corner_count: None,
            rings: Vec::new(),
            lit_corner: None,
        })
    }

    /// What the mode remembers from arming.
    #[must_use]
    pub const fn armed(&self) -> PickArmed {
        self.armed
    }

    /// The Cut slider value before the mode parked it.
    #[must_use]
    pub const fn saved_cutoff(&self) -> i32 {
        self.saved_cutoff
    }

    /// The armed tier's display name.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.names[self.armed.tier]
    }

    /// The tier names of the design, by tier index (the names the tier table shows).
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The rings of the last landed frame, in keyboard order.
    #[must_use]
    pub fn rings(&self) -> &[PickRing] {
        &self.rings
    }

    /// The position in [`Self::rings`] of the lit ring, `None` when none is lit.
    #[must_use]
    pub fn lit(&self) -> Option<usize> {
        let corner = self.lit_corner?;
        self.rings.iter().position(|ring| ring.corner == corner)
    }

    /// Stores the rings of the frame that just landed and how many corners the tier can be
    /// cut to. Returns true when a non-zero count becomes known for the first time, so the
    /// Meet Point row publishes again.
    #[must_use]
    pub fn set_rings(&mut self, rings: Vec<PickRing>, corner_count: usize) -> bool {
        self.rings = rings;
        let first = self.corner_count.is_none() && corner_count > 0;
        if corner_count > 0 {
            self.corner_count = Some(corner_count);
        }
        first
    }

    /// Lights the ring at `index` (`None`: none). Returns whether the lit ring changed.
    #[must_use]
    pub fn light(&mut self, index: Option<usize>) -> bool {
        let corner = index
            .and_then(|i| self.rings.get(i))
            .map(|ring| ring.corner);
        let changed = self.lit_corner != corner;
        self.lit_corner = corner;
        changed
    }

    /// Lights the ring `delta` steps on from the lit one through the rings
    /// ([`step_ring`]). Returns whether the lit ring changed.
    #[must_use]
    pub fn step(&mut self, delta: i32) -> bool {
        let Some(next) = step_ring(&self.rings, self.lit(), delta) else {
            return false;
        };
        self.light(Some(next))
    }

    /// The hint strip: what the lit ring is and what a click does, or why there is no ring to
    /// pick.
    #[must_use]
    pub fn hint(&self) -> String {
        match self
            .lit()
            .and_then(|i| self.rings.get(i).map(|ring| (i, ring)))
        {
            Some((position, ring)) => format!(
                "{} {}",
                hint_ring(ring, self.label(), &self.names),
                accessible_ring(position, self.rings.len(), ring)
            ),
            None if self.rings.is_empty() => hint_none_visible(self.label()),
            None => hint_armed(self.label()),
        }
    }

    /// The facet ids to outline for the lit ring, empty when no pickable ring is lit.
    #[must_use]
    pub fn outline(&self) -> Vec<u32> {
        self.lit()
            .and_then(|i| self.rings.get(i))
            .filter(|ring| ring.pickable())
            .map_or_else(Vec::new, |ring| ring.facets.clone())
    }

    /// The sentence in the Meet Point row while the mode is armed.
    #[must_use]
    pub fn note(&self) -> String {
        armed_note(&self.meet_names, self.corner_count)
    }

    /// What clicking or accepting the ring at `index` does in the world `now`.
    ///
    /// Nothing for a missing or unnamed ring. Then the world is judged ([`pending_exit`], the
    /// check every landed frame runs), so a click that outlived its selection, design, slider
    /// or view ends the mode instead of cutting the design as it is now. The ring the tier
    /// already meets on leaves the mode; any other cuts the tier to the ring's corner.
    #[must_use]
    pub fn choose(&self, index: usize, now: &PickWorld) -> PickChoice {
        let Some(ring) = self.rings.get(index) else {
            return PickChoice::Nothing;
        };
        if ring.kind == PickRingKind::Unnamed {
            return PickChoice::Nothing;
        }
        if let Some(exit) = pending_exit(&self.armed, now) {
            return PickChoice::Leave(exit);
        }
        if ring.kind == PickRingKind::Current {
            return PickChoice::Leave(PickExit::Cancel);
        }
        PickChoice::Cut {
            corner: ring.corner,
            toast: toast_picked(self.label(), &ring.names),
        }
    }
}

/// What accepting a ring does. `C` names the corner: its position in the cached corners
/// ([`PickMode::choose`]) or the corner itself ([`PickSession::accept`]).
#[derive(Debug, PartialEq, Eq)]
pub enum PickChoice<C = usize> {
    /// Nothing is picked: no ring at that position, or a ring that cannot be picked.
    Nothing,
    /// The mode ends for this reason and picks nothing.
    Leave(PickExit),
    /// Cut the armed tier to the corner at `corner`; `toast` says so afterwards.
    Cut {
        /// The corner.
        corner: C,
        /// The toast of the pick.
        toast: String,
    },
}

/// What the outcome of the pick edit does to the mode.
#[derive(Debug, PartialEq, Eq)]
pub enum PickAfter {
    /// The mode ends: with an optional toast after a pick, none when the ring was the pick the
    /// tier already had.
    Leave {
        /// Why the mode ended.
        exit: PickExit,
        /// The toast to show after leaving, if any.
        toast: Option<String>,
    },
    /// The edit was refused with this reason; the mode stays armed.
    Refused(String),
}

/// What the outcome of the session's pick edit means for the mode.
///
/// A changed design leaves with the pick's toast, an unchanged one (`Ok(false)`) leaves
/// without one, and an error stays armed with the reason.
#[must_use]
pub fn after_pick(outcome: Result<bool, String>, toast: String) -> PickAfter {
    match outcome {
        Ok(true) => PickAfter::Leave {
            exit: PickExit::Picked,
            toast: Some(toast),
        },
        Ok(false) => PickAfter::Leave {
            exit: PickExit::Cancel,
            toast: None,
        },
        Err(text) => PickAfter::Refused(text),
    }
}

/// The rings that stay on screen while the mode is off: those of the selected tier's own pick.
#[must_use]
pub fn resting_rings(rings: Vec<PickRing>) -> Vec<PickRing> {
    rings
        .into_iter()
        .filter(|ring| ring.kind == PickRingKind::Current)
        .collect()
}

/// The state of pick mode a caller keeps: the armed mode, the corner cache and the row stamp.
#[derive(Debug, Default)]
pub struct PickSession {
    /// The armed mode, `None` while the mode is off.
    pub mode: Option<PickMode>,
    /// The corners of the stone cut before the tier on screen.
    pub corners: PickCornerCache,
    /// The masts the Meet Point row was last worked out from, and the last landed frame.
    pub row: PickRowStamp,
}

impl PickSession {
    /// No mode, no cached corners, nothing stamped.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: None,
            corners: PickCornerCache::new(),
            row: PickRowStamp::new(),
        }
    }

    /// What clicking or accepting the ring at `index` does in the world `now`
    /// ([`PickMode::choose`]), with the corner taken from the cache.
    ///
    /// Nothing when the mode is off or the cache does not hold that corner for the armed
    /// tier and design generation.
    #[must_use]
    pub fn accept(&self, index: usize, now: &PickWorld) -> PickChoice<PickCorner> {
        let Some(mode) = self.mode.as_ref() else {
            return PickChoice::Nothing;
        };
        match mode.choose(index, now) {
            PickChoice::Nothing => PickChoice::Nothing,
            PickChoice::Leave(exit) => PickChoice::Leave(exit),
            PickChoice::Cut { corner, toast } => self
                .corners
                .corner(mode.armed.tier, mode.armed.generation, corner)
                .map_or(PickChoice::Nothing, |corner| PickChoice::Cut {
                    corner,
                    toast,
                }),
        }
    }
}
