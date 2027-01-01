//! The zone callbacks: typed edits, locks, suggestions, marks and refinement.

use super::{
    super::{flow::BoundaryMarks, state::State},
    ChromophoreCatalogue, Host, Rc, ShapeKind, ZoneEdit, fitwork, push_all, set_error, set_status,
    settle::{ready_to_start, settled},
    spawn_job,
    trace_cache::{CacheBound, trace_cache_dir},
    view_model, zone_rows,
};
use pleochroma_editor::material_reference::text::count_text;
use slint::Model as _;
use std::fmt::Write as _;

// --- Zones -----------------------------------------------------------------------------------

/// Applies a typed edit, selecting zone `select` when it was taken. Returns whether it was.
fn apply_edit(host: &Rc<Host>, edit: &ZoneEdit, select: Option<usize>) -> bool {
    let result = view_model::change_inputs(host, |state| {
        let result = state.apply_zone_edit(edit);
        if let (Ok(_), Some(zone)) = (&result, select) {
            state.selected_zone = zone;
        }
        result
    });
    match result {
        Ok(_) => true,
        Err(error) => {
            set_error(host, &format!("The zone edit was refused: {error}"));
            false
        }
    }
}

/// Takes back the newest zone edit (a typed value, an added or removed zone, or a whole drag of a
/// 3D handle in the Rough Planner's view).
pub(super) fn undo_zone_edit(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    if !view_model::change_inputs(host, State::undo_zone_edit) {
        set_status(host, "No zone edit to undo.");
    }
}

fn add_zone_shape(host: &Rc<Host>, shape: pleochroma::optics::zoning::ZoneShape) {
    let result = view_model::change_inputs(host, |state| state.add_zone(shape));
    if let Err(error) = result {
        set_error(host, &format!("The zone edit was refused: {error}"));
    }
}

pub(super) fn add_zone(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        return;
    }
    let Some(kind) = ShapeKind::from_index(index) else {
        return;
    };
    if refuse_full_list(host) {
        return;
    }
    let reach = host.state.borrow().rough_reach();
    add_zone_shape(
        host,
        zone_rows::default_shape(kind, reach.anchor, reach.extent_mm),
    );
}

pub(super) fn remove_zone(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        return;
    }
    let Ok(zone) = usize::try_from(index) else {
        return;
    };
    if zone == 0 {
        return;
    }
    apply_edit(host, &ZoneEdit::Remove { zone }, Some(0));
}

pub(super) fn select_zone(host: &Rc<Host>, index: i32) {
    if !settled(host) {
        return;
    }
    host.state.borrow_mut().selected_zone = usize::try_from(index).unwrap_or(0);
    view_model::push_zones(host);
}

/// Keeps what is typed in a parameter box in its row, where the next action reads it, also
/// when the box is gone. This runs on every key: nothing is parsed or drawn anew.
pub(super) fn param_edited(host: &Rc<Host>, row: i32, text: &str) {
    let Ok(row) = usize::try_from(row) else {
        return;
    };
    let rows = host.window.get_param_rows();
    if let Some(mut entry) = rows.row_data(row) {
        entry.value = text.into();
        rows.set_row_data(row, entry);
    }
}

pub(super) fn toggle_lock(host: &Rc<Host>, row: i32) {
    if !settled(host) {
        return;
    }
    let Ok(row) = usize::try_from(row) else {
        return;
    };
    let edit = {
        let state = host.state.borrow();
        let zone = state.selected_zone;
        zone_rows::parameter_of_row(&state.geometry_or_empty(), zone, row).map(|parameter| {
            if state.locks.is_locked(zone, parameter) {
                ZoneEdit::Unlock { zone, parameter }
            } else {
                ZoneEdit::Lock { zone, parameter }
            }
        })
    };
    if let Some(edit) = edit {
        // A lock is not a change of the geometry: the fit stays. It is an Undo step.
        let result = host.state.borrow_mut().apply_lock_change(&edit);
        if let Err(error) = result {
            set_error(host, &format!("The lock was refused: {error}"));
        }
    }
    view_model::push_zones(host);
}

/// A job's setup as the UI thread builds it: the fit setup for the worker, plus the
/// trace-cache bounding the worker runs before its step.
pub(super) struct JobSetup {
    pub(super) setup: fitwork::FitSetup,
    cache: CacheBound,
}

impl JobSetup {
    /// Runs the job's worker step: bounds the trace cache on this worker thread, then runs
    /// `work`. Both run on the thread that calls this -- the job's worker in production.
    pub(super) fn on_worker<T>(&self, work: impl FnOnce() -> T) -> T {
        self.cache.bound();
        work()
    }
}

/// The host species picked in the window, when the list is shown.
fn picked_host(host: &Host) -> Option<String> {
    if !crate::gui::zoning_ui::host_picker_visible() {
        return None;
    }
    usize::try_from(host.window.get_host_index())
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| ChromophoreCatalogue::global().hosts.get(i))
        .map(|h| h.id.clone())
}

/// Builds the fit setup and the trace-cache bounding for a job from the wizard's state, on the
/// UI thread. Nothing is read from or deleted in the cache folder
/// here: the sweep and eviction run on the job's worker.
pub(super) fn current_setup(host: &Rc<Host>) -> Result<JobSetup, String> {
    let host_id = picked_host(host);
    job_setup(
        &mut host.state.borrow_mut(),
        host_id,
        CacheBound::for_dir(trace_cache_dir()),
    )
}

/// [`current_setup`] for a step that traces nothing: no cache folder, so nothing is swept.
fn current_plain_setup(host: &Rc<Host>) -> Result<fitwork::FitSetup, String> {
    let host_id = picked_host(host);
    plain_setup(&mut host.state.borrow_mut(), host_id)
}

/// The fit setup from the wizard's state, without a cache folder.
pub(super) fn plain_setup(
    state: &mut State,
    host_id: Option<String>,
) -> Result<fitwork::FitSetup, String> {
    state.fit_setup(None, host_id)
}

/// Builds a job's setup from the wizard's state: the fit setup
/// (which names the cache folder) and the trace-cache bounding its worker runs. Reads no file
/// and deletes nothing: the sweep and eviction run later, on the job's worker thread.
pub(super) fn job_setup(
    state: &mut State,
    host_id: Option<String>,
    cache: CacheBound,
) -> Result<JobSetup, String> {
    let mut setup = plain_setup(state, host_id)?;
    setup.cache_dir = Some(cache.dir().to_path_buf());
    Ok(JobSetup { setup, cache })
}

pub(super) fn suggest_zones(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    let setup = match current_plain_setup(host) {
        Ok(setup) => setup,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    // Suggestions come from what a fit leaves unexplained, never from the photos alone: the
    // stone's own faces would be read as zones (`fitwork::suggest`).
    let fit = host.state.borrow().fit_output().cloned();
    let Some(fit) = fit else {
        set_status(
            host,
            "Run Start Fit first: suggestions come from what a fit leaves unexplained.",
        );
        return;
    };
    spawn_job(
        host,
        "Looking for color boundaries...",
        move |cancel, _| fitwork::suggest(&setup, &fit.fit, &cancel),
        |host, result| {
            // The earlier list goes first, so a failure never leaves old suggestions.
            let taken = host.state.borrow_mut().replace_suggestions(result);
            match taken {
                Ok(0) => set_status(host, "No clear color boundary was found."),
                Ok(_) => set_status(
                    host,
                    "Suggestions found. They are starting points, check them against the photos.",
                ),
                Err(message) => set_error(host, &message),
            }
            view_model::push_zones(host);
        },
    );
}

/// Says why no further zone can be added. Returns whether none can.
fn refuse_full_list(host: &Host) -> bool {
    let full = host.state.borrow().zones_full();
    if let Some(message) = full {
        set_error(host, message);
    }
    full.is_some()
}

pub(super) fn accept_suggestion(host: &Rc<Host>, index: i32) {
    if !settled(host) || refuse_full_list(host) {
        return;
    }
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let result = view_model::change_inputs(host, |state| state.accept_suggestion(index));
    if let Err(error) = result {
        set_error(host, &format!("The zone edit was refused: {error}"));
    }
}

pub(super) fn marks_undo(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    {
        let mut state = host.state.borrow_mut();
        let view = state.active_view;
        state.marks.undo(view);
    }
    view_model::push_canvas(host);
    view_model::push_zones(host);
}

pub(super) fn marks_clear(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    {
        let mut state = host.state.borrow_mut();
        state.marks.clear();
        state.pending_first = None;
    }
    view_model::push_canvas(host);
    view_model::push_zones(host);
}

pub(super) fn marks_fit(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    let Some(kind) = ShapeKind::from_index(host.window.get_mark_kind_index()) else {
        return;
    };
    // Before the marks are read: a first boundary is not kept for a zone that cannot be added.
    if refuse_full_list(host) {
        return;
    }
    let needs_second = matches!(kind, ShapeKind::Slab | ShapeKind::Sector);
    // Reading takes nothing: the marks are spent only once the zone was located.
    let boundaries = host.state.borrow().boundary_marks(needs_second);
    let (first, second) = match boundaries {
        BoundaryMarks::TooFew => {
            set_error(host, "Mark the boundary in at least two views first.");
            return;
        }
        BoundaryMarks::NeedSecond(lines) => {
            host.state.borrow_mut().keep_first_boundary(lines);
            set_status(
                host,
                "First boundary kept. Mark the second boundary and press Fit Zone again.",
            );
            view_model::push_canvas(host);
            view_model::push_zones(host);
            return;
        }
        BoundaryMarks::Ready { first, second } => (first, second),
    };
    let setup = match current_plain_setup(host) {
        Ok(setup) => setup,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let sides = fitwork::prism_sides(host.window.get_prism_sides_index());
    spawn_job(
        host,
        "Locating the marked boundary...",
        move |cancel, _| {
            fitwork::zone_from_marks(&setup, kind, sides, &first, &second, &cancel)
        },
        marks_done,
    );
}

/// Takes the answer of "Fit Zone".
pub(super) fn marks_done(host: &Rc<Host>, result: Result<fitwork::MarkedZone, String>) {
    match result {
        Ok(marked) => {
            let taken = view_model::change_inputs(host, |state| {
                state.take_marked_zone(marked.shape)
            });
            match taken {
                Ok(()) => set_status(
                    host,
                    &format!("Zone added from the marks ({}).", marked.quality),
                ),
                Err(error) => set_error(
                    host,
                    &format!("The zone edit was refused: {error}. Your marks are kept."),
                ),
            }
        }
        Err(message) => set_error(host, &message),
    }
}

/// The status line after a refinement: its rounds, its misfit before and after, and the zones
/// that left the stone's surface.
fn refined_text(rounds: usize, misfit: [f64; 2], detached: &[usize]) -> String {
    let [before, after] = misfit;
    let mut text = format!(
        "Geometry refined in {}: misfit {before:.0} to {after:.0}. Run the fit again.",
        count_text(rounds, "round", "rounds")
    );
    match detached {
        [] => {}
        [zone] => {
            // Writing to a `String` cannot fail.
            let _ = write!(
                text,
                " Zone {zone} no longer meets the stone's surface: it has moved off the stone or swallows it. Move it back or undo the refinement."
            );
        }
        [others @ .., last] => {
            let others: Vec<String> = others.iter().map(ToString::to_string).collect();
            // Writing to a `String` cannot fail.
            let _ = write!(
                text,
                " Zones {} and {last} no longer meet the stone's surface: they have moved off the stone or swallow it. Move them back or undo the refinement.",
                others.join(", ")
            );
        }
    }
    text
}

pub(super) fn refine(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    let (geometry, locks) = {
        let state = host.state.borrow();
        (state.geometry_or_empty(), state.locks.clone())
    };
    if geometry.zones.is_empty() {
        set_error(host, "Add a zone first: there is no geometry to refine.");
        return;
    }
    let job = match current_setup(host) {
        Ok(job) => job,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let iterations = host.state.borrow().inputs.iterations;
    let options = zone_rows::refine_options(iterations);
    spawn_job(
        host,
        "Refining the zone geometry...",
        move |cancel, sink| {
            job.on_worker(|| {
                fitwork::run_refine(&job.setup, &geometry, &locks, &options, &cancel, &mut |p| {
                    sink(
                        format!(
                            "Refining the zones: round {} of up to {iterations}",
                            p.iteration + 1
                        ),
                        (p.iteration as f32 / iterations as f32).min(1.0),
                    );
                })
            })
        },
        |host, result| {
            match result {
                Ok(refined) => {
                    let text = refined_text(
                        refined.iterations,
                        [refined.chi2_before, refined.chi2_after],
                        &refined.detached_zones,
                    );
                    // One Undo step with the geometry it replaces, as the text promises.
                    host.state.borrow_mut().adopt_refined(refined.zoned);
                    set_status(host, &text);
                }
                Err(message) => set_error(host, &message),
            }
            push_all(host);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{marks_done, push_all, refined_text, set_error};
    use crate::gui::rough_colour::wizard::{
        fitwork::MarkedZone,
        state::State,
        test_fixtures::{Planner, wizard},
        zone_rows::{ShapeKind, default_shape},
    };
    use glam::DVec3;
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneSuggestion;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;

    const FULL: &str =
        "The stone has four zones already, the most a fit can take. Remove one first.";

    fn with_zones(count: usize) -> State {
        let mut state = State::new();
        for _ in 0..count {
            state
                .add_zone(default_shape(ShapeKind::HalfSpace, DVec3::ZERO, 12.0))
                .expect("room for a zone");
        }
        state.marks.resize(2);
        state.marks.click(0, [1.0, 1.0]);
        state.marks.click(1, [2.0, 2.0]);
        state
    }

    fn marked() -> MarkedZone {
        MarkedZone {
            shape: default_shape(ShapeKind::Slab, DVec3::ZERO, 12.0),
            quality: "rms 0.08 mm".into(),
        }
    }

    #[test]
    fn a_refinement_says_how_many_rounds_it_took() {
        const AFTER: &str = "misfit 120 to 80. Run the fit again.";
        assert_eq!(
            refined_text(1, [120.4, 80.0], &[]),
            format!("Geometry refined in 1 round: {AFTER}")
        );
        assert_eq!(
            refined_text(2, [120.4, 80.0], &[2]),
            format!(
                "Geometry refined in 2 rounds: {AFTER} Zone 2 no longer meets the stone's surface: it has moved off the stone or swallows it. Move it back or undo the refinement."
            )
        );
        for (detached, named) in [(&[2, 3][..], "2 and 3"), (&[1, 2, 3][..], "1, 2 and 3")] {
            assert_eq!(
                refined_text(3, [120.4, 80.0], detached),
                format!(
                    "Geometry refined in 3 rounds: {AFTER} Zones {named} no longer meet the stone's surface: they have moved off the stone or swallow it. Move them back or undo the refinement."
                )
            );
        }
    }

    #[test]
    fn accepting_a_suggestion_updates_the_window() {
        on_ui_thread(|| {
            let suggestion = |score: f64| ZoneSuggestion {
                shape: default_shape(ShapeKind::Cylinder, DVec3::ZERO, 12.0),
                score,
                views_supporting: 2,
                rms_mm: 0.1,
                boundary_points: 10,
                labels: [0, 1],
                target_label: 0,
                target_centre: [0.0; 3],
            };
            let mut state = State::new();
            state.suggestions = vec![suggestion(0.5), suggestion(0.4)];
            let host = wizard(&Planner::default(), state);
            push_all(&host);
            let w = &host.window;
            assert_eq!(w.get_suggestions().row_count(), 2);
            let zones = w.get_zone_rows().row_count();

            w.invoke_accept_suggestion(0);
            assert_eq!(w.get_suggestions().row_count(), 1);
            assert_eq!(w.get_zone_rows().row_count(), zones + 1);

            for index in [7, -1] {
                w.invoke_accept_suggestion(index);
                assert_eq!(w.get_suggestions().row_count(), 1, "index {index}");
                assert_eq!(w.get_zone_rows().row_count(), zones + 1, "index {index}");
            }
        });
    }

    #[test]
    fn the_window_says_what_became_of_the_marks() {
        on_ui_thread(|| {
            let host = wizard(&Planner::default(), with_zones(3));
            marks_done(&host, Ok(marked()));
            assert_eq!(
                host.window.get_status_text().as_str(),
                "Zone added from the marks (rms 0.08 mm)."
            );

            let host = wizard(&Planner::default(), with_zones(4));
            marks_done(&host, Ok(marked()));
            assert_eq!(
                host.window.get_error_text().as_str(),
                "The zone edit was refused: 5 zones given, at most 4 are allowed. Your marks are kept."
            );
            assert_eq!(host.state.borrow().marks.polylines().len(), 2);

            marks_done(&host, Err("The marks could not be located: x".into()));
            assert_eq!(
                host.window.get_error_text().as_str(),
                "The marks could not be located: x"
            );
            assert_eq!(host.state.borrow().marks.polylines().len(), 2);

            host.state.borrow_mut().suggestions = vec![ZoneSuggestion {
                shape: default_shape(ShapeKind::Cylinder, DVec3::ZERO, 12.0),
                score: 0.5,
                views_supporting: 2,
                rms_mm: 0.1,
                boundary_points: 10,
                labels: [0, 1],
                target_label: 0,
                target_centre: [0.0; 3],
            }];
            let w = &host.window;
            let calls: [&dyn Fn(); 4] = [
                &|| {
                    w.set_mark_kind_index(0);
                    w.invoke_marks_fit();
                },
                &|| {
                    w.set_mark_kind_index(1);
                    w.invoke_marks_fit();
                },
                &|| w.invoke_add_zone(0),
                &|| w.invoke_accept_suggestion(0),
            ];
            for call in calls {
                set_error(&host, "");
                call();
                assert_eq!(host.window.get_error_text().as_str(), FULL);
                let state = host.state.borrow();
                assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(4));
                assert!(state.job.is_none() && state.pending_first.is_none());
                assert_eq!(state.marks.polylines().len(), 2);
                assert_eq!(state.suggestions.len(), 1);
            }
        });
    }
}
