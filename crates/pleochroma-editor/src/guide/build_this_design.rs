//! "Build this design": turns a library design into a generated, step-by-step lesson that
//! rebuilds it from an empty design with the tier form.
//!
//! [`build_this_design_guide`] is a pure function of the target design (and its solved
//! depths): the desktop calls it off the UI thread, registers the result as a generated
//! guide and starts it. The lesson holds the target itself (in the goal of its last step),
//! so the learner builds in a NEW design while the original stays untouched.
//!
//! # The lesson
//!
//! 1. **Start a new design**: the target's gear, symmetry and mirror setting, and a preform
//!    shaped like the target's.
//! 2. **One step per tier, in cutting order** (the order the cutting sheet lists them, and
//!    titled with the tier's code as the sheet labels it, `P1 Pavilion Main`):
//!    the exact text to type into the tier form, why the tier exists, and a goal that holds
//!    when a tier with that name, angle (within 0.02 degrees), index set and "Meets" kind is
//!    in the design. The first tier of each block (crown, pavilion, girdle) is the anchor
//!    and states its depth with Exact scale value, because the solver needs one in every
//!    block. The Simple interface leaves that entry out of the Meets list, so a step that
//!    asks for it unlocks the Advanced group (`TIER_STEP_EXACT`); the girdle step also names
//!    the Girdle Facet Preset. A design of more than [`LARGE_DESIGN_TIERS`] tiers groups
//!    consecutive tiers of the same kind into one step with a checklist.
//! 3. **Concave tiers** get a step each (the facet line and the tool line).
//! 4. **Solve and check**, then **Compare with the original**, whose goal is
//!    [`Goal::DesignRebuilt`]: every tier cut as in the original and every solved depth
//!    within [`REBUILD_MAST_REL_TOL`] of it.
//!
//! # Names the tier table shows as typed
//!
//! A tier is typed under its own name where that says something. A tier without a name, or
//! with an old-style label (`1`, `A`), is typed under its code (`P1`, `G1`, `C2`, `T`): the
//! editor shows such a tier by its code wherever it lists tiers, so a learner who typed `1`
//! would find a `P1` row. The code is also what a later step puts into its "Meets" list.
//!
//! # Meets a cutter would cut to
//!
//! A step asks for an exact depth only where the stone has no point to cut to. For a tier the
//! original pins to a depth (every tier of a design imported from `.asc`), the generator looks
//! at the stone as it is when the tier is cut ([`Design::pick_corners_by_tier`]). When the tier
//! ends on a corner there, within the cutting sheet's own margin for a meet, the step names the
//! tiers that form the corner with Named facet(s). A facet that runs from one meet point to
//! another ends on both: the step then names the corner the file's notes name, else the one
//! with the fewest facets, else the one cut first. The corners' depths decide nothing, because
//! within the margin they differ by rounding only. What the file's notes said the tier meets
//! (`imported_meet`), as the notes list it, comes after the corners: a reconstruction from
//! those notes is often several percent off. A tier with a meet of its own keeps it.
//!
//! The solver cuts a tier with named facets to the shallowest corner all of them share, so a
//! corner is taught only when that rule leads back to it. And because the solver also looks at
//! the finished stone, the generator trusts none of this: it types the planned lesson into a
//! scratch design exactly as a learner would (through the real tier-form parser), solves it,
//! and looks at every tier that came out more than a small margin (0.4 percent) away. Of those,
//! a tier whose named facets all came out right takes its next choice, at last an exact depth;
//! a tier that names a facet which is itself off may only be following it and is judged again
//! by the next solve. The last solve but one states the depth of every tier from the first that
//! is still off, and should even that not reproduce the original, every depth is stated, so the
//! lesson can always be finished.

use super::{
    Goal, Guide, GuideCategory, MeetKind, StartingState,
    build_text::{
        IndicesText, Role, angle_text, indices_text, infer_roles, mast_text, teaching_names,
    },
    is_valid_guide_id,
    model::BUILD_ID_PREFIX,
    rebuilt::{MAST_FLOOR, mast_within},
    steps::{TIER_STEP, TIER_STEP_EXACT},
};
use crate::loading::{TierFormFields, parse_tier_form};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, SolveStrategy, SolvedTier, classify_blocks,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, MEET_TOLERANCE_FRACTION, PickCorner, PreformSpec, design::TierRef,
};
use std::{collections::VecDeque, fmt};

#[cfg(test)]
mod corner_tests;
mod step_builders;

use step_builders::{compare_step, final_step, lesson_steps, solve_step, start_step};

/// What a lesson's title starts with; the rest is the design's own title.
pub const BUILD_TITLE_PREFIX: &str = "Build ";

/// The title of a lesson's first step.
pub const START_STEP_TITLE: &str = "Start a new design";

/// The title of the step that solves the rebuilt design.
pub const SOLVE_STEP_TITLE: &str = "Solve and check";

/// The title of the step that compares the rebuild with the original. The desktop installs
/// the original as the held snapshot when this step is entered.
pub const COMPARE_STEP_TITLE: &str = "Compare with the original";

/// A design with more flat tiers than this gets steps that cover several tiers each.
pub const LARGE_DESIGN_TIERS: usize = 40;

/// The most tiers one grouped step covers.
pub const MAX_TIERS_PER_STEP: usize = 6;

/// How far a tier's angle may sit from the original's, in degrees, for a step's goal.
pub const REBUILD_ANGLE_TOL_DEG: f64 = 0.02;

/// How far a solved depth may sit from the original's, as a fraction of it, for the last
/// step's goal.
pub const REBUILD_MAST_REL_TOL: f64 = 0.01;

/// The margin the generator's own check of a planned lesson uses: tighter than
/// [`REBUILD_MAST_REL_TOL`], so typing rounding and the small drift of neighbouring tiers
/// cannot push a faithful rebuild out of the last step's tolerance.
const VERIFY_MAST_REL_TOL: f64 = 0.004;

/// How many times the generator solves a planned lesson to check it: fewer for a larger design,
/// whose solve takes longer.
const fn verify_rounds(tiers: usize) -> usize {
    if tiers <= 24 {
        6
    } else if tiers <= 40 {
        4
    } else {
        3
    }
}

/// A design of more tiers than this states every depth directly: solving a large design
/// takes seconds, and the lesson would be checked several times over.
const MAX_MEET_TIERS: usize = 60;

/// The steps around the tier steps: start, solve, compare and the closing reading step.
const BOOKEND_STEPS: usize = 4;

/// The gear sizes the New Design dialog lists besides "Custom".
const DIALOG_GEARS: [u32; 6] = [96, 80, 77, 72, 64, 120];

/// Why a lesson cannot be made for a design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildGuideError {
    /// The design has no flat tiers to rebuild.
    NoTiers,
    /// Every depth of the design is zero: it was reconstructed from an angle table and has
    /// no real cutting data.
    NoUsableMasts,
    /// The design does not solve (the reason is the editor's own sentence).
    DoesNotSolve(String),
    /// The design's key cannot be part of a lesson id.
    BadKey,
    /// A tier of the design cannot be typed into the tier form (the reason names it).
    CannotTeach(String),
    /// The generated lesson failed its own fitness check (a bug, with the reason).
    NotFit(String),
}

impl fmt::Display for BuildGuideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTiers => f.write_str("This design has no flat tiers to rebuild."),
            Self::NoUsableMasts => f.write_str(
                "This design only has placeholder depths (every depth is zero), so there is \
                 nothing to rebuild it from.",
            ),
            Self::DoesNotSolve(reason) => write!(
                f,
                "This design does not solve, so a lesson could not check the rebuild: {reason}"
            ),
            Self::BadKey => f.write_str("This design has no usable library key for a lesson."),
            Self::CannotTeach(reason) => write!(
                f,
                "A tier of this design cannot be typed into the tier form: {reason}"
            ),
            Self::NotFit(reason) => write!(f, "The lesson could not be built: {reason}"),
        }
    }
}

impl std::error::Error for BuildGuideError {}

/// The tier form entries behind one tier step, as the form takes them. A UI could prefill
/// the form from one; the generator and the tests parse it with the real form parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierRecipe {
    /// The Name field.
    pub name: String,
    /// The Angle field.
    pub angle: String,
    /// The Indices field; empty when it stays blank.
    pub indices: String,
    /// The Meets combo: `0` Unspecified vertex, `1` Named facet(s), `2` Exact scale value.
    pub constraint_kind: i32,
    /// The Meets text field: the facet names, or the depth.
    pub constraint_text: String,
}

impl TierRecipe {
    /// The form entries as [`TierFormFields`], for `gear_teeth_abs` teeth and with the names
    /// of the tiers already in the design.
    #[must_use]
    pub fn fields(&self, gear_teeth_abs: u32, other_tier_names: Vec<String>) -> TierFormFields<'_> {
        TierFormFields {
            angle: &self.angle,
            constraint_kind: self.constraint_kind,
            constraint_text: &self.constraint_text,
            name: &self.name,
            indices: &self.indices,
            gear_teeth_abs,
            imported_meet: None,
            original_notes: None,
            other_tier_names,
        }
    }
}

/// A generated lesson and the form entries behind its tier steps.
#[derive(Clone, Debug)]
pub struct BuildPlan {
    /// The lesson.
    pub guide: Guide,
    /// One recipe per flat tier, in the order the lesson adds them.
    pub recipes: Vec<TierRecipe>,
    /// For each recipe, the position of the tier in the target design's own tier list.
    pub original_positions: Vec<usize>,
}

/// The original a lesson compares the learner's design with.
#[derive(Clone, Copy, Debug)]
pub struct ReferenceDesign<'a> {
    /// The original design, its tiers named as the lesson names them and every tier pinned
    /// to its solved depth.
    pub design: &'a Design,
    /// The solved depth of every tier of `design`, in its tier order.
    pub masts: &'a [f64],
}

/// The original a lesson holds, if `guide` is a "Build this design" lesson.
#[must_use]
pub fn reference_design(guide: &Guide) -> Option<ReferenceDesign<'_>> {
    if !is_build_guide_id(&guide.id) {
        return None;
    }
    guide.steps.iter().find_map(|step| find_rebuilt(&step.goal))
}

fn find_rebuilt(goal: &Goal) -> Option<ReferenceDesign<'_>> {
    match goal {
        Goal::DesignRebuilt {
            target,
            target_masts,
            ..
        } => Some(ReferenceDesign {
            design: target,
            masts: target_masts,
        }),
        Goal::All(goals) | Goal::Any(goals) => goals.iter().find_map(find_rebuilt),
        _ => None,
    }
}

/// Whether `id` is the id of a "Build this design" lesson.
#[must_use]
pub fn is_build_guide_id(id: &str) -> bool {
    id.starts_with(BUILD_ID_PREFIX)
}

/// The id of the lesson for the design with this library key.
#[must_use]
pub fn build_guide_id(design_key: &str) -> String {
    format!("{BUILD_ID_PREFIX}{design_key}")
}

/// Whether step `index` of `guide` is the step that compares with the original.
#[must_use]
pub fn is_compare_step(guide: &Guide, index: usize) -> bool {
    is_build_guide_id(&guide.id)
        && guide
            .steps
            .get(index)
            .is_some_and(|step| step.title == COMPARE_STEP_TITLE)
}

/// The label the original gets when a UI holds it as the snapshot to compare against.
#[must_use]
pub fn original_label(guide: &Guide) -> String {
    let title = guide
        .title
        .strip_prefix(BUILD_TITLE_PREFIX)
        .unwrap_or(&guide.title);
    format!("Original: {title}")
}

/// The lesson that rebuilds `target`.
///
/// `solved` is the target's solved depths when the caller has them (parallel to
/// `target.tiers`); without them the generator solves the target itself unless every tier
/// is already pinned to an exact depth. `source_title` names the design in the lesson.
/// `design_key` is the library's key for the design: the lesson's id is
/// `build:<design_key>`, and its completion is recorded under that id.
///
/// Solving takes seconds for a large design, so call this off the UI thread.
///
/// # Errors
///
/// A [`BuildGuideError`] saying why the design cannot be turned into a lesson: it has no
/// tiers, only placeholder depths, does not solve, or a tier cannot be typed into the form.
pub fn build_this_design_guide(
    target: &Design,
    solved: Option<&[SolvedTier]>,
    source_title: &str,
    design_key: &str,
) -> Result<Guide, BuildGuideError> {
    build_this_design_plan(target, solved, source_title, design_key).map(|plan| plan.guide)
}

/// [`build_this_design_guide`], keeping the form entries behind the tier steps.
///
/// # Errors
///
/// As [`build_this_design_guide`].
pub fn build_this_design_plan(
    target: &Design,
    solved: Option<&[SolvedTier]>,
    source_title: &str,
    design_key: &str,
) -> Result<BuildPlan, BuildGuideError> {
    let id = build_guide_id(design_key);
    if !is_valid_guide_id(&id) {
        return Err(BuildGuideError::BadKey);
    }
    if target.tiers.is_empty() {
        return Err(BuildGuideError::NoTiers);
    }
    let masts = target_masts(target, solved)?;
    let blocks = classify_blocks(&target.meet_tier_inputs());
    let names = teaching_names(&target.tiers, &blocks);
    let roles = infer_roles(&target.tiers, &names, &blocks);
    let order = flat_order(target);
    let corners = stone_corners(target, &masts);
    let facts = TierFacts {
        blocks,
        names,
        roles,
        masts,
        corners,
    };
    let mut plan = plan_tiers(target, &facts, &order);
    verify_meets(target, &mut plan)?;

    let title = display_title(source_title);
    let mut steps = lesson_steps(target, &plan);
    let step_count = steps.len() + BOOKEND_STEPS;
    steps.insert(0, start_step(target, &title, step_count));
    steps.push(solve_step());
    steps.push(compare_step(target, &facts));
    steps.push(final_step(target, &title));

    let flat = plan.len();
    let mut guide = Guide::new(
        id,
        format!("{BUILD_TITLE_PREFIX}{title}"),
        format!(
            "Rebuild {title} from an empty design, {flat} {} in cutting order, then compare it \
             with the original.",
            if flat == 1 { "tier" } else { "tiers" }
        ),
        GuideCategory::BuildThisDesign,
    )
    .starting(StartingState::CurrentDesign);
    guide.steps = steps;
    if let Some(problem) = guide.problem() {
        return Err(BuildGuideError::NotFit(problem));
    }
    Ok(BuildPlan {
        guide,
        recipes: plan.iter().map(|tier| tier.recipe.clone()).collect(),
        original_positions: order,
    })
}

/// The name the lesson calls the design by.
fn display_title(source_title: &str) -> String {
    let title = source_title.trim();
    if title.is_empty() {
        "this design".to_owned()
    } else {
        title.to_owned()
    }
}

/// The solved depth of every tier of `target`, parallel to its tiers.
fn target_masts(
    target: &Design,
    solved: Option<&[SolvedTier]>,
) -> Result<Vec<f64>, BuildGuideError> {
    let pinned = target.tier_targets.is_empty()
        && target
            .tiers
            .iter()
            .all(|tier| matches!(tier.constraint, MeetConstraint::ScaleReference(_)));
    let masts = match solved.filter(|solved| solved.len() == target.tiers.len()) {
        Some(solved) => solved_depths(solved)?,
        None if pinned => target
            .tiers
            .iter()
            .map(|tier| match tier.constraint {
                MeetConstraint::ScaleReference(value) => value,
                _ => 0.0,
            })
            .collect(),
        None => {
            let solved = target
                .solve()
                .map_err(|error| BuildGuideError::DoesNotSolve(error.to_string()))?;
            solved_depths(&solved)?
        }
    };
    if masts.iter().any(|mast| !mast.is_finite()) {
        return Err(BuildGuideError::DoesNotSolve(
            "a depth is not a number.".to_owned(),
        ));
    }
    if masts.iter().all(|mast| mast.abs() < 1e-9) {
        return Err(BuildGuideError::NoUsableMasts);
    }
    Ok(masts)
}

fn solved_depths(solved: &[SolvedTier]) -> Result<Vec<f64>, BuildGuideError> {
    if solved
        .iter()
        .any(|tier| matches!(tier.strategy, SolveStrategy::Failed))
    {
        Err(BuildGuideError::DoesNotSolve(
            "the solver could not place every tier.".to_owned(),
        ))
    } else {
        Ok(solved.iter().map(|tier| tier.mast).collect())
    }
}

/// The positions of the flat tiers in the order the lesson adds them: the target's cutting
/// order.
fn flat_order(target: &Design) -> Vec<usize> {
    target
        .cutting_order()
        .into_iter()
        .filter_map(|tier| match tier {
            TierRef::Flat(index) => Some(index),
            TierRef::Concave(_) => None,
        })
        .collect()
}

/// What the generator knows about each tier of the target, by its position in the target.
struct TierFacts {
    blocks: Vec<Block>,
    names: Vec<String>,
    roles: Vec<Role>,
    masts: Vec<f64>,
    /// The corners of the stone cut so far. `None` when they were not looked at: the design is
    /// too large to teach by meets, or its stone does not close.
    corners: Option<StoneCorners>,
}

/// The corners of the stone cut so far, for every tier of the target.
struct StoneCorners {
    /// Per tier, the corners it can be cut to on the stone cut before it.
    by_tier: Vec<Vec<PickCorner>>,
    /// How far the depth that puts a tier through a corner may sit from the tier's own depth
    /// for the tier to end on that corner, in design units: the cutting sheet's margin for a
    /// meet, so a step names facets where the sheet would print a meet.
    tolerance: f64,
}

/// The corners each tier can be cut to on the stone cut before it. `None` for a design too
/// large to teach by meets ([`MAX_MEET_TIERS`]) and for a stone that does not close.
fn stone_corners(target: &Design, masts: &[f64]) -> Option<StoneCorners> {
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
    let size = target.cut_meets(&solved)?.size;
    Some(StoneCorners {
        by_tier: target.pick_corners_by_tier(&solved)?,
        tolerance: MEET_TOLERANCE_FRACTION * size,
    })
}

/// Why a tier states its depth with Exact scale value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ExactReason {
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
enum Meets {
    Exact(ExactReason),
    Named(Vec<String>),
    Unspecified,
}

impl Meets {
    const fn kind(&self) -> MeetKind {
        match self {
            Self::Exact(_) => MeetKind::ExactScale,
            Self::Named(_) => MeetKind::Named,
            Self::Unspecified => MeetKind::Unspecified,
        }
    }

    const fn is_exact(&self) -> bool {
        matches!(self, Self::Exact(_))
    }

    /// The entry of the Meets combo (`0` Unspecified vertex, `1` Named facet(s), `2` Exact scale
    /// value) and the text beside it, for a tier at depth `mast`.
    fn form_entry(&self, mast: f64) -> (i32, String) {
        match self {
            Self::Unspecified => (0, String::new()),
            Self::Named(names) => (1, names.join(", ")),
            Self::Exact(_) => (2, mast_text(mast)),
        }
    }
}

/// One flat tier of the lesson.
struct PlannedTier {
    /// The tier's code in the target's cutting order (`P1`, `G1`, `C1`, `T`, `Culet`): the
    /// label the finished sheet and the tier table's code column show, and what a step's
    /// title calls the tier.
    code: String,
    block: Block,
    role: Role,
    angle_deg: f64,
    indices: Vec<f64>,
    indices_text: IndicesText,
    mast: f64,
    meets: Meets,
    /// What the tier states next, in order, when the generator's check finds that `meets` does
    /// not bring it back to the original's depth.
    fallbacks: VecDeque<Meets>,
    recipe: TierRecipe,
}

impl PlannedTier {
    /// States the tier's meets as `meets`.
    fn state(&mut self, meets: Meets) {
        let (kind, text) = meets.form_entry(self.mast);
        self.recipe.constraint_kind = kind;
        self.recipe.constraint_text = text;
        self.meets = meets;
    }

    /// Sets the tier to state its depth directly, whatever else it could still try.
    fn pin(&mut self, reason: ExactReason) {
        self.fallbacks.clear();
        self.state(Meets::Exact(reason));
    }

    /// The tier came out `percent` percent away from the original: it takes its next way of
    /// stating its meets, or states its depth when there is none left.
    fn miss(&mut self, percent: f64) {
        let next = self
            .fallbacks
            .pop_front()
            .unwrap_or(Meets::Exact(ExactReason::Missed(percent)));
        self.state(next);
    }
}

/// The tier form entries for a tier named `name` at `angle_deg` with these index positions,
/// meets and (for an exact scale value) depth.
fn recipe_for(
    name: &str,
    angle_deg: f64,
    indices: &IndicesText,
    meets: &Meets,
    mast: f64,
) -> TierRecipe {
    let (constraint_kind, constraint_text) = meets.form_entry(mast);
    TierRecipe {
        name: name.to_owned(),
        angle: angle_text(angle_deg),
        indices: indices.typed.clone(),
        constraint_kind,
        constraint_text,
    }
}

/// Plans every flat tier, in lesson order.
fn plan_tiers(target: &Design, facts: &TierFacts, order: &[usize]) -> Vec<PlannedTier> {
    let gear = target.meta.gear_teeth_abs();
    let mut position = vec![0_usize; target.tiers.len()];
    for (at, &original) in order.iter().enumerate() {
        position[original] = at;
    }
    let large = target.tiers.len() > MAX_MEET_TIERS;
    let codes = target.tier_codes().flat;
    let mut anchored: Vec<Block> = Vec::new();
    let mut plan = Vec::with_capacity(order.len());
    for &original in order {
        let tier = &target.tiers[original];
        let block = facts.blocks[original];
        let anchor = !anchored.contains(&block);
        if anchor {
            anchored.push(block);
        }
        let (meets, fallbacks) = if anchor {
            (Meets::Exact(ExactReason::Anchor), VecDeque::new())
        } else if large {
            (Meets::Exact(ExactReason::TooLarge), VecDeque::new())
        } else {
            meet_choices(target, original, facts, &position)
        };
        let typed = indices_text(&tier.indices, gear, tier.angle_deg);
        let mast = facts.masts[original];
        let recipe = recipe_for(&facts.names[original], tier.angle_deg, &typed, &meets, mast);
        plan.push(PlannedTier {
            code: codes
                .get(original)
                .map_or_default(|label| label.code.clone()),
            block,
            role: facts.roles[original],
            angle_deg: tier.angle_deg,
            indices: tier.indices.clone(),
            indices_text: typed,
            mast,
            meets,
            fallbacks,
            recipe,
        });
    }
    plan
}

/// How the lesson states the meets of tier `original`, and what the tier falls back on, in
/// order, when the generator's check finds that it does not come out as the original.
///
/// A tier the original pins to a depth is cut to a corner of the stone cut so far that it
/// ends on ([`corner_meets`]: the corner the file's notes name comes first), then to what the
/// file's notes say it meets, as they list it. A tier with a meet of its own keeps it, with
/// the corners it ends on as its next choices. A tier with none of these states its depth.
fn meet_choices(
    target: &Design,
    original: usize,
    facts: &TierFacts,
    position: &[usize],
) -> (Meets, VecDeque<Meets>) {
    let tier = &target.tiers[original];
    let stated = |constraint: &MeetConstraint| {
        stated_meets(constraint, original, &target.tiers, &facts.names, position)
    };
    let noted = noted_tiers(tier.imported_meet.as_ref(), original, &target.tiers);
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
    tiers: &[ConstraintTier],
    names: &[String],
    position: &[usize],
) -> Meets {
    match stated {
        MeetConstraint::MeetExisting => Meets::Unspecified,
        MeetConstraint::MeetNamed(list) => resolve_named(list, this, tiers, names, position)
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
struct CornerRank {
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
fn corner_rank(tiers: &[usize], position: &[usize], noted: &[usize]) -> CornerRank {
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
/// Empty when the notes name no facets. A name that matches no tier is left out, and so is
/// the tier's own: the list only orders the corners the tier ends on ([`corner_rank`]).
fn noted_tiers(
    imported: Option<&MeetConstraint>,
    this: usize,
    tiers: &[ConstraintTier],
) -> Vec<usize> {
    let Some(MeetConstraint::MeetNamed(list)) = imported else {
        return Vec::new();
    };
    let mut noted: Vec<usize> = Vec::new();
    for wanted in list {
        if let Some(found) = tier_named(tiers, wanted)
            && found != this
            && !noted.contains(&found)
        {
            noted.push(found);
        }
    }
    noted
}

/// The tier that a meets list calls `wanted`: the first that bears the name as written, else
/// the first that bears it whatever the case of its letters.
fn tier_named(tiers: &[ConstraintTier], wanted: &str) -> Option<usize> {
    let wanted = wanted.trim();
    tiers
        .iter()
        .position(|tier| tier.names().contains(&wanted))
        .or_else(|| {
            tiers
                .iter()
                .position(|tier| tier.names().iter().any(|n| n.eq_ignore_ascii_case(wanted)))
        })
}

/// The lesson names of the tiers that `list` names. Each must exist, be another tier and be
/// added before tier `this`; otherwise the tier falls back to an exact depth.
fn resolve_named(
    list: &[String],
    this: usize,
    tiers: &[ConstraintTier],
    names: &[String],
    position: &[usize],
) -> Result<Vec<String>, ExactReason> {
    let mut resolved: Vec<String> = Vec::new();
    for wanted in list {
        let found = tier_named(tiers, wanted)
            .filter(|&found| found != this)
            .ok_or(ExactReason::NoMeetInfo)?;
        if position[found] > position[this] {
            return Err(ExactReason::MeetsLater);
        }
        if !resolved.contains(&names[found]) {
            resolved.push(names[found].clone());
        }
    }
    if resolved.is_empty() {
        Err(ExactReason::NoMeetInfo)
    } else {
        Ok(resolved)
    }
}

/// The preform the start step asks for: the original's shape, with its three sizes rounded UP
/// to two decimals. The numbers stay short to type, and the rough still holds all of the
/// original's rough, and so the whole stone. The lesson is checked on this preform too
/// ([`rebuild`]).
pub(super) fn lesson_preform(original: &PreformSpec) -> PreformSpec {
    PreformSpec {
        shape: original.shape.clone(),
        half_width: up_to_hundredths(original.half_width),
        length_over_width: up_to_hundredths(original.length_over_width),
        depth: up_to_hundredths(original.depth),
    }
}

/// `value` rounded up to two decimals. A value with two decimals already, up to float noise
/// (1.35 held as 1.3500000000000001), stays as it is.
const fn up_to_hundredths(value: f64) -> f64 {
    value.mul_add(100.0, -1e-6).ceil() / 100.0
}

/// Types the planned tiers into a scratch design exactly as the learner will: through the
/// tier form's own parser, on the preform the start step asks for.
fn rebuild(target: &Design, plan: &[PlannedTier]) -> Result<Design, BuildGuideError> {
    let gear = target.meta.gear_teeth_abs();
    let mut tiers = Vec::with_capacity(plan.len());
    let mut names: Vec<String> = Vec::with_capacity(plan.len());
    for planned in plan {
        let tier =
            parse_tier_form(planned.recipe.fields(gear, names.clone())).map_err(|error| {
                BuildGuideError::CannotTeach(format!("{}: {error}", planned.recipe.name))
            })?;
        names.push(planned.recipe.name.clone());
        tiers.push(tier);
    }
    Ok(Design::new(
        lesson_preform(&target.preform),
        target.meta.clone(),
        tiers,
    ))
}

/// The tiers of `plan` (by position) whose solved depth is off the original's, with how many
/// percent.
fn deviations(solved: &[SolvedTier], plan: &[PlannedTier]) -> Vec<(usize, f64)> {
    solved
        .iter()
        .zip(plan)
        .enumerate()
        .filter(|(_, (solved, planned))| {
            matches!(solved.strategy, SolveStrategy::Failed)
                || !mast_within(solved.mast, planned.mast, VERIFY_MAST_REL_TOL)
        })
        .map(|(at, (solved, planned))| {
            let relative = (solved.mast - planned.mast).abs() / planned.mast.abs().max(MAST_FLOOR);
            (at, relative * 100.0)
        })
        .collect()
}

/// Solves the planned lesson and changes what does not come out as the original, until it does.
///
/// Of the tiers that are off, those whose named facets all came out right take their next way
/// of stating their meets ([`PlannedTier::miss`]); the others may only be following a tier that
/// is off and are judged by the next solve ([`first_causes`]). The last solve but one states
/// the depth of every tier from the first that is off ([`pin_from_first_off`]), and when the
/// last solve still finds a tier off, every depth that rests on a meet is stated, so the lesson
/// always reproduces the original.
fn verify_meets(target: &Design, plan: &mut [PlannedTier]) -> Result<(), BuildGuideError> {
    let rounds = verify_rounds(plan.len());
    for round in 0..rounds {
        if plan.iter().all(|planned| planned.meets.is_exact()) {
            return Ok(());
        }
        let Ok(solved) = rebuild(target, plan)?.solve() else {
            break;
        };
        if solved.len() != plan.len() {
            break;
        }
        let off = deviations(&solved, plan);
        if off.is_empty() {
            return Ok(());
        }
        if round + 1 == rounds {
            break;
        }
        if round + 2 == rounds {
            pin_from_first_off(plan, &off);
            continue;
        }
        let causes = first_causes(plan, &off);
        if causes.is_empty() {
            break;
        }
        for (at, percent) in causes {
            plan[at].miss(percent);
        }
    }
    for planned in plan.iter_mut().filter(|planned| !planned.meets.is_exact()) {
        planned.pin(ExactReason::Everything);
    }
    Ok(())
}

/// Of the tiers that came out off the original (`off`: position in the plan and percent), the
/// ones to change first: those that rest on a meet and name no facet that is itself off.
///
/// A tier that names a facet which is off may only be following it. When every tier that is
/// off follows another, all of those that rest on a meet are returned.
fn first_causes(plan: &[PlannedTier], off: &[(usize, f64)]) -> Vec<(usize, f64)> {
    let follows_one_that_is_off = |planned: &PlannedTier| match &planned.meets {
        Meets::Named(names) => names.iter().any(|name| {
            off.iter()
                .any(|&(at, _)| plan[at].recipe.name.eq_ignore_ascii_case(name))
        }),
        Meets::Unspecified | Meets::Exact(_) => false,
    };
    let on_meets: Vec<(usize, f64)> = off
        .iter()
        .copied()
        .filter(|&(at, _)| !plan[at].meets.is_exact())
        .collect();
    let causes: Vec<(usize, f64)> = on_meets
        .iter()
        .copied()
        .filter(|&(at, _)| !follows_one_that_is_off(&plan[at]))
        .collect();
    if causes.is_empty() { on_meets } else { causes }
}

/// States the depth of every tier that rests on a meet, from the first tier that is off
/// (`off`: position in the plan and percent) to the end of the lesson: the last try before
/// every depth is stated.
fn pin_from_first_off(plan: &mut [PlannedTier], off: &[(usize, f64)]) {
    let Some(first) = off.iter().map(|&(at, _)| at).min() else {
        return;
    };
    for (at, planned) in plan.iter_mut().enumerate().skip(first) {
        if planned.meets.is_exact() {
            continue;
        }
        let reason = off
            .iter()
            .find(|&&(tier, _)| tier == at)
            .map_or(ExactReason::AfterMissed, |&(_, percent)| {
                ExactReason::Missed(percent)
            });
        planned.pin(reason);
    }
}

/// The original with the lesson's tier names and every tier pinned to its depth: what the
/// last step compares with and what the compare window shows.
fn reference_copy(target: &Design, facts: &TierFacts) -> Design {
    let mut copy = target.clone();
    for ((tier, name), &mast) in copy.tiers.iter_mut().zip(&facts.names).zip(&facts.masts) {
        tier.name.clone_from(name);
        tier.constraint = MeetConstraint::ScaleReference(mast);
        tier.imported_meet = None;
        tier.original_notes = None;
    }
    copy.tier_targets.clear();
    copy.tier_relations.clear();
    copy
}
