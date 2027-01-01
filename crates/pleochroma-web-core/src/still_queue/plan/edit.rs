//! The row menu's changes: Edit..., Update from View and Copy to Materials.

use pleochroma_render_jobs::{
    edit::{Decision, Requeue, decide, edit_rule, label_after_edit},
    names::with_material_suffix,
};

use super::{
    Refusal, Situation,
    add::{
        automatic_label, check_scene, describe, new_row, put_scene, unique_file_name, unique_label,
    },
    change_row, set_state,
};
use crate::{
    display::typed_export_file_name,
    scene::MaterialSpec,
    still_queue::{
        commit::Draft,
        queue::StillQueue,
        record::{StillMeta, StillScene},
    },
};

/// One copy of a job in another material, resolved by the app.
#[derive(Debug, Clone)]
pub struct MaterialCopy {
    /// The material's name.
    pub material: String,
    /// The download's file name, before it is made unique.
    pub file_name: String,
    /// The job's scene with that material.
    pub scene: StillScene,
}

/// What Edit... wants the job to be. `None`, or the value the job has, changes nothing.
#[derive(Debug, Clone, Default)]
pub struct StillValues {
    /// Picture width.
    pub width: Option<u32>,
    /// Picture height.
    pub height: Option<u32>,
    /// Samples per pixel of a Path-Traced job.
    pub samples: Option<u32>,
    /// Anti-aliasing taps of a Ray-Traced job, whose samples follow them.
    pub ray_taps: Option<u8>,
    /// The export color space index.
    pub color_space: Option<i32>,
    /// Denoise of a Path-Traced job.
    pub denoise: Option<bool>,
    /// The material, already resolved for the job's scene.
    pub material: Option<Box<MaterialSpec>>,
    /// The download's file name as typed.
    pub file_name: Option<String>,
}

impl StillValues {
    /// `current` with these values. The samples of a Ray-Traced job follow its taps, and it
    /// is never denoised.
    #[must_use]
    pub fn applied_to(&self, current: &StillScene) -> StillScene {
        let mut scene = current.clone();
        if let Some(width) = self.width {
            scene.spec.width = width;
        }
        if let Some(height) = self.height {
            scene.spec.height = height;
        }
        if scene.engine.is_ray() {
            if let Some(taps) = self
                .ray_taps
                .filter(|&taps| taps != scene.engine.ray.aa_taps)
            {
                scene.engine.ray.aa_taps = taps;
                scene.samples = scene.engine.target_samples(scene.samples);
            }
        } else {
            scene.samples = self.samples.unwrap_or(scene.samples);
            scene.denoise = self.denoise.unwrap_or(scene.denoise);
        }
        scene.color_space = self.color_space.unwrap_or(scene.color_space);
        if let Some(material) = &self.material {
            if let Some(optical) = scene.optical.as_mut() {
                optical.material_name.clone_from(&material.name);
            }
            scene.spec.material = material.as_ref().clone();
        }
        scene
    }
}

/// A change made through the row menu. `current` is the job's stored scene, as the app read it
/// at the command's scene revision.
#[derive(Debug, Clone)]
pub enum EditChange {
    /// Edit....
    Values {
        /// The job's scene.
        current: Box<StillScene>,
        /// What the job shall be.
        values: Box<StillValues>,
        /// Whether "Render this job again?" was answered with yes.
        confirmed: bool,
    },
    /// Update from View.
    FromView {
        /// The job's scene.
        current: Box<StillScene>,
        /// The scene captured from the view, with the job's size.
        scene: Box<StillScene>,
        /// The bytes of the HDR map the new scene names, when the store may not hold it.
        map: Option<Vec<u8>>,
        /// Whether "Render this job again?" was answered with yes.
        confirmed: bool,
    },
    /// Copy to Materials: new waiting jobs after the job, which stays as it is.
    Copies {
        /// The copies, in order.
        copies: Vec<MaterialCopy>,
        /// The material names whose " · name" suffix a label may already end in.
        known: Vec<String>,
    },
}

/// What an edit puts in place of a job's scene and name.
struct Replacement<'a> {
    scene: &'a StillScene,
    /// The bytes of the HDR map the scene names, when the store may not hold it.
    map: Option<&'a [u8]>,
    /// The new file name; `None` keeps it.
    file_name: Option<String>,
}

/// Whether `label` is `automatic`, or the " (2)" variant the list made of it.
fn is_automatic(label: &str, automatic: &str) -> bool {
    label.strip_prefix(automatic).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix(" (")
                .and_then(|rest| rest.strip_suffix(')'))
                .is_some_and(|number| number.parse::<u32>().is_ok())
    })
}

/// The label of `row` once its scene `before` becomes `after`: an automatic label follows the
/// scene, a typed one stays.
fn label_for(
    row: &StillMeta,
    before: &StillScene,
    after: &StillScene,
    rows: &[StillMeta],
) -> String {
    let old = automatic_label(&before.design_title, row.width, row.height);
    let new = automatic_label(&after.design_title, after.spec.width, after.spec.height);
    let base = if is_automatic(&row.label, &old) {
        old.as_str()
    } else {
        row.label.as_str()
    };
    let wanted = label_after_edit(base, &old, &new);
    if old == new || wanted == row.label {
        row.label.clone()
    } else {
        unique_label(&wanted, rows, Some(row.id))
    }
}

impl StillQueue {
    pub(super) fn edit(
        &self,
        id: i64,
        scene_revision: u32,
        change: EditChange,
        situation: Situation,
    ) -> Result<Draft, Refusal> {
        let row = self.known(id)?;
        if row.scene_revision != scene_revision {
            return Err(Refusal::SceneChanged);
        }
        match change {
            EditChange::Values {
                current,
                values,
                confirmed,
            } => {
                let scene = values.applied_to(&current);
                let file_name = self.new_file_name(row, values.file_name.as_deref())?;
                let wanted = Replacement {
                    scene: &scene,
                    map: None,
                    file_name,
                };
                self.replace_scene(row, &current, wanted, confirmed)
            }
            EditChange::FromView {
                current,
                scene,
                map,
                confirmed,
            } => {
                let wanted = Replacement {
                    scene: &scene,
                    map: map.as_deref(),
                    file_name: None,
                };
                self.replace_scene(row, &current, wanted, confirmed)
            }
            EditChange::Copies { copies, known } => {
                self.copy_to_materials(row, copies, &known, situation)
            }
        }
    }

    /// The new file name of `row` for what was typed: `None` when it stays, else the cleaned
    /// name that no other job has.
    fn new_file_name(
        &self,
        row: &StillMeta,
        typed: Option<&str>,
    ) -> Result<Option<String>, Refusal> {
        let Some(typed) = typed.filter(|&typed| typed != row.file_name) else {
            return Ok(None);
        };
        let cleaned = typed_export_file_name(typed)
            .ok_or_else(|| Refusal::Invalid("Enter a file name.".to_string()))?;
        let others: Vec<StillMeta> = self
            .rows()
            .iter()
            .filter(|other| other.id != row.id)
            .cloned()
            .collect();
        let unique = unique_file_name(&cleaned, &others);
        Ok((unique != row.file_name).then_some(unique))
    }

    /// Gives `row` what `wanted` holds instead of `current`, as the desktop's Save table says
    /// for its state.
    ///
    /// The browser's job keeps no frames: its one result is what the person downloaded, so a
    /// change of the picture asks before a finished job renders again. A file name alone is
    /// a label: the job stays as it is.
    fn replace_scene(
        &self,
        row: &StillMeta,
        current: &StillScene,
        wanted: Replacement<'_>,
        confirmed: bool,
    ) -> Result<Draft, Refusal> {
        let mode = edit_rule(row.job_state()).map_err(Refusal::Edit)?;
        let mut draft = self.draft();
        // The stored scene has no run-time map number, so two scenes compare without it.
        let mut compared = wanted.scene.clone();
        compared.spec.hdr_id = current.spec.hdr_id;
        let pixels = compared != *current;
        if !pixels && wanted.file_name.is_none() {
            return Ok(draft);
        }
        let requeue = if confirmed {
            Requeue::RenderAgain
        } else {
            Requeue::NotAsked
        };
        let plan = match decide(mode, !pixels, false, requeue) {
            Decision::Ask => return Err(Refusal::ConfirmationNeeded),
            Decision::Write(plan) => plan,
        };
        let scene = wanted.scene;
        let label = if pixels {
            check_scene(&mut draft, self, scene, wanted.map)?;
            put_scene(&mut draft, row.id, scene)?;
            Some(label_for(row, current, scene, self.rows()))
        } else {
            None
        };
        let file_name = wanted.file_name;
        change_row(&mut draft, row.id, |row| {
            if let Some(label) = label {
                row.label = label;
                describe(row, scene);
                row.scene_revision = row.scene_revision.saturating_add(1);
            }
            if let Some(file_name) = file_name {
                row.file_name = file_name;
            }
            if let Some(state) = plan.new_state {
                set_state(row, state, plan.reset_progress);
            }
        });
        Ok(draft)
    }

    fn copy_to_materials(
        &self,
        source: &StillMeta,
        copies: Vec<MaterialCopy>,
        known: &[String],
        situation: Situation,
    ) -> Result<Draft, Refusal> {
        let mut draft = self.draft();
        let first = draft
            .rows
            .iter()
            .position(|row| row.id == source.id)
            .map_or(draft.rows.len(), |at| at + 1);
        for (at, copy) in (first..).zip(copies) {
            check_scene(&mut draft, self, &copy.scene, None)?;
            let mut row = new_row(&mut draft, self, &copy.scene, situation.now_ms);
            let wanted = with_material_suffix(&source.label, &copy.material, known);
            row.label = unique_label(&wanted, &draft.rows, None);
            row.file_name = unique_file_name(&copy.file_name, &draft.rows);
            row.position = source.position;
            put_scene(&mut draft, row.id, &copy.scene)?;
            draft.rows.insert(at, row);
        }
        Ok(draft)
    }
}
