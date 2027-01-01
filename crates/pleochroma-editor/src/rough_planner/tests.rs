//! Shared checks of the Rough Planner screen logic: no clock, no threads, the progress line
//! and the summary line.

use crate::rough_planner::{progress::PlanProgress, texts::summary_text};
use pleochroma_cut_core::rough_plan::{PlanHint, PlanPath, PlanProgress as CoreProgress};
use std::path::{Path, PathBuf};

/// Every `.rs` file below `dir`, in a stable order.
fn rust_sources(dir: &Path) -> Vec<PathBuf> {
    let mut pending = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", folder.display()));
        for entry in entries {
            let path = entry.expect("a readable directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(std::ffi::OsStr::new("rs")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn the_planner_logic_reads_no_clock_and_starts_no_thread() {
    // Built from parts so this file does not hold the needles it searches for.
    let needles = [
        concat!("std", "::time"),
        concat!("In", "stant"),
        concat!("thread", "::"),
        concat!("Data", "base"),
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/rough_planner");
    let files = rust_sources(&root);
    assert!(files.len() > 5, "the planner sources are scanned");
    for file in &files {
        let source = std::fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
        for needle in needles {
            assert!(
                !source.contains(needle),
                "{} holds {needle}",
                file.display()
            );
        }
    }
}

#[test]
fn the_progress_line_reads_the_same_with_the_time_passed_in() {
    let mut progress = PlanProgress::new(PlanPath::PlainBlock);
    progress.on_hint(&PlanHint::Dp(4));
    progress.on_hint(&PlanHint::OrderFinished);
    let events = [
        CoreProgress::Pareto,
        CoreProgress::Grid { done: 1, total: 4 },
        CoreProgress::Dp { order: 0, of: 6 },
        CoreProgress::Dp { order: 0, of: 6 },
        CoreProgress::Alternatives { done: 1, total: 3 },
        CoreProgress::Uniform { done: 2, total: 8 },
        CoreProgress::Refine,
        CoreProgress::Fit {
            stage: pleochroma_cut_core::rough_plan::FitStage::Screen,
            done: 1,
            total: 2,
        },
    ];
    let mut last = 0.0_f32;
    for event in events {
        progress.on_event(&event);
        let current = progress.fraction();
        assert!(current >= last, "{current} < {last} after {event:?}");
        last = current;
    }
    assert!(last > 0.0, "the fraction moved");

    // The stage line is the desktop's own, and the time left is appended the way the desktop
    // tracker appends it.
    let mut plain = PlanProgress::new(PlanPath::PlainBlock);
    plain.on_hint(&PlanHint::Dp(4));
    plain.on_hint(&PlanHint::OrderFinished);
    plain.on_event(&CoreProgress::Dp { order: 0, of: 6 });
    assert_eq!(plain.line(None), "Planning: cut orders (1 of 6 finished)");
    assert_eq!(
        plain.line(Some(12.0)),
        "Planning: cut orders (1 of 6 finished) - 12 s left"
    );
}

#[test]
fn summary_text_takes_seconds() {
    assert_eq!(
        summary_text(3, 5, 2.5, ""),
        "3 layouts from 5 designs -- 2.5 s"
    );
}
