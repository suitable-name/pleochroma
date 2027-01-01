//! The explicit, local rehearsal path for a fixed set of built-in tutorial videos.

use super::{
    Config, ExitCode, Format, GuideCatalog, Harness, HarnessApp, Job, Jobs, Rc, RefCell, Renderer,
    SharedApp, owner_homes, register, scrub_report, teardown_app, video_profile,
};
use pleochroma_cut_test_support::capture_verification::{Target, Verification};
use std::cell::Cell;

/// Handles verification before normal GPU cache setup, video configuration or publication.
pub fn run_if_requested() -> Option<ExitCode> {
    let catalog = GuideCatalog::new();
    let names: Vec<_> = catalog
        .all()
        .iter()
        .map(|guide| format!("video:{}", guide.id))
        .collect();
    match Verification::from_args(Target::Videos, &names) {
        Ok(Some(verification)) => Some(run(verification, &catalog, names)),
        Ok(None) => None,
        Err(reason) => Some(refused(&reason)),
    }
}

fn run(verification: Verification, catalog: &GuideCatalog, names: Vec<String>) -> ExitCode {
    let homes = owner_homes();
    let report_dir = verification.dir().join("report");
    let config = Rc::new(Config::verification(verification.dir()));
    let verification = Rc::new(verification);
    super::use_app_estimator();

    let mut harness = Harness::new()
        .profile(video_profile())
        .renderer(Renderer::Software)
        .jobs(Jobs::Serial)
        .report_dir(report_dir.clone())
        .formats([Format::Markdown]);
    let app: SharedApp = Rc::new(RefCell::new(HarnessApp::empty()));
    for (guide, name) in catalog.all().iter().zip(names) {
        if verification.includes(&name) {
            harness = register(
                harness,
                &app,
                &config,
                name,
                Job::Tutorial(guide.id.clone()),
                Some((Rc::clone(&verification), guide.steps.len())),
            );
        }
    }

    let clean = Rc::new(Cell::new(false));
    let after = Rc::clone(&clean);
    let status = harness
        .teardown(move || after.set(teardown_app(&app)))
        .run();
    if let Err(why) = scrub_report(&report_dir, &homes) {
        return refused(&format!("could not clean the report: {why}"));
    }
    if status != ExitCode::SUCCESS {
        return status;
    }
    if !clean.get() {
        return refused("the app did not finish shutting down");
    }
    for name in ["report.md", "report.json"] {
        let written = report_dir
            .join(name)
            .metadata()
            .is_ok_and(|file| file.is_file() && file.len() > 0);
        if !written {
            return refused(&format!("the run did not write {name}"));
        }
    }
    if let Err(why) = verification.finish() {
        return refused(&why);
    }
    status
}

fn refused(reason: &str) -> ExitCode {
    eprintln!("tutorial-videos: verification: {reason}");
    ExitCode::FAILURE
}
