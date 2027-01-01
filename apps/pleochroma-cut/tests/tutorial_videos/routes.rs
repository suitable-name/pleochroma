//! The routes a learner takes for the steps that have no recipe (a step that waits for a UI
//! event), shown in the video, plus the small app helpers the director shares.
//!
//! Every route is a click or key input on a visible control; native file dialogs are answered
//! with `queue_picker_path` after the filmed click that opens them. An event with no route is
//! never raised through `GuideModel.event`: the video is abandoned instead.

use crate::{director::Film, pacing, support::app::pump};
use pleochroma_cut::{
    ActivityModel, GuideModel, LibraryModel, MainWindow, PreferencesModel, TutorialRowData,
    TutorialsModel,
    harness_routes::{
        library::select_row,
        preferences::press_interface,
        table::{Key, Step, event_route, route},
    },
};
use slint::{ComponentHandle, Model};

mod library_filter_routes;
pub use library_filter_routes::{receipt as library_receipt, wait_narrowed_page};
pub use pleochroma_cut::harness_routes::library::query as library_search_query;
pub use pleochroma_cut_test_support::{library_verdicts, library_wait};

/// The gallery card the tutorials that need an open design get one from (the Standard Round
/// Brilliant).
pub const OPEN_DESIGN_CARD: i32 = 1;

/// Whether a "Path tracing" activity is running in `ui`.
#[must_use]
pub fn trace_running(ui: &MainWindow) -> bool {
    ui.global::<ActivityModel>()
        .get_activities()
        .iter()
        .any(|activity| activity.kind.as_str() == "trace")
}

/// The browser row for guide `id`, if the browser lists it.
#[must_use]
pub fn browser_row(ui: &MainWindow, id: &str) -> Option<TutorialRowData> {
    let rows = ui.global::<TutorialsModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|at| rows.row_data(at))
        .find(|row| row.id.as_str() == id)
}

impl Film<'_> {
    /// Dispatch only observed UI routes. State setters and fabricated completion events
    /// cannot stand in for an interaction, including members of composite goals.
    pub(crate) fn drive_event(&mut self, n: usize, name: &str) -> Result<(), String> {
        crate::debug_log::route_event(name);
        if name.starts_with("cut_slider_") {
            // The shared drag, watched: the picture has to change and settle at each position.
            self.film_cut_slider(name)?;
        } else {
            let lesson = self.id.clone();
            let title = self.step_title(n)?;
            let step = Step {
                lesson: &lesson,
                title: &title,
            };
            let route = event_route(name, step).ok_or_else(|| {
                format!("event {name:?} has no route; no event is raised in place of the app")
            })?;
            if matches!(name, "facet_picked" | "tier_selected") {
                self.frame_for_pick()?;
            }
            self.film_before_route(name)?;
            self.film_event_route(name, route, step)?;
            self.film_after_route(name)?;
            self.film_after_solving_route(name)?;
        }
        self.hold(pacing::RESULT_HOLD)?;
        Ok(())
    }

    /// What the video adds after the shared route of a solving event.
    fn film_after_solving_route(&mut self, name: &str) -> Result<(), String> {
        if name == "compare_window_opened" {
            self.attach_compare_window()?;
        }
        Ok(())
    }

    /// Runs the shared route of the goal `name` (no event) for step `n`.
    pub(crate) fn film_goal(&mut self, n: usize, name: &'static str) -> Result<(), String> {
        self.run_shared(Key::Goal(name), n)?;
        self.hold(pacing::RESULT_HOLD)
    }

    /// The title of step `n` of the open guide.
    pub(crate) fn step_title(&self, n: usize) -> Result<String, String> {
        self.ui
            .global::<GuideModel>()
            .get_steps()
            .row_data(n)
            .map(|row| row.title.to_string())
            .ok_or_else(|| format!("the open guide has no step {}", n + 1))
    }

    /// Runs the shared route of `key` for step `n` of the open guide.
    pub(crate) fn run_shared(&mut self, key: Key, n: usize) -> Result<(), String> {
        let lesson = self.id.clone();
        let title = self.step_title(n)?;
        let step = Step {
            lesson: &lesson,
            title: &title,
        };
        let found = route(key, step).ok_or_else(|| format!("no shared route for {key}"))?;
        (found.run)(self, step)
    }

    /// Clicks the card of library row `index` (entry `id`) through the shared route and
    /// requires the committed detail of exactly that record: a detail that
    /// never lands fails the lesson.
    pub(crate) fn click_library_row(&mut self, index: usize, id: i32) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let source_epoch = library.get_source_epoch();
        select_row(self, index)?;
        if library.get_selected_entry_id() != id {
            return Err(format!("library row {index} is not entry {id}"));
        }
        library_filter_routes::wait_selected_detail(&library, source_epoch)?;
        pump(60);
        Ok(())
    }

    /// Films the switch to the Advanced interface (a captioned "Setup" chapter) when the app
    /// runs in Simple mode and the tutorial is not about the mode itself: its steps use
    /// advanced-only controls such as the "Exact Scale Value" Meets choice.
    pub(crate) fn advanced_prelude(&mut self, guide_id: &str) -> Result<(), String> {
        if matches!(guide_id, "welcome-tour" | "prefs-interface-mode") {
            return Ok(());
        }
        if !self.ui.global::<PreferencesModel>().get_simple_mode() {
            return Ok(());
        }
        self.rec.chapter("Setup");
        self.rec
            .caption("These steps use the Advanced interface; switch to it first.");
        press_interface(self, true)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.rec.caption("");
        Ok(())
    }
}
