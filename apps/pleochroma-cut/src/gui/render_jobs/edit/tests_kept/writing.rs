//! The rows that a save, a copy and a duplicate write: their line, stamp, place and name.

use super::super::{
    naming::{JobKindTag, automatic_label, queued_outputs, reserve_in},
    save::{
        SaveAnswer, SaveOrder, SaveOutcome, duplicate_on, insert_behind, queue_new_job,
        save_until_free, stamped, with_vault, write_save,
    },
    tests_save::{
        db, insert_after, label_edit, put, reload, save, still_job, store, store_under_the_tray,
        tray_sentence,
    },
};
use crate::gui::{
    background::Lost,
    render_jobs::{controller::claim_job, job_summary::job_summary},
    vault_desk::Vault,
};
use pleochroma_render_jobs::{
    edit::{EditRefusal, JobEdit, Requeue},
    job::format_for,
};
use pleochroma_vault::db::sqlite::ExpectedRow;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// A row that a save or a copy writes has the line of the file it stores.
#[test]
fn an_edited_and_an_inserted_row_have_the_line_of_their_file() {
    let db = db();
    let source = store(&db, &still_job("out/a.png"));
    let edit = JobEdit {
        samples_per_pixel: Some(8),
        ..JobEdit::default()
    };
    assert_eq!(
        save(&db, source, &edit, Requeue::NotAsked),
        SaveOutcome::Saved
    );
    let copy = stamped(still_job("out/c.png"), 77).expect("stamps");
    let copies = insert_behind(&db, source, &[copy], 77)
        .expect("inserts")
        .expect("the name is free");
    for row in std::iter::once(source).chain(copies) {
        let (meta, stored) = reload(&db, row);
        assert_eq!(meta.summary, job_summary(&stored), "job {row}");
    }
}

#[test]
fn a_new_job_is_stamped_and_placed_behind_its_source() {
    let mut source = still_job("out/a.png");
    source.label.clear();
    let new = stamped(source.clone(), 77).expect("stamps");
    assert_ne!(new.token, source.token);
    assert_eq!(new.created_at, 77);
    assert_eq!(new.label, automatic_label(&new));
    assert_eq!(new.format, format_for(&new));
    let mut own = still_job("out/a.png");
    own.label = "mine".into();
    assert_eq!(stamped(own, 77).expect("stamps").label, "mine");
    let mut broken = still_job("out/a.png");
    broken.scene.width = 4;
    let refused = stamped(broken, 77).expect_err("no such size");
    assert!(refused.contains("picture size"), "{refused}");

    let library = db();
    let first = store(&library, &still_job("out/a.png"));
    let later = store(&library, &still_job("out/z.png"));
    let held = stamped(still_job("OUT/A.PNG"), 77).expect("stamps");
    assert_eq!(insert_behind(&library, first, &[held], 77), Ok(None));
    assert_eq!(library.list_render_jobs().expect("lists").len(), 2);
    let both = ["out/b.png", "out/c.png"].map(|output| stamped(still_job(output), 77));
    let both = both.map(|job| job.expect("stamps"));
    let ids = insert_behind(&library, first, &both, 77)
        .expect("inserts")
        .expect("the names are free");
    let order = |library: &pleochroma_vault::db::sqlite::Database| {
        library
            .list_render_jobs()
            .expect("lists")
            .iter()
            .map(|meta| meta.job_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&library), [first, ids[0], ids[1], later]);

    let library = db();
    let first = store(&library, &still_job("out/a.png"));
    let later = store(&library, &still_job("out/z.png"));
    let library = Arc::new(Mutex::new(library));
    let vault = Vault::for_test(Arc::clone(&library), None);
    let queued = queue_new_job(&vault, first, &still_job("out/a.png")).expect("queues");
    assert_eq!(queued.output, PathBuf::from("out/a (2).png"));
    let library = library.lock().expect("the vault");
    let (_, stored) = reload(&library, queued.id);
    assert_eq!(PathBuf::from(stored.output), queued.output);
    assert_eq!(order(&library), [first, queued.id, later]);
}

#[test]
fn an_unreadable_queue_reserves_no_name() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("vault.sqlite");
    let library = pleochroma_vault::db::sqlite::Database::new(path.to_str()).expect("opens");
    let second = rusqlite::Connection::open(&path).expect("a second connection");
    pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
    second
        .execute("ALTER TABLE render_jobs RENAME COLUMN output_path TO place", [])
        .expect("renames");
    let unread = queued_outputs(&library, None).expect_err("the column is gone");
    assert!(
        unread.starts_with("The render job list could not be read: "),
        "{unread}"
    );
    let refused = insert_after(&library, 1, still_job("out/a.png")).expect_err("no names");
    assert!(
        refused.starts_with("The render job list could not be read: "),
        "{refused}"
    );
}

/// A queued still "out/a.png" and one "out/b.png"; the vault over them, its handle and the id
/// of the first.
fn two_stills() -> (Vault, Arc<Mutex<pleochroma_vault::db::sqlite::Database>>, i64) {
    let library = db();
    let first = store(&library, &still_job("out/a.png"));
    store(&library, &still_job("out/b.png"));
    let library = Arc::new(Mutex::new(library));
    (Vault::for_test(Arc::clone(&library), None), library, first)
}

/// The order of a press on job `id` as the dialog seeded from it now would send it.
fn order_of(
    library: &Mutex<pleochroma_vault::db::sqlite::Database>,
    id: i64,
    edit: JobEdit,
) -> SaveOrder {
    let (meta, job) = reload(&library.lock().expect("the vault"), id);
    SaveOrder {
        id,
        expected: ExpectedRow::from_meta(&meta),
        job,
        edit,
        as_new: false,
        requeue: Requeue::NotAsked,
    }
}

#[test]
fn a_save_on_the_worker_does_what_the_dialog_did() {
    let (vault, library, id) = two_stills();
    let stored = |id| reload(&library.lock().expect("the vault"), id);

    let answer = write_save(&vault, &order_of(&library, id, label_edit()), false);
    assert_eq!(answer.outcome, SaveOutcome::Saved);
    assert_eq!(answer.taken, None);

    let moved = JobEdit {
        output: Some(PathBuf::from("out/b.png")),
        ..JobEdit::default()
    };
    let answer = write_save(&vault, &order_of(&library, id, moved), false);
    assert_eq!(answer.outcome, SaveOutcome::Saved);
    assert_eq!(
        answer.taken.as_deref(),
        Some("The name was taken, so it writes to b (2).png.")
    );
    assert_eq!(PathBuf::from(stored(id).1.output), PathBuf::from("out/b (2).png"));

    let order = SaveOrder {
        as_new: true,
        ..order_of(&library, id, label_edit())
    };
    let SaveOutcome::Created(new_id) = write_save(&vault, &order, false).outcome else {
        panic!("not created");
    };
    let listed: Vec<i64> = library
        .lock()
        .expect("the vault")
        .list_render_jobs()
        .expect("lists")
        .iter()
        .map(|meta| meta.job_id)
        .collect();
    assert_eq!(listed.iter().position(|job| *job == new_id), Some(1));
}

/// A claimed, running, changed, finished or gone job is not written.
#[test]
fn a_refused_save_on_the_worker_writes_nothing() {
    let (vault, library, id) = two_stills();
    let stored = |id| reload(&library.lock().expect("the vault"), id).1;
    let running = EditRefusal::Running.to_string();
    let before = stored(id);
    let labelled = |label: &str| JobEdit {
        label: Some(label.to_owned()),
        ..JobEdit::default()
    };
    let claim = claim_job(&library.lock().expect("the vault"), id)
        .expect("claims")
        .expect("free");
    let answer = write_save(&vault, &order_of(&library, id, labelled("Held")), false);
    assert_eq!(answer, SaveAnswer::refused(running.clone()));
    drop(claim);
    let answer = write_save(&vault, &order_of(&library, id, labelled("Busy")), true);
    assert_eq!(answer, SaveAnswer::refused(running));
    let mut old = order_of(&library, id, labelled("Old"));
    old.job.label = "Another job".to_owned();
    assert_eq!(
        write_save(&vault, &old, false).outcome,
        SaveOutcome::RowChanged
    );
    assert_eq!(stored(id), before);

    put(&library.lock().expect("the vault"), id, "done", 1);
    let done = stored(id);
    let compute = JobEdit {
        target: Some(pleochroma_render_jobs::ComputeChoice::Both),
        ..JobEdit::default()
    };
    let answer = write_save(&vault, &order_of(&library, id, compute), false);
    assert_eq!(answer.outcome, SaveOutcome::AskRequeue);
    assert_eq!(stored(id), done);

    let mut gone = order_of(&library, id, label_edit());
    gone.id = 999;
    assert_eq!(
        write_save(&vault, &gone, false).outcome,
        SaveOutcome::RowChanged
    );
    assert_eq!(stored(id), done);
}

#[test]
fn a_save_looks_again_when_its_name_is_taken_meanwhile() {
    let wanted = Path::new("out/b.png");
    let never = |_: &Path| false;
    let mut reads = 0;
    let mut tries = 0;
    let saved = save_until_free(
        wanted,
        JobKindTag::Still,
        || {
            reads += 1;
            Ok(if reads == 1 {
                Vec::new()
            } else {
                vec![PathBuf::from("out/b.png")]
            })
        },
        &never,
        |_| {
            tries += 1;
            Ok((tries > 1).then_some(tries))
        },
    );
    assert_eq!(saved, Ok((2, PathBuf::from("out/b (2).png"))));

    let mut tries = 0;
    let full = save_until_free(
        wanted,
        JobKindTag::Still,
        || Ok(Vec::new()),
        &never,
        |_| {
            tries += 1;
            Ok(None::<()>)
        },
    );
    assert_eq!(
        full,
        Err("The job list changed while the job was saved. Try again.".to_owned())
    );
    assert_eq!(tries, 8);

    let unread = save_until_free(
        wanted,
        JobKindTag::Still,
        || Err("x".to_owned()),
        &never,
        |_| -> Result<Option<()>, String> { panic!("no save without a list") },
    );
    assert_eq!(unread, Err("x".to_owned()));
    let failed = save_until_free(
        wanted,
        JobKindTag::Still,
        || Ok(Vec::new()),
        &never,
        |_| Err::<Option<()>, _>("y".to_owned()),
    );
    assert_eq!(failed, Err("y".to_owned()));
}

#[test]
fn two_duplicates_get_two_files() {
    let (vault, library, id) = two_stills();
    let (first, notice) = duplicate_on(&vault, id).expect("duplicates");
    assert_eq!(notice, None);
    let (second, _) = duplicate_on(&vault, id).expect("duplicates");
    assert_eq!(first.output, PathBuf::from("out/a (2).png"));
    assert_eq!(second.output, PathBuf::from("out/a (3).png"));
    let listed: Vec<i64> = library
        .lock()
        .expect("the vault")
        .list_render_jobs()
        .expect("lists")
        .iter()
        .map(|meta| meta.job_id)
        .collect();
    assert_eq!(listed[..3], [id, second.id, first.id]);

    let tray = store_under_the_tray(&library.lock().expect("the vault"));
    let (copy, notice) = duplicate_on(&vault, tray).expect("duplicates");
    assert_eq!(
        notice,
        Some(tray_sentence(&format!("the new job {}", copy.id)))
    );
    assert_eq!(
        duplicate_on(&vault, 999),
        Err("This job no longer exists.".to_owned())
    );
}

#[test]
fn a_job_writer_without_a_library_answers() {
    assert_eq!(with_vault(None, |_| 5), Err(Lost::Closed));
    let (vault, _library, _) = two_stills();
    assert_eq!(with_vault(Some(vault), |_| 5), Ok(5));
}

#[test]
fn the_own_output_does_not_count_as_taken() {
    let library = db();
    assert_eq!(queued_outputs(&library, None), Ok(Vec::new()));
    store(&library, &still_job("out/a.png"));
    store(&library, &still_job("out/b.png"));
    let own = Path::new("out/a.png");
    let mut all = queued_outputs(&library, None).expect("reads");
    all.sort();
    let others = queued_outputs(&library, Some(own)).expect("reads");
    assert_eq!(all, [PathBuf::from("out/a.png"), PathBuf::from("out/b.png")]);
    assert_eq!(others, [PathBuf::from("out/b.png")]);
    let reserved = |taken: &[PathBuf]| reserve_in(own, JobKindTag::Still, taken, &|_| false);
    assert_eq!(reserved(&all), PathBuf::from("out/a (2).png"));
    assert_eq!(reserved(&others), PathBuf::from("out/a.png"));
}
