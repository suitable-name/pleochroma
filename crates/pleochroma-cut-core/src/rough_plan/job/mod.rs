//! A whole plan job without a platform: the job's inputs, the design store it reads its designs
//! from, the finished run, and the layout edits the stone menu makes.
//!
//! A platform implements [`DesignStore`] (the desktop over its library database, the browser
//! worker over the measurements the page sent) and hands a [`PlanJob`] to [`run_job`], which
//! measures nothing itself, reads no clock, spawns no thread of its own and plans on the lanes
//! the caller gives. [`axis`] holds the Crystal Axis side of a job: the rule each design is cut
//! under, the locked stones, the alternatives of a Preferred rule, the single-stone re-fit and
//! the free turn; [`append_locked`] and [`replace_stone`] are the plain-data edits to a layout,
//! and [`locked_stones`], [`locked_reasons`] and [`locks_of`] carry a result's locked stones
//! across a re-plan.

use std::{borrow::Cow, collections::BTreeMap};

use pleochroma::optics::materials::GemMaterial;
use pleochroma_vault::model::{solid_extents::StoredSolidExtents, solid_hull::SolidHull};

use super::{
    DesignHull, PlacedStone, PlanSettings, RoughLayout, RoughModel, SingleFit,
    layout_from_single_fit,
    orientation::{PlanSettingsOverrides, StoneChoice},
};

pub mod axis;
mod run;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_caps;
#[cfg(test)]
mod tests_outcomes;

pub use axis::{
    DesignKit, FreeKit, PlanBase, alternatives, assemble, fit_in_original_frame, free_kit,
    is_plain_block, load_design_kit, load_locked_hulls, outline_of, plan_base, refit,
    resolve_designs,
};
pub use run::{
    JobRun, LockedOnly, SkippedDesigns, fits_assembled_caps, leftover_settings, locked_extents,
    locked_only_run, reduced_design_slots, run_job, validate_job,
};

/// The cached measurements and convex hulls of some designs, by entry id: lent by a store that
/// holds them, or built for the question.
pub type StoredMeasures<'a> = (
    Cow<'a, BTreeMap<i64, StoredSolidExtents>>,
    Cow<'a, BTreeMap<i64, SolidHull>>,
);

/// The answer of a store that builds its maps.
#[must_use]
pub const fn owned_measures(
    stored: BTreeMap<i64, StoredSolidExtents>,
    hulls: BTreeMap<i64, SolidHull>,
) -> StoredMeasures<'static> {
    (Cow::Owned(stored), Cow::Owned(hulls))
}

/// Where a plan job reads its designs from: the cached measurements and convex outlines of the
/// candidate ids, a fresh measurement when the cache has no outline, and the material.
///
/// The desktop implements it over its library database, the browser worker over the
/// measurements the page sent. `run_job` reads it on the calling thread only.
pub trait DesignStore {
    /// The cached extents and convex hulls of `ids`, by entry id: a design the store has no
    /// row or hull for is absent from the map.
    ///
    /// # Errors
    ///
    /// The message for a cache that could not be read.
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String>;

    /// Design `id` measured from its solid now, without saving, as its extents and hulls in
    /// the shape [`DesignStore::measures`] answers with. Called only for a locked design whose
    /// outline the cache does not have; `None` when it cannot be measured.
    fn measure_now(&self, id: i64) -> Option<StoredMeasures<'static>>;

    /// The material called `name`: a built-in one or the library's, `None` when it is unknown.
    fn material(&self, name: &str) -> Option<GemMaterial>;
}

/// The inputs of one plan job: a snapshot, so editing a model while it runs changes nothing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanJob {
    /// The candidate design ids the job reads from its store (sorted ascending, unique).
    pub ids: Vec<i64>,
    /// The modelled rough.
    pub model: RoughModel,
    /// Design cap, stone cap, losses, minimum width and specific gravity.
    pub settings: PlanSettings,
    /// The material's name: a built-in one or the library's ("" when no material is picked).
    pub material_name: String,
    /// The Crystal Axis settings: the plan's rule and the rules of single designs. With the
    /// rough's orientation they give each design the rule it is cut under; the default has no
    /// axis rule.
    pub overrides: PlanSettingsOverrides,
    /// The stones the cutter locked: the plan keeps their pieces out of the rough and lists
    /// them in every layout (empty for a plan that locks nothing).
    pub locked: Vec<PlacedStone>,
}

/// Whether a time limit can stop a plan of `model`.
///
/// It can when the rough has a mesh, or the plan keeps locked stones (their pieces are left out of
/// the rough as inclusions, which gives it a mesh). The pipeline arms the deadline of
/// [`PlanHooks::arm_deadline`](super::PlanHooks::arm_deadline) for exactly these plans.
#[must_use]
pub fn obeys_time_limit(model: &RoughModel, keeps_stones: bool) -> bool {
    keeps_stones || model.has_mesh()
}

/// Sets the totals of `layout` from its stones. The yield is the volume over `rough_volume_mm3`
/// when that is known; otherwise the old yield scaled by the change of the volume.
fn retotal(layout: &mut RoughLayout, rough_volume_mm3: Option<f64>) {
    let old_volume = layout.total_volume_mm3;
    layout.total_carat = layout.stones.iter().map(|stone| stone.carat).sum();
    layout.total_volume_mm3 = layout.stones.iter().map(|stone| stone.volume_mm3).sum();
    match rough_volume_mm3.filter(|volume| *volume > 0.0) {
        Some(volume) => layout.yield_fraction = layout.total_volume_mm3 / volume,
        None if old_volume > 0.0 => {
            layout.yield_fraction *= layout.total_volume_mm3 / old_volume;
        }
        None => {}
    }
}

/// Appends the locked stones `locked` to `layout`, after its own, and counts them in the totals.
pub fn append_locked(
    layout: &mut RoughLayout,
    locked: &[PlacedStone],
    rough_volume_mm3: Option<f64>,
) {
    if locked.is_empty() {
        return;
    }
    layout.stones.extend(locked.iter().copied());
    retotal(layout, rough_volume_mm3);
}

/// The layout of an exact single-stone fit after the stone was turned by hand.
///
/// It holds the one stone (its piece is the stone's box in its new pose) and the locked stones
/// `tail` after it. The stone keeps `entry_id`, the id the results name its design by: for an
/// opened saved plan that is the plan's own id, not the library entry `hull` was read from.
#[must_use]
pub fn rebuilt_exact_fit(
    fit: &SingleFit,
    hull: &DesignHull,
    entry_id: i64,
    rough_volume_mm3: f64,
    tail: &[PlacedStone],
) -> RoughLayout {
    let mut layout = layout_from_single_fit(fit, hull, rough_volume_mm3);
    for stone in &mut layout.stones {
        stone.entry_id = entry_id;
    }
    append_locked(&mut layout, tail, Some(rough_volume_mm3));
    layout
}

/// Puts `stone` in place of stone `index` of `layout` (a re-fit of its piece) and recounts the
/// totals. Returns whether the layout has such a stone.
pub fn replace_stone(
    layout: &mut RoughLayout,
    index: usize,
    stone: PlacedStone,
    rough_volume_mm3: Option<f64>,
) -> bool {
    let Some(slot) = layout.stones.get_mut(index) else {
        return false;
    };
    *slot = stone;
    retotal(layout, rough_volume_mm3);
    true
}

/// The locked stones of result `result` of `layout` (its stones whose choice in `choices` is
/// locked), in the layout's order: the stones a re-plan keeps, in their chosen poses.
#[must_use]
pub fn locked_stones(
    layout: &RoughLayout,
    result: u32,
    choices: &PlanSettingsOverrides,
) -> Vec<PlacedStone> {
    layout
        .stones
        .iter()
        .enumerate()
        .filter_map(|(index, stone)| {
            let choice = choices.stone_choice(result, u32::try_from(index).ok()?)?;
            choice.locked.then(|| PlacedStone {
                pose: choice.pose_for(&stone.pose),
                ..*stone
            })
        })
        .collect()
}

/// The Reasons of the locked stones of result `result`, in the order [`locked_stones`] lists
/// them, for [`locks_of`] to give back to the same stones in the results a re-plan makes.
#[must_use]
pub fn locked_reasons(
    layout: &RoughLayout,
    result: u32,
    choices: &PlanSettingsOverrides,
) -> Vec<String> {
    (0..layout.stones.len())
        .filter_map(|index| {
            u32::try_from(index)
                .ok()
                .and_then(|stone| choices.stone_choice(result, stone))
                .filter(|choice| choice.locked)
                .map(|choice| choice.reason.clone())
        })
        .collect()
}

/// The choices that mark the locked stones a fresh list of results carries: the stones at the
/// end of every layout beyond its saw plan are the locked ones.
///
/// `reasons` are the Reasons the cutter gave those stones before the re-plan, in the same
/// order: a locked stone keeps its Reason.
#[must_use]
pub fn locks_of(layouts: &[RoughLayout], reasons: &[String]) -> BTreeMap<(u32, u32), StoneChoice> {
    let mut locks = BTreeMap::new();
    for (result, layout) in layouts.iter().enumerate() {
        let tail = crate::rough_plan::saved::convert::locked_tail(layout);
        let first = layout.stones.len() - tail;
        for stone in first..layout.stones.len() {
            if let (Ok(result), Ok(stone)) = (u32::try_from(result), u32::try_from(stone)) {
                locks.insert(
                    (result, stone),
                    StoneChoice {
                        locked: true,
                        reason: reasons
                            .get((stone as usize) - first)
                            .cloned()
                            .unwrap_or_default(),
                        ..StoneChoice::default()
                    },
                );
            }
        }
    }
    locks
}
