//! The Slice tool's provisional tier: a facet from a line dragged across the stone, tweaked
//! with the same three handles, then kept as one `Edit::AddTier` or discarded.
//!
//! [`ProvisionalSlice`] keeps its own design with one extra tier. Its frames stay
//! out of committed caches and its edits leave undo history untouched. A change
//! to the committed generation invalidates the slice (see [`session_outlives`]).
//!
//! The session and its rules are the only ones: the desktop, the web app and Android
//! each hold a [`ProvisionalSlice`] and add their own storage, widgets and replan
//! submission around it.

mod landing;
mod plan;

use super::{
    gesture::{AppliedEdit, GestureAnchor, GestureInputs, Step, tier_label},
    handles::HandleAvailability,
    slice::{SliceSide, SnappedFacet, flipped_mast, slice_indices},
    target::{DrawnFrame, HandleTarget, handle_map, ids_aligned, target_for},
    text,
};
use crate::{
    depth_rule::{DepthSource, depth_source, pin_edit},
    session::clamp_direct_angle,
    solve_policy::usable_geometry,
};
use glam::Vec3;
use pleochroma::geometry::meet_solver::{MeetConstraint, SolvedTier};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, TierId, TierMeetPick, TierTarget, design::TierRef, rotate_indices,
};
use pleochroma_solid::{
    facet_map::FacetMap,
    preview::{
        FrameGeometry, frame_answers_revision, is_provisional_generation, provisional_generation,
    },
};
use std::{collections::BTreeSet, rc::Rc, sync::Arc};

pub use landing::{LandedAction, expected_plane_count};
pub use plan::{SliceLine, SlicePlan, plan_slice, with_provisional_tier};

/// The angle step a sliced facet snaps to, in degrees.
pub const SLICE_ANGLE_STEP_DEG: f64 = 0.1;

/// The committed stone's corner points, shared with the frame they came from
/// (`FrameGeometry::corner_points`).
pub type CornerPoints = Arc<Vec<Vec3>>;

/// Only committed frames may update the solved-mast cache and the tier table.
#[must_use]
pub const fn frame_updates_mast_cache(generation: u64) -> bool {
    !is_provisional_generation(generation)
}

/// Whether a provisional session taken against `base_generation` still describes the
/// design: it does exactly while the editor's generation has not moved.
#[must_use]
pub const fn session_outlives(base_generation: u64, current_generation: u64) -> bool {
    base_generation == current_generation
}

/// The whole-tooth turn `more` amounts to on a wheel of `gear` teeth.
///
/// A turn of the wheel is periodic, so `more` is reduced into `0..gear` (never dropped,
/// however large the `i64` is), which always fits a `u32` and converts to `f64` without
/// a cast. `None` for a wheel with no teeth and for a turn by whole revolutions
/// (nothing moves).
#[must_use]
pub fn wheel_turn(more: i64, gear: u32) -> Option<u32> {
    if gear == 0 {
        return None;
    }
    u32::try_from(more.rem_euclid(i64::from(gear)))
        .ok()
        .filter(|&teeth| teeth != 0)
}

/// How many of `tier_facets` (the provisional tier's facet ids) touch the stone.
///
/// Counts those with a centroid in the frame on screen. `None` while `map` does not number
/// the facets of the frame `drawn` ([`ids_aligned`]), so nothing is known.
#[must_use]
pub fn surviving_facets(
    tier_facets: &[u32],
    centroids: &[Option<Vec3>],
    map: &FacetMap,
    drawn: DrawnFrame,
) -> Option<usize> {
    ids_aligned(map, drawn, centroids.len()).then(|| {
        tier_facets
            .iter()
            .filter(|&&id| centroids.get(id as usize).is_some_and(Option::is_some))
            .count()
    })
}

/// The Cut slider's value for the rough, before any tier is cut: `-1` is the whole design,
/// `n >= 0` the stone after the steps up to `n`.
pub const CUT_ROUGH: i32 = -2;

/// Whether the Cut slider shows fewer steps than reach the cutting step `step`.
///
/// `cutoff` is `-1` for the whole design and [`CUT_ROUGH`] for the rough alone. A step it
/// stops short of is not in the mesh on screen at all; at the rough every step is hidden.
///
/// `step` is a position in the cutting order ([`tier_step`]), the thing the slider counts,
/// NOT a tier's stored index: once concave tiers exist the cutting order interleaves them
/// with the flat tiers, so a flat tier's step is later than its stored index.
#[must_use]
pub fn cut_hides_tier(cutoff: i32, step: usize) -> bool {
    cutoff == CUT_ROUGH || usize::try_from(cutoff).is_ok_and(|through| through < step)
}

/// The cutting step that cuts the flat tier `tier_index` of `design`.
///
/// Its position in [`Design::preview_steps`], the order the Cut slider walks. For a design
/// without concave tiers that is the stored index itself. `None` when the design has no such
/// tier.
#[must_use]
pub fn tier_step(design: &Design, tier_index: usize) -> Option<usize> {
    design
        .preview_steps()
        .iter()
        .position(|step| *step == TierRef::Flat(tier_index))
}

/// Whether Keep may commit a provisional tier with `surviving` facets on the stone: a
/// tier that cuts nothing (or whose picture has not landed yet) is refused.
#[must_use]
pub const fn keep_allowed(surviving: Option<usize>) -> bool {
    matches!(surviving, Some(count) if count > 0)
}

/// Why a provisional slice is being dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardReason {
    /// The Discard button, Escape, or leaving Slice mode.
    User,
    /// The committed design was edited underneath the session.
    DesignChanged,
    /// A tier-list selection change is about to replan the committed design itself.
    SelectionChanged,
    /// A preview of another design is about to take the picture.
    PreviewStarted,
}

impl DiscardReason {
    /// Whether the committed design must be re-rendered to make the provisional
    /// outline disappear (a selection change replans on its own).
    #[must_use]
    pub const fn replans(self) -> bool {
        !matches!(self, Self::SelectionChanged)
    }

    /// The toast that says the session ended; `label` is the dropped tier's name.
    #[must_use]
    pub fn toast(self, label: &str) -> String {
        match self {
            Self::User => text::slice_discarded_toast(label),
            Self::DesignChanged => text::SLICE_CHANGED_TOAST.to_string(),
            Self::SelectionChanged => text::SLICE_SELECTION_TOAST.to_string(),
            Self::PreviewStarted => text::SLICE_PREVIEW_TOAST.to_string(),
        }
    }
}

/// The provisional tier and its snapped facet as they were at a handle press, for
/// Escape.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Identity of the provisional tier at the press.
    pub id: TierId,
    /// Its authored target, if any.
    pub target: Option<TierTarget>,
    /// Its picked corner, if any.
    pub pick: Option<TierMeetPick>,
    /// The provisional tier.
    pub tier: ConstraintTier,
    /// Its snapped facet.
    pub snapped: SnappedFacet,
}

/// The scale-reference mast of a provisional tier (its plane's distance along its
/// outward normal), or `None` for a tier pinned another way or without one.
const fn scale_reference_mast(tier: &ConstraintTier) -> Option<f64> {
    match &tier.constraint {
        MeetConstraint::ScaleReference(mast) if mast.is_finite() => Some(*mast),
        _ => None,
    }
}

/// The provisional slice: a design clone with the new tier last, and everything needed
/// to render, tweak, flip and keep it.
#[derive(Debug)]
pub struct ProvisionalSlice {
    /// The editor's generation when the session began.
    pub base_generation: u64,
    /// The revision of the provisional design: every edit of it takes a new one
    /// ([`Self::geometry_changed`], [`Self::restore`]). The replans are stamped with
    /// [`Self::generation`], and only a frame carrying that tag is the picture of this design
    /// ([`Self::answers`]).
    pub revision: u32,
    /// The committed design plus the provisional tier at `tier_index`.
    pub design: Arc<Design>,
    /// Where the provisional tier sits: the committed design's tier count.
    pub tier_index: usize,
    /// Which side of the line is cut away.
    pub side: SliceSide,
    /// The tangency mast of this side's line: the scale-reference mast the tier started
    /// at, before any depth drag. Flip measures the cut depth dragged in from it.
    pub tangent_mast: f64,
    /// Whether the Symmetric switch is on: the tier's indices are the symmetric orbit of
    /// `snapped.index` (or just that index with the switch off), except at angle 0, where a
    /// table or culet slice has no index positions.
    pub symmetric: bool,
    /// The snapped facet; `index` follows the index handle so the Symmetric toggle can
    /// rebuild the orbit from it.
    pub snapped: SnappedFacet,
    /// The dragged line, for Flip.
    pub line: SliceLine,
    /// The COMMITTED stone's corner points (a provisional frame's geometry describes
    /// the cut stone).
    pub base_corners: CornerPoints,
    /// The solved masts of the latest provisional frame.
    pub masts: Option<Vec<SolvedTier>>,
    /// A valid previous solve can seed an incremental replan after editing,
    /// but cannot describe the current frame or authorize Keep.
    replan_seed: Option<Vec<SolvedTier>>,
    /// The facet map of `design` against `masts`, rebuilt lazily.
    facet_map: Option<Rc<FacetMap>>,
    /// The facet ids currently outlined green.
    outline: Vec<u32>,
    /// Whether `masts` changed since the outline was last computed.
    masts_new: bool,
    /// How many of the tier's facets touch the stone in the latest provisional frame
    /// (`None` until one has landed for this design) -- see [`surviving_facets`].
    surviving: Option<usize>,
    /// The depth the tier was last pinned at, until the frame that solved it answers
    /// ([`Self::take_depth_cut`]).
    pending_depth_mast: Option<f64>,
    /// Whether a replan was submitted whose frame has not arrived
    /// ([`Self::await_frame`]).
    awaiting: bool,
    /// The Cut slider's cut (`None`: finished) at the latest replan
    /// ([`Self::set_cut_steps`]).
    cut_steps: Option<usize>,
    /// The handles the newest placement put on screen ([`Self::note_shown_handles`]): the
    /// hints name only these.
    shown: HandleAvailability,
}

impl ProvisionalSlice {
    /// Plan and append a slice against `base_generation`. See [`plan_slice`] for
    /// the cases where the slice cannot be created.
    #[must_use]
    pub fn build(
        line: SliceLine,
        side: SliceSide,
        corners: CornerPoints,
        design: &Design,
        base_generation: u64,
        symmetric: bool,
    ) -> Option<Self> {
        let plan = plan_slice(&line, side, &corners, design, symmetric)?;
        let tangent_mast = scale_reference_mast(&plan.tier)?;
        let (provisional, tier_index) = with_provisional_tier(design, plan.tier)?;
        Some(Self {
            base_generation,
            revision: 0,
            design: Arc::new(provisional),
            tier_index,
            side,
            tangent_mast,
            symmetric,
            snapped: plan.snapped,
            line,
            base_corners: corners,
            masts: None,
            replan_seed: None,
            facet_map: None,
            outline: Vec::new(),
            masts_new: false,
            surviving: None,
            pending_depth_mast: None,
            awaiting: false,
            cut_steps: None,
            shown: HandleAvailability::ALL,
        })
    }

    /// Keeps the cut depth of `previous` (the same line on its own side) on this freshly
    /// built session for the other side: `previous`'s tier sits `previous.tangent_mast - mast`
    /// inside its tangency, and the flipped tier is placed that far inside its own
    /// ([`flipped_mast`]), so the green outline lands on the other side at the cut it had
    /// and a second flip returns to the same depth. Returns whether the mast moved; `false`
    /// when `previous` is not pinned by a scale reference.
    pub fn carry_depth_from(&mut self, previous: &Self) -> bool {
        let Some(current) = previous.tier().and_then(scale_reference_mast) else {
            return false;
        };
        let mast = flipped_mast(current, previous.tangent_mast, self.tangent_mast);
        let Some(tier) = Arc::make_mut(&mut self.design)
            .tiers
            .get_mut(self.tier_index)
        else {
            return false;
        };
        let MeetConstraint::ScaleReference(existing) = &tier.constraint else {
            return false;
        };
        if existing.to_bits() == mast.to_bits() {
            return false;
        }
        tier.constraint = MeetConstraint::ScaleReference(mast);
        true
    }

    /// Starts the session at `revision`, so a frame of an earlier session (one that used
    /// [`Self::next_revision`]) can never carry a revision this one holds.
    #[must_use]
    pub const fn with_revision(mut self, revision: u32) -> Self {
        self.revision = revision;
        self
    }

    /// The revision a session that replaces `replaced` starts at, or that begins when none is
    /// held (`floor`: one past where the last session of the tool ended, see
    /// [`Self::successor_revision`]).
    #[must_use]
    pub fn next_revision(replaced: Option<&Self>, floor: u32) -> u32 {
        replaced.map_or(floor, Self::successor_revision)
    }

    /// The first revision no frame of this session carries.
    #[must_use]
    pub const fn successor_revision(&self) -> u32 {
        self.revision.wrapping_add(1)
    }

    /// The tag a replan of this design is stamped with.
    #[must_use]
    pub fn generation(&self) -> u64 {
        provisional_generation(self.revision)
    }

    /// Whether a frame stamped `frame_generation` is the picture of this design as it is now
    /// (a frame still in flight when an edit landed carries an older revision).
    #[must_use]
    pub fn answers(&self, frame_generation: u64) -> bool {
        frame_answers_revision(self.revision, frame_generation)
    }

    /// The provisional tier.
    #[must_use]
    pub fn tier(&self) -> Option<&ConstraintTier> {
        self.design.tiers.last().filter(|_| self.is_appended_tier())
    }

    /// The provisional tier's name for hints, buttons and toasts.
    #[must_use]
    pub fn label(&self) -> Option<String> {
        self.tier().map(|tier| tier_label(tier, self.tier_index))
    }

    fn is_appended_tier(&self) -> bool {
        self.tier_index.checked_add(1) == Some(self.design.tiers.len())
    }

    fn current_masts(&self) -> Option<&[SolvedTier]> {
        self.masts
            .as_deref()
            .filter(|rows| self.is_appended_tier() && usable_geometry(&self.design, rows))
    }

    /// The facet map of the provisional design ([`handle_map`]: flat facets and concave
    /// tool facets, as the frame numbers them), built on first use after a change.
    /// `None` until a frame's masts describe the design.
    pub fn facet_map(&mut self) -> Option<Rc<FacetMap>> {
        let masts = self.current_masts()?;
        if self.facet_map.is_none() {
            let map = handle_map(&self.design, masts)?;
            self.facet_map = Some(Rc::new(map));
        }
        self.facet_map.clone()
    }

    fn current_survival(&self) -> Option<usize> {
        self.surviving.filter(|_| self.current_masts().is_some())
    }

    /// How many facets the tier has: the ones that touch the stone once a frame landed,
    /// else one per index position -- one for a tier without index positions (a table or
    /// culet slice).
    #[must_use]
    pub fn facet_count(&self) -> usize {
        self.current_survival()
            .unwrap_or_else(|| self.tier().map_or(0, |tier| tier.indices.len().max(1)))
    }

    /// Whether Keep may commit the tier now: no frame is awaited
    /// ([`Self::await_frame`]) and the latest one shows a facet on the stone
    /// ([`keep_allowed`]).
    #[must_use]
    pub fn may_keep(&self) -> bool {
        !self.awaiting && keep_allowed(self.current_survival())
    }

    /// What a refused Keep says, or `None` when [`Self::may_keep`] allows it.
    #[must_use]
    pub fn keep_refusal(&self) -> Option<&'static str> {
        if self.may_keep() {
            None
        } else if self.awaiting {
            Some(text::SLICE_WAITING_HINT)
        } else {
            Some(self.no_depth_hint())
        }
    }

    /// What asks the cutter to take the facet into the stone: by the depth handle, or by
    /// turning the stone first while that handle is hidden.
    #[must_use]
    pub const fn no_depth_hint(&self) -> &'static str {
        if self.shown.depth {
            text::SLICE_NO_DEPTH_HINT
        } else {
            text::SLICE_TURN_FOR_DEPTH_HINT
        }
    }

    /// The handles on screen on the provisional tier.
    #[must_use]
    pub const fn shown_handles(&self) -> HandleAvailability {
        self.shown
    }

    /// Records the handles a placement put on screen, and says whether they changed (a
    /// hint already written may then name a handle that is gone).
    pub fn note_shown_handles(&mut self, shown: HandleAvailability) -> bool {
        std::mem::replace(&mut self.shown, shown) != shown
    }

    /// The hint for the provisional tier as it stands, worded for `input`.
    ///
    /// How to discard it names the Esc key for a pointer and the Discard button for
    /// touch.
    #[must_use]
    pub fn hint(&self, input: text::InputStyle) -> String {
        let Some(tier) = self.tier() else {
            return String::new();
        };
        if self.current_survival() == Some(0) {
            let discard = match input {
                text::InputStyle::Pointer => "Esc discards it.",
                text::InputStyle::Touch => "Tap Discard to drop it.",
            };
            return format!(
                "New tier {}: {} {discard}",
                tier_label(tier, self.tier_index),
                self.no_depth_hint()
            );
        }
        let index = (!tier.indices.is_empty()).then_some(self.snapped.index);
        text::slice_provisional_hint(
            &tier_label(tier, self.tier_index),
            self.facet_count(),
            tier.angle_deg,
            index,
            input,
        )
    }

    /// The handle target on the provisional tier for the frame `geometry` (numbered as
    /// `drawn` says), or `None` before a frame's masts describe it.
    pub fn place(&mut self, geometry: &FrameGeometry, drawn: DrawnFrame) -> Option<HandleTarget> {
        let map = self.facet_map()?;
        let target = target_for(
            geometry,
            drawn,
            &map,
            &self.design,
            self.tier_index,
            None,
            true,
        )?;
        self.note_shown_handles(target.shown_handles(true, None));
        Some(target)
    }

    /// The provisional tier and snapped facet now, to restore on Escape.
    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        Some(Snapshot {
            id: self.design.tier_id_at(self.tier_index)?,
            target: self.design.tier_target(self.tier_index),
            pick: self.design.tier_meet_pick(self.tier_index).copied(),
            tier: self.tier()?.clone(),
            snapped: self.snapped,
        })
    }

    /// What a handle press on the provisional tier starts from.
    ///
    /// `epoch` is the front end's count of design replacements (the gesture's anchor);
    /// `dead_zone_px` is the dead zone radius around the press in pick pixels (see
    /// [`GestureInputs::dead_zone_px`]).
    #[must_use]
    pub fn gesture_inputs(&self, epoch: u64, dead_zone_px: f32) -> Option<GestureInputs> {
        let tier = self.tier()?;
        Some(GestureInputs {
            start_angle_deg: tier.angle_deg,
            masts: self.current_masts().map(<[_]>::to_vec),
            anchor: GestureAnchor::new(epoch, self.base_generation),
            restore: self.snapshot(),
            dead_zone_px,
        })
    }

    /// What the next provisional replan chains from, given `committed_masts` (the solved
    /// masts of the committed design, if the UI has them): the masts of the session's
    /// last usable frame (including a seed held through edits), with `dirty = {tier}` -- a subgraph
    /// re-solve that fits the preview budget on a large design. Before any frame has
    /// landed (or after a Flip) the tier is pinned by its scale reference, so the
    /// committed masts plus that pinned mast chain just as well. Otherwise `(None, {})`:
    /// a full solve.
    #[must_use]
    pub fn replan_chain(
        &self,
        committed_masts: Option<&[SolvedTier]>,
    ) -> (Option<Vec<SolvedTier>>, BTreeSet<usize>) {
        if !self.is_appended_tier() {
            return (None, BTreeSet::new());
        }
        if let Some(masts) = self.masts.as_deref().or(self.replan_seed.as_deref())
            && usable_geometry(&self.design, masts)
        {
            return (Some(masts.to_vec()), BTreeSet::from([self.tier_index]));
        }
        let pinned = match depth_source(&self.design, self.tier_index) {
            Some(DepthSource::Depth(mast)) if mast.is_finite() => Some(mast),
            _ => None,
        };
        match (committed_masts, pinned) {
            (Some(committed), Some(mast)) if committed.len() == self.tier_index => {
                let mut masts = committed.to_vec();
                masts.push(SolvedTier::given(mast.abs()));
                if !usable_geometry(&self.design, &masts) {
                    return (None, BTreeSet::new());
                }
                (Some(masts), BTreeSet::from([self.tier_index]))
            }
            _ => (None, BTreeSet::new()),
        }
    }

    /// Replaces the frame, clearing any stale outline and Keep decision if
    /// the new solve is unavailable, misaligned, failed or over the plane cap.
    pub fn note_masts(&mut self, masts: Vec<SolvedTier>) {
        self.replan_seed = None;
        self.invalidate_geometry();
        if self.is_appended_tier() && usable_geometry(&self.design, &masts) {
            self.masts = Some(masts);
            self.masts_new = true;
        }
    }

    fn invalidate_geometry(&mut self) {
        self.masts = None;
        self.facet_map = None;
        self.surviving = None;
        self.masts_new = !self.outline.is_empty();
    }

    fn geometry_changed(&mut self) {
        // Another edit: no frame answers the depth request before it.
        self.pending_depth_mast = None;
        self.revision = self.successor_revision();
        if let Some(masts) = self.masts.take() {
            self.replan_seed = Some(masts);
        }
        self.invalidate_geometry();
    }

    /// Turns a landed provisional frame's masts into the green outline: `Some((changed,
    /// ids))` with the tier's facet ids when new masts arrived since the last call
    /// (`changed` says whether the ids differ from the outline already shown), `None`
    /// when nothing is new. Cheap in that case. `frame` (the geometry on screen and how it is
    /// numbered) also refreshes how many facets touch the stone. A frame numbered another
    /// way (the Cut slider cuts the tier off, or the stone is held over) outlines nothing:
    /// the tier's ids would land on other facets. Invalidating a visible outline emits one
    /// empty list to clear it.
    pub fn take_outline_update(
        &mut self,
        frame: Option<(&FrameGeometry, DrawnFrame)>,
    ) -> Option<(bool, Vec<u32>)> {
        if !std::mem::take(&mut self.masts_new) {
            return None;
        }
        let Some(map) = self.facet_map() else {
            if self.outline.is_empty() {
                return None;
            }
            self.outline.clear();
            return Some((true, Vec::new()));
        };
        let mut ids = map.facets_of_tier(self.tier_index).to_vec();
        if let Some((geometry, drawn)) = frame {
            self.surviving = surviving_facets(&ids, &geometry.facet_centroids, &map, drawn);
            if self.surviving.is_none() {
                ids.clear();
            }
        }
        let changed = ids != self.outline;
        if changed {
            self.outline.clone_from(&ids);
        }
        Some((changed, ids))
    }

    /// Applies one throttled handle step to the provisional tier in place (no history,
    /// no panel refresh). A fresh slice starts pinned. A depth step over
    /// another rule reports its replacement just like a committed drag.
    /// `None` when nothing changed.
    pub fn apply_step(&mut self, step: Step) -> Option<AppliedEdit> {
        if !self.is_appended_tier() {
            return None;
        }
        let mut replaced = None;
        let changed = match step {
            Step::Angle(deg) => self.set_angle(deg),
            Step::Mast(mast) => {
                let (edit, previous) = pin_edit(&self.design, self.tier_index, mast)?;
                Arc::make_mut(&mut self.design).apply_edit(edit).ok()?;
                replaced = previous;
                true
            }
            Step::Teeth(more) => self.turn(more),
        };
        if changed {
            self.geometry_changed();
            if let Step::Mast(mast) = step {
                self.pending_depth_mast = Some(mast);
            }
        }
        changed.then_some(AppliedEdit {
            generation: 0,
            replaced,
        })
    }

    /// A finite request stays between the tier's signed zero and vertical.
    /// Invalid or unchanged requests keep the current design and solve. Moving to or from
    /// angle 0 renews the tier's index positions: a table or culet has none, and a tier
    /// leaving 0 gets its orbit (or its single index) back from [`slice_indices`].
    fn set_angle(&mut self, deg: f64) -> bool {
        let Some(current) = self.tier() else {
            return false;
        };
        let old = current.angle_deg;
        let Some((new, _)) = clamp_direct_angle(old, deg) else {
            return false;
        };
        if new.to_bits() == old.to_bits() {
            return false;
        }
        let indices = ((old == 0.0) != (new == 0.0)).then(|| {
            let snapped = SnappedFacet {
                angle_deg: new,
                index: self.snapped.index,
            };
            slice_indices(&snapped, &self.design.meta, self.symmetric)
        });
        let Some(tier) = Arc::make_mut(&mut self.design)
            .tiers
            .get_mut(self.tier_index)
        else {
            return false;
        };
        tier.angle_deg = new;
        if let Some(indices) = indices {
            tier.indices = indices;
            tier.detached.clear();
        }
        self.snapped.angle_deg = new;
        true
    }

    /// Turns the provisional tier's index positions (and the snapped anchor) by `more`
    /// whole teeth. A turn by a whole number of wheel revolutions changes nothing
    /// (`false`), and neither does a turn of a tier with no index positions (a table or
    /// culet slice at angle 0).
    fn turn(&mut self, more: i64) -> bool {
        let gear = self.design.meta.gear_teeth_abs();
        let Some(teeth) = wheel_turn(more, gear).map(f64::from) else {
            return false;
        };
        if self.tier().is_none_or(|tier| tier.indices.is_empty()) {
            return false;
        }
        let index = self.tier_index;
        let Some(tier) = Arc::make_mut(&mut self.design).tiers.get_mut(index) else {
            return false;
        };
        let mut indices = rotate_indices(&tier.indices, teeth, gear);
        indices.sort_by(f64::total_cmp);
        tier.indices = indices;
        let anchor = rotate_indices(&[self.snapped.index], teeth, gear);
        self.snapped.index = anchor.first().copied().unwrap_or(self.snapped.index);
        true
    }

    /// Escape restores the original tier, target and corner together. Rejects
    /// a stale snapshot without changing the slice. The next frame must supply
    /// new masts and surviving facets before Keep is available again.
    pub fn restore(&mut self, snapshot: Snapshot) -> bool {
        let index = self.tier_index;
        if !self.is_appended_tier() || self.design.tier_id_at(index) != Some(snapshot.id) {
            return false;
        }
        let edit = Edit::Batch(vec![
            Edit::ModifyTier {
                index,
                tier: snapshot.tier,
            },
            Edit::SetTierTarget {
                index,
                target: snapshot.target,
            },
            Edit::SetTierMeetPick {
                index,
                pick: snapshot.pick,
            },
        ]);
        if Arc::make_mut(&mut self.design).apply_edit(edit).is_err() {
            return false;
        }
        self.snapped = snapshot.snapped;
        self.replan_seed = None;
        self.pending_depth_mast = None;
        self.revision = self.successor_revision();
        self.invalidate_geometry();
        true
    }

    /// Gives the provisional tier the whole symmetric orbit of its anchor index, or
    /// just that one index, and remembers the Symmetric switch for the next angle change;
    /// angle and mast stay as they are. A tier at angle 0 (a table or culet) keeps no
    /// index positions whatever the switch says.
    pub fn rebuild_indices(&mut self, symmetric: bool) -> bool {
        if !self.is_appended_tier() {
            return false;
        }
        let indices = slice_indices(&self.snapped, &self.design.meta, symmetric);
        let index = self.tier_index;
        let Some(tier) = Arc::make_mut(&mut self.design).tiers.get_mut(index) else {
            return false;
        };
        tier.indices = indices;
        tier.detached.clear();
        self.symmetric = symmetric;
        self.geometry_changed();
        true
    }
}

/// The hint that belongs to no handle, worded for `input`.
///
/// It is the Cut-slider warning when `cutoff` hides the provisional tier, else the
/// provisional tier's own hint, else Slice mode's, else nothing.
#[must_use]
pub fn resting_hint(
    provisional: Option<&ProvisionalSlice>,
    cutoff: i32,
    slice_mode: bool,
    symmetric: bool,
    input: text::InputStyle,
) -> String {
    provisional
        .filter(|p| {
            tier_step(&p.design, p.tier_index).is_some_and(|step| cut_hides_tier(cutoff, step))
        })
        .map(|_| text::SLICE_CUT_SLIDER_HINT.to_string())
        .or_else(|| provisional.map(|p| p.hint(input)))
        .or_else(|| slice_mode.then(|| text::slice_mode_hint(symmetric, input)))
        .unwrap_or_default()
}
