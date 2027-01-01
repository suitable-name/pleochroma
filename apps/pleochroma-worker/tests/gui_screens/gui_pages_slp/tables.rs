//! Window checks of the pinned messages, the rows a table builds, the loading notes and the
//! shared words.

use crate::{
    gui_parts::{expect, labelled, window},
    s,
};
use pleochroma_worker::gui::app::{
    JobRowData, JobsState, LibraryState, LogState, OverviewState, RenderState, SettingsState,
    WorkerModeState,
};
use slint::ComponentHandle;
use uiprobe::prelude::*;

/// The failure text of a page is outside the scrolling content, above it.
pub(super) fn error_strip_is_pinned() -> Result<(), Finding> {
    let window = window(3)?;
    window
        .global::<JobsState>()
        .set_error("The job could not be deleted.".into());
    pump(200);
    let strip = labelled(&window, "The job could not be deleted.");
    let chip = labelled(&window, "All, 0 jobs");
    let (Some(strip), Some(chip)) = (strip.first(), chip.first()) else {
        return Err(Finding::simple(
            "pages",
            "the failure text or the filter is not drawn",
        ));
    };
    expect(
        strip.absolute_position().y < chip.absolute_position().y,
        "the failure text is not above the scrolling content",
    )
}

/// A copy that failed is told inside the code dialog, where Copy was pressed.
pub(super) fn copy_failure_in_the_dialog() -> Result<(), Finding> {
    let window = window(5)?;
    let state = window.global::<SettingsState>();
    state.set_code_error("The link could not be copied.".into());
    pump(200);
    expect(
        labelled(&window, "The link could not be copied.").is_empty(),
        "the failure showed on the page behind a closed dialog",
    )?;
    state.set_dialog(4);
    pump(200);
    expect(
        !labelled(&window, "The link could not be copied.").is_empty(),
        "the code dialog does not show the failed copy",
    )
}

/// A table of many jobs builds the rows in view, not one per job.
pub(super) fn long_table_builds_few_rows() -> Result<(), Finding> {
    let window = window(3)?;
    let rows: Vec<JobRowData> = (0..300)
        .map(|n| JobRowData {
            id: s(&format!("{n:032x}")),
            label: s(&format!("Job {n}")),
            owner: s("Pixel"),
            state: 2,
            ..JobRowData::default()
        })
        .collect();
    let reads = super::lists::Reads::default();
    window.global::<JobsState>().set_jobs(reads.model(rows));
    pump(300);
    super::lists::few_rows(&reads, &window, "JobRow")
}

/// The pages whose `loaded` flag was never read say they are loading until Rust fills them.
pub(super) fn loading_notes() -> Result<(), Finding> {
    let overview = window(0)?;
    let state = overview.global::<OverviewState>();
    state.set_loaded(false);
    pump(200);
    expect(
        !labelled(&overview, "Loading\u{2026}").is_empty(),
        "the Overview does not say it is loading",
    )?;
    state.set_loaded(true);
    pump(200);
    expect(
        labelled(&overview, "Loading\u{2026}").is_empty(),
        "the Overview still says it is loading",
    )?;
    // The Library page must not claim "no library" before the status was read.
    let library = window(4)?;
    let state = library.global::<LibraryState>();
    state.set_has_library(false);
    pump(200);
    expect(
        !labelled(&library, "Loading\u{2026}").is_empty(),
        "the Library page does not say it is loading",
    )?;
    expect(
        labelled(&library, "Choose a library\u{2026}").is_empty(),
        "the Library page claimed there is no library before it was filled",
    )?;
    state.set_loaded(true);
    pump(200);
    expect(
        labelled(&library, "Loading\u{2026}").is_empty(),
        "the Library page still says it is loading",
    )
}

/// An empty Log says "nothing logged" when the log has no lines, and blames the filter
/// only when there are lines the filter hides.
pub(super) fn log_empty_text() -> Result<(), Finding> {
    let window = window(6)?;
    let state = window.global::<LogState>();
    state.set_loaded(true);
    state.set_total_lines(0);
    pump(200);
    expect(
        !labelled(&window, "Nothing has been logged yet.").is_empty(),
        "an empty log does not say that nothing was logged",
    )?;
    state.set_total_lines(40);
    pump(200);
    expect(
        !labelled(&window, "No lines to show with this filter.").is_empty(),
        "a log with hidden lines does not blame the filter",
    )
}

/// The same choice has the same words on every page, and a text about this
/// coordinator does not say "this computer" when a remote one is shown.
pub(super) fn shared_words() -> Result<(), Finding> {
    let render = window(2)?;
    let state = render.global::<RenderState>();
    state.set_own_mode(0);
    state.set_own_threads(0);
    pump(200);
    expect(
        !labelled(
            &render,
            "Render threads: default, the CPU threads of the settings",
        )
        .is_empty(),
        "the Render computers page does not name its thread setting",
    )?;
    let help = window(7)?;
    let state = help.global::<WorkerModeState>();
    state.set_mode(0);
    state.set_threads(0);
    pump(200);
    expect(
        !labelled(&help, "Render threads: automatic").is_empty(),
        "the Help page does not name its thread setting like the Render computers page",
    )?;
    let library = window(4)?;
    let state = library.global::<LibraryState>();
    state.set_loaded(true);
    state.set_has_library(false);
    state.set_running(true);
    pump(200);
    expect(
        !labelled(
            &library,
            "Devices can send renders here, but they cannot search or open designs on this coordinator. Choose a library to change that.",
        )
        .is_empty(),
        "the Library page speaks of this computer, also for a remote coordinator",
    )
}
