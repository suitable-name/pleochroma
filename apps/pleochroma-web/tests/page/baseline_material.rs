//! The Baseline strip follows the material its sides resolve to, also
//! when a custom material changes under its name or is gone.

use pleochroma_editor::sweep::RowMetrics;
use pleochroma_web::{
    BaselineModel, MaterialEditorModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{ToWorker, WorkerRole},
    solve::SolveRequest,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, type_pavilion_angle},
    material_editor::{open_editor, open_stage, press_button, rename},
    trials::waiting_jobs,
};

/// The custom material of the design.
const NAME: &str = "My Garnet";

const fn is_score(request: &SolveRequest) -> bool {
    matches!(request, SolveRequest::ScoreDesign { .. })
}

/// Lets the solve and both sides' scoring jobs run, one after another.
fn score(page: &Page) {
    for _ in 0..4 {
        page.wait_ms(1500);
        page.workers().finish_solves();
    }
    page.wait_ms(300);
}

/// Saves the material under its name with the index `index`.
fn save_index(page: &Page, index: f32) {
    open_editor(page);
    rename(page, NAME);
    page.ui()
        .global::<MaterialEditorModel>()
        .set_refractive_index(index);
    press_button(page, "save-button");
    // A material of that name in the library asks before it is overwritten.
    if page.ui().global::<MaterialEditorModel>().get_open() {
        page.press("Return");
    }
}

/// A design of the material whose Baseline is the design as it was opened, at another
/// pavilion angle than the design now.
fn prepare(page: &Page) {
    page.click("Advanced Interface");
    open_stage(page, &center_points(41.0));
    open_editor(page);
    rename(page, NAME);
    press_button(page, "apply-button");
    score(page);
    type_pavilion_angle(page, "43");
    score(page);
}

/// What the strip holds as the Baseline's figures.
#[derive(Debug, PartialEq)]
enum Figures {
    NotScored,
    NoStone,
    Scored(Box<RowMetrics>),
}

/// What the strip shows: the Baseline's figures and the cells' texts.
fn shown(page: &Page) -> (Figures, Vec<String>) {
    let cells = page
        .ui()
        .global::<BaselineModel>()
        .get_cells()
        .iter()
        .map(|cell| cell.text.to_string())
        .collect();
    let figures = match page.baseline_figures() {
        None => Figures::NotScored,
        Some((_, None)) => Figures::NoStone,
        Some((_, Some(metrics))) => Figures::Scored(Box::new(metrics)),
    };
    (figures, cells)
}

/// The design text of the waiting job `job` of `worker`.
fn design_of(page: &Page, worker: WorkerId, job: u64) -> String {
    page.workers()
        .inbox(worker)
        .into_iter()
        .find_map(|message| match message {
            ToWorker::Solve {
                job_id,
                design_toml,
                ..
            } if job_id == job => Some(design_toml),
            _ => None,
        })
        .expect("the job waits")
}

/// Answers every job the page asks for, and returns the design of each scoring job.
fn answer_counting(page: &Page) -> Vec<String> {
    let mut seen = Vec::new();
    let mut designs = Vec::new();
    for _ in 0..40 {
        page.wait_ms(200);
        let _ = page.workers().boot();
        // The job Workers only: the render Workers would trace the picture for minutes. The
        // answer of one Worker can post a scoring job to the next one, so what waits is read
        // before every message.
        for worker in page.workers().alive() {
            for (scorer, job) in waiting_jobs(page, is_score) {
                if !seen.contains(&job) {
                    seen.push(job);
                    designs.push(design_of(page, scorer, job));
                }
            }
            if worker.role == Some(WorkerRole::Solve) {
                let _ = page.workers().run_next(worker.id);
            }
        }
    }
    designs
}

/// The strip after a clean run with the index 1.9, the reference of the test below.
fn clean_run() -> (Figures, Vec<String>) {
    Browser::new().page(|page| {
        prepare(page);
        save_index(page, 1.9);
        score(page);
        shown(page)
    })
}

/// The answer of the old index arrives late and files nothing, both sides are asked for
/// again, and the strip shows the figures of the new index. Fails when the late answer is
/// filed, when only one side is scored again, or when the old figures stay.
#[test]
fn a_custom_material_edited_while_scoring_drops_the_late_answer() {
    let wanted = clean_run();
    assert!(
        wanted.0 != Figures::NotScored && !wanted.1.is_empty(),
        "{wanted:?}"
    );
    Browser::new().page(|page| {
        prepare(page);
        let before = shown(page);
        assert_ne!(before, wanted, "control: the index changes the figures");

        save_index(page, 1.6);
        page.wait_ms(1500);
        let waiting = waiting_jobs(page, is_score);
        assert_eq!(waiting.len(), 1, "one side is being scored");
        let (worker, _) = waiting[0];
        let held = page
            .workers()
            .compute_next(worker)
            .expect("the figures Worker scores the old index");

        save_index(page, 1.9);
        page.wait_ms(300);
        page.workers().deliver(held);
        assert_eq!(page.baseline_figures(), None, "the late answer is dropped");

        let designs = answer_counting(page);
        assert_eq!(designs.len(), 2, "both sides are asked for again");
        assert_ne!(designs[0], designs[1], "the Baseline and the design");
        assert_eq!(shown(page), wanted);
    });
}

/// A material that is gone clears the strip, says why and asks the Worker for nothing; when
/// it is back both sides are scored again. Fails when the old figures stay or the return
/// scores nothing.
#[test]
fn a_custom_material_that_is_gone_clears_the_strip_until_it_returns() {
    Browser::new().page(|page| {
        prepare(page);
        assert!(!shown(page).1.is_empty(), "control: figures are shown");

        open_editor(page);
        page.ui()
            .global::<MaterialEditorModel>()
            .invoke_delete_requested();
        page.settle();
        page.ui()
            .global::<MaterialEditorModel>()
            .invoke_confirm_primary();
        page.settle();
        assert!(page.app().custom_records.is_empty(), "the material is gone");
        page.wait_ms(1500);
        assert_eq!(shown(page), (Figures::NotScored, Vec::new()));
        let note = page.ui().global::<BaselineModel>().get_note();
        assert!(note.starts_with("Material My Garnet is not"), "{note}");
        assert_eq!(waiting_jobs(page, is_score).len(), 0);

        save_index(page, 1.9);
        score(page);
        let (figures, cells) = shown(page);
        assert!(figures != Figures::NotScored && !cells.is_empty());
    });
}
