//! The fit, compare, accept and export callbacks.

use super::{
    super::state::{LoadedColour, ShownFit, comparable, compare_pictures, space_note},
    FitClock, FitOutput, Host, Instant, PathBuf, PickerKind, PickerRequest, PreparedView, Rc,
    ReportImage, ReportInput, ResampledImage, RoughColour, State, Step, commit_point, compare, current_setup,
    fitwork, on_host, pick, push_all, refresh_from_planner, refuse_while_busy, report, set_error,
    set_status,
    settle::{ready_to_start, settled},
    spawn_commit_job, spawn_job, sync_plan_id, view_model,
};
use crate::{
    gui::rough_colour::{
        accept_guard::{self, AcceptError, FitWrite, StoredConflict, check_plan_mesh},
        wizard::{flow::setup_lines, question::Question},
    },
    gui::vault_desk::Vault,
    local_time::WallClock,
};
use pleochroma_cut_core::rough_plan::colour_fit::solve::FitSetupRecord;
use pleochroma_editor::material_reference::text::count_text;
use pleochroma_vault::model::zoning::ColourRevision;
use slint::ComponentHandle as _;
use std::sync::{Arc, atomic::AtomicBool};

// --- Fit -------------------------------------------------------------------------------------

pub(super) fn start_fit(host: &Rc<Host>) {
    if !ready_to_start(host) {
        return;
    }
    set_error(host, "");
    let job = match current_setup(host) {
        Ok(job) => job,
        Err(message) => {
            set_error(host, &message);
            return;
        }
    };
    let geometry = host.state.borrow().geometry_or_empty();
    let search = fitwork::searches_roughness(&job.setup);
    // The settings the fit is made with: the report states these.
    let settings = host.state.borrow().capture_fit_settings(&job.setup);
    spawn_job(
        host,
        "Fitting the colors...",
        move |cancel, sink| {
            let mut clock = FitClock::new(search);
            job.on_worker(|| {
                fitwork::run_fit(&job.setup, &geometry, &cancel, &mut |p| {
                    let (line, overall) = clock.report(Instant::now(), p.stage, p.fraction);
                    sink(line, overall);
                })
            })
        },
        move |host, result| match result {
            Ok(output) => fit_done(host, output, settings),
            Err(message) => {
                set_error(host, &message);
                push_all(host);
            }
        },
    );
}

fn fit_done(host: &Rc<Host>, mut output: FitOutput, settings: Option<FitSetupRecord>) {
    let prompt = compare::zoned_prompt(&output.fit).is_some();
    {
        let mut state = host.state.borrow_mut();
        state.geometry = Some(output.zoned.clone());
        // What was made from the fit before goes with it.
        state.forget_fit();
        output.fit.setup = settings;
        state.show_fit(ShownFit {
            output: Arc::new(output),
            accepted: false,
        });
        state.step = Step::Compare;
        state.forget_overlay();
    }
    set_status(
        host,
        if prompt {
            "Fit done. The residual looks structured: the stone may be zoned."
        } else {
            "Fit done. Compare the render with the photos."
        },
    );
    push_all(host);
}

// --- Compare ---------------------------------------------------------------------------------

pub(super) fn compare_clicked(host: &Rc<Host>, click: [f32; 2], pane: [f32; 2]) {
    let (image, old) = {
        let state = host.state.borrow();
        let image = state
            .prepared
            .get(state.active_view)
            .and_then(Option::as_ref)
            .map(|p| [p.grid.width as f32, p.grid.height as f32]);
        (image, state.compare_centre)
    };
    let zoom = host.window.get_compare_zoom();
    let Some(new) = compare::centre_after_click(old, zoom, click, pane, image) else {
        return;
    };
    host.state.borrow_mut().compare_centre = new;
    view_model::push_compare(host);
}

// --- Accept and export -----------------------------------------------------------------------

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// The report's date line, as the clock on the wall shows it.
fn date_line(now: WallClock) -> String {
    format!("Created on {} at {}.", now.date_text(), now.time_text())
}

pub(super) fn accept_result(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    store_fit(host, false);
}

/// "Replace It": the fit is stored over exactly the data the question was about. A further
/// change in between ends in the same question.
pub(in crate::gui::rough_colour::wizard) fn replace_stored(
    host: &Rc<Host>,
    conflict: StoredConflict,
) {
    {
        let mut state = host.state.borrow_mut();
        state.loaded_colour = Some(LoadedColour {
            revision: *conflict.current,
            plan_saved: false,
        });
        state.colour_conflict = false;
    }
    store_fit(host, true);
}

/// Whether the cached views the window does not hold stay. They do for a restored fit that is
/// accepted unchanged; after "Replace It" the stored views belong to another color.
const fn keeps_stored_photos(has_render: bool, replacing: bool) -> bool {
    !has_render && !replacing
}

/// The prepared views the fit used, shared with the job that stores them. A prepared view left
/// out of the fit is not kept.
fn fitted_views(
    prepared: &[Option<Arc<PreparedView>>],
    fitted: &[usize],
) -> Vec<Arc<PreparedView>> {
    prepared
        .iter()
        .flatten()
        .filter(|view| fitted.contains(&view.view))
        .cloned()
        .collect()
}

/// The working image of each view with its combined mask, as it is cached with the color. A
/// view whose number does not fit the library's is left out.
fn images_to_store(views: &[Arc<PreparedView>]) -> Vec<(u32, ResampledImage)> {
    views
        .iter()
        .filter_map(|prepared| {
            let view = u32::try_from(prepared.view).ok()?;
            let mut image = prepared.observed.clone();
            image.mask = prepared.combined_mask().clone();
            Some((view, image))
        })
        .collect()
}

/// What the click hands to the store job: pointers and numbers.
struct AcceptWork {
    plan_id: i64,
    mesh_id: u64,
    views: Vec<Arc<PreparedView>>,
    output: Arc<FitOutput>,
    loaded: Option<LoadedColour>,
    /// "Replace It": the stored views belong to another color.
    replacing: bool,
}

/// The store job: builds the pictures to store and writes them with the color of the fit.
fn write_fit(
    vault: &Vault,
    work: AcceptWork,
    cancel: &AtomicBool,
) -> Result<ColourRevision, AcceptError> {
    let AcceptWork {
        plan_id,
        mesh_id,
        views,
        output,
        loaded,
        replacing,
    } = work;
    commit_point(cancel)?;
    let mut photos = Vec::with_capacity(views.len());
    for view in &views {
        commit_point(cancel)?;
        photos.extend(images_to_store(std::slice::from_ref(view)));
    }
    let colour = RoughColour::new(output.zoned.clone(), &output.fit, now_seconds())
        .map_err(|e| format!("Could not store the color: {e}"))?;
    let fit = FitWrite {
        plan_id,
        colour,
        photos,
        keep_cached: keeps_stored_photos(output.has_render(), replacing),
        loaded,
    };
    // A Cancel is checked between every phase, the last time right before the write. The saved
    // plan must still exist and be the plan of the mesh that was fitted; the write refuses a
    // plan that changed after this check.
    accept_guard::write_fit(vault, fit, cancel, |payload| {
        check_plan_mesh(
            crate::gui::rough_plan::stored_plan_mesh_id(payload)?,
            mesh_id,
        )
    })
}

fn store_fit(host: &Rc<Host>, replacing: bool) {
    // A running step may be about to change the fit.
    if refuse_while_busy(host) {
        return;
    }
    // The fitted rough and plan are read before any sync: a sync would overwrite them with the
    // planner's, and the mismatch would go unseen.
    let live = (host.link.context)();
    // A statement of its own: the borrow ends before the refresh writes the state.
    let mismatch = host.state.borrow().accept_mismatch(live.as_ref());
    if let Some(message) = mismatch {
        // The planner holds another rough or plan than the fit was made for: nothing is stored,
        // and the refresh forgets the work that belonged to the earlier one.
        refresh_from_planner(host, Some(message));
        return;
    }
    sync_plan_id(host);
    let (plan_id, mesh_id, output, views) = {
        let state = host.state.borrow();
        let (Some(plan_id), Some(output)) = (
            state.context.as_ref().and_then(|c| c.plan_id),
            state.fit_output().cloned(),
        ) else {
            drop(state);
            set_error(
                host,
                "Save the plan in the Rough Planner first, then accept.",
            );
            return;
        };
        let views = fitted_views(&state.prepared, &output.fit.chosen_fit().view_ids);
        let mesh_id = state.context.as_ref().map_or(0, |c| c.mesh_id);
        (plan_id, mesh_id, output, views)
    };
    let work = AcceptWork {
        plan_id,
        mesh_id,
        views,
        output,
        loaded: host.state.borrow().loaded_colour.clone(),
        replacing,
    };
    let vault = host.link.vault.clone();
    spawn_commit_job(
        host,
        "Storing the rough color...",
        move |cancel, _| write_fit(&vault, work, &cancel),
        // The library changed, whether or not the window can still take the answer.
        move |host, stored: &ColourRevision| {
            host.state.borrow_mut().note_stored(plan_id, stored.clone());
            // The planner's previews and "Use Color" pick the new color up.
            crate::gui::rough_plan::colour_stored();
        },
        accept_done,
    );
}

/// Takes the answer of the store job.
fn accept_done(host: &Rc<Host>, result: Result<ColourRevision, AcceptError>) {
    match result {
        Ok(_) => {
            host.state.borrow_mut().mark_accepted();
            push_all(host);
            set_status(host, "Rough color stored with the saved plan.");
            crate::gui::keyboard_home::hidden(&host.window);
            let _ = host.window.hide();
        }
        Err(AcceptError::Stopped(message)) => {
            push_all(host);
            set_error(host, &message);
        }
        Err(AcceptError::Conflict(conflict)) => {
            {
                let mut state = host.state.borrow_mut();
                state.colour_conflict = true;
                state.question = Some(Question::ReplaceStored(conflict));
            }
            push_all(host);
        }
    }
}

/// What the report says about how its fit was made.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::gui::rough_colour) struct FitFacts {
    /// The rough's name.
    pub(in crate::gui::rough_colour) rough_name: String,
    /// The rig's name, `None` when the fit does not say.
    pub(in crate::gui::rough_colour) rig_name: Option<String>,
    /// The names of the views, by rig view index.
    pub(in crate::gui::rough_colour) view_names: Vec<String>,
    /// The notes about the masks.
    pub(in crate::gui::rough_colour) mask_notes: Vec<String>,
    /// The lines of the Setup section.
    pub(in crate::gui::rough_colour) setup_lines: Vec<String>,
}

/// The facts of the fit `shown`: what was recorded with it, so that nothing the window holds now
/// is stated for it. A fit stored without that record names its views by number, the masks of
/// the views that came from the plan's cache, and says that its settings are not stored.
#[must_use]
pub(in crate::gui::rough_colour) fn fit_facts(shown: &ShownFit, state: &State) -> FitFacts {
    let fit = &shown.output.fit;
    if let Some(record) = fit.setup.as_ref() {
        return FitFacts {
            rough_name: record.rough_name.clone(),
            rig_name: Some(record.rig_name.clone()),
            view_names: record.view_names.clone(),
            mask_notes: record.mask_notes.clone(),
            setup_lines: setup_lines(record),
        };
    }
    let views = fit
        .chosen_fit()
        .view_ids
        .iter()
        .max()
        .map_or(0, |&highest| highest + 1);
    FitFacts {
        rough_name: state
            .context
            .as_ref()
            .map_or_else(|| "Rough".to_owned(), |context| context.rough_name.clone()),
        rig_name: None,
        view_names: (1..=views).map(|number| format!("View {number}")).collect(),
        mask_notes: state.cached_mask_notes(),
        setup_lines: vec!["The settings of this fit are not stored with the plan.".to_owned()],
    }
}

pub(super) fn export_report(host: &Rc<Host>) {
    if !settled(host) {
        return;
    }
    if host.state.borrow().fit.is_none() {
        set_error(host, "Run the fit first.");
        return;
    }
    let request = PickerRequest {
        kind: PickerKind::PickFolder,
        title: Some("Choose a Folder for the Report".to_owned()),
        filters: Vec::new(),
        default_file_name: None,
        start_at: None,
    };
    pick(&host.window, request, |_, folder| {
        let Some(folder) = folder else {
            return;
        };
        on_host(|host| write_report(host, folder));
    });
}

pub(super) fn write_report(host: &Rc<Host>, folder: PathBuf) {
    // The folder dialog answers late: a step may be running by now.
    if !ready_to_start(host) {
        return;
    }
    let prepared = {
        let state = host.state.borrow();
        let Some(shown) = state.fit.as_ref() else {
            return;
        };
        let output = &shown.output;
        // The names, masks and settings of the fit, not of whatever the window holds now.
        let FitFacts {
            rough_name,
            rig_name,
            view_names,
            mask_notes,
            setup_lines: mut fit_lines,
        } = fit_facts(shown, &state);
        // The pictures are rasterised on the worker, which shares what they read.
        let mut picture_jobs = Vec::new();
        let mut picture_views = Vec::new();
        for (view, name) in view_names.iter().enumerate() {
            let Some(view_data) = state.prepared.get(view).and_then(Option::as_ref) else {
                continue;
            };
            if comparable(view_data, output) {
                if let Some(note) = space_note(view_data, state.calibrated_space().as_ref()) {
                    fit_lines.push(format!("{name}: {note}"));
                }
                picture_views.push(view);
                picture_jobs.push((view, name.clone(), Arc::clone(view_data)));
            }
        }
        let input_text = report::markdown(&ReportInput {
            rough_name: &rough_name,
            rig_name: rig_name.as_deref(),
            view_names: &view_names,
            fit: &output.fit,
            zoned: &output.zoned,
            mask_notes: &mask_notes,
            setup_lines: &fit_lines,
            date: &date_line(WallClock::now()),
            picture_views: &picture_views,
        });
        (
            input_text,
            picture_jobs,
            Arc::clone(output),
            state.calibrated_space(),
        )
    };
    let (text, picture_jobs, output, calibrated) = prepared;
    spawn_commit_job(
        host,
        "Writing the report...",
        move |cancel, _| {
            let mut images = Vec::with_capacity(picture_jobs.len() * 3);
            for (view, name, view_data) in &picture_jobs {
                commit_point(&cancel)?;
                let Some(pictures) = compare_pictures(view_data, &output, calibrated.as_ref())
                else {
                    continue;
                };
                for (kind, image) in [
                    ("photo", pictures.photo),
                    ("render", pictures.render),
                    ("difference", pictures.heat),
                ] {
                    images.push(ReportImage {
                        file_name: report::image_file_name(kind, *view, name),
                        image,
                    });
                }
            }
            report::write_report(&folder, &text, &images, &cancel)
        },
        |_, _| {},
        |host, result| match result {
            Ok(files) => set_status(host, &written_text(files.len())),
            Err(message) => set_error(host, &message),
        },
    );
}

/// The status line after a report was written.
fn written_text(files: usize) -> String {
    format!("Report written: {}.", count_text(files, "file", "files"))
}

#[cfg(test)]
mod accept_tests;

#[cfg(test)]
mod tests {
    use super::{
        AcceptError, ColourRevision, FitFacts, FitOutput, ShownFit, State, Step, StoredConflict,
        WallClock, accept_done, date_line, fit_done, fit_facts, fitted_views, images_to_store,
        keeps_stored_photos, setup_lines, write_report, written_text,
    };
    use crate::gui::rough_colour::{
        accept_guard::ConflictKind,
        wizard::{
            compare::fixtures::sample_fit,
            test_fixtures::{
                Planner, context, fitted_state, image, one_zone, ready_state, two_view_rig, wizard,
            },
            work::PreparedView,
            zone_rows::{ShapeKind, default_shape},
        },
    };
    use pleochroma_cut_core::rough_plan::colour_fit::solve::{FitSetupRecord, FitSurface};
    use std::sync::Arc;
    use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneSuggestion;
    use pleochroma_cut_core::rough_plan::photometry::flag;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle as _, Model as _};

    const REPLACE: &str = "Replace It stores the new fit with its zones and photos in its place. This cannot be undone.";

    #[test]
    fn replacing_a_stored_color_never_keeps_its_photos() {
        assert!(keeps_stored_photos(false, false));
        assert!(!keeps_stored_photos(true, false));
        assert!(!keeps_stored_photos(false, true));
        assert!(!keeps_stored_photos(true, true));
    }

    #[test]
    fn an_accept_reports_success_a_stop_and_a_conflict() {
        on_ui_thread(|| {
            let shown = || {
                let mut state = fitted_state();
                state.context = Some(context(1, Some(7)));
                let host = wizard(&Planner::default(), state);
                host.window.show().expect("a window");
                host
            };

            let host = shown();
            accept_done(&host, Ok(ColourRevision::default()));
            assert!(host.state.borrow().fit_accepted());
            assert!(!host.window.get_question_open());
            assert_eq!(
                host.window.get_status_text().as_str(),
                "Rough color stored with the saved plan."
            );
            assert!(!host.window.window().is_visible());

            let host = shown();
            accept_done(&host, Err(AcceptError::from("Cancelled.".to_owned())));
            assert_eq!(host.window.get_error_text().as_str(), "Cancelled.");
            assert!(!host.window.get_question_open());
            assert!(!host.state.borrow().colour_conflict);
            assert!(host.state.borrow().fit.is_some());

            for (kind, first) in [
                (
                    ConflictKind::NotLoaded,
                    "This saved plan already holds a rough color that this window did not load.",
                ),
                (
                    ConflictKind::Changed,
                    "The saved plan or its stored color changed since this window loaded it.",
                ),
            ] {
                let host = shown();
                let conflict = StoredConflict {
                    kind,
                    current: Box::new(ColourRevision::default()),
                };
                accept_done(&host, Err(AcceptError::Conflict(conflict)));
                assert!(host.state.borrow().colour_conflict);
                assert_eq!(
                    host.window.get_question_heading().as_str(),
                    "Replace the Stored Color?"
                );
                assert_eq!(
                    host.window.get_question_text().as_str(),
                    format!("{first} {REPLACE}")
                );
                assert_eq!(host.window.get_question_accept().as_str(), "Replace It");
                assert_eq!(host.window.get_question_keep().as_str(), "Cancel");
            }
        });
    }

    #[test]
    fn the_report_does_not_read_the_width_field() {
        on_ui_thread(|| {
            let mut state = fitted_state();
            state.context = Some(context(1, Some(7)));
            let host = wizard(&Planner::default(), state);
            host.window.set_planned_text("9".into());
            // The refusal keeps the job thread from starting, so no file is written.
            let fault = crate::harness_support::refuse_next_thread("rough-color-job");
            write_report(&host, std::path::PathBuf::from("unused"));
            assert!(fault.reached());
            assert_ne!(
                host.window.get_error_text().as_str(),
                "The planned width is not a number."
            );
        });
    }

    #[test]
    fn a_new_fit_starts_with_an_empty_list() {
        on_ui_thread(|| {
            let suggestion = |score: f64| ZoneSuggestion {
                shape: default_shape(ShapeKind::Cylinder, glam::DVec3::ZERO, 12.0),
                score,
                views_supporting: 2,
                rms_mm: 0.1,
                boundary_points: 10,
                labels: [0, 1],
                target_label: 0,
                target_centre: [0.0; 3],
            };
            let mut state = fitted_state();
            state.suggestions = vec![suggestion(0.5), suggestion(0.4)];
            let host = wizard(&Planner::default(), state);
            fit_done(
                &host,
                FitOutput::from_stored(one_zone(), sample_fit()),
                None,
            );
            assert_eq!(host.state.borrow().suggestions, [] as [pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneSuggestion; 0]);
            assert_eq!(host.window.get_suggestions().row_count(), 0);
            assert_eq!(host.state.borrow().step, Step::Compare);
            assert!(!host.state.borrow().fit_accepted());
        });
    }

    /// A state with the rig "Bench", the rough "Rough B", a cached view "A" and a view with a
    /// white frame.
    fn bench_state() -> State {
        let mut state = ready_state();
        let mut rig = two_view_rig();
        rig.name = "Bench".to_owned();
        state.rigs = vec![rig];
        let mut planner = context(1, Some(7));
        planner.rough_name = "Rough B".to_owned();
        state.context = Some(planner);
        if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
            view.white_frame = None;
            view.name = "A".to_owned();
        }
        state
    }

    fn shown_with(setup: Option<FitSetupRecord>, view_ids: Vec<usize>, accepted: bool) -> ShownFit {
        let mut fit = sample_fit();
        fit.setup = setup;
        fit.fits[0].view_ids = view_ids;
        ShownFit {
            output: Arc::new(FitOutput::from_stored(one_zone(), fit)),
            accepted,
        }
    }

    #[test]
    fn the_facts_of_the_report_come_from_the_fit_it_describes() {
        let state = bench_state();
        let record = FitSetupRecord {
            rough_name: "Tourmaline 1".to_owned(),
            rig_name: "Old Rig".to_owned(),
            view_names: vec!["X".to_owned(), "Y".to_owned()],
            mask_notes: vec!["X: nothing masked".to_owned()],
            surface: FitSurface::Polished,
            panel_setback_mm: 30.0,
            panel_size_mm: 80.0,
            edge_band_px: 4,
            coverage_notes: Vec::new(),
        };
        for accepted in [false, true] {
            let facts = fit_facts(
                &shown_with(Some(record.clone()), vec![0, 1], accepted),
                &state,
            );
            assert_eq!(
                facts,
                FitFacts {
                    rough_name: "Tourmaline 1".to_owned(),
                    rig_name: Some("Old Rig".to_owned()),
                    view_names: record.view_names.clone(),
                    mask_notes: record.mask_notes.clone(),
                    setup_lines: setup_lines(&record),
                },
                "accepted {accepted}"
            );
        }

        let facts = fit_facts(&shown_with(None, vec![0, 1], true), &state);
        assert_eq!(facts.rough_name, "Rough B");
        assert_eq!(facts.rig_name, None);
        assert_eq!(facts.view_names, ["View 1", "View 2"]);
        assert_eq!(facts.mask_notes.len(), 1, "the view with a white frame is left out");
        assert!(facts.mask_notes[0].starts_with("A: "), "{:?}", facts.mask_notes);
        assert_eq!(
            facts.setup_lines,
            ["The settings of this fit are not stored with the plan."]
        );
        assert!(state.prepared[0].as_ref().is_some_and(|view| view.is_cached()));

        let facts = fit_facts(&shown_with(None, vec![0, 4], true), &state);
        assert_eq!(
            facts.view_names,
            ["View 1", "View 2", "View 3", "View 4", "View 5"]
        );

        let mut bare = bench_state();
        bare.context = None;
        let facts = fit_facts(&shown_with(None, Vec::new(), true), &bare);
        assert_eq!(facts.rough_name, "Rough");
        assert_eq!(facts.view_names, [] as [String; 0]);
    }

    #[test]
    fn accept_shares_the_fitted_views_and_the_job_builds_the_images() {
        let view = |index| PreparedView::from_cache(index, "view", image(4, 3));
        let mut first = view(0);
        let mut auto = first.masks.auto().clone();
        auto.set(0, 0, flag::EDGE_BAND);
        first.masks.set_auto(&first.observed.mask, auto);
        let mut third = view(2);
        third.paint(
            [1.5, 1.5],
            0.75,
            crate::gui::rough_colour::wizard::brush::BrushMode::Exclude,
        );
        let prepared = [
            Some(Arc::new(first)),
            Some(Arc::new(view(1))),
            Some(Arc::new(third)),
            None,
        ];

        let views = fitted_views(&prepared, &[0, 2, 7]);
        assert_eq!(views.len(), 2);
        for (shared, slot) in views.iter().zip([0, 2]) {
            let held = prepared[slot].as_ref().expect("a view");
            assert!(Arc::ptr_eq(shared, held), "slot {slot}");
        }

        let images = images_to_store(&views);
        let numbers: Vec<u32> = images.iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, [0, 2]);
        assert!(images[0].1.mask.has(0, 0, flag::EDGE_BAND));
        assert!(images[1].1.mask.has(1, 1, flag::USER));
        assert_eq!(images[0].1.values, views[0].observed.values);

        assert_eq!(images_to_store(&[Arc::new(view(usize::MAX))]), [] as [(u32, pleochroma_cut_core::rough_plan::photometry::ResampledImage); 0]);
    }

    #[test]
    fn files_are_counted_in_words() {
        assert_eq!(written_text(1), "Report written: 1 file.");
        assert_eq!(written_text(7), "Report written: 7 files.");
    }

    #[test]
    fn the_report_is_dated_in_local_time() {
        assert_eq!(
            date_line(WallClock::with_offset(1_798_068_600, 3600)),
            "Created on 2026-12-24 at 00:30."
        );
        assert_eq!(
            date_line(WallClock::with_offset(1_798_068_600, 0)),
            "Created on 2026-12-23 at 23:30."
        );
    }
}
