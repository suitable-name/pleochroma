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
//!    the exact text to type into the tier form (the Meets segment and field labels the form
//!    shows, `Scale — Scale Value: 1.0`), why the tier exists, and a goal that holds when a
//!    tier with that name, angle (within 0.02 degrees and on the same side of zero: -0 is
//!    the culet, +0 the table), index set and "Meets" kind is in the design. The first tier
//!    of each block (crown, pavilion, girdle) is the anchor and states its depth with
//!    Meets: Scale, because the solver needs one in every block. The Simple interface leaves
//!    the Scale segment out of the Meets choices, so a step that asks for it unlocks the
//!    Advanced group (`TIER_STEP_EXACT`); the girdle step also names the Girdle Facet Preset
//!    (90°, Scale = 1). A design of more than [`LARGE_DESIGN_TIERS`] tiers groups
//!    consecutive tiers of the same kind into one step with a checklist.
//! 3. **Concave tiers** get a step each (the facet line and the tool line).
//! 4. **The gear index offset** gets a step of its own, right after the start step, when the
//!    original has one; and a flat tier with a cheater offset gets a step right after that
//!    tier.
//! 5. **Solve and check**, then **Compare with the original**, whose goal is
//!    [`Goal::DesignRebuilt`] (every tier cut as in the original with its cheater offset,
//!    every concave tier matched by content, the gear index offset matched, every solved
//!    depth within [`REBUILD_MAST_REL_TOL`] of it) and the comparison opened.
//!
//! # Names the tier table shows as typed
//!
//! A tier is typed under its own name where that says something. A tier without a name, or
//! with an old-style label (`1`, `A`), is typed under its code (`P1`, `G1`, `C2`, `T`): the
//! editor shows such a tier by its code wherever it lists tiers, so a learner who typed `1`
//! would find a `P1` row. Concave names and codes are reserved first. If a name or code
//! is taken, the flat tier gets a free name, also used in later "Meets" lists.
//!
//! # Meets a cutter would cut to
//!
//! A step asks for an exact depth only where the stone has no point to cut to. For a tier the
//! original pins to a depth (every tier of a design imported from `.asc`), the generator looks
//! at the stone as it is when the tier is cut ([`Design::pick_corners_by_tier`]). When the tier
//! ends on a corner there, within the cutting sheet's own margin for a meet, the step names the
//! tiers that form the corner in Facet Names. A facet that runs from one meet point to
//! another ends on both: the step then names the corner the file's notes name, else the one
//! with the fewest facets, else the one cut first. The corners' depths decide nothing, because
//! within the margin they differ by rounding only. What the file's notes said the tier meets
//! (`imported_meet`), as the notes list it, comes after the corners: a reconstruction from
//! those notes is often several percent off. A tier with a meet of its own keeps it. A note
//! and a stated meet are resolved as the solver resolves them ([`MeetNameResolver`]).
//!
//! The solver cuts a tier with named facets to the shallowest corner all of them share, so a
//! corner is taught only when that rule leads back to it. And because the solver also looks at
//! the finished stone, the generator trusts none of this: it types the planned lesson into a
//! scratch design exactly as a learner would (through the real tier-form parser), solves it,
//! and looks at every tier that came out more than a small margin (0.4 percent) away. Of those,
//! a tier whose named facets all came out right takes its next choice, at last an exact depth;
//! a tier that names a facet which is itself off may only be following it and is judged again
//! by the next solve. A tier the solver could not place at all is never reported in percent: it
//! states its depth directly as well. The last solve but one states the depth of every tier
//! from the first that is still off, and should even that not reproduce the original, every
//! depth is stated. The lesson typed as the learner will type it is then checked once more
//! ([`verify::check_typed_lesson`]): a recipe the form refuses or reads as another tier, or a
//! typed design that does not solve to a closed stone at the original's depths, means the
//! design has no lesson, so no lesson is handed out unchecked.

use super::{
    Goal, Guide, GuideCategory, GuideText, StartingState,
    build_text::{IndicesText, Role, angle_text, indices_text, infer_roles, teaching_names},
    is_valid_guide_id,
    model::BUILD_ID_PREFIX,
    steps::{TIER_STEP, TIER_STEP_EXACT},
};
use crate::{
    loading::TierFormFields,
    tier_save::{TierFormInput, plan_tier_save, prepare_tier_form},
};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetNameResolver, SolveStrategy, SolvedTier, classify_blocks,
};
use pleochroma_cut_core::{
    Design, Edit, FreshDesignSpec, MaterialSelection, PreformSpec, design::TierRef,
};
use std::{collections::VecDeque, fmt};

mod concave_step;
#[cfg(test)]
mod corner_tests;
mod edge_steps;
mod meets;
mod step_builders;
mod verify;
#[cfg(test)]
mod verify_tests;

use edge_steps::index_offset_step;
use meets::{ExactReason, Meets, StoneCorners, meet_choices, stone_corners};
use step_builders::{compare_step, final_step, lesson_steps, solve_step, start_step};
use verify::{check_typed_lesson, verify_meets};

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
    /// The design does not solve (the reason is the editor's own sentence), or the lesson
    /// typed as the learner will type it does not solve to a closed stone.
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
/// the form from one. The generator verifies each recipe through the inspector's Save path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TierRecipe {
    /// The Name field.
    pub name: String,
    /// The Angle field.
    pub angle: String,
    /// The Indices field; empty when it stays blank.
    pub indices: String,
    /// The Meets choice: `0` Vertex, `1` Facets, `2` Scale.
    pub constraint_kind: i32,
    /// The Meets text field: the facet names, or the depth.
    pub constraint_text: String,
}

/// Save the lesson's fields with no selected row, so Add Tier appends in teaching order.
pub(super) fn plan_lesson_tier(
    design: &Design,
    input: TierFormInput<'_>,
) -> Result<(usize, Edit), String> {
    let save = prepare_tier_form(design, input).map_err(|error| error.to_string())?;
    plan_tier_save(
        design,
        input.index,
        save.tier,
        save.relation_text.as_deref(),
        save.target,
        None,
    )
    .map_err(|error| error.to_string())?
    .ok_or_else(|| "The tier is already there.".to_owned())
}

impl TierRecipe {
    pub(super) fn input(&self) -> TierFormInput<'_> {
        TierFormInput {
            index: -1,
            angle: &self.angle,
            constraint_kind: self.constraint_kind,
            constraint_text: &self.constraint_text,
            name: &self.name,
            indices: &self.indices,
        }
    }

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
    let spec = fresh_spec_for(target)?;
    let masts = target_masts(target, solved)?;
    let blocks = classify_blocks(&target.meet_tier_inputs());
    let names = teaching_names(target, &blocks);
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
    check_typed_lesson(target, &plan)?;

    let title = display_title(source_title);
    let mut steps = lesson_steps(target, &plan);
    if target.meta.gear_index_offset != 0.0 {
        steps.insert(0, index_offset_step(target));
    }
    let step_count = steps.len() + BOOKEND_STEPS;
    steps.insert(0, start_step(target, &spec, title.clone(), step_count));
    steps.push(solve_step());
    steps.push(compare_step(target, &facts));
    steps.push(final_step(target, title.clone()));

    let flat = plan.len();
    let mut guide = Guide::new(
        id,
        GuideText::from(BUILD_TITLE_PREFIX).then(title.clone()),
        GuideText::from("Rebuild ").then(title).then(format!(
            " from an empty design, {flat} {} in cutting order, then compare it with the original.",
            if flat == 1 { "tier" } else { "tiers" }
        )),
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
fn display_title(source_title: &str) -> GuideText {
    match source_title.trim() {
        "" => GuideText::from("this design"),
        title => GuideText::literal(title),
    }
}

/// The fresh design the start step creates: the original's gear, symmetry, mirror and preform
/// shape, with no material. The generator's own checks build their scratch design from it.
pub(super) fn fresh_spec_for(target: &Design) -> Result<FreshDesignSpec, BuildGuideError> {
    let meta = &target.meta;
    let gear_teeth = i32::try_from(meta.gear_teeth_abs())
        .map_err(|_| BuildGuideError::CannotTeach("the index gear has too many teeth".into()))?;
    Ok(FreshDesignSpec {
        gear_teeth,
        symmetry_order: meta.symmetry_order,
        mirror: meta.mirror,
        material: MaterialSelection::none(),
        preform: lesson_preform(&target.preform),
    })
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

/// One flat tier of the lesson.
struct PlannedTier {
    /// The tier's code in the target's cutting order (`P1`, `G1`, `C1`, `T`, `Culet`): the
    /// label the finished sheet and the tier table's code column show, and what a step's
    /// title calls the tier.
    code: String,
    /// What the design itself calls the tier: its name, or `code` when it has none. A refusal
    /// names the tier by it, because the lesson's name can be one the design does not have.
    own_name: String,
    block: Block,
    role: Role,
    angle_deg: f64,
    indices: Vec<f64>,
    indices_text: IndicesText,
    mast: f64,
    /// The cheater offset the original has on this tier, in degrees, when it is not zero.
    cheater_offset_deg: Option<f64>,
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

    /// The tier came out `deviation` from the original: it takes its next way of stating its
    /// meets, or states its depth when there is none left. A tier the solver failed to place
    /// is never given a percentage: it states its depth because its meet could not be solved.
    fn miss(&mut self, deviation: verify::Deviation) {
        let next = self
            .fallbacks
            .pop_front()
            .unwrap_or_else(|| Meets::Exact(verify::reason_for(deviation)));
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
    // The solver's own resolver: a note or a stated meet the solver understands is
    // understood here too.
    let inputs = target.meet_tier_inputs();
    let resolver = MeetNameResolver::new(&inputs);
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
            meet_choices(target, original, facts, &position, &resolver)
        };
        let typed = indices_text(&tier.indices, gear, tier.angle_deg);
        let mast = facts.masts[original];
        let recipe = recipe_for(&facts.names[original], tier.angle_deg, &typed, &meets, mast);
        let code = codes
            .get(original)
            .map_or_default(|label| label.code.clone());
        let own_name = match tier.name.trim() {
            "" => code.clone(),
            name => name.to_owned(),
        };
        plan.push(PlannedTier {
            code,
            own_name,
            block,
            role: facts.roles[original],
            angle_deg: tier.angle_deg,
            indices: tier.indices.clone(),
            indices_text: typed,
            mast,
            cheater_offset_deg: target
                .cheater_offset_deg(original)
                .filter(|offset| *offset != 0.0),
            meets,
            fallbacks,
            recipe,
        });
    }
    plan
}

/// The preform the start step asks for: the original's shape, with its three sizes rounded UP
/// to two decimals. The numbers stay short to type, and the rough still holds all of the
/// original's rough, and so the whole stone. The lesson is checked on this preform too
/// ([`verify::rebuild`]).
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

/// The original with the lesson's tier names and every tier pinned to its depth: what the
/// last step compares with and what the compare window shows. The cheater offsets stay on
/// the copy (the compare pairs tiers by name), and every concave tier is named as the lesson
/// names it (trimmed).
fn reference_copy(target: &Design, facts: &TierFacts) -> Design {
    let mut copy = target.clone();
    for ((tier, name), &mast) in copy.tiers.iter_mut().zip(&facts.names).zip(&facts.masts) {
        tier.name.clone_from(name);
        tier.constraint = MeetConstraint::ScaleReference(mast);
        tier.imported_meet = None;
        tier.original_notes = None;
    }
    for tier in &mut copy.concave_tiers {
        tier.name = tier.name.trim().to_owned();
    }
    copy.tier_targets.clear();
    copy.tier_relations.clear();
    copy
}
