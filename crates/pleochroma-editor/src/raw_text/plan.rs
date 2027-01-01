//! Applying an edited text to the design: the merge that keeps what the text left alone, the
//! summary of what changes and what is lost, and the plan the session applies in one step.

use super::{
    TextProblem,
    pairing::{check_edited, pair_tiers},
    parse_text, same, same_all, tier_label,
};
use crate::{
    loading::naming::name_tokens,
    session::{EditChange, EditorSession, SessionEditError, TierIndexMap, can_seed_flat_ids},
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, EditError, ScheduleMeta, ScheduleState, TierFrosting, TierId,
    TierSurface, built_in_refractive_index, design::CONCAVE_FOOTNOTE_MARKER,
};
use pleochroma_formats::{
    asc::{AscSchedule, AscTier, MeetInstruction},
    native::same_wheel_position,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

mod base;
mod findings;

use base::Source;
pub use base::TextBase;
use findings::{Change, Findings, TierDiff};

/// One tier of the new schedule.
struct MergedTier {
    /// The tier.
    tier: ConstraintTier,
    /// Its id: the old tier's, or a fresh one for a tier the text adds.
    id: TierId,
    /// The position in the design's current list; `None` for a tier the text adds.
    old: Option<usize>,
    /// Whether the text changed the tier's depth (so a depth target no longer applies).
    depth_changed: bool,
}

/// What a tier line's instruction text says about the meet rule it could be adopted as,
/// the way `.asc` import records it: `None` for a stated scale reference (nothing to
/// adopt), a meet constraint for anything else.
fn imported_meet_of(tier: &AscTier) -> Option<MeetConstraint> {
    match tier.meet_instruction() {
        Some(MeetInstruction::Meet(names)) => Some(MeetConstraint::MeetNamed(names)),
        Some(MeetInstruction::ScaleReference | MeetInstruction::LevelGirdle) => None,
        _ => Some(MeetConstraint::MeetExisting),
    }
}

/// A tier the text adds, built the way `.asc` import builds one: its depth is pinned to
/// the mast in the text.
fn new_tier(edited: &AscTier) -> ConstraintTier {
    ConstraintTier {
        angle_deg: edited.angle_deg,
        name: edited.name().to_owned(),
        indices: edited.indices.clone(),
        constraint: MeetConstraint::ScaleReference(edited.mast),
        imported_meet: imported_meet_of(edited),
        original_notes: Some(edited.notes.clone()),
        detached: Vec::new(),
    }
}

/// `old` with the fields the text changed (compared with `base`, the text the design
/// produced) taken from `edited`. A field the text left alone keeps the design's own value.
///
/// A changed depth pins the tier to the mast in the text. A changed instruction does
/// the same unless a target still sets the depth.
fn merge_one(
    old: &ConstraintTier,
    base: &AscTier,
    edited: &AscTier,
    driven: bool,
    targeted: bool,
) -> (ConstraintTier, TierDiff) {
    let mut tier = old.clone();
    let mut diff = TierDiff::default();
    if !same(base.angle_deg, edited.angle_deg) {
        if driven {
            diff.mark(Change::AngleIgnored);
        } else {
            tier.angle_deg = edited.angle_deg;
            diff.mark(Change::Angle);
        }
    }
    if base.name() != edited.name() {
        edited.name().clone_into(&mut tier.name);
        diff.mark(Change::Name);
    }
    if !same_all(&base.indices, &edited.indices) {
        tier.indices.clone_from(&edited.indices);
        let before = tier.detached.len();
        tier.detached
            .retain(|mark| edited.indices.iter().any(|index| same(*index, *mark)));
        diff.detached_dropped = before - tier.detached.len();
        diff.mark(Change::Indices);
    }
    diff.mark_if(Change::Depth, !same(base.mast, edited.mast));
    diff.mark_if(Change::Notes, base.notes != edited.notes);
    if diff.has(Change::Depth) || diff.has(Change::Notes) {
        if targeted && !diff.has(Change::Depth) {
            // The exported mast is a solved value. Restore the target's placeholder
            // even if an earlier instruction edit stored the solved mast here.
            tier.constraint = MeetConstraint::ScaleReference(0.0);
        } else {
            diff.mark_if(
                Change::MeetReplaced,
                !matches!(old.constraint, MeetConstraint::ScaleReference(_)),
            );
            tier.constraint = MeetConstraint::ScaleReference(edited.mast);
        }
        tier.imported_meet = imported_meet_of(edited);
        tier.original_notes = Some(edited.notes.clone());
    }
    (tier, diff)
}

/// Whether the material, rather than the `I` line, decides the design's refractive index.
fn material_decides_index(design: &Design, custom: &[GemMaterial]) -> bool {
    design.material.refractive_index_override.is_some()
        || design.material.name.as_deref().is_some_and(|name| {
            custom.iter().any(|gem| gem.name.eq_ignore_ascii_case(name))
                || built_in_refractive_index(name).is_some()
        })
}

/// Generated concave records and user notes, each in their original order. As in
/// `Design::append_concave_footnotes`, only a separate final field marks a record.
/// Without concave tiers even marked lines are ordinary notes from an earlier export.
fn split_footnotes(schedule: &AscSchedule, has_concave_tiers: bool) -> (Vec<&str>, Vec<&str>) {
    schedule
        .footnotes
        .iter()
        .map(String::as_str)
        .partition(|line| {
            has_concave_tiers
                && line
                    .strip_suffix(CONCAVE_FOOTNOTE_MARKER)
                    .is_some_and(|rest| rest.ends_with("  "))
        })
}

/// `design`'s metadata with the header lines the text changed. A field the text left alone
/// keeps the design's own value.
fn merge_meta(
    design: &Design,
    base: &AscSchedule,
    edited: &AscSchedule,
    custom: &[GemMaterial],
    findings: &mut Findings,
) -> ScheduleMeta {
    let mut meta = design.meta.clone();
    if edited.gemcad_version != base.gemcad_version {
        meta.gemcad_version.clone_from(&edited.gemcad_version);
        findings
            .meta_changed
            .push("The GemCad version line changes.".to_owned());
    }
    if edited.gear_teeth != base.gear_teeth {
        meta.gear_teeth = edited.gear_teeth;
        findings.meta_changed.push(format!(
            "The gear changes from {} to {} teeth.",
            base.gear_teeth, edited.gear_teeth
        ));
        findings.meta_lost.push(
            "The index numbers are used as written. They are not rescaled to the new gear."
                .to_owned(),
        );
    }
    if !same(edited.gear_index_offset, base.gear_index_offset) {
        meta.gear_index_offset = edited.gear_index_offset;
        findings.meta_changed.push(format!(
            "The index offset changes from {} to {} teeth.",
            base.gear_index_offset, edited.gear_index_offset
        ));
    }
    if edited.symmetry_order != base.symmetry_order {
        meta.symmetry_order = edited.symmetry_order;
        findings.meta_changed.push(format!(
            "The symmetry order changes from {} to {}.",
            base.symmetry_order, edited.symmetry_order
        ));
    }
    if edited.mirror != base.mirror {
        meta.mirror = edited.mirror;
        let now = if edited.mirror { "on" } else { "off" };
        findings
            .meta_changed
            .push(format!("Mirror symmetry is now {now}."));
    }
    if !same(edited.refractive_index, base.refractive_index) {
        meta.refractive_index = edited.refractive_index;
        findings.meta_changed.push(format!(
            "The refractive index changes from {} to {}.",
            base.refractive_index, edited.refractive_index
        ));
        if material_decides_index(design, custom) {
            findings.meta_lost.push(
                "The material sets the refractive index, so the I line only changes the stored \
                 fallback value."
                    .to_owned(),
            );
        }
    }
    if edited.headers != base.headers {
        meta.headers.clone_from(&edited.headers);
        findings
            .meta_changed
            .push("The header lines change.".to_owned());
    }
    let has_concave_tiers = !design.concave_tiers.is_empty();
    let (base_records, before) = split_footnotes(base, has_concave_tiers);
    let (edited_records, after) = split_footnotes(edited, has_concave_tiers);
    if base_records != edited_records {
        findings.meta_lost.push(
            "Changes to generated concave tier footnotes are ignored. The concave tiers stay \
             unchanged."
                .to_owned(),
        );
    }
    if before != after {
        meta.footnotes = after.into_iter().map(str::to_owned).collect();
        findings
            .meta_changed
            .push("The footnote lines change.".to_owned());
    }
    meta
}

/// The ids of the design's tiers whose relation survives the edited text: a relation of a
/// kept tier dies only when the text removes a tier it reads. A read the design no longer
/// holds does not count.
fn surviving_relations(design: &Design, pairs: &[Option<usize>]) -> BTreeSet<TierId> {
    let kept: BTreeSet<TierId> = pairs
        .iter()
        .flatten()
        .map(|&index| design.tier_ids[index])
        .collect();
    let held: BTreeSet<TierId> = design.tier_ids.iter().copied().collect();
    design
        .tier_relations
        .iter()
        .filter(|(id, relation)| {
            kept.contains(*id)
                && relation
                    .references()
                    .iter()
                    .all(|read| !held.contains(read) || kept.contains(read))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// The problem when the design's tier numbering has no room for another tier.
fn tier_ids_used_up() -> TextProblem {
    TextProblem::general("The design's tier numbering is used up, so the text cannot add a tier.")
}

/// The new tier list and the next free tier id: the design's own tier for every line the
/// text continues (with the fields the text changed), and a new tier with the next free id
/// for every line it adds. A tier whose relation survives in `surviving` keeps its
/// relation-driven angle, so an angle typed for it in the text is ignored. Records what
/// changed in `findings`.
///
/// # Errors
///
/// A [`TextProblem`] when the design's tier numbering is used up before every added tier
/// has an id.
fn merge_tiers(
    design: &Design,
    base: &AscSchedule,
    edited: &AscSchedule,
    pairs: &[Option<usize>],
    surviving: &BTreeSet<TierId>,
    findings: &mut Findings,
) -> Result<(Vec<MergedTier>, u64), TextProblem> {
    let mut next_id = design.next_tier_id;
    let mut merged: Vec<MergedTier> = Vec::with_capacity(edited.tiers.len());
    for (edited_tier, pair) in edited.tiers.iter().zip(pairs) {
        let position = merged.len();
        if let Some(old_index) = *pair {
            let old = &design.tiers[old_index];
            let driven = surviving.contains(&design.tier_ids[old_index]);
            let targeted = design.tier_target(old_index).is_some();
            let (tier, diff) =
                merge_one(old, &base.tiers[old_index], edited_tier, driven, targeted);
            findings.record(old, &tier, old_index, position, diff);
            merged.push(MergedTier {
                tier,
                id: design.tier_ids[old_index],
                old: Some(old_index),
                depth_changed: diff.has(Change::Depth),
            });
        } else {
            let tier = new_tier(edited_tier);
            findings.added.push(tier_label(&tier, position));
            merged.push(MergedTier {
                tier,
                id: TierId(next_id),
                old: None,
                depth_changed: false,
            });
            next_id = next_id.checked_add(1).ok_or_else(tier_ids_used_up)?;
        }
    }
    findings.note_removed(design, pairs);
    findings.reordered = !pairs.iter().flatten().is_sorted();
    Ok((merged, next_id))
}

/// Every lower-case name (a folded `a/b` name counts as two) the tiers answer to.
fn name_set<'a>(tiers: impl Iterator<Item = &'a ConstraintTier>) -> BTreeSet<String> {
    tiers
        .flat_map(|tier| name_tokens(&tier.name))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The meet rules in the new list that name a tier the design had and the new list does
/// not, as "tier (needs name)".
fn broken_meets(design: &Design, merged: &[MergedTier]) -> Vec<String> {
    let before = name_set(design.tiers.iter());
    let after = name_set(merged.iter().map(|entry| &entry.tier));
    let mut broken = Vec::new();
    for (position, entry) in merged.iter().enumerate() {
        let MeetConstraint::MeetNamed(wanted) = &entry.tier.constraint else {
            continue;
        };
        for name in wanted {
            let key = name.to_ascii_lowercase();
            if before.contains(&key) && !after.contains(&key) {
                broken.push(format!(
                    "{} (needs {name})",
                    tier_label(&entry.tier, position)
                ));
            }
        }
    }
    broken
}

/// Carry only marks that were on a facet and still name one. Resolve a mark on the old
/// wheel first. For example, a mark at 96 on index 0 must follow 0 when a larger wheel
/// makes 96 a separate tooth. The text keeps tooth numbers as written, without rescaling.
fn carry_finishes(
    design: &Design,
    old: usize,
    entry: &MergedTier,
    state: &mut ScheduleState,
) -> (usize, usize) {
    let before = &design.tiers[old].indices;
    let after = &entry.tier.indices;
    let old_gear = f64::from(design.meta.gear_teeth_abs().max(1));
    let gear = f64::from(state.meta.gear_teeth_abs().max(1));
    let changed = old_gear != gear || !same_all(before, after);
    let surviving = |mark: f64| {
        let tooth = before
            .iter()
            .copied()
            .find(|&at| same_wheel_position(mark, at, old_gear))?;
        // Never wrap a removed tooth onto an unrelated facet of a smaller wheel.
        if old_gear != gear && !(0.0..=gear).contains(&tooth) {
            return None;
        }
        let position = if old_gear == gear { mark } else { tooth };
        after
            .iter()
            .any(|&at| same_wheel_position(position, at, gear))
            .then_some(position)
    };

    let mut frosting_lost = 0;
    if let Some(frosting) = design.tier_frosting(old) {
        if let TierFrosting::Facets(marks) = frosting
            && changed
        {
            let kept = TierFrosting::of_facets(marks.iter().copied().filter_map(surviving));
            frosting_lost = marks.len();
            if let Some(TierFrosting::Facets(positions)) = kept {
                frosting_lost -= positions.len();
                state
                    .tier_frosting
                    .insert(entry.id, TierFrosting::Facets(positions));
            }
        } else {
            state.tier_frosting.insert(entry.id, frosting.clone());
        }
    }

    let mut surfaces_lost = 0;
    if let Some(surface) = design.tier_surface(old) {
        if !changed || surface.facets.is_empty() {
            state.tier_surfaces.insert(entry.id, surface.clone());
        } else {
            let kept = TierSurface {
                finish: surface.finish,
                facets: surface
                    .facets
                    .iter()
                    .filter_map(|&(at, finish)| surviving(at).map(|p| (p, finish)))
                    .collect(),
            };
            surfaces_lost = surface.facets.len();
            if let Some(kept) = kept.normalised_on_gear(gear) {
                surfaces_lost -= kept.facets.len();
                state.tier_surfaces.insert(entry.id, kept);
            }
        }
    }
    (frosting_lost, surfaces_lost)
}

/// The state `Edit::ReplaceSchedule` takes: `meta` and the merged tiers, the next free
/// tier id `next_tier_id` that [`merge_tiers`] returned, the notes and cheater offsets
/// that follow their tiers to their new positions, the targets that survive, and the
/// relations in `surviving`. Records what is dropped in `findings`.
fn assemble(
    design: &Design,
    meta: ScheduleMeta,
    merged: &[MergedTier],
    next_tier_id: u64,
    surviving: &BTreeSet<TierId>,
    findings: &mut Findings,
) -> ScheduleState {
    let new_ids: BTreeSet<TierId> = merged.iter().map(|entry| entry.id).collect();
    let mut state = ScheduleState {
        meta,
        tiers: merged.iter().map(|entry| entry.tier.clone()).collect(),
        tier_ids: merged.iter().map(|entry| entry.id).collect(),
        next_tier_id,
        cheater_offsets_deg: BTreeMap::new(),
        tier_notes: BTreeMap::new(),
        tier_targets: BTreeMap::new(),
        tier_relations: BTreeMap::new(),
        tier_frosting: BTreeMap::new(),
        tier_surfaces: BTreeMap::new(),
        // A picked corner is not in the text either: it follows its tier by id, and reads as
        // dormant when the tier's G text no longer names the picked tiers.
        tier_meet_picks: design
            .tier_meet_picks
            .iter()
            .filter(|(id, _)| new_ids.contains(id))
            .map(|(id, pick)| (*id, *pick))
            .collect(),
    };
    let label_of = |id: TierId| {
        merged
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.id == id)
            .map_or_else(String::new, |(position, entry)| {
                tier_label(&entry.tier, position)
            })
    };
    for (position, entry) in merged.iter().enumerate() {
        let Some(old) = entry.old else {
            continue;
        };
        let (frosting, surfaces) = carry_finishes(design, old, entry, &mut state);
        findings.note_finish_losses(&entry.tier, position, frosting, surfaces);
        if let Some(offset) = design.cheater_offsets_deg.get(&old) {
            state.cheater_offsets_deg.insert(position, *offset);
        }
        if let Some(note) = design.tier_notes.get(&old) {
            state.tier_notes.insert(position, note.clone());
        }
    }
    let depth_set: BTreeSet<TierId> = merged
        .iter()
        .filter(|entry| entry.depth_changed)
        .map(|entry| entry.id)
        .collect();
    for (id, target) in &design.tier_targets {
        if !new_ids.contains(id) {
            continue;
        }
        if depth_set.contains(id) {
            findings.dropped_targets.push(label_of(*id));
        } else {
            state.tier_targets.insert(*id, *target);
        }
    }
    for (id, relation) in &design.tier_relations {
        if !new_ids.contains(id) {
            continue;
        }
        if surviving.contains(id) {
            state.tier_relations.insert(*id, relation.clone());
        } else {
            findings.dropped_relations.push(label_of(*id));
        }
    }
    state
}

// --- the plan ----------------------------------------------------------------------------

/// What applying an edited text changes and what it loses, as sentences for the summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    /// What changes.
    pub changed: Vec<String>,
    /// What is lost, dropped or ignored.
    pub lost: Vec<String>,
}

/// An edited text ready to apply: the state for `Edit::ReplaceSchedule`, the design
/// it was planned against, and the summary of what it does.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyPlan {
    /// The whole new schedule.
    pub state: ScheduleState,
    /// What changes and what is lost.
    pub report: ApplyReport,
    /// The original design, including the identities of the tiers paired by position.
    base: Arc<Source>,
    /// Whether the state is the design's own state (nothing to apply).
    noop: bool,
    /// Parser notes that part of the edited text was ignored (lines the reader skipped).
    ignored: Vec<String>,
}

impl ApplyPlan {
    /// Whether the text changes nothing in the design, so there is nothing to apply (and no
    /// undo step to make). The report can still list lines the reader ignored.
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.noop
    }

    /// The parser notes that say part of the edited text was ignored; the live check shows the
    /// first as a problem with its line.
    #[must_use]
    pub fn ignored_warnings(&self) -> &[String] {
        &self.ignored
    }
}

/// Fill missing flat ids only after checking the shared counter and both lists.
/// `ReplaceSchedule` cannot supply missing concave ids. New rows in the text
/// draw from the remaining capacity in [`merge_tiers`].
fn synced(design: &Design) -> Result<Cow<'_, Design>, TextProblem> {
    if !can_seed_flat_ids(design, false) {
        return Err(TextProblem::general(
            "The design's tier numbering is inconsistent or used up. Cannot assign tier \
             identities safely.",
        ));
    }
    if design.tier_ids.len() == design.tiers.len() {
        return Ok(Cow::Borrowed(design));
    }
    let mut copy = design.clone();
    copy.ensure_tier_ids();
    Ok(Cow::Owned(copy))
}

/// The problem shown when the text the plan starts from no longer belongs to the design.
fn stale_problem() -> TextProblem {
    TextProblem::general(
        "This text no longer matches the open design. Use Revert to write it again.",
    )
}

/// Compares `edited_text` with `base_text`, the text [`generate_text`](super::generate_text)
/// wrote for `design`, and builds the plan that turns the design into what the edited text
/// says.
///
/// A line that was not touched keeps everything the design holds behind it. A tier the
/// text changes keeps its id, note, cheater offset, target and relation unless the change
/// contradicts them (see [`ApplyReport::lost`]); a tier the text removes takes them with
/// it. The angle typed for a tier is ignored only while its relation survives the text; a
/// relation dies when the text removes a tier it reads. `custom` is the custom material
/// catalogue the text was generated with. [`apply_plan`] checks the design again at commit.
///
/// This string-only entry point solves the design to check every field the text carries.
/// For live checks, keep a [`TextBase`] from generation instead. It also detects changes
/// invisible in the text, such as a replacement tier with an identical line and a new id.
///
/// # Errors
///
/// A [`TextProblem`] when the edited text cannot be read, has an angle outside -90 to 90
/// degrees, an index off the gear or a name a concave tier already has, when the design's
/// tier numbering is inconsistent or lacks room for existing or added tiers, or when
/// `base_text` no longer belongs to `design`.
pub fn plan_apply(
    design: &Design,
    base_text: &str,
    edited_text: &str,
    custom: &[GemMaterial],
) -> Result<ApplyPlan, TextProblem> {
    TextBase::from_text(design, base_text, custom)?.plan_apply(design, edited_text, custom)
}

/// Pair only after verifying that the base still describes these exact tier positions.
fn plan_for(
    source: Arc<Source>,
    base: &crate::raw_text::ParsedText,
    edited_text: &str,
    custom: &[GemMaterial],
) -> Result<ApplyPlan, TextProblem> {
    let design = &source.0;
    let edited = parse_text(edited_text)?;
    let pairs = pair_tiers(&base.schedule.tiers, &edited.schedule.tiers);
    check_edited(design, base, &edited, &pairs)?;

    let surviving = surviving_relations(design, &pairs);
    let mut findings = Findings::default();
    let meta = merge_meta(
        design,
        &base.schedule,
        &edited.schedule,
        custom,
        &mut findings,
    );
    let (merged, next_tier_id) = merge_tiers(
        design,
        &base.schedule,
        &edited.schedule,
        &pairs,
        &surviving,
        &mut findings,
    )?;
    let state = assemble(
        design,
        meta,
        &merged,
        next_tier_id,
        &surviving,
        &mut findings,
    );
    findings.broken_meets = broken_meets(design, &merged);
    findings.parse_notes.clone_from(&edited.schedule.warnings);
    let ignored: Vec<String> = edited
        .schedule
        .warnings
        .iter()
        .filter(|warning| warning.contains("ignored"))
        .cloned()
        .collect();
    let noop = state == ScheduleState::of(design);
    Ok(ApplyPlan {
        state,
        report: findings.into_report(),
        base: source,
        noop,
        ignored,
    })
}

/// Why [`apply_plan`] did not change the session.
#[derive(Debug, Clone, PartialEq)]
pub enum ApplyError {
    /// The session's design changed since the plan was made: applying the plan would
    /// overwrite that change.
    DesignMoved,
    /// The session refused the edit; its sentence says why.
    Refused(SessionEditError),
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DesignMoved => f.write_str(
                "The design changed since this text was written. Use Revert to write it again.",
            ),
            Self::Refused(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for ApplyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::DesignMoved => None,
            Self::Refused(error) => Some(error),
        }
    }
}

impl From<SessionEditError> for ApplyError {
    fn from(error: SessionEditError) -> Self {
        Self::Refused(error)
    }
}

/// Applies `plan` to the session, as one undoable edit; `Ok(None)` when the plan changes
/// nothing.
///
/// # Errors
///
/// [`ApplyError::DesignMoved`] when the session's design changed since the plan was made,
/// so the plan would overwrite that change. [`ApplyError::Refused`] when tier ids cannot
/// be assigned safely or the session refuses the edit.
pub fn apply_plan(
    session: &mut EditorSession,
    plan: ApplyPlan,
) -> Result<Option<EditChange>, ApplyError> {
    Ok(apply_plan_mapped(session, plan)?.map(|(change, _)| change))
}

/// [`apply_plan`], also returning where each tier row went, for a caller that keeps a
/// selected row of its own. See [`TierIndexMap::map_table_row`].
///
/// # Errors
///
/// As [`apply_plan`].
pub fn apply_plan_mapped(
    session: &mut EditorSession,
    plan: ApplyPlan,
) -> Result<Option<(EditChange, TierIndexMap)>, ApplyError> {
    let current = synced(&session.design).map_err(|problem| {
        SessionEditError::Edit(
            EditError::whole_design(session.design.tiers.len()).with_detail(problem.message),
        )
    })?;
    if !plan.base.matches(&current) {
        return Err(ApplyError::DesignMoved);
    }
    if plan.noop {
        return Ok(None);
    }
    Ok(session
        .try_apply_mapped(Edit::ReplaceSchedule(Box::new(plan.state)), None)
        .map(Some)?)
}
