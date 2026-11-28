//! Filmed routes that open a design: an imported design from the library (the Adopt Imported
//! Meets lesson's first step and the Deep Solve lesson's Setup) and the design file the Open
//! lesson has just saved.
//!
//! Every click is on a visible control. The native file dialog of File > Open is answered with
//! `queue_picker_path` after the filmed click that opens it, as everywhere in the harness.

use super::adopt_pick::{self, MAX_ROWS, Pick};
use crate::{
    debug_log::{debug_check, debug_check_with},
    director::Film,
    pacing,
    scripts::pure_tables::output_path,
    support::app::pump,
    targets::{self, Spot},
};
use pleochroma_cut::{EditorModel, LibraryModel, ViewportModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};
use uiprobe::AccessibleRole;

/// How long the listed designs must stay the same after a search is typed before the list counts
/// as settled (the search runs on a worker after a debounce).
const SEARCH_SETTLE: Duration = Duration::from_millis(600);

/// How many designs of the library list are tried, from the top, before the video is abandoned.
/// A design that is not an import (a native file, an angle table) has no imported meet.
const MAX_DESIGNS: usize = 4;

/// How long one load may take to show its tiers (real time, shown as a time-lapse).
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

/// The file name the Save step of a lesson writes (`routes.rs`, the `design_saved` route).
const SAVED_DESIGN: &str = "tutorial-design.psdd";

/// The label of the Adopt button a row of the tier table carries while it can adopt the meet its
/// file stated.
const ADOPT_BUTTON: &str = "Adopt";

/// The label of the chip a row of an unanchored block carries (the tier table's missing-anchor
/// remedy; it opens the Tier form on that row, set to an exact scale value).
const ANCHOR_BUTTON: &str = "Add Anchor";

impl Film<'_> {
    /// Films the step "Open an imported design": the library list is shown and a design is picked
    /// in it, until the design has a meet its file stated.
    ///
    /// The lesson starts from a design built in the editor, which has nothing to adopt. A click on
    /// a row opens its design by itself, unless the open design has unsaved changes: the row is
    /// then shown view-only, Edit This Design on the view-only line opens it, and the editor's
    /// question about the unsaved changes is answered with its own Discard button, as a learner
    /// would.
    pub(super) fn open_imported_library_design(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let listed = library.get_diagram_list().row_count();
        if listed == 0 {
            return Err("the library lists no design to open".to_owned());
        }
        let tries = listed.min(MAX_DESIGNS);
        for at in 0..tries {
            self.show_library_list()?;
            let row = library
                .get_diagram_list()
                .row_data(at)
                .ok_or_else(|| format!("library row {at} disappeared"))?;
            let editor = self.ui.global::<EditorModel>();
            let held_back = editor.get_has_design() && editor.get_is_dirty();
            self.click_library_row(at, row.title.as_str(), row.id)?;
            self.load_selected_design(held_back)?;
            if self.wait_for_imported_meet()? {
                return self.hold(pacing::RESULT_HOLD);
            }
        }
        Err(format!(
            "none of the first {tries} designs of the library has an imported meet to adopt; \
             PLEOCHROMA_HARNESS_LIBRARY must name a library of imported designs"
        ))
    }

    /// Films the step "Open an imported design" of the Adopt Imported Meets lesson: the design is
    /// chosen on the data first (`adopt_pick.rs`: of the top library rows whose adopted meets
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
        let library = self.ui.global::<LibraryModel>();
        let rows: Vec<(i32, String)> = library
            .get_diagram_list()
            .iter()
            .take(MAX_ROWS)
            .map(|row| (row.id, row.title.to_string()))
            .collect();
        let (pick, survey) = adopt_pick::best_design(&harness_support::database_path(), &rows)?;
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
        let editor = self.ui.global::<EditorModel>();
        let held_back = editor.get_has_design() && editor.get_is_dirty();
        let at = self.search_library_for(&pick)?;
        self.click_library_row(at, pick.title.as_str(), pick.id)?;
        self.load_selected_design(held_back)?;
        if self.wait_for_imported_meet()? {
            return self.hold(pacing::RESULT_HOLD);
        }
        Err(format!(
            "the library design {:?}, chosen because its imported meets adopt cleanly, showed no \
             imported meet to adopt after it was opened",
            pick.title
        ))
    }

    /// Types the title of `pick` into the library search box and waits for the filtered list to
    /// settle on it; returns the position of the design's row in that list.
    fn search_library_for(&mut self, pick: &Pick) -> Result<usize, String> {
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
        self.click_and_type(&field, &pick.title)?;
        debug_check(
            "search text",
            &pick.title,
            &library.get_search_text().to_string(),
        );
        if library.get_search_text().as_str() != pick.title {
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
                && seen.0.contains(&pick.id)
                && (seen.0.len() < before || before == 1)
        });
        let position = seen.0.iter().position(|id| *id == pick.id);
        match position {
            Some(at) if settled => Ok(at),
            _ => Err(format!(
                "searching the library for {:?} did not settle on a list with that design: \
                 {} of {before} designs are listed",
                pick.title,
                seen.0.len()
            )),
        }
    }

    /// Films the first part of the Deep Solve lesson's Setup: a catalogue design is loaded from
    /// the library, the way [`Self::open_imported_library_design`] films it.
    ///
    /// Deep Solve stays dim until a design with printed proportions is loaded and a tier adopted,
    /// as the lesson's first step says; a template design (see `Film::film_design_setup`) has
    /// neither.
    pub(crate) fn film_catalogue_setup(&mut self) -> Result<(), String> {
        self.rec.chapter("Setup");
        self.rec.caption(
            "Deep Solve needs a catalog design: load one from the library and adopt a tier.",
        );
        self.open_imported_library_design()
    }

    /// Films the second part of the Deep Solve lesson's Setup, as a learner would do it, and
    /// leaves Deep Solve enabled on a design that solves.
    ///
    /// Every tier of the loaded design is pinned, and Deep Solve is dim ("nothing to repair"), so
    /// Adopt is clicked on the first row that offers it. A row offers Adopt only while another
    /// tier of its block stays pinned, so the block keeps its anchor and the design keeps its
    /// solve.
    ///
    /// A design that comes with a block that has no anchor at all is given one first: its rows
    /// show Add Anchor once the solve has failed. Add Anchor opens the Tier form on Exact Scale
    /// Value, the scale the file recorded for the tier is typed again and the tier is saved.
    /// Every tier may be pinned again then, so one more tier is adopted, from a block that keeps
    /// another pinned tier.
    ///
    /// Deep Solve must then be enabled and the design must solve, so the lesson's run has a real
    /// search to do and a verdict to read.
    pub(crate) fn adopt_for_deep_solve(&mut self) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        // What each row recorded in the file, before anything is adopted: the scale an anchor
        // types back in.
        let recorded: Vec<(i32, String)> = editor
            .get_tiers()
            .iter()
            .map(|row| (row.constraint_kind, row.constraint_text.to_string()))
            .collect();
        let first = self.adopt_imported_tier(None)?;
        pump(100);
        // The solve after the Adopt ends in one of three states: Deep Solve is enabled (the
        // usual one), a block has no anchor, or the design has another problem. A wait that
        // runs out is read by the checks below.
        let needs_anchor = || editor.get_tiers().iter().any(|row| row.needs_anchor);
        pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            !editor.get_solve_running()
                && (editor.get_deep_solve_available()
                    || needs_anchor()
                    || editor.get_status_is_problem())
        })?;
        if needs_anchor() {
            self.add_anchor_after_adopt(first, &recorded)?;
            // The anchor pins its tier again; Deep Solve needs a tier that is not pinned.
            if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || !editor.get_solve_running())? {
                return Err("the solve after Add Anchor did not finish".to_owned());
            }
        }
        if !editor.get_deep_solve_available() {
            self.rec.caption(
                "Deep Solve repairs tiers that are not pinned, so adopt a tier of a block that keeps its anchor.",
            );
            let second = self.adopt_imported_tier(Some(first))?;
            pump(100);
            if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
                editor.get_deep_solve_available() && !editor.get_solve_running()
            })? {
                let row = editor.get_tiers().row_data(second);
                return Err(format!(
                    "Deep Solve stays dim after adopting Tier {}; kind={}, available={}, hint={:?}",
                    second + 1,
                    row.map_or(-1, |row| row.constraint_kind),
                    editor.get_deep_solve_available(),
                    editor.get_deep_solve_hint()
                ));
            }
        }
        // The lesson's run needs a design that solves, or its verdict has nothing to read.
        if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            !editor.get_solve_running() && !editor.get_status_is_problem()
        })? {
            return Err(format!(
                "the Deep Solve setup design does not solve: {:?}",
                editor.get_status_text()
            ));
        }
        self.rec.caption("");
        self.hold(pacing::RESULT_HOLD)
    }

    /// Clicks Add Anchor on the row of the unanchored block, types the scale the file recorded
    /// for that tier into the Tier form the click opened, and saves the tier. Nothing happens
    /// (and a note says so) when no row asks for an anchor.
    fn add_anchor_after_adopt(
        &mut self,
        adopted: usize,
        recorded: &[(i32, String)],
    ) -> Result<(), String> {
        let editor = self.ui.global::<EditorModel>();
        // The failed solve names the block: its rows carry the Add Anchor chip.
        if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            !editor.get_solve_running() && editor.get_tiers().iter().any(|row| row.needs_anchor)
        })? {
            self.note_once(
                "deep-solve-no-anchor-row",
                format!(
                    "Deep Solve setup: no tier row asked for an anchor after adopting Tier {} \
                     (status {:?}); Add Anchor was not clicked",
                    adopted + 1,
                    editor.get_status_text()
                ),
            );
            return Ok(());
        }
        let target = editor
            .get_tiers()
            .iter()
            .position(|row| row.needs_anchor)
            .ok_or("the row that needs an anchor disappeared")?;
        let scale = recorded
            .get(target)
            .filter(|(kind, _)| *kind == 2)
            .or_else(|| recorded.get(adopted).filter(|(kind, _)| *kind == 2))
            .map(|(_, text)| text.clone())
            .ok_or("the tier that needs an anchor recorded no scale value in the file")?;
        if scale.parse::<f64>().is_err() {
            return Err(format!(
                "the recorded scale value {scale:?} is not a number"
            ));
        }
        self.rec
            .caption("The Pavilion has no anchor: Add Anchor on its row.");
        let prefix = format!("Tier {},", target + 1);
        let (chip, turns) = self.row_chip_for_row(&prefix, ANCHOR_BUTTON)?;
        self.click_and_invoke(&chip)?;
        let selected = i32::try_from(target).unwrap_or(-1);
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            editor.get_selected_tier_index() == selected && editor.get_inspector_tab() == 0
        }) {
            return Err(format!(
                "Add Anchor on {prefix:?} did not open the Tier form on that row (selected row {}, inspector tab {})",
                editor.get_selected_tier_index(),
                editor.get_inspector_tab()
            ));
        }
        self.unturn_table(turns)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.save_exact_scale(&scale)?;
        pump(100);
        if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            !editor.get_solve_running() && !editor.get_tiers().iter().any(|row| row.needs_anchor)
        })? {
            return Err(format!(
                "Add Anchor and Save Tier left {prefix:?} without an anchor: {:?}",
                editor.get_status_text()
            ));
        }
        self.hold(pacing::RESULT_HOLD)
    }

    /// Clicks Adopt on one imported row that still has its pinned source constraint, then checks
    /// that the same row changed before restoring the table's scroll position.
    pub(super) fn adopt_one_imported_tier(&mut self) -> Result<(), String> {
        self.adopt_imported_tier(None).map(|_| ())
    }

    /// Clicks Adopt on the first row that offers it and returns its index: an imported row that
    /// is still pinned and is not the last pinned tier of its block (the app shows no imported
    /// meet, and so no Adopt, on that one). With `after_anchor` (the row Add Anchor pinned again)
    /// the row must not be that one and must sit in a block that keeps another pinned tier.
    fn adopt_imported_tier(&mut self, after_anchor: Option<usize>) -> Result<usize, String> {
        let editor = self.ui.global::<EditorModel>();
        let rows = editor.get_tiers();
        let pinned_in_block = |block: &str| {
            rows.iter()
                .filter(|row| row.block.as_str() == block && row.constraint_kind == 2)
                .count()
        };
        let (index, row) = rows
            .iter()
            .enumerate()
            .find(|(at, row)| {
                !row.imported_meet_text.is_empty()
                    && row.constraint_kind == 2
                    && after_anchor
                        .is_none_or(|skip| *at != skip && pinned_in_block(row.block.as_str()) >= 2)
            })
            .ok_or("there is no imported, still-pinned tier to adopt")?;
        let prefix = format!("Tier {},", index + 1);
        let (adopt, turns) = self.row_chip_for_row(&prefix, ADOPT_BUTTON)?;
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
        self.unturn_table(turns)?;
        Ok(index)
    }

    /// The menu item `label` (Adopt or Add Anchor) of the row `row_prefix` names, with its menu
    /// opened, and the sideways turns taken (always 0 now; the caller still passes them to
    /// `unturn_table`).
    ///
    /// The row must show at least 60% of its height in the dock-clipped viewport. Vertical wheel
    /// turns reveal the row, which is looked up again after each turn; a row out of view is not
    /// in the tree, and the wheel then turns towards it by the numbers of the rows on view.
    fn row_chip_for_row(&mut self, row_prefix: &str, label: &str) -> Result<(Spot, usize), String> {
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
        // Adopt and Add Anchor are items of the row's "Actions for Tier N" menu now: the menu
        // opens first, so no sideways turns are taken.
        let item = self
            .tier_row_menu_item(row_index, label)
            .map_err(|why| format!("{label} for {row_prefix:?}: {why}"))?;
        Ok((item, 0))
    }

    /// Films the step "Open it" of the Open lesson: File > Open on the file the lesson's Save step
    /// wrote, which the picker answers with.
    pub(super) fn open_saved_design(&mut self) -> Result<(), String> {
        let path = output_path(&self.id, SAVED_DESIGN);
        if !path.is_file() {
            return Err(format!(
                "File > Open: the saved design {} is missing",
                path.display()
            ));
        }
        self.ensure_design_place()?;
        harness_support::queue_picker_path(path);
        let file = targets::file_button(&self.view()).ok_or("File button is missing")?;
        self.click_and_invoke(&file)?;
        self.hold(pacing::MENU_HOLD)?;
        let open = targets::menu_item(&self.view(), "Open").ok_or("File > Open is missing")?;
        self.click_and_invoke(&open)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            harness_support::pending_picker_answers() == 0
        }) {
            return Err("File > Open did not consume its picker path".to_owned());
        }
        let editor = self.ui.global::<EditorModel>();
        if !pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            editor.get_has_design() && !editor.get_solve_running()
        })? {
            return Err(
                "File > Open consumed the picker path but the design did not finish loading".into(),
            );
        }
        Ok(())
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

    /// Waits for the clicked row's design to open by itself (the selection rests 250 ms first),
    /// or, when the open design has unsaved changes (`held_back`) and the row is shown view-only,
    /// clicks Edit This Design on the view-only line and answers the unsaved-changes question
    /// when the editor asks it.
    fn load_selected_design(&mut self, held_back: bool) -> Result<(), String> {
        if !held_back {
            pump(400);
            return Ok(());
        }
        // The click is judged when the selection has rested 250 ms. Only then is the row shown
        // view-only and Edit This Design on screen.
        let viewport = self.ui.global::<ViewportModel>();
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            viewport.get_view_only_reason() == 1
        }) {
            return Err(format!(
                "the clicked library row was not shown view-only although the open design has unsaved changes (view-only reason {})",
                viewport.get_view_only_reason()
            ));
        }
        pump(60);
        self.click_edit_this_design()
    }

    /// Finishes a click on a Catalog card for a lesson that waits for the design to open: the
    /// selection rests 250 ms before the click is judged, and when the open design has unsaved
    /// changes (`view_only_reason` 1) the row is shown view-only, so Edit This Design opens it.
    /// Any other state has opened the design by itself.
    pub(crate) fn finish_library_open(&mut self) -> Result<(), String> {
        pump(400);
        if self.ui.global::<ViewportModel>().get_view_only_reason() == 1 {
            return self.click_edit_this_design();
        }
        Ok(())
    }

    /// Clicks "Edit This Design" on the line above the tier list of a library design shown
    /// view-only (the command bar is not on screen then), and answers the editor's
    /// unsaved-changes question with its own Discard button, as a learner would.
    pub(crate) fn click_edit_this_design(&mut self) -> Result<(), String> {
        // The line stands above the library design's own steps, which the Tiers tab shows once
        // the picture is that design's (`view_owner` 2). Its file is read and solved off the UI
        // thread first, so that is later than the row being held view-only.
        let viewport = self.ui.global::<ViewportModel>();
        if !pacing::wait_real(pacing::START_TIMEOUT, || {
            viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == 1
        }) {
            return Err(format!(
                "the library design was not shown view-only with its own steps (picture owner {}, view-only reason {})",
                viewport.get_view_owner(),
                viewport.get_view_only_reason()
            ));
        }
        pump(60);
        let view = self.view();
        let edit = targets::role_label(
            &view,
            "Edit This Design",
            AccessibleRole::Button,
            Some("LibraryTiersView"),
        )
        .or_else(|| targets::run_label(&view, "Edit This Design"))
        .ok_or("Edit This Design is missing on the view-only line above the tier list")?;
        self.click_and_invoke(&edit)?;
        pump(150);
        if self.ui.global::<EditorModel>().get_unsaved_dialog_open() {
            self.hold(pacing::RESULT_HOLD)?;
            let discard = self.scoped_button("ConfirmActionDialog", "Discard")?;
            self.click_and_invoke(&discard)?;
            pump(100);
        }
        Ok(())
    }

    /// Waits for the loaded design to show a tier with a meet its file stated; whether it did.
    fn wait_for_imported_meet(&mut self) -> Result<bool, String> {
        let editor = self.ui.global::<EditorModel>();
        pacing::wait_lapse(&mut self.rec, LOAD_TIMEOUT, || {
            editor.get_has_design()
                && !editor.get_solve_running()
                && editor
                    .get_tiers()
                    .iter()
                    .any(|row| !row.imported_meet_text.is_empty() && row.constraint_kind == 2)
        })
    }
}
