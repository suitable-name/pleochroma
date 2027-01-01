//! Filmed routes that open a design: an imported design from the library (the Adopt Imported
//! Meets lesson's first step and the Deep Solve lesson's Setup) and the design file the Open
//! lesson has just saved. Both imported designs are chosen on the data first
//! (`harness_effects::lesson_designs`).
//!
//! Every click is on a visible control. The native file dialog of File > Open is answered with
//! `queue_picker_path` after the filmed click that opens it, as everywhere in the harness.

use crate::{
    debug_log::{debug_check, debug_check_with},
    director::Film,
    pacing,
    scripts::pure_tables::output_path,
    support::{app::pump, lesson_library::LessonLibrary},
    targets::{self, Spot},
};
use pleochroma_cut::{
    EditorModel, LibraryModel,
    harness_effects::lesson_designs::{MAX_ROWS, adopt, deep_solve::deep_solve_design},
    harness_routes::{
        files::SAVED_DESIGN,
        library::{self, open_row},
    },
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

/// How long the listed designs must stay the same after a search is typed before the list counts
/// as settled (the search runs on a worker after a debounce).
const SEARCH_SETTLE: Duration = Duration::from_millis(600);

/// How long one load may take to show its tiers (real time, shown as a time-lapse).
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

/// The label of the Adopt button a row of the tier table carries while it can adopt the meet its
/// file stated.
const ADOPT_BUTTON: &str = "Adopt";

impl Film<'_> {
    /// The first [`MAX_ROWS`] rows of the library list, as entry id and title.
    fn listed_rows(&self) -> Vec<(i32, String)> {
        self.ui
            .global::<LibraryModel>()
            .get_diagram_list()
            .iter()
            .take(MAX_ROWS)
            .map(|row| (row.id, row.title.to_string()))
            .collect()
    }

    /// Films the step "Open an imported design" of the Adopt Imported Meets lesson: the design is
    /// chosen on the data first (`lesson_designs::adopt`: of the top library rows whose adopted meets
    /// all land on their pinned depths, the one in which the two clicks switch the most tiers),
    /// so that the two Adopt clicks of the lesson do not end in the app's warning toast and Adopt
    /// All has something to show. Nothing of the choice is
    /// seen: the video starts with the library list and the search box, where the chosen
    /// design's title is typed and its row is clicked, as a learner would find it.
    ///
    /// The title goes into the debug step log and into the report's notes (the debug folder of a
    /// lesson without a finding does not travel with the report). A debug run adds how the two
    /// clicks end on every row tried.
    pub(super) fn open_clean_adopting_design(&mut self) -> Result<(), String> {
        let rows = self.listed_rows();
        let library_file = LessonLibrary::open(&harness_support::database_path())?;
        let (pick, survey) = adopt::best_design(&rows, |id| library_file.design(id))?;
        let chosen = format!(
            "{:?} (id {}, row {} of the {} listed; the two clicks adopt {} tiers{})",
            pick.title,
            pick.id,
            pick.tried,
            rows.len(),
            pick.adopted,
            if pick.clean {
                ""
            } else {
                "; no row is clean, this one's toasts are notices of a small move"
            }
        );
        debug_check_with(
            "design that adopts cleanly",
            &"the top library row whose adopted meets all land on their pinned depths and whose two Adopt clicks switch the most tiers",
            &chosen,
            true,
        );
        self.note_once(
            "adopt-lesson-design",
            format!("Adopt Imported Meets opens {chosen}"),
        );
        if self.cfg.debug {
            self.note_once("adopt-lesson-survey", survey);
        }
        self.show_library_list()?;
        let at = self.search_library_for(pick.id, &pick.title)?;
        open_row(self, at)?;
        if self.wait_for_imported_meet()? {
            return self.hold(pacing::RESULT_HOLD);
        }
        Err(format!(
            "the library design {:?}, chosen because its imported meets adopt cleanly, showed no \
             imported meet to adopt after it was opened",
            pick.title
        ))
    }

    /// Types `title` into the library search box and waits for the filtered list to settle on
    /// the entry `id`; returns the position of the design's row in that list.
    fn search_library_for(&mut self, id: i32, title: &str) -> Result<usize, String> {
        let library = self.ui.global::<LibraryModel>();
        let listed_ids = || -> Vec<i32> {
            library
                .get_diagram_list()
                .iter()
                .map(|row| row.id)
                .collect()
        };
        let before = listed_ids().len();
        let field = targets::text_input(&self.view(), "Search the Library")
            .ok_or("Library search input is missing")?;
        self.click_and_type(&field, title)?;
        debug_check(
            "search text",
            &title,
            &library.get_search_text().to_string(),
        );
        if library.get_search_text().as_str() != title {
            return Err("Library search text did not read back as typed".to_owned());
        }
        let mut seen = (listed_ids(), Instant::now());
        let settled = pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let now = listed_ids();
            if now != seen.0 {
                seen = (now, Instant::now());
                return false;
            }
            seen.1.elapsed() >= SEARCH_SETTLE
                && seen.0.contains(&id)
                && (seen.0.len() < before || before == 1)
        });
        let position = seen.0.iter().position(|listed| *listed == id);
        match position {
            Some(at) if settled => Ok(at),
            _ => Err(format!(
                "searching the library for {title:?} did not settle on a list with that design: \
                 {} of {before} designs are listed",
                seen.0.len()
            )),
        }
    }

    /// Films the Setup of the Deep Solve lesson: the library design chosen for it is searched for
    /// and its row is clicked.
    ///
    /// The design has printed proportions and an imported meet; the adopt is the lesson's step
    /// "Make Deep Solve usable".
    pub(crate) fn film_catalogue_setup(&mut self) -> Result<(), String> {
        self.rec.chapter("Setup");
        self.rec.caption(
            "Deep Solve needs a design with printed proportions: open one from the library.",
        );
        let rows = self.listed_rows();
        let library_file = LessonLibrary::open(&harness_support::database_path())?;
        let pick = deep_solve_design(&rows, |id| library_file.design(id))?;
        self.note_once(
            "deep-solve-design",
            format!(
                "Deep Solve opens {:?} (id {}, row {} of the {} listed)",
                pick.title,
                pick.id,
                pick.tried,
                rows.len()
            ),
        );
        self.show_library_list()?;
        let at = self.search_library_for(pick.id, &pick.title)?;
        open_row(self, at)?;
        if self.wait_for_imported_meet()? {
            return self.hold(pacing::RESULT_HOLD);
        }
        Err(format!(
            "the library design {:?}, chosen for Deep Solve, showed no imported meet to adopt \
             after it was opened",
            pick.title
        ))
    }

    /// Clicks Adopt on the first imported row that still has its pinned source constraint, then
    /// checks that the same row changed.
    pub(super) fn adopt_one_imported_tier(&mut self) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        let rows = editor.get_tiers();
        let (index, row) = rows
            .iter()
            .enumerate()
            .find(|(_, row)| !row.imported_meet_text.is_empty() && row.constraint_kind == 2)
            .ok_or("there is no imported, still-pinned tier to adopt")?;
        let prefix = format!("Tier {},", index + 1);
        let adopt = self.tier_row_item(&prefix, ADOPT_BUTTON)?;
        self.click_and_invoke(&adopt)?;
        let after = editor
            .get_tiers()
            .row_data(index)
            .ok_or("the imported tier disappeared after Adopt")?;
        if after.constraint_kind == 2 || after.constraint_kind == row.constraint_kind {
            return Err(format!(
                "Adopt did not change {prefix:?} from its pinned constraint (kind {})",
                after.constraint_kind
            ));
        }
        Ok(())
    }

    /// The item `label` (Adopt or Add Anchor) of the menu of the row `row_prefix` names, with the
    /// menu opened.
    ///
    /// The row must show at least 60% of its height in the dock-clipped viewport. Vertical wheel
    /// turns reveal the row, which is looked up again after each turn; a row out of view is not
    /// in the tree, and the wheel then turns towards it by the numbers of the rows on view.
    fn tier_row_item(&mut self, row_prefix: &str, label: &str) -> Result<Spot, String> {
        let row_index = row_prefix
            .strip_prefix("Tier ")
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.parse::<i32>().ok())
            .map(|n| n - 1)
            .ok_or("invalid tier row label")?;
        let mut row_revealed = false;
        let mut last_row_y: Option<f32> = None;
        for _ in 0..40 {
            let viewport = self.safe_tier_table_viewport()?;
            let Ok(row) = self.tier_row_spot(row_index) else {
                // A row out of view is not in the tree: turn the wheel towards it, by the numbers
                // of the rows that are on view, and look again.
                let on_view = self.tier_rows_on_view();
                let above = on_view.iter().min().is_some_and(|first| *first > row_index);
                self.wheel_over(&viewport, if above { 100.0 } else { -100.0 })?;
                pump(60);
                last_row_y = None;
                continue;
            };
            let inside = (row.y + row.h).min(viewport.y + viewport.h) - row.y.max(viewport.y);
            if row.h > 0.0 && inside >= 0.6 * row.h {
                debug_check("tier row visible share", &true, &true);
                row_revealed = true;
                break;
            }
            if last_row_y.is_some_and(|y| (y - row.y).abs() <= 0.5) {
                debug_check("tier row visible share", &true, &false);
                return Err(format!(
                    "tier row {row_prefix:?} never fit inside the safe table viewport: table \
                     cannot scroll further; row {:?}, safe viewport {:?}",
                    (row.x, row.y, row.w, row.h),
                    (viewport.x, viewport.y, viewport.w, viewport.h)
                ));
            }
            last_row_y = Some(row.y);
            let delta = (row.center().1 - viewport.center().1).clamp(-120.0, 120.0);
            let wheel = if delta.abs() >= 1.0 {
                -delta
            } else if row.y < viewport.y {
                80.0
            } else {
                -80.0
            };
            self.wheel_over(&viewport, wheel)?;
            pump(60);
        }
        if !row_revealed {
            return Err(format!(
                "tier row {row_prefix:?} never fit inside the safe table viewport"
            ));
        }
        // Adopt and Add Anchor are items of the row's "Actions for Tier N" menu, so the menu
        // opens first.
        self.tier_row_menu_item(row_index, label)
            .map_err(|why| format!("{label} for {row_prefix:?}: {why}"))
    }

    /// Films the step "Open it" of the Open lesson: the shared File > Open route on the file the
    /// lesson's Save step wrote, and the app's own receipt of it.
    pub(super) fn open_saved_design(&mut self) -> Result<(), String> {
        let requested = output_path(&self.id, SAVED_DESIGN).display().to_string();
        let opened_before = harness_support::opened_designs();
        library::open_saved_design(self)?;
        let editor = self.ui.global::<EditorModel>();
        if !self.rec.wait_while_recording(LOAD_TIMEOUT, || {
            harness_support::opened_designs().len() > opened_before.len()
                && editor.get_has_design()
                && !editor.get_solve_running()
        })? {
            return Err("File > Open: the design did not finish loading".into());
        }
        // The receipt of the app itself: it opened THIS file, once. A design that was already
        // open does not stand in for it.
        crate::settle_rules::open_receipt(
            &requested,
            &opened_before,
            &harness_support::opened_designs(),
        )
        .map_err(|why| format!("File > Open: {why}"))
    }

    /// Expands the library panel when the stage collapsed it, by clicking its rail button.
    fn show_library_list(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        if !library.get_panel_collapsed() {
            return Ok(());
        }
        let button = targets::show_library_button(&self.view())
            .ok_or("the Show Library button is missing")?;
        self.click_and_invoke(&button)?;
        pump(30);
        if library.get_panel_collapsed() {
            return Err("the Show Library click did not expand the panel".to_owned());
        }
        self.hold(pacing::STAGE_HOLD)
    }

    /// Waits for the loaded design to show a tier with a meet its file stated; whether it did.
    fn wait_for_imported_meet(&mut self) -> Result<bool, String> {
        let editor = self.ui.global::<EditorModel>();
        self.rec.wait_while_recording(LOAD_TIMEOUT, || {
            editor.get_has_design()
                && !editor.get_solve_running()
                && editor
                    .get_tiers()
                    .iter()
                    .any(|row| !row.imported_meet_text.is_empty() && row.constraint_kind == 2)
        })
    }
}
