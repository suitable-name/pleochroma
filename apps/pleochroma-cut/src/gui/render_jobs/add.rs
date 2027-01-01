//! Adding new jobs to the queue under names nobody else holds.
//!
//! The disk is looked at while no library lock is held, because a share that does not answer
//! must not stop the library. The write then compares the names with the queue once more in its
//! own transaction, and a name that was taken in between starts the loop again.

use super::{
    controller::{JobController, with_controller},
    convert,
    edit::naming::{JobKindTag, reserve_in},
    job_summary::job_summary,
};
use crate::{
    MainWindow,
    gui::{
        background::{run_in_background, settled},
        vault_desk::{self, Vault},
    },
};
use pleochroma_render_jobs::{RenderJobFile, codec, paths::path_text};
use pleochroma_vault::{db::sqlite::Database, model::render_job::NewRenderJob};
use std::path::{Path, PathBuf};

/// How often [`add_until_free`] starts over before it gives up.
const ATTEMPTS: usize = 8;

/// Adds `jobs` to the end of the queue, all or none, and returns their ids.
///
/// The `output` of each job is the place it would like; it gets the first free name beside it.
/// On a worker only.
///
/// # Errors
///
/// A sentence when the queue cannot be read, a job cannot be stored or the names keep being
/// taken.
pub(super) fn add_jobs(
    vault: &Vault,
    jobs: Vec<RenderJobFile>,
    now: i64,
) -> Result<Vec<i64>, String> {
    add_until_free(
        jobs,
        || {
            vault
                .read(Database::render_job_output_paths)
                .map(|paths| paths.into_iter().map(PathBuf::from).collect())
                .map_err(|error| format!("The render job list could not be read: {error}"))
        },
        &|path: &Path| path.exists(),
        |jobs| vault.write(|db| insert_all(db, jobs, now)),
    )
}

/// [`add_jobs`] on the thread "render-job-add"; `done` gets the ids or one sentence.
pub(super) fn add_in_background(
    ui: &MainWindow,
    jobs: Vec<RenderJobFile>,
    now: i64,
    done: impl FnOnce(&MainWindow, Result<Vec<i64>, String>) + 'static,
) {
    let vault = vault_desk::vault();
    run_in_background(
        "render-job-add",
        ui,
        move || {
            vault.map_or_else(
                || Err("The library is not open.".to_owned()),
                |vault| add_jobs(&vault, jobs, now),
            )
        },
        move |ui, answer| {
            let answer = settled(answer, "The jobs could not be added");
            with_controller(JobController::refresh);
            done(ui, answer);
        },
    );
}

/// The outputs of `wanted`, free against `taken`, the disk and each other.
pub(super) fn free_outputs(
    wanted: &[(PathBuf, JobKindTag)],
    taken: &[PathBuf],
    exists: &dyn Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut taken = taken.to_vec();
    wanted
        .iter()
        .map(|(path, kind)| {
            let free = reserve_in(path, *kind, &taken, exists);
            taken.push(free.clone());
            free
        })
        .collect()
}

/// Appends `jobs` to the queue, all or none, and returns their ids. `None` when another job
/// holds one of their outputs now; nothing is written then.
///
/// # Errors
///
/// A sentence when a job cannot be encoded or the library refuses the write.
pub(super) fn insert_all(
    db: &Database,
    jobs: &[RenderJobFile],
    now: i64,
) -> Result<Option<Vec<i64>>, String> {
    let mut prepared = Vec::with_capacity(jobs.len());
    for job in jobs {
        let text = codec::to_text(job).map_err(|error| error.to_string())?;
        prepared.push((text, job_summary(job)));
    }
    let rows: Vec<NewRenderJob<'_>> = jobs
        .iter()
        .zip(&prepared)
        .map(|(job, (text, summary))| NewRenderJob {
            kind: convert::vault_kind(job),
            label: &job.label,
            summary,
            frames_total: job.frames_total(),
            output_path: &job.output,
            snapshot_version: job.format,
            snapshot: text,
        })
        .collect();
    let still_free = |queued: &[String]| {
        let queued: Vec<PathBuf> = queued.iter().map(PathBuf::from).collect();
        jobs.iter().all(|job| {
            let output = Path::new(&job.output);
            reserve_in(output, JobKindTag::of(job), &queued, &|_| false) == output
        })
    };
    db.add_render_jobs(&rows, still_free, now)
        .map_err(|error| format!("The job could not be saved: {error:#}"))
}

/// Gives each of `jobs` the first free name beside the output it wants and hands them to
/// `insert`, starting over while it answers `None` because a name was taken in between.
///
/// `taken` reads the outputs of the queue, `exists` asks the disk.
///
/// # Errors
///
/// The sentence of `taken` or `insert`, or that the queue kept changing.
pub(super) fn add_until_free(
    mut jobs: Vec<RenderJobFile>,
    mut taken: impl FnMut() -> Result<Vec<PathBuf>, String>,
    exists: &dyn Fn(&Path) -> bool,
    mut insert: impl FnMut(&[RenderJobFile]) -> Result<Option<Vec<i64>>, String>,
) -> Result<Vec<i64>, String> {
    let wanted: Vec<(PathBuf, JobKindTag)> = jobs
        .iter()
        .map(|job| (PathBuf::from(&job.output), JobKindTag::of(job)))
        .collect();
    for _ in 0..ATTEMPTS {
        let free = free_outputs(&wanted, &taken()?, exists);
        for (job, path) in jobs.iter_mut().zip(&free) {
            job.output = path_text(path)?;
        }
        if let Some(ids) = insert(&jobs)? {
            return Ok(ids);
        }
    }
    Err("The job list changed while the jobs were added. Try again.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{
            background::Lost, render_jobs::edit::tests_save::still_job, window_local,
        },
        harness_support::refuse_next_thread,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::sync::{Arc, Mutex};

    fn labeled(label: &str, output: &Path) -> RenderJobFile {
        let mut job = still_job(&output.to_string_lossy());
        job.label = label.to_owned();
        job
    }

    #[test]
    fn a_failed_insert_adds_no_job() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("queue.sqlite");
        let library = Database::new(file.to_str()).expect("vault");
        let library = Arc::new(Mutex::new(library));
        let vault = Vault::for_test(Arc::clone(&library), file.to_str().map(str::to_owned));
        let other = rusqlite::Connection::open(&file).expect("connection");
        other
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON render_jobs \
                 WHEN (SELECT COUNT(*) FROM render_jobs) = 2 \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .expect("trigger");
        let wanted = dir.path().join("gem.png");
        let labels = ["a", "b", "c", "d", "e"];
        let jobs = || labels.map(|label| labeled(label, &wanted)).to_vec();

        let refused = add_jobs(&vault, jobs(), 7).expect_err("the third insert fails");
        assert!(refused.starts_with("The job could not be saved: "), "{refused}");
        let listed = || vault.read(Database::list_render_jobs).expect("list");
        assert_eq!(listed().len(), 0);

        other.execute_batch("DROP TRIGGER refuse").expect("drop");
        let ids = add_jobs(&vault, jobs(), 7).expect("added");
        assert_eq!(ids.len(), 5);
        let outputs = [
            "gem.png",
            "gem (2).png",
            "gem (3).png",
            "gem (4).png",
            "gem (5).png",
        ];
        for ((id, label), output) in ids.iter().zip(labels).zip(outputs) {
            let row = vault
                .read(|db| db.get_render_job(*id))
                .expect("read")
                .expect("row");
            assert_eq!(row.meta.label, label);
            let stored = codec::from_text(&row.snapshot).expect("decode");
            assert_eq!(Path::new(&stored.output), dir.path().join(output));
            assert_eq!(row.meta.summary, job_summary(&stored));
        }
        let order: Vec<i64> = listed().iter().map(|meta| meta.job_id).collect();
        assert_eq!(order, ids);
    }

    #[test]
    fn still_outputs_are_reserved_against_the_disk_the_queue_and_each_other() {
        let dir = Path::new("/out");
        let still = |name: &str| (dir.join(name), JobKindTag::Still);
        let wanted = [
            still("gem.png"),
            still("gem.png"),
            still("other.png"),
            still("gem.png"),
            (dir.join("clip"), JobKindTag::TiltVideo),
        ];
        // `other.png` is already the output of a queued job; `gem.png` and the frame folder
        // `clip` exist on disk.
        let taken = [dir.join("other.png")];
        let on_disk = [dir.join("gem.png"), dir.join("clip")];
        let planned = free_outputs(&wanted, &taken, &|path| {
            on_disk.iter().any(|there| there == path)
        });
        assert_eq!(
            planned,
            [
                dir.join("gem (2).png"),
                dir.join("gem (3).png"),
                dir.join("other (2).png"),
                dir.join("gem (4).png"),
                dir.join("clip (2)"),
            ]
        );

        // With nothing in the way, every name is kept.
        let free = free_outputs(&[still("a.png"), still("b.png")], &[], &|_| false);
        assert_eq!(free, [dir.join("a.png"), dir.join("b.png")]);
    }

    #[test]
    fn a_refused_add_leaves_the_queue_alone() {
        on_ui_thread(|| {
            let db = Arc::new(Mutex::new(
                Database::new(Some(":memory:")).expect("in-memory vault"),
            ));
            vault_desk::install(&db);
            let ui = MainWindow::new().expect("the window is built");
            let fault = refuse_next_thread("render-job-add");
            add_in_background(&ui, vec![still_job("gem.png")], 7, |_, _| {});
            assert!(fault.reached());
            let queued = db.lock().expect("library").list_render_jobs().expect("list");
            assert_eq!(queued.len(), 0);
            let sentence = settled::<Vec<i64>>(
                Err(Lost::NotStarted("no threads".into())),
                "The jobs could not be added",
            )
            .expect_err("refused");
            assert!(sentence.starts_with("The jobs could not be added: "), "{sentence}");
            window_local::release_all();
        });
    }

    #[test]
    fn a_name_taken_meanwhile_is_reserved_again() {
        let jobs = || vec![still_job("out/a.png")];
        let none = |_: &Path| false;

        // The write itself compares the names with the queue, without regard to case.
        let db = Database::new(Some(":memory:")).expect("in-memory vault");
        assert!(
            insert_all(&db, &jobs(), 7)
                .expect("write")
                .is_some()
        );
        assert_eq!(insert_all(&db, &[still_job("OUT/A.PNG")], 7), Ok(None));
        assert_eq!(db.list_render_jobs().expect("list").len(), 1);

        // The write finds the name taken, then the queue shows it.
        let mut looks = 0;
        let mut seen = Vec::new();
        let ids = add_until_free(
            jobs(),
            || {
                looks += 1;
                Ok(if looks == 1 {
                    Vec::new()
                } else {
                    vec![PathBuf::from("out/a.png")]
                })
            },
            &none,
            |jobs| {
                seen.push(jobs[0].output.clone());
                Ok((seen.len() > 1).then(|| vec![9]))
            },
        );
        assert_eq!(ids, Ok(vec![9]));
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], "out/a.png");
        assert!(seen[1].ends_with("a (2).png"), "{seen:?}");

        let mut inserts = 0;
        let gave_up = add_until_free(jobs(), || Ok(Vec::new()), &none, |_| {
            inserts += 1;
            Ok(None)
        });
        assert_eq!(
            gave_up,
            Err("The job list changed while the jobs were added. Try again.".to_owned())
        );
        assert_eq!(inserts, ATTEMPTS);

        let unread = add_until_free(jobs(), || Err("x".to_owned()), &none, |_| {
            panic!("nothing is written")
        });
        assert_eq!(unread, Err("x".to_owned()));
        let refused = add_until_free(jobs(), || Ok(Vec::new()), &none, |_| Err("y".to_owned()));
        assert_eq!(refused, Err("y".to_owned()));
        let empty = add_until_free(Vec::new(), || Ok(Vec::new()), &none, |_| Ok(Some(Vec::new())));
        assert_eq!(empty, Ok(Vec::new()));
    }
}
