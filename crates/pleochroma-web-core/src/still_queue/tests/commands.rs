//! Each command on a list of jobs in different states, with what a refusal and an unapplied
//! commit leave behind.

use pleochroma_render_jobs::{edit::EditRefusal, run::JobOutcome, state::JobCommand};

use super::*;
use crate::{
    still_queue::{
        plan::{EditChange, MaterialCopy, StillValues},
        record::StillMap,
    },
    storage_keys::sha256_hex,
};

fn done() -> JobOutcome {
    JobOutcome::Done {
        result: std::path::PathBuf::from("gem.png"),
        note: None,
    }
}

/// Job 1 Done, job 2 Paused, job 3 Queued.
fn mixed() -> Page {
    let mut page = Page::three();
    let (id, attempt) = page.render_next();
    page.run(Command::Finish {
        id,
        attempt,
        outcome: done(),
    });
    page.run(Command::PauseQueue);
    page.run(Command::Row(2, JobCommand::Pause));
    assert_eq!(page.states(), ["done", "paused", "queued"]);
    page
}

#[test]
fn new_jobs_have_unique_labels_and_file_names() {
    let page = Page::three();
    let labels: Vec<&str> = page.queue.rows().iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Round \u{b7} Current View \u{b7} 64\u{d7}48",
            "Round \u{b7} Current View \u{b7} 64\u{d7}48 (2)",
            "Round \u{b7} Current View \u{b7} 64\u{d7}48 (3)",
        ]
    );
    let files: Vec<&str> = page
        .queue
        .rows()
        .iter()
        .map(|r| r.file_name.as_str())
        .collect();
    assert_eq!(files, ["gem.png", "gem (2).png", "gem (3).png"]);
    assert_eq!(
        page.meta(1).summary,
        "Diamond \u{b7} 64 \u{d7} 48 \u{b7} 16 samples \u{b7} 4 bounces \u{b7} sRGB \u{b7} D65 Daylight (6500 K)"
    );
    assert_eq!(page.meta(1).created_ms, 1_000);
    assert_eq!(page.next_id, Some(4));
}

#[test]
fn row_commands_follow_the_shared_table() {
    let mut page = mixed();
    page.run(Command::Row(2, JobCommand::Resume));
    assert_eq!(page.states(), ["done", "queued", "queued"]);
    page.run(Command::Row(2, JobCommand::Cancel));
    assert_eq!(page.states(), ["done", "cancelled", "queued"]);
    page.run(Command::Row(1, JobCommand::Restart));
    assert_eq!(page.states(), ["queued", "cancelled", "queued"]);
    page.run(Command::Row(3, JobCommand::RunNext));
    assert_eq!(page.ids(), [3, 1, 2]);
    page.run(Command::Row(3, JobCommand::MoveDown));
    assert_eq!(page.ids(), [1, 3, 2]);
    page.run(Command::Row(2, JobCommand::MoveUp));
    assert_eq!(page.ids(), [1, 2, 3]);
    page.run(Command::Row(1, JobCommand::MoveUp));
    assert_eq!(page.ids(), [1, 2, 3]);
    page.run(Command::Row(2, JobCommand::Delete));
    assert_eq!(page.ids(), [1, 3]);
    // The order survives a reload.
    page.run(Command::Row(3, JobCommand::MoveUp));
    page.reload(false);
    assert_eq!(page.ids(), [3, 1]);
}

#[test]
fn a_refusal_and_an_unapplied_commit_change_nothing() {
    let page = mixed();
    let before = (page.queue.rows().to_vec(), page.jobs.clone());
    assert_eq!(
        page.queue.plan(Command::Row(1, JobCommand::Pause), NOW),
        Err(Refusal::Command("This job is not waiting."))
    );
    assert_eq!(
        page.queue.plan(Command::Row(9, JobCommand::Delete), NOW),
        Err(Refusal::NoSuchJob)
    );
    let planned = page
        .queue
        .plan(Command::Row(2, JobCommand::Delete), NOW)
        .expect("a paused job can be deleted");
    assert_eq!(planned.delete_rows.len(), 1);
    assert_eq!((page.queue.rows().to_vec(), page.jobs.clone()), before);
}

#[test]
fn a_commit_planned_on_an_old_state_conflicts() {
    let mut page = Page::three();
    let pause = page
        .queue
        .plan(Command::Row(1, JobCommand::Pause), NOW)
        .expect("pause");
    let cancel = page
        .queue
        .plan(Command::Row(1, JobCommand::Cancel), NOW)
        .expect("cancel");
    assert_eq!(page.store(&pause), Ok(()));
    assert_eq!(page.store(&cancel), Err(Conflict));
    // Another tab added a job: the next id moved.
    let delete = page
        .queue
        .plan(Command::Row(2, JobCommand::Delete), NOW)
        .expect("delete");
    page.next_id = Some(9);
    assert_eq!(page.store(&delete), Err(Conflict));
}

#[test]
fn clear_finished_removes_done_and_cancelled_only() {
    let mut page = mixed();
    page.run(Command::Row(3, JobCommand::Cancel));
    page.run(Command::ClearFinished);
    assert_eq!(page.ids(), [2]);
    assert_eq!(page.scenes.keys().copied().collect::<Vec<_>>(), [2]);
}

#[test]
fn duplicate_copies_the_stored_scene_right_after_its_source() {
    let mut page = mixed();
    page.run(Command::Duplicate(1));
    assert_eq!(page.ids(), [1, 4, 2, 3]);
    assert_eq!(page.meta(4).state, "queued");
    assert_eq!(page.meta(4).attempt, 0);
    assert_eq!(page.meta(4).file_name, "gem (4).png");
    assert_eq!(page.scenes[&4], page.scenes[&1]);
}

fn size_change(current: StillScene, width: u32, confirmed: bool) -> EditChange {
    EditChange::Values {
        current: Box::new(current),
        values: Box::new(StillValues {
            width: Some(width),
            height: Some(48),
            ..StillValues::default()
        }),
        confirmed,
    }
}

#[test]
fn edit_size_follows_the_edit_rule_of_the_state() {
    let mut page = mixed();
    let edit = |id, width, confirmed| Command::Edit {
        id,
        scene_revision: 0,
        change: Box::new(size_change(scene(), width, confirmed)),
    };
    // Paused: saved in place; the automatic label follows the size.
    page.run(edit(2, 96, false));
    assert_eq!(
        (page.meta(2).state.as_str(), page.meta(2).width),
        ("paused", 96)
    );
    assert_eq!(
        page.meta(2).label,
        "Round \u{b7} Current View \u{b7} 96\u{d7}48"
    );
    assert_eq!(page.meta(2).scene_revision, 1);
    assert_eq!(page.meta(2).file_name, "gem (2).png");
    assert_eq!(
        page.queue.plan(edit(2, 128, false), NOW),
        Err(Refusal::SceneChanged)
    );
    // Done: it renders again only after the question.
    assert_eq!(
        page.queue.plan(edit(1, 96, false), NOW),
        Err(Refusal::ConfirmationNeeded)
    );
    page.run(edit(1, 96, true));
    assert_eq!(page.meta(1).state, "queued");
    // The same size changes nothing.
    assert!(
        page.queue
            .plan(edit(3, 64, false), NOW)
            .expect("no change")
            .writes_nothing()
    );
    assert_eq!(
        page.queue.plan(edit(3, 0, false), NOW),
        Err(Refusal::Invalid(
            "The picture size 0 x 48 is outside 1 to 4096 pixels.".to_string()
        ))
    );
    page.run(Command::Row(1, JobCommand::Cancel));
    page.run(Command::Row(3, JobCommand::RunNext));
    let (running, _) = page.render_next();
    assert_eq!(
        page.queue.plan(edit(running, 96, true), NOW),
        Err(Refusal::Edit(EditRefusal::Running))
    );
}

#[test]
fn update_from_view_replaces_the_frozen_scene() {
    let mut page = mixed();
    let mut seen = scene();
    seen.spec.camera.yaw = 1.0;
    page.run(Command::Edit {
        id: 3,
        scene_revision: 0,
        change: Box::new(EditChange::FromView {
            current: Box::new(scene()),
            scene: Box::new(seen.clone()),
            map: None,
            confirmed: false,
        }),
    });
    assert_eq!(StillScene::decode(&page.scenes[&3]), Ok(seen));
    assert_eq!(page.meta(3).scene_revision, 1);
}

fn values_change(values: StillValues) -> EditChange {
    EditChange::Values {
        current: Box::new(scene()),
        values: Box::new(values),
        confirmed: false,
    }
}

fn name_change(id: i64, typed: &str) -> Command {
    Command::Edit {
        id,
        scene_revision: 0,
        change: Box::new(values_change(StillValues {
            file_name: Some(typed.to_string()),
            ..StillValues::default()
        })),
    }
}

/// Fails when a new file name asks to render a done job again, changes its
/// state or scene, is not cleaned, may be empty, or takes another job's name.
#[test]
fn a_file_name_alone_keeps_the_job_and_stays_unique() {
    let mut page = mixed();
    let scene_before = page.scenes[&1].clone();
    page.run(name_change(1, " ruby.PNG "));
    assert_eq!(page.meta(1).file_name, "ruby.png");
    assert_eq!(page.meta(1).state, "done");
    assert_eq!(page.meta(1).scene_revision, 0);
    assert_eq!(page.scenes[&1], scene_before);
    page.run(name_change(3, "ruby"));
    assert_eq!(page.meta(3).file_name, "ruby (2).png");
    for empty in ["", "  ", ".png"] {
        assert_eq!(
            page.queue.plan(name_change(2, empty), NOW),
            Err(Refusal::Invalid("Enter a file name.".to_string())),
            "{empty:?}"
        );
    }
}

/// Fails when a Ray-Traced job takes samples or denoise, or its samples do
/// not follow its taps.
#[test]
fn the_values_of_a_ray_job_are_its_taps() {
    let mut ray = scene();
    ray.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    ray.samples = ray.engine.target_samples(ray.samples);
    let values = StillValues {
        samples: Some(512),
        ray_taps: Some(4),
        denoise: Some(true),
        ..StillValues::default()
    };
    let edited = values.applied_to(&ray);
    assert_eq!((edited.engine.ray.aa_taps, edited.samples), (4, 4));
    assert_eq!(edited.denoise, ray.denoise);
    // Control: a Path-Traced job takes samples and ignores the taps.
    let edited = values.applied_to(&scene());
    assert_eq!((edited.samples, edited.engine), (512, scene().engine));
}

#[test]
fn copies_in_other_materials_follow_their_source() {
    let mut page = mixed();
    let mut sapphire = scene();
    sapphire.spec.material = MaterialSpec::catalogue("Sapphire");
    page.run(Command::Edit {
        id: 1,
        scene_revision: 0,
        change: Box::new(EditChange::Copies {
            copies: vec![MaterialCopy {
                material: "Sapphire".to_string(),
                file_name: "gem.png".to_string(),
                scene: sapphire,
            }],
            known: vec!["Diamond".to_string(), "Sapphire".to_string()],
        }),
    });
    assert_eq!(page.ids(), [1, 4, 2, 3]);
    assert_eq!(
        page.meta(4).label,
        "Round \u{b7} Current View \u{b7} 64\u{d7}48 \u{b7} Sapphire"
    );
    assert_eq!(page.meta(4).state, "queued");
    assert!(page.meta(4).summary.starts_with("Sapphire \u{b7} "));
    assert_eq!(page.meta(1).state, "done");
}

/// A map two jobs share stays while either names it.
#[test]
fn a_shared_map_goes_with_its_last_job() {
    let mut lit = scene();
    lit.map = Some(StillMap {
        sha256: sha256_hex(b"sky"),
        name: "sky.hdr".to_string(),
    });
    let mut page = Page::default();
    assert_eq!(
        page.queue.plan(enqueue_of(lit.clone(), None), NOW),
        Err(Refusal::MissingMap)
    );
    page.run(enqueue_of(lit.clone(), Some(b"sky".to_vec())));
    page.run(enqueue_of(lit, Some(b"sky".to_vec())));
    assert_eq!(page.maps.len(), 1);
    page.run(Command::Row(1, JobCommand::Delete));
    assert_eq!(page.maps.len(), 1);
    page.run(Command::Row(2, JobCommand::Delete));
    assert_eq!(page.maps.len(), 0);
}

#[test]
fn a_queued_picture_with_a_map_names_it() {
    let mut lit = scene();
    lit.map = Some(StillMap {
        sha256: sha256_hex(b"sky"),
        name: "sky.hdr".to_string(),
    });
    let mut page = Page::default();
    page.run(enqueue_of(lit, Some(b"sky".to_vec())));
    let summary = &page.meta(1).summary;
    assert!(summary.ends_with(" \u{b7} sky.hdr"), "{summary}");
}

#[test]
fn another_tab_owns_the_queue() {
    let mut page = Page::three();
    let (id, _) = page.render_next();
    page.reload(true);
    assert_eq!(page.meta(id).state, "running");
    for command in [
        Command::StartQueue,
        Command::PauseQueue,
        Command::BeginNext,
        Command::Row(id, JobCommand::Cancel),
    ] {
        assert_eq!(
            page.queue.plan(command, OTHER_TAB),
            Err(Refusal::HeldElsewhere)
        );
    }
    let view = page.queue.view(None, true);
    assert_eq!(view.notice, Some("Another tab is rendering the queue."));
    assert_eq!(
        view.list.rows[0].progress_text,
        "Another tab is rendering this job"
    );
    assert!(!view.list.can_start_queue);
}
