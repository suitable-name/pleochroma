//! Tests of the edit dialog's saves: the Save table, the optimistic guard, the token, the new-job path and the footer.

use super::{
    fixtures::{self, Sweep},
    footer::{EditKind, FooterFacts, VideoChanges, footer_text},
    naming::{JobKindTag, queued_outputs, reserve_in},
    save::{
        QueuedJob, SaveOutcome, create_from_edit, insert_behind, queued_from, save_row, stamped,
        write_edit,
    },
    seed::{Seed, edit_from_controls},
};
use crate::gui::{render_jobs::convert, vault_desk::Vault};
use pleochroma_render_jobs::{
    ComputeChoice, RenderJobFile, codec,
    edit::{JobEdit, Requeue},
    job::MetricCurvesData,
    paths::path_text,
    state::JobState,
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob},
    model::render_job::{NewRenderJob, RenderJobMeta},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(in crate::gui::render_jobs) fn still_job(output: &str) -> RenderJobFile {
    let mut job = fixtures::still();
    job.output = output.to_string();
    job
}

/// Inserts `job` as a new queued row right after `after_id`: fresh token, a free output and the
/// summary rebuilt. Returns the new id.
pub(super) fn insert_after(
    db: &Database,
    after_id: i64,
    job: RenderJobFile,
) -> Result<i64, String> {
    let taken = queued_outputs(db, None)?;
    let now = 0;
    let mut job = stamped(job, now)?;
    let reserved = reserve_in(
        Path::new(&job.output),
        JobKindTag::of(&job),
        &taken,
        &|path| path.exists(),
    );
    job.output = path_text(&reserved)?;
    let ids = insert_behind(db, after_id, std::slice::from_ref(&job), now)?
        .ok_or_else(|| "The job list changed while the job was added. Try again.".to_owned())?;
    ids.first()
        .copied()
        .ok_or_else(|| "The job could not be saved.".to_owned())
}

/// The vault over `db`, and the handle the test reads it with.
fn shared(db: Database) -> (Vault, Arc<Mutex<Database>>) {
    let db = Arc::new(Mutex::new(db));
    (Vault::for_test(Arc::clone(&db), None), db)
}

/// The line of a job in the list shows the title of its lighting, not the stored name.
#[test]
fn a_job_line_shows_the_title_of_its_lighting() {
    let mut job = still_job("line.png");
    job.scene.lighting_preset = pleochroma::optics::LightingPreset::ShopLights;
    let line = crate::gui::render_jobs::job_summary::job_summary(&job);
    assert!(
        line.ends_with(" \u{b7} Jewelry Shop (Diffuse + Spots)"),
        "{line}"
    );
}

pub(super) fn video_job(output: &str) -> RenderJobFile {
    let mut job = fixtures::video(Sweep::default());
    job.output = output.to_string();
    job
}

pub(super) fn db() -> Database {
    Database::new(Some(":memory:")).expect("the vault opens")
}

pub(super) fn store(db: &Database, job: &RenderJobFile) -> i64 {
    let text = codec::to_text(job).expect("the job encodes");
    db.add_render_job(
        &NewRenderJob {
            kind: convert::vault_kind(job),
            label: &job.label,
            summary: "test",
            frames_total: job.frames_total(),
            output_path: &job.output,
            snapshot_version: job.format,
            snapshot: &text,
        },
        0,
    )
    .expect("the row is added")
}

pub(super) fn reload(db: &Database, id: i64) -> (RenderJobMeta, RenderJobFile) {
    let row = db.get_render_job(id).expect("reads").expect("exists");
    let job = codec::from_text(&row.snapshot).expect("decodes");
    (row.meta, job)
}

fn expected(meta: &RenderJobMeta) -> ExpectedRow {
    ExpectedRow::from_meta(meta)
}

pub(super) fn save(db: &Database, id: i64, edit: &JobEdit, requeue: Requeue) -> SaveOutcome {
    let (meta, job) = reload(db, id);
    write_edit(db, &meta, &job, &expected(&meta), edit, requeue, false)
}

/// A row that holds both tray options under the Grading tray (format 4), serialized directly
/// because the writer refuses such a job.
pub(super) fn store_under_the_tray(db: &Database) -> i64 {
    let mut job = still_job("tray.png");
    job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    job.scene.backdrop = 0.9;
    job.scene.stone_shadow = true;
    job.scene.tray_reflection = 0.04;
    job.format = 4;
    let text = serde_json::to_string(&job).expect("the job is JSON");
    db.add_render_job(
        &NewRenderJob {
            kind: convert::vault_kind(&job),
            label: &job.label,
            summary: "test",
            frames_total: 1,
            output_path: &job.output,
            snapshot_version: job.format,
            snapshot: &text,
        },
        0,
    )
    .expect("the row is added")
}

pub(super) fn tray_sentence(what: &str) -> String {
    format!(
        "Stone Shadow and Tray Reflection were switched off in {what}: the Grading tray does \
         not take them."
    )
}

/// A save that is refused says nothing about the tray options; the save that writes says it,
/// and the next one is silent. Fails when the sentence comes before the write, is lost, or comes
/// twice.
#[test]
fn a_save_says_what_it_left_out_once_after_the_write() {
    let db = db();
    let id = store_under_the_tray(&db);
    let rename = |name: &str| JobEdit {
        label: Some(name.to_string()),
        ..JobEdit::default()
    };
    let save = |edit: &JobEdit, running: bool| {
        let (meta, job) = reload(&db, id);
        save_row(
            &db,
            id,
            &expected(&meta),
            &job,
            edit,
            Requeue::NotAsked,
            running,
        )
    };

    let (refused, notice) = save(&rename("One"), true);
    assert!(matches!(refused, SaveOutcome::Refused(_)));
    assert_eq!(notice, None);
    let (saved, notice) = save(&rename("One"), false);
    assert_eq!(saved, SaveOutcome::Saved);
    assert_eq!(notice, Some(tray_sentence(&format!("job {id}"))));
    let (saved, notice) = save(&rename("Two"), false);
    assert_eq!(saved, SaveOutcome::Saved);
    assert_eq!(notice, None);
}

/// A duplicate and a new job from the dialog say what the new job lacks; the source row keeps
/// its text. A job that cannot be queued says nothing.
#[test]
fn a_job_made_from_a_stored_grading_job_says_what_it_lacks() {
    let db = db();
    let id = store_under_the_tray(&db);
    let before = db
        .get_render_job(id)
        .expect("reads")
        .expect("exists")
        .snapshot;
    let (_, source) = reload(&db, id);
    let (vault, db) = shared(db);
    let added = |after: i64, job: RenderJobFile| {
        move |vault: &Vault| -> Result<QueuedJob, String> {
            let id = vault.write(|db| insert_after(db, after, job))?;
            Ok(QueuedJob {
                id,
                output: PathBuf::new(),
            })
        }
    };

    let (copy, notice) =
        queued_from(&vault, id, added(id, source.clone())).expect("duplicates");
    let copy = copy.id;
    assert_eq!(notice, Some(tray_sentence(&format!("the new job {copy}"))));
    let library = db.lock().expect("the vault");
    let row = library.get_render_job(copy).expect("reads").expect("exists");
    let (_, read) = codec::from_text_with_notes(&row.snapshot).expect("decodes");
    assert_eq!(read, codec::ReadNotes::default());
    let kept = library
        .get_render_job(id)
        .expect("reads")
        .expect("exists")
        .snapshot;
    assert_eq!(kept, before);
    drop(library);

    let failed = queued_from(&vault, id, |_| Err("no room".to_string()));
    assert_eq!(failed, Err("no room".to_string()));

    let (again, notice) =
        queued_from(&vault, copy, added(copy, source)).expect("duplicates");
    assert_ne!(again.id, copy);
    assert_eq!(notice, None, "the source of this copy holds neither option");
}

/// Puts the row in `state` with `frames` finished.
pub(super) fn put(db: &Database, id: i64, state: &str, frames: u32) {
    let state = RenderJobState::parse(state).expect("a known state");
    db.set_render_job_state(id, state, None, 1).expect("state");
    db.set_render_job_progress(id, state, frames, 1)
        .expect("progress");
}

pub(super) fn label_edit() -> JobEdit {
    JobEdit {
        label: Some("New label".to_string()),
        ..JobEdit::default()
    }
}

fn compute_edit() -> JobEdit {
    JobEdit {
        target: Some(ComputeChoice::Both),
        ..JobEdit::default()
    }
}

#[test]
fn a_failed_job_with_a_compute_change_keeps_its_frames_and_goes_back_in_the_queue() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    put(&db, id, "failed", 1);
    assert_eq!(
        save(&db, id, &compute_edit(), Requeue::NotAsked),
        SaveOutcome::Saved
    );
    let (meta, job) = reload(&db, id);
    assert_eq!((meta.state.as_str(), meta.frames_done), ("queued", 1));
    assert_eq!(job.compute.target, ComputeChoice::Both);
}

/// The vault's guarded update keeps the zone side-table row of a job, so the app's
/// `delete_job_zoning` after a saved edit is what clears it (the job file now holds the zones).
/// Fails if that call is removed from `write_edit`.
#[test]
fn a_saved_edit_leaves_no_stale_side_table_zones() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    db.save_render_job_zoning(id, 1, "{}").expect("a stale row");
    assert_eq!(
        save(&db, id, &label_edit(), Requeue::NotAsked),
        SaveOutcome::Saved
    );
    assert_eq!(db.load_render_job_zoning(id).expect("reads"), None);
}

#[test]
fn a_failed_job_with_a_label_only_edit_stays_failed() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    put(&db, id, "failed", 0);
    assert_eq!(
        save(&db, id, &label_edit(), Requeue::NotAsked),
        SaveOutcome::Saved
    );
    let (meta, job) = reload(&db, id);
    assert_eq!(meta.state, RenderJobState::Failed);
    assert_eq!(job.label, "New label");
    assert_eq!(meta.label, "New label");
}

#[test]
fn a_done_job_keeps_its_state_for_a_label_and_asks_for_a_compute_change() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    put(&db, id, "done", 1);
    assert_eq!(
        save(&db, id, &label_edit(), Requeue::NotAsked),
        SaveOutcome::Saved
    );
    assert_eq!(reload(&db, id).0.state, RenderJobState::Done);

    assert_eq!(
        save(&db, id, &compute_edit(), Requeue::NotAsked),
        SaveOutcome::AskRequeue
    );
    assert_eq!(
        reload(&db, id).1.compute.target,
        ComputeChoice::Local,
        "nothing written yet"
    );

    assert_eq!(
        save(&db, id, &compute_edit(), Requeue::SaveOnly),
        SaveOutcome::Saved
    );
    let (meta, job) = reload(&db, id);
    assert_eq!((meta.state.as_str(), meta.frames_done), ("done", 1));
    assert_eq!(job.compute.target, ComputeChoice::Both);
}

#[test]
fn render_again_resets_the_frames() {
    let db = db();
    let job = still_job("out/a.png");
    let id = store(&db, &job);
    put(&db, id, "cancelled", 1);
    let edit = JobEdit {
        target: Some(ComputeChoice::Both),
        ..JobEdit::default()
    };
    assert_eq!(
        save(&db, id, &edit, Requeue::RenderAgain),
        SaveOutcome::Saved
    );
    let meta = reload(&db, id).0;
    assert_eq!((meta.state.as_str(), meta.frames_done), ("queued", 0));
}

#[test]
fn a_pixel_change_resets_the_frames_and_never_changes_the_token() {
    let db = db();
    let job = still_job("out/a.png");
    let id = store(&db, &job);
    put(&db, id, "paused", 1);
    let edit = JobEdit {
        size: Some((32, 32)),
        ..JobEdit::default()
    };
    assert_eq!(save(&db, id, &edit, Requeue::NotAsked), SaveOutcome::Saved);
    let (meta, saved) = reload(&db, id);
    assert_eq!((meta.state.as_str(), meta.frames_done), ("paused", 0));
    assert_eq!((saved.scene.width, saved.scene.height), (32, 32));
    assert_eq!(saved.token, job.token);
    assert!(
        meta.summary.contains("32"),
        "the detail line follows the size"
    );
}

#[test]
fn a_running_job_is_refused() {
    let db = db();
    let id = store(&db, &still_job("out/a.png"));
    let (meta, job) = reload(&db, id);
    let outcome = write_edit(
        &db,
        &meta,
        &job,
        &expected(&meta),
        &label_edit(),
        Requeue::NotAsked,
        true,
    );
    assert!(matches!(outcome, SaveOutcome::Refused(_)));
}

/// A new row holds the scene frozen for the file: a Path-Traced job that still carries a Ray tap
/// count is stored as its normalized twin, and the stored text is the text of the job read back
/// from it.
#[test]
fn insert_after_normalizes_a_job_before_it_writes_it() {
    use pleochroma::renderer::engine::RenderEngine;
    let db = db();
    let first = store(&db, &still_job("out/a.png"));
    let mut job = still_job("out/b.png");
    job.engine.engine = RenderEngine::PathTraced;
    job.scene.engine.engine = RenderEngine::PathTraced;
    job.engine.ray.aa_taps = 16;
    job.scene.engine.ray.aa_taps = 16;
    let id = insert_after(&db, first, job).expect("inserts");
    let row = db
        .get_render_job(id)
        .expect("reads")
        .expect("the row exists");
    let (_, stored) = reload(&db, id);
    assert_eq!(
        stored.engine.ray,
        pleochroma::renderer::engine::RayOptions::default()
    );
    assert_eq!(
        stored.scene.engine.ray,
        pleochroma::renderer::engine::RayOptions::default()
    );
    assert_eq!(
        row.snapshot,
        codec::to_text(&stored).expect("encodes"),
        "the file holds the normalized job, not the Ray taps it was given"
    );
}

#[test]
fn a_new_job_goes_right_after_its_source_with_its_own_output_and_token() {
    let db = db();
    let job = still_job("out/a.png");
    let first = store(&db, &job);
    let second = store(&db, &still_job("out/b.png"));
    let new_id = insert_after(&db, first, job.clone()).expect("inserts");
    let order: Vec<i64> = db
        .list_render_jobs()
        .expect("lists")
        .iter()
        .map(|meta| meta.job_id)
        .collect();
    assert_eq!(order, vec![first, new_id, second]);
    let (meta, copy) = reload(&db, new_id);
    assert_eq!(meta.state, RenderJobState::Queued);
    assert_ne!(copy.token, job.token);
    let outputs: Vec<PathBuf> = db
        .render_job_output_paths()
        .expect("paths")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    assert_eq!(outputs.len(), 3);
    assert!(outputs[1] != outputs[0] && outputs[1] != outputs[2]);
}

pub(super) fn measured(value: f32) -> Vec<MetricCurvesData> {
    vec![MetricCurvesData {
        brilliance: vec![value; 181],
        windowing: vec![value; 181],
        extinction: vec![value; 181],
    }]
}

pub(super) fn video_seed(meta: &RenderJobMeta, job: RenderJobFile) -> Seed {
    let name = job.scene.material.name.clone();
    Seed::new(
        meta.job_id,
        expected(meta),
        JobState::Queued,
        job,
        vec![name],
    )
}

#[test]
fn a_delayed_measurement_cannot_land_in_a_reloaded_dialog_and_the_copy_keeps_its_seed() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let path = tmp.path().join("vault.sqlite");
    let path = path.to_str().expect("UTF-8 vault path");
    let db = Database::new(Some(path)).expect("first vault");
    let other = Database::new(Some(path)).expect("second vault");
    let original = video_job("frames/clip");
    let id = store(&db, &original);
    let next = store(&db, &video_job("frames/next"));
    let (meta, frozen) = reload(&db, id);
    let mut old = video_seed(&meta, frozen);
    let mut controls = old.controls.clone();
    controls.overlay[0] = true;
    old.curves.follow(controls.material_index);
    let late = old.curves.begin(old.generation).0;

    // Load Job Again after an external geometry edit, retaining the same axes and material.
    let mut edited = original.clone();
    edited.scene.planes[0].d *= 0.9;
    let updated = UpdatedJob {
        label: meta.label,
        summary: meta.summary,
        output_path: meta.output_path,
        frames_total: meta.frames_total,
        snapshot_version: edited.format,
        snapshot: codec::to_text(&edited).expect("encode edited job"),
        new_state: None,
        reset_progress: false,
    };
    assert!(
        other
            .update_render_job_at(id, &old.expected, &updated, 7)
            .expect("edit source")
    );
    let (fresh_meta, reloaded) = reload(&db, id);
    let mut current = video_seed(&fresh_meta, reloaded);
    current.curves.follow(controls.material_index);
    let ticket = current.curves.begin(current.generation).0;
    assert!(!current.curves.accept(late, Ok(measured(0.1))));
    let waiting = edit_from_controls(&current, &controls).expect("waiting edit");
    assert!(waiting.needs_curves(&current.job));
    assert!(waiting.curves.is_none());
    assert!(current.curves.accept(ticket, Ok(measured(0.2))));
    let edit = edit_from_controls(&current, &controls).expect("measured edit");

    // Another edit lands before Save as New. The dialog's frozen scene and curves go together.
    edited.scene.planes[0].d *= 0.9;
    let replaced = UpdatedJob {
        snapshot: codec::to_text(&edited).expect("encode source"),
        ..updated
    };
    assert!(
        other
            .update_render_job_at(id, &current.expected, &replaced, 8)
            .expect("change source")
    );
    let (vault, db) = shared(db);
    let new_id = create_from_edit(&vault, id, &current.job, &edit)
        .expect("save seeded copy")
        .id;
    let db = db.lock().expect("the vault");
    let (copy_meta, copy) = reload(&db, new_id);
    assert_eq!(copy.scene.planes, current.job.scene.planes);
    assert_ne!(copy.scene.planes, edited.scene.planes);
    assert_eq!(
        copy.video().expect("video").curves,
        Some(measured(0.2).remove(0))
    );
    assert_ne!(copy.output, original.output);
    assert_ne!(copy.token, original.token);
    assert_eq!(copy_meta.state, RenderJobState::Queued);
    let order: Vec<_> = db
        .list_render_jobs()
        .expect("list")
        .into_iter()
        .map(|meta| meta.job_id)
        .collect();
    drop(db);
    assert_eq!(order, [id, new_id, next]);
}

#[test]
fn a_video_whose_frame_folder_changed_renders_from_the_start() {
    let db = db();
    let id = store(&db, &video_job("frames/clip"));
    put(&db, id, "paused", 2);
    let edit = JobEdit {
        output: Some(PathBuf::from("other/clip")),
        ..JobEdit::default()
    };
    assert_eq!(save(&db, id, &edit, Requeue::NotAsked), SaveOutcome::Saved);
    let (meta, job) = reload(&db, id);
    assert_eq!((meta.state.as_str(), meta.frames_done), ("paused", 0));
    assert!(job.output.contains("other"));

    let renamed = JobEdit {
        video_name: Some("clip two".to_string()),
        ..JobEdit::default()
    };
    put(&db, id, "paused", 2);
    assert_eq!(
        save(&db, id, &renamed, Requeue::NotAsked),
        SaveOutcome::Saved
    );
    assert_eq!(
        reload(&db, id).0.frames_done,
        0,
        "renaming a video resets it too"
    );
}

/// The dialog's degree fields round to whole degrees and fall back on a value that is not a
/// number.
#[test]
fn the_dialog_degree_fields_convert_without_casts() {
    use super::seed::whole_degrees;
    assert_eq!(whole_degrees(-30.4), -30);
    assert_eq!(whole_degrees(29.6), 30);
    assert_eq!(whole_degrees(-0.2), 0);
    assert_eq!(whole_degrees(f64::NAN), 0);
    assert_eq!(whole_degrees(-29.5), -30);
    assert_eq!(whole_degrees(1.0e30), i32::MAX);
    assert_eq!(whole_degrees(f64::INFINITY), 0);
}

/// The dialog's Transfer pick is 0 for Full Data and 1 for Final Picture Only, and each value
/// maps back to the same choice.
#[test]
fn the_job_dialog_transfer_pick_round_trips_both_choices() {
    use super::seed::{transfer_choice_of, transfer_index_of};
    use pleochroma_render_jobs::job::TransferChoice;
    assert_eq!(transfer_index_of(TransferChoice::FullData), 0);
    assert_eq!(transfer_index_of(TransferChoice::FinalPicture), 1);
    for choice in [TransferChoice::FullData, TransferChoice::FinalPicture] {
        assert_eq!(transfer_choice_of(transfer_index_of(choice)), choice);
    }
}

pub(super) fn facts(state: JobState) -> FooterFacts {
    FooterFacts {
        state,
        is_video: false,
        frames_done: 0,
        edit: EditKind::default(),
        field: None,
        video: VideoChanges::default(),
        measuring: false,
        total_frames: 1,
    }
}

/// A finished video whose picture changes says that its kept frames go with the next run; in
/// another folder, and for a still, the old files stay.
#[test]
fn a_finished_video_says_that_its_kept_frames_go() {
    let changed = FooterFacts {
        edit: EditKind {
            edited: true,
            resets: true,
            only_label: false,
        },
        field: Some("size"),
        ..facts(JobState::Done)
    };
    let video = FooterFacts {
        is_video: true,
        total_frames: 36,
        ..changed
    };
    let moved = FooterFacts {
        video: VideoChanges {
            folder_changed: true,
            ..VideoChanges::default()
        },
        ..video
    };
    let frames_go = "Done job: Save puts it back in the queue and renders it again. The old video stays on disk, PNG frames kept with it are deleted.";
    let file_stays =
        "Done job: Save puts it back in the queue and renders it again. The old file stays on disk.";
    assert_eq!(footer_text(&video), frames_go);
    assert_eq!(footer_text(&moved), file_stays);
    assert_eq!(footer_text(&changed), file_stays);
    let same_picture = FooterFacts {
        edit: EditKind {
            resets: false,
            ..video.edit
        },
        ..video
    };
    assert_eq!(
        footer_text(&same_picture),
        "Done job: Save asks whether to render it again."
    );
    let chapter = include_str!("../../../../docs/manual/23-render-jobs.md");
    let row = format!("| Done tilt video, the picture changes | \"{frames_go}\" |");
    assert!(chapter.contains(&row), "{row}");
}
