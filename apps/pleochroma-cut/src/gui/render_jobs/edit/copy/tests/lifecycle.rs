//! Distinguishes Stop from window shutdown at a real video-copy sweep checkpoint.

use super::super::run::{self, CopyRun, Outcome, RUN};
use crate::{
    JobCopyModel, MainWindow,
    gui::{
        render_jobs::edit::{
            fixtures::{Sweep, video, with_overlay},
            load::load_from,
            tests_copy::copy_tools,
            tests_save::{db, store},
        },
        vault_desk::Vault,
        window_local,
    },
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_render_jobs::job::CURVE_POINTS;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle as _;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
};
use tempfile::TempDir;

use super::END_BOUND;

struct ActiveSweep {
    _folder: TempDir,
    database: Arc<Mutex<Database>>,
    source: i64,
    release: Sender<()>,
    events: Receiver<SweepEvent>,
}

enum SweepEvent {
    Step,
    Finished(Outcome),
}

impl ActiveSweep {
    fn finished(&self) -> (Outcome, usize) {
        // The fixture plays one axis. Its full profile and the final write gate bound
        // the number of checkpoints before the result.
        for steps in 0..=CURVE_POINTS + 1 {
            match self.events.recv_timeout(END_BOUND).expect("the copy stopped making progress") {
                SweepEvent::Step => {}
                SweepEvent::Finished(outcome) => return (outcome, steps),
            }
        }
        panic!("the copy stepped beyond its video axis and write gate");
    }
}

fn at_first_sweep_step() -> ActiveSweep {
    let folder = tempfile::tempdir().expect("create output folder");
    let mut source = with_overlay(video(Sweep::default()), FIGURE_MODEL_VERSION);
    source.output = folder.path().join("clip").to_string_lossy().into_owned();
    let database = db();
    let source_id = store(&database, &source);
    let database = Arc::new(Mutex::new(database));
    let vault = Vault::for_test(Arc::clone(&database), None);
    let tools = copy_tools("gem");
    let materials = ["Sapphire".to_owned(), "Spinel".to_owned()];
    let (measuring, started) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let (observe, events) = mpsc::channel();
    let run = CopyRun::start(source_id, materials.len(), "Measuring", move |control, closing| {
        let mut measuring = Some(measuring);
        let outcome = run::run_copies(
            &vault, &tools, source_id, &materials, control, closing, &mut || {
                measuring.take().is_none_or(|measuring| {
                    measuring.send(()).is_ok() && gate.recv().is_ok()
                }) && observe.send(SweepEvent::Step).is_ok()
            },
        );
        drop(vault);
        let _ = observe.send(SweepEvent::Finished(outcome.clone()));
        outcome
    })
    .expect("start the real copy worker");
    RUN.set(Some(run));
    started.recv_timeout(END_BOUND).expect("the real video sweep reached its first step");
    assert!(database.try_lock().is_ok(), "the sweep must not hold the database lock");
    assert_eq!(Arc::strong_count(&database), 2, "the current copy retains the vault");
    ActiveSweep { _folder: folder, database, source: source_id, release, events }
}

#[test]
fn closing_the_window_aborts_the_measuring_copy_and_releases_the_database() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let active = at_first_sweep_step();
        window_local::release_all();
        active.release.send(()).expect("let the sweep observe shutdown");
        let (outcome, steps) = active.finished();
        assert_eq!(steps, 1, "shutdown refuses the first active sweep checkpoint");
        assert!(outcome.copies.made.is_empty());
        assert_eq!(outcome.copies.refusal, None);
        assert!(RUN.peek(Option::is_none));
        assert_eq!(Arc::strong_count(&active.database), 1);
        let database = active.database.lock().expect("the vault is free");
        let rows = database.list_render_jobs().expect("the queue can be read");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].job_id, active.source);
    });
}

#[test]
fn stop_finishes_the_measuring_copy_and_skips_the_next_material() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let active = at_first_sweep_step();
        run::cancel(&ui);
        assert_eq!(ui.global::<JobCopyModel>().get_busy_text(), "Stopping after this copy...");
        active.release.send(()).expect("let the current copy continue");
        let (outcome, steps) = active.finished();
        assert_eq!(steps, CURVE_POINTS + 1, "the current axis and write gate finish after Stop");
        assert_eq!(outcome.copies.refusal, None);
        let [(material, copied)] = outcome.copies.made.as_slice() else {
            panic!("Stop must keep exactly the current copy: {:?}", outcome.copies.made);
        };
        assert_eq!(material, "Sapphire");
        assert_eq!(Arc::strong_count(&active.database), 1);
        let database = active.database.lock().expect("the vault is free");
        let rows = database.list_render_jobs().expect("the queue can be read");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].job_id, active.source);
        assert_eq!(rows[1].job_id, *copied);
        let (_, job) = load_from(&database, *copied).expect("the current copy was stored");
        assert_eq!(job.design.material, "Sapphire");
        assert_eq!(job.video().expect("a video").curves_model, FIGURE_MODEL_VERSION);
        assert_eq!(job.validate(), Ok(()));
        window_local::release_all();
    });
}
