//! Saving the results on screen as a stored plan.
//!
//! What is saved comes from the snapshot the results were planned for (model, settings,
//! material), never from the form or the live-edited model. The write itself, including
//! the shapes of the used designs, runs on a worker thread.

use super::{
    LoadedFingerprints,
    atomic::{Carried, Claim, PlanRevision, Publication},
    axis::split_stone_choices,
    clock::current_unix_time,
    convert::CandidateSource,
    dto::{DesignShape, SavedDesignDto},
    format::{
        CarriedSections, LoadedPlan, RankedLayout, SerializeInput, design_shape,
        parse_and_validate_plan, serialize_assembled_plan,
    },
    positions::remap_stone_choices,
    reason,
    source::SourceBinding,
    stone_choices::{StoneChoices, row_of},
};
use crate::{
    gui::{
        messages::MessageKind,
        rough_plan::{
            run::{ResultsSource, RunState},
            session::Session,
        },
    },
    local_time::WallClock,
};
use pleochroma_cut_core::rough_plan::{
    PlanSettings, RoughLayout, RoughModel, orientation::PlanSettingsOverrides,
};
use pleochroma_editor::rough_planner::{
    replace_question::{Replacement, replace_question},
    saved_texts::{rows_to_save, save_refusal, saved_message},
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::StoneChoiceRow};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

mod window;
#[cfg(test)]
pub(super) use window::{SaveAsk, land_prepared, land_written};
pub(super) use window::{PendingSave, begin_save, confirm_overwrite, confirm_save};

/// Whose entry ids a saved plan carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LibraryId {
    /// This library's: results planned here, every id is one of its designs.
    Local,
    /// The library a loaded plan came from (none if the file named none): the ids of
    /// designs that were not found here are still that library's.
    Kept(Option<u32>),
}

/// Everything a save needs, copied off the session so the write can leave the UI thread.
pub(super) struct Snapshot {
    /// The model the layouts were planned for.
    model: RoughModel,
    source_frame: Option<pleochroma_cut_core::rough_plan::shape::hull::SourceFrame>,
    /// The settings the layouts were planned with.
    settings: PlanSettings,
    /// The plan's material.
    material_name: String,
    /// The plan's weighed carat, if one was entered.
    weighed_ct: Option<f64>,
    /// Where the plan's candidate designs came from.
    candidate_source: CandidateSource,
    /// The layouts to save with their rank (1-based) in the plan they came from.
    pub(super) layouts: Vec<(usize, RoughLayout)>,
    /// How many layouts were on screen, starred or not.
    all_rows: usize,
    /// The design titles of every entry id in `layouts`.
    titles: BTreeMap<i64, String>,
    /// The shapes the designs had when the layouts were planned (a loaded plan: what its
    /// file came with); they win over today's measurements.
    stored_shapes: BTreeMap<i64, DesignShape>,
    /// Whose ids the plan carries.
    library: LibraryId,
    /// The Crystal Axis settings the plan is saved with: its rule, the rules of its designs and
    /// the choices for its stones (by the result row on screen). The default for a plan that
    /// never used the axis.
    overrides: PlanSettingsOverrides,
    /// The rules the layouts were planned with (`run.shown.plan_overrides`), when the snapshot knows
    /// them: written beside `overrides` only when they differ from it, so a reopened plan
    /// still warns "Rules changed since planning".
    planned: Option<PlanSettingsOverrides>,
    /// The stored plan the layouts belong to.
    source: Option<SourceBinding>,
}

/// The shapes a save stores for the designs of `run`'s layouts, and whose entry ids they
/// are.
///
/// A loaded plan that is still the one on screen (`loaded` names its stored plan) keeps
/// the shapes its file came with and the library its file came from; every other result
/// keeps the shapes it was planned with (`run.shown.shapes`) in this library. Neither reads
/// today's measurements, so a design that was rescaled since planning is not re-measured
/// into the file.
pub(super) fn stored_shapes_and_library(
    run: &RunState,
    loaded: Option<&LoadedFingerprints>,
) -> (BTreeMap<i64, DesignShape>, LibraryId) {
    match (&run.shown.source, loaded) {
        (ResultsSource::Loaded { plan_id, .. }, Some(loaded)) if loaded.plan_id == *plan_id => {
            (loaded.shapes.clone(), LibraryId::Kept(loaded.library_id))
        }
        (ResultsSource::Detached, Some(loaded)) => {
            (loaded.shapes.clone(), LibraryId::Kept(loaded.library_id))
        }
        _ => (run.shown.shapes.clone(), LibraryId::Local),
    }
}

/// Copies what a save writes off the session.
pub(super) fn snapshot(session: &Session, selected_only: bool) -> Result<Snapshot, String> {
    let mut taken = snapshot_of(&session.run, session.saved.loaded.as_ref(), selected_only)?;
    // The cutter's settings are taken as they are now, so a rule edited after planning is kept;
    // the window keeps warning "Rules changed since planning" against `run.shown.plan_overrides`.
    taken.overrides = session.history.overrides.clone();
    taken.planned = Some(session.run.shown.plan_overrides.clone());
    taken.source.clone_from(&session.saved.source);
    Ok(taken)
}

/// [`snapshot`] from the parts of the session it reads: the results on screen and the
/// stored shapes of the loaded plan, if one is shown.
pub(super) fn snapshot_of(
    run: &RunState,
    loaded: Option<&LoadedFingerprints>,
    selected_only: bool,
) -> Result<Snapshot, String> {
    if let Some(refusal) = save_refusal(run.shown.layouts.len(), &run.keep, selected_only) {
        return Err(refusal.to_string());
    }
    let (Some(model), Some(settings)) = (&run.shown.plan_model, &run.shown.plan_settings) else {
        return Err("The layouts on screen carry no model to save.".to_string());
    };
    let layouts = rows_to_save(run.shown.layouts.len(), &run.keep, selected_only)
        .into_iter()
        .filter_map(|row| Some((row + 1, run.shown.layouts.get(row)?.clone())))
        .collect();
    let (stored_shapes, library) = stored_shapes_and_library(run, loaded);
    Ok(Snapshot {
        model: model.clone(),
        source_frame: run.shown.source_frame,
        settings: *settings,
        material_name: run.shown.material_name.clone(),
        weighed_ct: run.shown.weighed_ct,
        candidate_source: run.shown.candidate_source,
        layouts,
        all_rows: run.shown.layouts.len(),
        titles: run.shown.titles.clone(),
        stored_shapes,
        library,
        overrides: PlanSettingsOverrides::default(),
        planned: None,
        source: None,
    })
}

/// The designs a save stores: title and shape of every design the layouts use.
fn design_records(snapshot: &Snapshot, database: &Database) -> Result<Vec<SavedDesignDto>, String> {
    let ids: Vec<i64> = snapshot
        .layouts
        .iter()
        .flat_map(|(_, layout)| layout.stones.iter().map(|stone| stone.entry_id))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let extents = if snapshot.library == LibraryId::Local {
        database
            .solid_extents_for(&ids)
            .map_err(|e| format!("Could not read the design measurements: {e:#}"))?
    } else {
        BTreeMap::new()
    };
    Ok(ids
        .into_iter()
        .map(|entry_id| {
            let shape = snapshot
                .stored_shapes
                .get(&entry_id)
                .copied()
                .or_else(|| {
                    extents
                        .get(&entry_id)
                        .and_then(|row| row.extents)
                        .map(|found| design_shape(&found))
                })
                .unwrap_or_default();
            SavedDesignDto {
                entry_id,
                title: snapshot
                    .titles
                    .get(&entry_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Design {entry_id}")),
                fingerprint: shape.fingerprint,
                width_caliper: shape.width_caliper,
                extents_version: shape.extents_version,
            }
        })
        .collect())
}

/// A fully staged save and its exact, approved set of previous rows.
pub(super) struct PreparedSave {
    claim: Claim,
    pub(super) payload: String,
    pub(super) version: u32,
    /// The list description of the plan in `payload`.
    pub(super) summary: String,
    choices: Vec<StoneChoiceRow>,
    source_choices: StoneChoices,
    /// The rank each saved layout had on screen, in file order.
    ranks: Vec<usize>,
    /// How many stones each saved layout has.
    pub(super) stone_counts: Vec<usize>,
    /// How many layouts the save stores.
    saved: usize,
    /// How many layouts were on screen.
    all_rows: usize,
    pub(super) keep_color: bool,
    /// The id of the plan the layouts belonged to, when its row was found gone.
    pub(super) lost_source: Option<i64>,
    /// What the save leaves behind, told after the write.
    pub(super) note: Option<String>,
}

pub(super) struct CommittedSave {
    pub(super) revision: PlanRevision,
    pub(super) choices: StoneChoices,
    pub(super) vault: Arc<crate::gui::vault_write::VaultIdentity>,
    pub(super) lost_source: Option<i64>,
    pub(super) note: Option<String>,
}

#[cfg(test)]
impl CommittedSave {
    /// A write of plan `id` in the test library `vault`, as if `choices` had been stored.
    pub(super) fn for_test(
        vault: &super::tests_db::TestVault,
        id: i64,
        name: &str,
        created: i64,
        choices: StoneChoices,
    ) -> Self {
        let binding =
            SourceBinding::for_test(vault, id, name, super::fixtures::plain_block());
        let mut row = (*binding.row).clone();
        row.created = created;
        Self {
            revision: PlanRevision::for_test(row),
            choices,
            vault: binding.vault,
            lost_source: None,
            note: None,
        }
    }
}

impl PreparedSave {
    pub(super) fn commit(mut self, db: &Mutex<Database>) -> Result<CommittedSave, String> {
        let database = db.lock().unwrap_or_else(PoisonError::into_inner);
        let carry = self.keep_color.then_some(Carried {
            ranks: &self.ranks,
            stone_counts: &self.stone_counts,
        });
        let revision = self
            .claim
            .commit(
                &database,
                &Publication {
                    payload: &self.payload,
                    version: self.version,
                    summary: &self.summary,
                    choices: &self.choices,
                    carry,
                },
            )
            .map_err(|error| reason(&error))?;
        drop(database);
        Ok(CommittedSave {
            revision,
            choices: self.source_choices,
            vault: self.claim.identity(),
            lost_source: self.lost_source,
            note: self.note,
        })
    }

    /// The text of "Replace Saved Plan?"; `None` when the save replaces nothing.
    pub(super) fn replacement_message(&self) -> Option<String> {
        let replaced = self.claim.replaced()?;
        let from_source = self
            .claim
            .source()
            .is_some_and(|source| source.plan.id == replaced.plan.id);
        let left_out = if from_source {
            self.all_rows.saturating_sub(self.saved)
        } else {
            0
        };
        // The window's own choices came with the open of the source and are written back; the
        // Rough Color window's orientations stay only with its color.
        let loses_choices = (replaced.has_planner_choices() && !from_source)
            || (replaced.has_wizard_poses() && !(from_source && self.keep_color));
        Some(replace_question(&Replacement {
            name: &replaced.plan.name,
            date: &WallClock::at(replaced.plan.created).date_text(),
            namesakes: self.claim.namesakes(),
            saved: self.saved,
            left_out,
            loses_color: replaced.has_color_or_photos() && !(from_source && self.keep_color),
            loses_choices,
        }))
    }
}

/// A stone choice changed both in this window and in the stored plan.
struct ChoiceConflict;

/// Apply only the changes made in this planner to the latest corresponding wizard choices.
fn merge_choices(
    snapshot: &Snapshot,
    latest: &StoneChoices,
) -> Result<StoneChoices, ChoiceConflict> {
    let desired = &snapshot.overrides.stones;
    let none = StoneChoices::new();
    let baseline = snapshot
        .source
        .as_ref()
        .map_or(&none, |source| &source.choices);
    let mut merged = latest.clone();
    for key in baseline.keys().chain(desired.keys()).copied() {
        let (before, now, current) = (baseline.get(&key), desired.get(&key), latest.get(&key));
        if now == before {
            continue;
        }
        if current != before && current != now {
            return Err(ChoiceConflict);
        }
        if let Some(choice) = now {
            merged.insert(key, choice.clone());
        } else {
            merged.remove(&key);
        }
    }
    Ok(merged)
}

/// What a save reads from the library before it writes its text: the rows it would touch, the
/// stamp of the library whose ids the plan carries and the records of its designs.
struct Claimed {
    claim: Claim,
    library_id: Option<u32>,
    designs: Vec<SavedDesignDto>,
}

/// Reads [`Claimed`] and refuses a save whose stored plan is in another library.
fn claim_save(db: &Mutex<Database>, name: &str, snapshot: &Snapshot) -> Result<Claimed, String> {
    let claimed = {
        let database = db.lock().unwrap_or_else(PoisonError::into_inner);
        let source_id = snapshot.source.as_ref().map(|source| source.row.id);
        let claim = Claim::bind(&database, name, source_id).map_err(|error| reason(&error))?;
        if snapshot
            .source
            .as_ref()
            .is_some_and(|source| source.vault != claim.identity())
        {
            return Err(
                "The library changed since this plan was opened. Open the plan again before saving."
                    .into(),
            );
        }
        let library_id = match snapshot.library {
            LibraryId::Local => Some(
                database
                    .library_stamp()
                    .map_err(|error| reason(&error))?,
            ),
            LibraryId::Kept(id) => id,
        };
        let designs = design_records(snapshot, &database)?;
        drop(database);
        Claimed {
            claim,
            library_id,
            designs,
        }
    };
    Ok(claimed)
}

/// What a save takes over from the stored plan its layouts came from.
struct FromSource {
    choices: StoneChoices,
    keep_color: bool,
    note: Option<String>,
}

/// The refusal to overwrite a plan another window changed.
fn changed_elsewhere(name: &str) -> String {
    format!(
        "\"{name}\" was changed in another window. Save under another name to keep these layouts, or open it again."
    )
}

/// What a save under another name says about the color it left behind.
fn color_not_copied(source: &str) -> String {
    format!("The rough color was not copied, because \"{source}\" was changed in another window.")
}

/// `written` is the plan the save is about to store, `name` its name. A source that another
/// window changed is refused when it would be overwritten, and released otherwise.
///
/// Parses texts of up to 16 MB, so it runs with the library unlocked.
fn take_from_source(
    claim: &mut Claim,
    snapshot: &Snapshot,
    written: &LoadedPlan,
    name: &str,
) -> Result<FromSource, String> {
    let Some(stored) = claim.source() else {
        return Ok(FromSource {
            choices: snapshot.overrides.stones.clone(),
            keep_color: false,
            note: None,
        });
    };
    let stored_name = stored.plan.name.clone();
    let changed = snapshot
        .source
        .as_ref()
        .is_some_and(|binding| !binding.row.is_same_plan(&stored.plan));
    if !changed {
        let source = parse_and_validate_plan(&stored.plan.payload)?;
        let model = snapshot
            .source
            .as_ref()
            .map_or(&source.model, |binding| &binding.model);
        let keep_color = model == &snapshot.model
            && source.source_frame == written.source_frame
            && source.material_name == snapshot.material_name;
        let mut latest = source.overrides.stones;
        latest.extend(
            claim
                .source_choices
                .iter()
                .map(|(&key, choice)| (key, choice.clone())),
        );
        if let Ok(choices) = merge_choices(snapshot, &latest) {
            return Ok(FromSource {
                choices,
                keep_color,
                note: None,
            });
        }
    }
    if stored_name == name {
        return Err(changed_elsewhere(name));
    }
    let note = claim
        .release_source()
        .filter(PlanRevision::has_color_or_photos)
        .map(|_| color_not_copied(&stored_name));
    Ok(FromSource {
        choices: snapshot.overrides.stones.clone(),
        keep_color: false,
        note,
    })
}

/// The confirmation of a save, a warning when something of the source was left behind.
fn saved_text(count: usize, name: &str, note: Option<&str>) -> (String, MessageKind) {
    let saved = saved_message(count, name);
    match note {
        Some(note) => (format!("{saved} {note}"), MessageKind::Warning),
        None => (saved, MessageKind::Success),
    }
}

/// Collect, map and validate the full payload before asking to replace anything.
pub(super) fn prepare_save(
    db: &Mutex<Database>,
    name: &str,
    snapshot: &Snapshot,
) -> Result<PreparedSave, String> {
    let Claimed {
        mut claim,
        library_id,
        designs,
    } = claim_save(db, name, snapshot)?;
    let lost_source = snapshot
        .source
        .as_ref()
        .filter(|_| claim.source().is_none())
        .map(|source| source.row.id);
    let ranked: Vec<RankedLayout<'_>> = snapshot
        .layouts
        .iter()
        .map(|(rank, layout)| RankedLayout {
            rank: *rank,
            layout,
        })
        .collect();
    let written = serialize_assembled_plan(
        &SerializeInput {
            name,
            created_at: current_unix_time(),
            library_id,
            model: &snapshot.model,
            material_name: &snapshot.material_name,
            weighed_ct: snapshot.weighed_ct,
            settings: &snapshot.settings,
            candidate_source: snapshot.candidate_source,
            designs: &designs,
            layouts: &ranked,
        },
        &snapshot.overrides,
        snapshot.planned.as_ref(),
        snapshot.source_frame.map(super::hull_base::frame_dto),
        // The library keeps the color and the pose choices beside the payload.
        &CarriedSections::default(),
    )?;
    let parsed = written.plan;
    let FromSource {
        choices: taken,
        keep_color,
        note,
    } = take_from_source(&mut claim, snapshot, &parsed, name)?;
    let ranks: Vec<usize> = ranked.iter().map(|ranked| ranked.rank).collect();
    let stone_counts = snapshot
        .layouts
        .iter()
        .map(|(_, layout)| layout.stones.len())
        .collect();
    let source_choices = remap_stone_choices(&taken, &ranks);
    let (poses, rich) = split_stone_choices(&source_choices);
    super::sections::check_poses(&poses, &parsed.layouts)?;
    super::axis::check_stone_choices(&poses, &rich, &parsed.layouts)?;
    let choices = source_choices
        .iter()
        .map(|(&(layout, stone), choice)| row_of(layout, stone, choice))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PreparedSave {
        claim,
        payload: written.text,
        version: parsed.version,
        summary: parsed.summary(),
        choices,
        source_choices,
        ranks,
        stone_counts,
        saved: snapshot.layouts.len(),
        all_rows: snapshot.all_rows,
        keep_color,
        lost_source,
        note,
    })
}

#[cfg(test)]
pub(super) fn write_plan(
    db: &Mutex<Database>,
    name: &str,
    snapshot: &Snapshot,
) -> Result<i64, String> {
    let prepared = prepare_save(db, name, snapshot)?;
    if prepared.replacement_message().is_some() {
        return Err("The test save must use a vacant name".into());
    }
    prepared.commit(db).map(|saved| saved.revision.plan.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_turns_the_success_message_into_a_warning() {
        const NOTE: &str =
            "The rough color was not copied, because \"A\" was changed in another window.";
        assert_eq!(
            saved_text(3, "B", None),
            (saved_message(3, "B"), MessageKind::Success)
        );
        assert_eq!(
            saved_text(3, "B", Some(NOTE)),
            (
                format!("{} {NOTE}", saved_message(3, "B")),
                MessageKind::Warning
            )
        );
    }
}
