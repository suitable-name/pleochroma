//! New jobs: Add to Queue and Duplicate, with the unique names and the map each needs.

use std::path::{Path, PathBuf};

use pleochroma_render_jobs::{
    names::{lighting_name, still_label, still_summary},
    paths::{reserve_unique_file, reserve_unique_folder},
    state::JobState,
};

use super::{Refusal, Situation};
use crate::{
    display::export_color_space,
    still_queue::{
        commit::{Draft, SceneCopy},
        queue::StillQueue,
        record::{Delivery, STILL_RECORD_VERSION, StillMeta, StillScene},
    },
};

/// What Add to Queue brings.
#[derive(Debug, Clone)]
pub struct NewStill {
    /// The frozen scene at the picture's size.
    pub scene: StillScene,
    /// The download's file name, before it is made unique.
    pub file_name: String,
    /// The bytes of the HDR map the scene names.
    pub map: Option<Vec<u8>>,
}

/// `wanted`, or `wanted (2)`, `wanted (3)` ... when another row than `own` has that label.
pub(super) fn unique_label(wanted: &str, rows: &[StillMeta], own: Option<i64>) -> String {
    let taken: Vec<PathBuf> = rows
        .iter()
        .filter(|row| Some(row.id) != own)
        .map(|row| PathBuf::from(&row.label))
        .collect();
    reserve_unique_folder(Path::new(wanted), &taken, &|_| false)
        .to_string_lossy()
        .into_owned()
}

/// `wanted`, or its first free " (2)" variant before the extension.
pub(super) fn unique_file_name(wanted: &str, rows: &[StillMeta]) -> String {
    let taken: Vec<PathBuf> = rows
        .iter()
        .map(|row| PathBuf::from(&row.file_name))
        .collect();
    reserve_unique_file(Path::new(wanted), &taken, &|_| false)
        .to_string_lossy()
        .into_owned()
}

/// The automatic label of a picture.
pub(super) fn automatic_label(design_title: &str, width: u32, height: u32) -> String {
    still_label(design_title, "", width, height)
}

/// Writes into `row` what it says about `scene`.
pub(super) fn describe(row: &mut StillMeta, scene: &StillScene) {
    let (width, height) = (scene.spec.width, scene.spec.height);
    row.width = width;
    row.height = height;
    row.samples = scene.samples;
    row.ray = scene.engine.is_ray();
    row.map_sha256 = scene.map.as_ref().map(|map| map.sha256.clone());
    row.summary = still_summary(
        &scene.spec.material.name,
        width,
        height,
        scene.samples,
        scene.spec.max_bounces,
        export_color_space(scene.color_space).label(),
        &lighting_name(
            scene.spec.lighting.preset().title(),
            scene.map.as_ref().map(|map| map.name.as_str()),
        ),
    );
}

/// A waiting row with the next free id, described by `scene`.
pub(super) fn new_row(
    draft: &mut Draft,
    queue: &StillQueue,
    scene: &StillScene,
    now_ms: i64,
) -> StillMeta {
    let id = draft
        .commit
        .next_id
        .unwrap_or_else(|| queue.first_free_id());
    draft.commit.next_id = Some(id.saturating_add(1));
    let mut row = StillMeta {
        version: STILL_RECORD_VERSION,
        id,
        revision: 0,
        state: JobState::Queued.as_str().to_string(),
        position: 0,
        attempt: 0,
        label: String::new(),
        summary: String::new(),
        file_name: String::new(),
        width: 0,
        height: 0,
        samples: 0,
        ray: false,
        scene_revision: 0,
        map_sha256: None,
        error_text: None,
        delivery: Delivery::None,
        created_ms: now_ms,
    };
    describe(&mut row, scene);
    row
}

/// Checks `scene` and sees that the map it names is stored after the commit: `bytes` are
/// written, or a job that stays already names it.
pub(super) fn check_scene(
    draft: &mut Draft,
    queue: &StillQueue,
    scene: &StillScene,
    bytes: Option<&[u8]>,
) -> Result<(), Refusal> {
    let Some(map) = &scene.map else {
        return scene.validate_scene().map_err(Refusal::Invalid);
    };
    if let Some(bytes) = bytes {
        scene.validate(Some(bytes)).map_err(Refusal::Invalid)?;
        if !draft
            .commit
            .put_maps
            .iter()
            .any(|(sha, _)| *sha == map.sha256)
        {
            draft
                .commit
                .put_maps
                .push((map.sha256.clone(), bytes.to_vec()));
        }
        return Ok(());
    }
    scene.validate_scene().map_err(Refusal::Invalid)?;
    let holder = queue
        .rows()
        .iter()
        .find(|row| row.map_sha256.as_ref() == Some(&map.sha256))
        .filter(|_| queue.holds_map(&map.sha256))
        .ok_or(Refusal::MissingMap)?;
    draft.commit.unchanged.push((holder.id, holder.revision));
    Ok(())
}

/// Adds the record text of `scene` for job `id` to the commit.
pub(super) fn put_scene(draft: &mut Draft, id: i64, scene: &StillScene) -> Result<(), Refusal> {
    let text = scene.encode().map_err(Refusal::Invalid)?;
    draft.commit.put_scenes.push((id, text));
    Ok(())
}

impl StillQueue {
    /// Add to Queue: the job goes to the end.
    pub(super) fn enqueue(&self, new: &NewStill, situation: Situation) -> Result<Draft, Refusal> {
        let mut draft = self.draft();
        check_scene(&mut draft, self, &new.scene, new.map.as_deref())?;
        let mut row = new_row(&mut draft, self, &new.scene, situation.now_ms);
        let wanted = automatic_label(&new.scene.design_title, row.width, row.height);
        row.label = unique_label(&wanted, &draft.rows, None);
        row.file_name = unique_file_name(&new.file_name, &draft.rows);
        put_scene(&mut draft, row.id, &new.scene)?;
        draft.rows.push(row);
        Ok(draft)
    }

    /// Duplicate: a waiting copy right after the job, its scene record copied as stored.
    pub(super) fn duplicate(&self, id: i64, situation: Situation) -> Result<Draft, Refusal> {
        let source = self.known(id)?;
        let mut draft = self.draft();
        let new_id = self.first_free_id();
        draft.commit.next_id = Some(new_id.saturating_add(1));
        // The copy has the source's place, so it is moved just past it.
        let row = StillMeta {
            id: new_id,
            revision: 0,
            state: JobState::Queued.as_str().to_string(),
            attempt: 0,
            label: unique_label(&source.label, self.rows(), None),
            file_name: unique_file_name(&source.file_name, self.rows()),
            scene_revision: 0,
            error_text: None,
            delivery: Delivery::None,
            created_ms: situation.now_ms,
            ..source.clone()
        };
        draft.commit.copy_scenes.push(SceneCopy {
            from: id,
            to: new_id,
        });
        draft.commit.unchanged.push((id, source.revision));
        let at = draft
            .rows
            .iter()
            .position(|other| other.id == id)
            .map_or(draft.rows.len(), |at| at + 1);
        draft.rows.insert(at, row);
        Ok(draft)
    }
}
