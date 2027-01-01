//! The tier inspector's Save/Add Tier: which `Edit` a parsed tier form becomes.
//!
//! Shared by the desktop and the web inspector, so both save a tier the same way: a new tier
//! inserts right after the selected row, an existing tier modifies itself in place, and a
//! depth / girdle-thickness / table-width target is written (or cleared) in the same undo
//! step. A picked meet corner is cleared in that step too when the save changes the tier's
//! Meets constraint.
//!
//! A relation typed into the Angle field (`=C1-4`) is set in the same undo step
//! ([`plan_tier_save`]).

mod shown_names;

pub(crate) use shown_names::meets_as_shown_with;
pub use shown_names::{as_stored, meets_as_shown, meets_as_stored, tier_shown_as};
use shown_names::{shown_as_in, shown_by_code};

use crate::{
    loading::{
        FormError, FormField, TierFormFields, naming::name_tokens, next_free_block_name,
        parse_tier_form, parse_tier_form_with_relation, parse_tier_target, tier_form_error_field,
    },
    manipulate::{
        dependents::{MeetPlanError, TierSave, meet_references, save_tier_steps},
        tiers_naming,
    },
    session::SessionEditError,
    tier_label::{flat_labels, shown_tier_name},
    view_model::{live_margin::relation_angle_deg, row_format::first_unresolved_meet_name},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, TierTarget,
    design::{ConcaveTier, RelationError},
};
use std::collections::BTreeSet;

/// The flat tier form as entered in the inspector.
#[derive(Clone, Copy, Debug)]
pub struct TierFormInput<'a> {
    /// The row being edited, or a negative index for Add Tier.
    pub index: i32,
    /// Degrees, arithmetic or an angle relation beginning with `=`.
    pub angle: &'a str,
    pub constraint_kind: i32,
    pub constraint_text: &'a str,
    pub name: &'a str,
    pub indices: &'a str,
}

/// A parsed form ready for comparison with the current row and [`plan_tier_save`].
#[derive(Debug)]
pub struct PreparedTierSave {
    /// The tier with its signed angle and stored labels.
    pub tier: ConstraintTier,
    /// The trimmed expression after `=`, if present.
    pub relation_text: Option<String>,
    /// An explicit target, or `None` to clear any previous one.
    pub target: Option<TierTarget>,
}

/// A pavilion name makes even a typed zero negative. Generated lessons
/// use the same rule to choose names that preserve the intended side.
pub(crate) fn new_tier_angle(angle_deg: f64, name: &str) -> f64 {
    if pleochroma_cut_core::design::labelling::name_indicates_pavilion(name) {
        -angle_deg.abs()
    } else {
        angle_deg
    }
}

/// Set a new tier's side and fill an empty name for both Add Tier and quick-add.
/// A blank name follows the signed angle, including the side supplied by a relation.
pub fn set_new_tier_side_and_name(tier: &mut ConstraintTier, other_tier_names: &[String]) {
    tier.angle_deg = new_tier_angle(tier.angle_deg, &tier.name);
    if tier.name.is_empty() {
        tier.name = next_free_block_name(tier.angle_deg, other_tier_names);
    }
}

/// Read the inspector's fields against the design before planning an edit.
///
/// An existing pavilion row shows a magnitude and retains its sign on Save.
/// Only indices still present on the row can keep their detached marks.
///
/// # Errors
/// Returns the field and message for invalid input, an unknown meet name
/// or a name another tier still needs. The planner checks the relation itself.
pub fn prepare_tier_form(
    design: &Design,
    input: TierFormInput<'_>,
) -> Result<PreparedTierSave, FormError> {
    let current = usize::try_from(input.index)
        .ok()
        .and_then(|i| design.tiers.get(i));
    let other_tier_names = other_tier_names_excluding(design, input.index);
    let fields = TierFormFields {
        angle: input.angle,
        constraint_kind: input.constraint_kind,
        constraint_text: input.constraint_text,
        name: input.name,
        indices: input.indices,
        gear_teeth_abs: design.meta.gear_teeth_abs(),
        imported_meet: current.and_then(|tier| tier.imported_meet.clone()),
        original_notes: current.and_then(|tier| tier.original_notes.clone()),
        other_tier_names: other_tier_names.clone(),
    };
    let (mut tier, relation_text) = if is_relation_text(input.angle) {
        let placeholder =
            relation_placeholder_angle_deg(design, input.index, input.angle, input.name);
        parse_tier_form_with_relation(fields, placeholder)?
    } else {
        (parse_tier_form(fields)?, None)
    };
    let target = parse_tier_target(input.constraint_kind, input.constraint_text)?;
    if let Some(current) = current {
        tier.detached = current
            .detached
            .iter()
            .copied()
            .filter(|tooth| tier.indices.contains(tooth))
            .collect();
        if current.angle_deg.is_sign_negative() {
            tier.angle_deg = -tier.angle_deg.abs();
        }
    } else if input.index < 0 {
        set_new_tier_side_and_name(&mut tier, &other_tier_names);
    }
    // Check names as typed, including the codes shown for imported tiers,
    // before translating them back to the labels the solver uses.
    if let MeetConstraint::MeetNamed(names) = &tier.constraint
        && let Some(bad_name) = first_unresolved_meet_name(design, names)
    {
        return Err(FormError {
            field: FormField::Constraint,
            message: format!("No facet named '{bad_name}' -- check the Meets field."),
        });
    }
    if let Some(message) = unnaming_blocked_message(design, input.index, input.name) {
        return Err(FormError {
            field: FormField::Name,
            message,
        });
    }
    Ok(PreparedTierSave {
        tier: as_stored(design, input.index, tier),
        relation_text,
        target,
    })
}

/// The name tokens unavailable to the flat form at `excluded_index`.
///
/// The names are every other tier's own name tokens (trimmed and split on `/`),
/// and the code the tier table shows for every other tier that has no name or an old-style
/// label ([`tier_shown_as`]): a new name that repeated such a code would put two rows of the
/// same reading into the table. Feeds `TierFormFields::other_tier_names`, so `parse_tier_form`
/// can reject a clash and a new tier left unnamed gets a free name. `excluded_index < 0` (a
/// brand-new tier) excludes nothing, since there is no existing row to exempt.
///
/// This includes each concave name that could equal a flat token. A slash in a
/// concave label is literal, so neither part is reserved as a separate name.
#[must_use]
pub fn other_tier_names_excluding(design: &Design, excluded_index: i32) -> Vec<String> {
    flat_reservations(names_in_use_except(
        design,
        usize::try_from(excluded_index).ok(),
        None,
    ))
}

/// All flat name tokens, literal concave names and displayed codes in use.
/// Use [`other_tier_names_excluding`] for the flat form, whose parser would
/// interpret a slash in a concave name as an alias separator.
#[must_use]
pub fn names_in_use(design: &Design) -> Vec<String> {
    names_in_use_except(design, None, None)
}

fn flat_reservations(mut names: Vec<String>) -> Vec<String> {
    // All flat names are already split. Only a literal concave name can
    // contain a slash, and no flat token can equal such a name.
    names.retain(|name| !name.contains('/'));
    names
}

/// Reserve both the codes users see now and the ones existing rows will
/// show after insertion. A copy can shift later rows in cutting order.
/// Also protect solver aliases and unresolved parts of live and imported
/// meets. A new literal name could otherwise capture a reference.
pub(crate) fn names_for_flat_insertion(
    design: &Design,
    at: usize,
    added: &[ConstraintTier],
) -> Vec<String> {
    let mut names = flat_reservations(names_in_use(design));
    names.extend(meet_references(design).map(|(_, token)| token.to_owned()));
    if added.is_empty() || !design.tiers.iter().any(shown_by_code) {
        return names;
    }
    let (before, after) = design.tiers.split_at(at.min(design.tiers.len()));
    let proposed: Vec<_> = before.iter().chain(added).chain(after).cloned().collect();
    let inserted = before.len()..before.len() + added.len();
    let labels = flat_labels(&proposed);
    for (index, (tier, label)) in proposed.iter().zip(labels).enumerate() {
        if !inserted.contains(&index) && shown_by_code(tier) {
            names.push(label.code);
        }
    }
    names
}

fn names_in_use_except(
    design: &Design,
    excluded_flat: Option<usize>,
    excluded_concave: Option<usize>,
) -> Vec<String> {
    let labels = flat_labels(&design.tiers);
    let shown_codes = design
        .tiers
        .iter()
        .zip(labels.iter())
        .enumerate()
        .filter(|&(i, (tier, _))| excluded_flat != Some(i) && shown_by_code(tier))
        .map(|(_, (_, label))| label.code.clone());
    design
        .tiers
        .iter()
        .enumerate()
        .filter(|&(i, _)| excluded_flat != Some(i))
        .flat_map(|(_, tier)| name_tokens(&tier.name).map(str::to_owned))
        .chain(
            design
                .concave_tiers
                .iter()
                .enumerate()
                .filter(|&(i, _)| excluded_concave != Some(i))
                .map(|(_, tier)| tier.name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
        )
        .chain(shown_codes)
        .collect()
}

fn unnaming_dependants(design: &Design, index: usize, new_name: &str) -> Vec<usize> {
    if name_tokens(new_name).next().is_none()
        && design
            .tiers
            .get(index)
            .is_some_and(|old| name_tokens(&old.name).next().is_some())
    {
        tiers_naming(design, index)
    } else {
        Vec::new()
    }
}

/// Explain why the tier must keep a usable name. An imported meet can become
/// active again when adopted, even while the referring tier is pinned.
///
/// This is a form hint. Both save builders check the edit themselves, including
/// conflicts that can only be seen after a rename or insertion.
#[must_use]
pub fn unnaming_blocked_message(design: &Design, index: i32, new_name: &str) -> Option<String> {
    let index = usize::try_from(index).ok()?;
    let dependants = unnaming_dependants(design, index, new_name);
    let (&first, rest) = dependants.split_first()?;
    let name = shown_tier_name(design, index);
    if rest.is_empty() {
        let label = shown_tier_name(design, first);
        Some(format!(
            "Cannot clear the name '{name}': {label} meets it by name. Change that tier first."
        ))
    } else {
        let labels = dependants
            .iter()
            .map(|&at| shown_tier_name(design, at))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "Cannot clear the name '{name}': {labels} meet it by name. Change those tiers first."
        ))
    }
}

/// The tiers that `tier`'s Meets list reaches only under the code the table shows them by
/// ([`tier_shown_as`]), each with that code: it becomes the tier's name, so the solver can
/// find it. `saved` is the row being saved (none for a new tier); a tier does not name itself.
fn tiers_to_name(
    design: &Design,
    saved: Option<usize>,
    tier: &ConstraintTier,
) -> Vec<(usize, String)> {
    let MeetConstraint::MeetNamed(entries) = &tier.constraint else {
        return Vec::new();
    };
    let codes = flat_labels(&design.tiers);
    let mut targets: Vec<(usize, String)> = Vec::new();
    for entry in entries {
        if let Some(at) = shown_as_in(design, &codes, entry)
            && Some(at) != saved
            && targets.iter().all(|&(seen, _)| seen != at)
            && let Some(label) = codes.get(at)
        {
            targets.push((at, label.code.clone()));
        }
    }
    targets
}

/// A tier save's edit and the index the saved tier ends up at.
///
/// A new tier (`index < 0`) inserts right after `selected` (the currently selected row)
/// instead of always appending -- an out-of-range or absent selection falls back to
/// appending at the end -- while an existing tier (`index >= 0`) simply modifies itself in
/// place.
///
/// The tier is read the way the tier table shows the tiers ([`as_stored`]): its Meets list,
/// and a Name field that only holds the code the tier is shown by. A tier that the list
/// reaches only under the code it is shown by gets that code as its name in the same
/// `Edit::Batch`, before a new tier is added, so one undo reverts all of it.
///
/// Renaming an existing tier rewrites both active and imported meets. A dormant
/// imported meet must still point at the same tier if adopted later. All changes
/// to the same row, including a name assigned from its code, share one edit.
///
/// A tier that has a picked meet corner ([`Design::tier_meet_pick`]) and is saved with a
/// different Meets constraint (another kind, other names, another order of the names) gets
/// `Edit::SetTierMeetPick { pick: None }` appended to the same batch: the pick belongs to the
/// constraint it was made with, so one undo brings both back. A save that keeps the constraint
/// keeps the pick and any existing target, preserving a dormant Meets list
/// behind that target as stored. A changed constraint removes the old
/// target too. Use [`tier_save_edit_with_target`] to set or clear a target
/// explicitly, even when the underlying constraint is unchanged.
///
/// # Errors
/// Returns [`MeetPlanError`] if the edit is invalid, a referenced tier would
/// lose its name, or a surviving meet could change meaning. Callers must handle
/// the refusal before applying an edit, even after [`unnaming_blocked_message`].
pub fn tier_save_edit(
    design: &Design,
    index: i32,
    tier: ConstraintTier,
    selected: Option<usize>,
) -> Result<(usize, Edit), MeetPlanError> {
    plan_save(design, index, tier, TargetChoice::Implicit, selected)
}

/// Save the tier and its depth, girdle thickness or table width target as one edit.
///
/// `Some` replaces the tier's rule and picked corner. The target supplies the
/// depth, so the stored constraint is a zero scale placeholder. Any incoming
/// raw Meets list is inactive and cannot assign other tiers new names.
/// `None` explicitly clears a previous target, even on an unchanged constraint.
///
/// # Errors
/// Returns the same [`MeetPlanError`] as [`tier_save_edit`] before offering a
/// partial edit. The caller applies the returned edit once, on success only.
pub fn tier_save_edit_with_target(
    design: &Design,
    index: i32,
    tier: ConstraintTier,
    target: Option<TierTarget>,
    selected: Option<usize>,
) -> Result<(usize, Edit), MeetPlanError> {
    plan_save(
        design,
        index,
        tier,
        TargetChoice::Explicit(target),
        selected,
    )
}

#[derive(Clone, Copy)]
enum TargetChoice {
    Implicit,
    Explicit(Option<TierTarget>),
}

fn plan_save(
    design: &Design,
    index: i32,
    mut tier: ConstraintTier,
    choice: TargetChoice,
    selected: Option<usize>,
) -> Result<(usize, Edit), MeetPlanError> {
    let target = match choice {
        TargetChoice::Implicit => None,
        TargetChoice::Explicit(target) => target,
    };
    if target.is_some() {
        tier.constraint = MeetConstraint::ScaleReference(0.0);
    }
    let saved = usize::try_from(index).ok();
    let current = saved.and_then(|i| design.tiers.get(i));
    let had_target = saved.and_then(|i| design.tier_target(i)).is_some();
    // A legacy target can override a stored Meets list. On a name-only
    // save leave that list as stored, without interpreting it as form input.
    let dormant = had_target
        && matches!(choice, TargetChoice::Implicit)
        && current.is_some_and(|old| old.constraint == tier.constraint);
    let tier = if dormant {
        shown_names::restore_label(design, index, tier)
    } else {
        as_stored(design, index, tier)
    };
    let (at, operation) = if let Some(at) = saved {
        if let Some(&dependant) = unnaming_dependants(design, at, &tier.name).first() {
            return Err(MeetPlanError::Unnamed {
                index: at,
                dependant,
            });
        }
        (at, TierSave::Modify(at))
    } else {
        let end = design.tiers.len();
        let at = selected.filter(|&i| i < end).map_or(end, |i| i + 1);
        (at, TierSave::Add(at))
    };
    let to_name = if dormant {
        Vec::new()
    } else {
        tiers_to_name(design, saved, &tier)
    };
    // A row inserted before an automatic target must not take its own
    // requested code and turn that meet into a self-reference.
    for (_, code) in &to_name {
        if name_tokens(&tier.name).any(|name| name.eq_ignore_ascii_case(code)) {
            return Err(MeetPlanError::Binding {
                index: at,
                token: code.clone(),
            });
        }
    }
    let changed = current.is_some_and(|old| old.constraint != tier.constraint);
    let write_target = target.is_some()
        || (had_target && (changed || matches!(choice, TargetChoice::Explicit(_))));
    let clear_pick =
        (changed || write_target) && saved.and_then(|i| design.tier_meet_pick(i)).is_some();
    let mut steps = save_tier_steps(design, operation, tier, to_name)?;
    if clear_pick {
        steps.push(Edit::SetTierMeetPick {
            index: at,
            pick: None,
        });
    }
    if write_target {
        steps.push(Edit::SetTierTarget { index: at, target });
    }
    if steps.len() == 1
        && let Some(step) = steps.pop()
    {
        return Ok((at, step));
    }
    Ok((at, Edit::Batch(steps)))
}

/// The edit that appends `tier` as a new concave tier.
///
/// A new concave tier appends rather than inserting after a selection: concave tiers
/// are cut in storage order within their section, so the author places one by
/// moving it afterwards.
#[must_use]
pub const fn concave_tier_add_edit(design: &Design, tier: ConcaveTier) -> Edit {
    Edit::AddConcaveTier {
        index: design.concave_tiers.len(),
        tier,
    }
}

/// The edit that saves a concave tier form: [`concave_tier_add_edit`] when `index` is
/// `None` (a new tier), `Edit::ModifyConcaveTier` replacing the tier at `index` otherwise.
///
/// `None`: the form describes the concave tier at `index` as it is. Make no edit.
///
/// There is no rename rewrite as for flat tiers (nothing meets a concave tier by name)
/// and no target to carry. Lives here, in the GUI-free crate, so every interface saves a
/// concave tier identically.
#[must_use]
pub fn concave_tier_save_edit(
    design: &Design,
    index: Option<usize>,
    tier: ConcaveTier,
) -> Option<Edit> {
    let Some(index) = index else {
        return Some(concave_tier_add_edit(design, tier));
    };
    if design.concave_tiers.get(index) == Some(&tier) {
        return None;
    }
    Some(Edit::ModifyConcaveTier { index, tier })
}

/// Why the concave form must refuse `name` for the concave tier at `existing`.
///
/// `existing` is `None` for a new tier. The reason is that another tier, flat or concave,
/// already holds the name or displays that code. A free or blank name is allowed.
///
/// The cutting sheet, the `.asc` footnotes and the cutting-mode pages tell tiers apart by
/// name, so two tiers sharing one would read as one step printed twice. The comparison
/// ignores case, like the flat form's own rule ([`other_tier_names_excluding`]). The error
/// names the field Name, like the parser's own refusals.
/// Not an `Edit` rule: an edit that refused a repeat would also refuse replays of data that
/// already holds one (a saved variant, the undo of a rename).
#[must_use]
pub fn concave_name_clash(
    design: &Design,
    existing: Option<usize>,
    name: &str,
) -> Option<FormError> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    // A concave label is one name, even if it contains a slash.
    let other = names_in_use_except(design, None, existing)
        .into_iter()
        .find(|other| other.eq_ignore_ascii_case(name))?;
    Some(FormField::Name.error(format!(
        "{}: Another tier is already named '{other}' -- facet names must be unique so the \
         cutting sheet and cutting mode can tell the tiers apart.",
        FormField::Name.concave_label()
    )))
}

/// Whether the tier form's Angle field holds a relation (`=C1-4`) rather than a number.
#[must_use]
pub fn is_relation_text(angle_text: &str) -> bool {
    angle_text.trim_start().starts_with('=')
}

/// The magnitude, in degrees, of the stand-in angle a new tier carries while its real angle
/// is still to be worked out from a relation that cannot be read yet.
const STAND_IN_ANGLE_DEG: f64 = 45.0;

/// The angle the tier form's parse carries while the Angle field holds a relation
/// (`=C1-4`).
///
/// An existing tier keeps its current angle: the relation, not the form, decides the new
/// one. A new tier takes the angle its relation would give ([`relation_angle_deg`]), on the
/// side of the first tier the relation reads; when the relation cannot be read yet, a
/// stand-in angle on the side its name suggests (a pavilion name such as `P3` is a pavilion
/// tier).
#[must_use]
pub fn relation_placeholder_angle_deg(
    design: &Design,
    index: i32,
    angle_text: &str,
    name: &str,
) -> f64 {
    if let Some(current) = usize::try_from(index)
        .ok()
        .and_then(|position| design.tiers.get(position))
    {
        return current.angle_deg;
    }
    relation_angle_deg(design, angle_text).unwrap_or_else(|| {
        if pleochroma_cut_core::design::labelling::name_indicates_pavilion(name.trim()) {
            -STAND_IN_ANGLE_DEG
        } else {
            STAND_IN_ANGLE_DEG
        }
    })
}

/// Why a tier form save could not be planned or applied.
///
/// The save plan refused the tier, or the session refused the edit or a relation cannot be
/// used.
#[derive(Debug, Clone, PartialEq)]
pub enum TierSaveError {
    /// The save plan refused the tier.
    Plan(MeetPlanError),
    /// The session refused the edit, or the relation text cannot be used.
    Session(SessionEditError),
}

impl From<MeetPlanError> for TierSaveError {
    fn from(error: MeetPlanError) -> Self {
        Self::Plan(error)
    }
}

impl From<SessionEditError> for TierSaveError {
    fn from(error: SessionEditError) -> Self {
        Self::Session(error)
    }
}

impl From<RelationError> for TierSaveError {
    fn from(error: RelationError) -> Self {
        Self::Session(error.into())
    }
}

impl std::fmt::Display for TierSaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plan(error) => std::fmt::Display::fmt(error, f),
            Self::Session(error) => std::fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for TierSaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Plan(error) => Some(error),
            Self::Session(error) => Some(error),
        }
    }
}

/// The edit a tier form save becomes, and the position the saved tier ends up at.
///
/// Without `relation_text` (the Angle field held a number or arithmetic) this is exactly
/// [`tier_save_edit_with_target`]: a plain angle on a tier that follows a relation is then
/// refused by the session, never silently applied.
///
/// With `relation_text` (the field held `=...`) the tier is saved as usual and the tier's
/// relation is set in the same edit, so one Undo reverts both. When only the relation
/// changes (the tier is otherwise as it was) the edit is the lone `SetTierRelation`, which
/// reads best in Edit > Undo. A relation the tier already follows exactly adds nothing.
///
/// `Ok(None)`: the form describes the tier as it is. Make no edit.
///
/// # Errors
///
/// [`TierSaveError::Session`] when the relation text cannot be read (unknown tier, a
/// bracket left open, ...) or the tier cannot follow a relation at all (a table, culet or
/// girdle tier). [`TierSaveError::Plan`] when the save plan refuses the tier.
pub fn plan_tier_save(
    design: &Design,
    index: i32,
    tier: ConstraintTier,
    relation_text: Option<&str>,
    target: Option<TierTarget>,
    selected: Option<usize>,
) -> Result<Option<(usize, Edit)>, TierSaveError> {
    let existing = usize::try_from(index).ok();
    let same_tier = existing.is_some_and(|position| {
        design.tiers.get(position) == Some(&tier) && design.tier_target(position) == target
    });
    let Some(text) = relation_text else {
        if same_tier {
            return Ok(None);
        }
        return Ok(Some(tier_save_edit_with_target(
            design, index, tier, target, selected,
        )?));
    };
    let relation = design.parse_relation(text)?;
    if let Some(position) = existing {
        design.check_relation_target(position)?;
    }
    let relation_changed =
        existing.is_none_or(|position| design.tier_relation(position) != Some(&relation));
    if !relation_changed {
        if same_tier {
            return Ok(None);
        }
        return Ok(Some(tier_save_edit_with_target(
            design, index, tier, target, selected,
        )?));
    }
    if let Some(position) = existing
        && same_tier
    {
        let edit = Edit::SetTierRelation {
            index: position,
            relation: Some(relation),
        };
        return Ok(Some((position, edit)));
    }
    let (saved_at, base) = tier_save_edit_with_target(design, index, tier, target, selected)?;
    let set = Edit::SetTierRelation {
        index: saved_at,
        relation: Some(relation),
    };
    let edit = match base {
        Edit::Batch(mut steps) => {
            steps.push(set);
            Edit::Batch(steps)
        }
        single => Edit::Batch(vec![single, set]),
    };
    Ok(Some((saved_at, edit)))
}

/// `seeds` plus every tier whose angle follows one of them, directly or through other
/// followers, as positions in `design` (the design after the edit).
///
/// These are the rows an edit of a seed moved, so the table, the stale marks and the
/// preview refresh them too.
#[must_use]
pub fn with_followers(design: &Design, seeds: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
    let mut all: BTreeSet<usize> = seeds.into_iter().collect();
    if design.tier_relations.is_empty() {
        return all;
    }
    let mut frontier: Vec<usize> = all.iter().copied().collect();
    while let Some(tier) = frontier.pop() {
        for dependant in design.relation_dependants(tier) {
            if all.insert(dependant) {
                frontier.push(dependant);
            }
        }
    }
    all
}

/// The message a failed tier form save shows and the form field it belongs under.
///
/// A refusal about tier angles (a loop, an angle out of range, a direct edit of a driven
/// tier) always names the Angle field. The remaining failures are classified by their
/// wording, as [`tier_form_error_field`] does.
#[must_use]
pub fn tier_save_error_text_and_field(error: &TierSaveError) -> (String, &'static str) {
    match error {
        TierSaveError::Session(error) => {
            let text = error.to_string();
            let field = match error {
                SessionEditError::Driven(_) | SessionEditError::Relation(_) => "angle",
                SessionEditError::Edit(_) => tier_form_error_field(&text),
            };
            (text, field)
        }
        TierSaveError::Plan(error) => {
            let text = error.to_string();
            let field = match error {
                MeetPlanError::Unnamed { .. } => "name",
                MeetPlanError::Binding { .. } => "constraint",
                _ => tier_form_error_field(&text),
            };
            (text, field)
        }
    }
}

#[cfg(test)]
mod tests;
