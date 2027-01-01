//! Explicit presentation actions, keyed by stable tutorial identity and step index.
//! Goals observe these actions; they are never decomposed into substitute edits.
//!
//! The registry is `script_table::ACTIONS` (guide id, step, action). `pure_tables::SCRIPTED` is
//! the typed list of the same steps (guide id, step, title), checked against the catalogue, and
//! a constant assertion makes the two agree at compile time.
use crate::{
    debug_log,
    director::Film,
    pacing,
    settle_rules::{LibraryStep, check_library_steps},
};
use pleochroma_cut::{
    harness_lessons::reading::{Reading, look_note, reading_step},
    harness_routes::{cutting, reading::reading_route, table::Step},
};
use pleochroma_editor::guide::{FacetAction, TierAction};
use script_table::Run;
use uiprobe::recording::pacing::{CAPTION_LINES, CAPTION_WIDTH, cues, reading_time};

mod actions;
mod annotation_routes;
mod batch_routes;
mod chip_routes;
mod crystal_axis_routes;
mod cutting_routes;
mod key_routes;
mod lesson_routes;
mod manual_tier_routes;
mod manual_view_routes;
mod open_routes;
mod optical_routes;
mod palette;
mod paths_routes;
mod pick_routes;
mod planner_routes;
mod script_table;
/// The pure tables that pin the scripted steps to the catalogue.
pub use pleochroma_cut::harness_lessons::pure_tables;
mod render_effect_routes;
mod render_jobs_routes;
mod setup_routes;
mod table_routes;
mod tuning_routes;
mod viewport_overlays;
mod welcome_routes;

/// Whether the registry of guide `id` runs the steps the library defines for it; checked
/// before the guide is filmed.
///
/// # Errors
///
/// The first step that runs something else.
pub fn check_library_rows(id: &str) -> Result<(), String> {
    let rows: Vec<(usize, Option<LibraryStep>)> = script_table::all_actions()
        .filter(|row| row.id == id)
        .map(|row| match row.run {
            Run::Film(_) => (row.at, None),
            Run::Library(step) => (row.at, Some(step)),
        })
        .collect();
    check_library_steps(id, &rows)
}

impl Film<'_> {
    /// Use the same visible controls and result checks as the explicit tier scripts.
    pub(crate) fn film_tier_action(&mut self, action: &TierAction) -> Result<(), String> {
        match action {
            TierAction::Facet { tier, action } => {
                let tier = tier.trim();
                match action {
                    FacetAction::Add(text) => self.add_chip_facet(tier, text),
                    FacetAction::Remove(at) => self.remove_chip(tier, *at, false),
                    FacetAction::RemoveDetached(at) => self.remove_chip(tier, *at, true),
                    FacetAction::Detach(at) => self.detach_chip(tier, *at),
                    FacetAction::Rotate(teeth) => self.rotate_chips(tier, *teeth),
                    FacetAction::Mirror => self.mirror_chips(tier),
                }
            }
            TierAction::AdoptOne => self.adopt_one_imported_tier(),
            TierAction::PinSolved(tier) => self.pin_solved_depth(tier.trim()),
            TierAction::SelectPair([a, b]) => cutting::tick_pair(self, [a, b]),
            TierAction::OffsetSelected {
                tiers: [a, b],
                degrees,
            } => self.offset_ticked_tiers([a, b], *degrees),
            TierAction::DeleteSelected([a, b]) => self.delete_ticked_tiers([a, b]),
        }
    }

    /// Returns false only when this step has no explicit script in this registry. Every row of
    /// `script_table::ACTIONS` is listed, with its step title, in `pure_tables::SCRIPTED` (a
    /// constant assertion enforces it), and the director checks the list against the catalogue
    /// before it films.
    pub(crate) fn explicit_script(&mut self, n: usize) -> Result<bool, String> {
        debug_log::route_script(&self.id, n);
        if self.film_reading_step(n)? {
            return Ok(true);
        }
        if self.id == "viewing-optical-diagnostics" {
            optical_routes::drive(self, n)?;
            return Ok(true);
        }
        // The Rough Planner in-depth lessons: every step is routed by `planner_routes.rs`.
        if self.id.starts_with("library-planner-") {
            planner_routes::drive(self, n)?;
            return Ok(true);
        }
        // The Explore Paths lesson: every step is routed by `paths_routes.rs`.
        if paths_routes::handles(&self.id) {
            paths_routes::drive(self, n)?;
            return Ok(true);
        }
        // The Crystal Axis lessons: every step is routed by `crystal_axis_routes.rs`.
        if crystal_axis_routes::handles(&self.id) {
            crystal_axis_routes::drive(self, n)?;
            return Ok(true);
        }
        // The render-effects lessons: every step is routed by `render_effect_routes.rs`.
        if render_effect_routes::handles(&self.id) {
            render_effect_routes::drive(self, n)?;
            return Ok(true);
        }
        // The color variant lessons: every step is routed by `color_variant_routes.rs`.
        if crate::event_extras::handles_color_variants(&self.id) {
            self.film_color_variants(n)?;
            return Ok(true);
        }
        // The one registry: `script_table::ACTIONS` is the dispatch, and a constant assertion
        // keeps it equal to `pure_tables::SCRIPTED`.
        let Some(row) = script_table::all_actions().find(|row| row.id == self.id && row.at == n)
        else {
            debug_log::drop_route();
            return Ok(false);
        };
        match row.run {
            Run::Film(action) => action(self, n)?,
            Run::Library(step) => self.film_library_step(step)?,
        }
        Ok(true)
    }

    /// Works the reading step `n`; `false` when the step has no row or is filmed by its
    /// module.
    fn film_reading_step(&mut self, n: usize) -> Result<bool, String> {
        let title = self.step_title(n)?;
        let Some(row) = reading_step(&self.id, &title) else {
            return Ok(false);
        };
        match row.act {
            Reading::Filmed => return Ok(false),
            Reading::Look(why) => {
                let note = look_note(&self.id, n, why);
                self.note_once(&format!("reading-step-{n}"), note);
            }
            Reading::Do(route) => {
                if route.in_side_panel() {
                    self.clear_guide_off_side_panel()?;
                }
                let lesson = self.id.clone();
                let step = Step {
                    lesson: &lesson,
                    title: &title,
                };
                reading_route(route)(self, step)?;
            }
        }
        self.hold(pacing::RESULT_HOLD)?;
        Ok(true)
    }

    /// A step that only points at work outside the recording: the chapter and its caption.
    pub(super) fn film_external_follow_up(
        &mut self,
        key: &str,
        chapter: &str,
        caption: &str,
    ) -> Result<(), String> {
        self.rec.chapter(chapter);
        self.note_once(
            key,
            format!("External follow-up is described but not recorded: {caption}"),
        );
        for cue in cues(chapter, &[caption.to_owned()], CAPTION_WIDTH, CAPTION_LINES) {
            self.rec.caption(&cue);
            self.hold(reading_time(cue.split_whitespace().count()))?;
        }
        Ok(())
    }
}
