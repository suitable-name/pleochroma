//! "Look at This Design": the sensing alone, and the sensing result the app keeps.
//!
//! The sensing runs on a worker thread (stage 1 of a run does the same work). The result is kept
//! for the design generation it describes and dropped on the next edit. While it is kept it also
//! feeds the Checks note ([`super::super::verdict::apply_sense`], and the verdict's own worker reads
//! [`super::current_sense`]) and the Center card of the live figures.

use crate::gui::messages::MessageKind;
use super::{
    deps,
    run::{rated_stone, start_thread},
    state::{About, Origin, SensedBase, Status, StoredSense, next_run, with_panel},
    view::{self, read_form},
};
use crate::{
    MainWindow, PathsModel,
    gui::{
        background::CancelOnDrop,
        long_jobs::{self, JobSpec},
        show_toast,
        thread_start::refusal_sentence,
        tutorial_events::raise,
    },
};
use pleochroma::observation::ObservationStatus;
use pleochroma_cut_core::explore::{ExploreProgress, ExploreStage, sense_design_observed};
use pleochroma_editor::{
    explore_view::{
        RunForm, RunProgress, form_from_values,
        observations::{base_observation_notice, was_cancelled},
        text::BUSY_TEXT,
    },
    guide::solving_events::PATHS_SENSED,
    long_jobs::LongJob,
};
use slint::ComponentHandle;
use std::sync::{Arc, atomic::Ordering};

/// Why a look ended without a result.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum LookEnd {
    /// The cutter stopped it.
    Cancelled,
    /// It failed: the sentence.
    Problem(String),
}

/// The end of a look whose observation is `status`.
fn look_end(status: ObservationStatus) -> LookEnd {
    if was_cancelled(status) {
        LookEnd::Cancelled
    } else {
        LookEnd::Problem(base_observation_notice(status))
    }
}

/// Another job blocks a Paths job: the sentence for the toast, or `None`.
#[must_use]
pub(super) fn other_action_running() -> Option<String> {
    long_jobs::refusal(LongJob::DesignPaths)
}

/// The form of the main window's model, or the toast for a field that cannot be read. For a
/// button that starts something; reading the form for any other reason is silent.
#[must_use]
pub(super) fn form_or_toast(ui: &MainWindow) -> Option<RunForm> {
    match form_from_values(&read_form(&ui.global::<PathsModel>())) {
        Ok(form) => Some(form),
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            None
        }
    }
}

/// "Look at This Design": starts the sensing of the open design.
pub(super) fn look(ui: &MainWindow) {
    let Some(deps) = deps() else {
        return;
    };
    if with_panel(|panel| panel.busy()) {
        return;
    }
    if let Some(reason) = other_action_running() {
        show_toast(ui, &reason, MessageKind::Info);
        return;
    }
    let Some(form) = form_or_toast(ui) else {
        return;
    };
    let (Some((design, _)), Some(origin)) = (deps.open_design(), deps.origin()) else {
        show_toast(ui, BUSY_TEXT, MessageKind::Info);
        return;
    };
    let custom = deps.custom_materials();
    let specific_gravity = deps.gravity_of(&design);
    let range = form.tilt_rating.degrees();
    let cancel = CancelOnDrop::new();
    let flag = cancel.shared();
    let stop = cancel.shared();
    let spec = JobSpec::with_chip(
        LongJob::DesignPaths,
        "Looking at This Design",
        Box::new(move || flag.store(true, Ordering::Relaxed)),
    );
    let Some(ticket) = long_jobs::begin_or_tell(ui, spec) else {
        return;
    };
    let epoch = next_run();
    with_panel(|panel| {
        panel.epoch = epoch;
        panel.in_flight.looking = true;
        panel.in_flight.cancelling = false;
        panel.cancel = Some(cancel);
        panel.ticket = Some(ticket);
        panel.status = None;
        panel.progress = RunProgress::default();
        panel.progress.apply(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 0,
            total: 1,
            step: 1,
            steps: 1,
        });
    });
    view::push_all(ui);
    let ui_weak = ui.as_weak();
    let asked = origin.clone();
    let spawned = start_thread("paths-sense", move || {
        let cancelled = move || stop.load(Ordering::Relaxed);
        let sense = rated_stone(&design, &custom)
            .map_err(LookEnd::Problem)
            .and_then(|rated| {
                sense_design_observed(
                    &design,
                    &rated.material,
                    specific_gravity,
                    range,
                    None,
                    &cancelled,
                )
                .map(|sense| SensedBase {
                    sense: Arc::new(sense),
                    stone: rated.stone,
                })
                .map_err(look_end)
            });
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            finish(&ui, epoch, asked, sense);
        });
    });
    if let Err(error) = spawned {
        let why = refusal_sentence("The design could not be looked at", &error);
        finish(ui, epoch, origin, Err(LookEnd::Problem(why)));
    }
}

/// The sensing ended: keeps it for its generation and shows it, or says it failed.
fn finish(
    ui: &MainWindow,
    epoch: u64,
    origin: Origin,
    sense: Result<SensedBase, LookEnd>,
) {
    let (current, ticket) = with_panel(|panel| {
        if panel.epoch != epoch {
            return (false, None);
        }
        panel.in_flight.looking = false;
        panel.in_flight.cancelling = false;
        panel.cancel = None;
        panel.progress = RunProgress::default();
        (true, panel.ticket.take())
    });
    if !current {
        return;
    }
    // Ending the job runs Slint code, so the ticket left the panel first.
    if let Some(ticket) = ticket {
        ticket.finish(ui);
    }
    let fresh = deps()
        .and_then(|deps| deps.origin())
        .is_none_or(|now| now.is_current(&origin));
    match sense {
        Ok(sense) if fresh => {
            store(ui, origin.generation, sense);
            raise(ui, PATHS_SENSED);
        }
        Err(LookEnd::Problem(text)) if fresh => with_panel(|panel| {
            panel.status = Some(Status {
                text,
                about: About::Design(origin.design),
            });
        }),
        Ok(_) | Err(_) => {}
    }
    view::push_all(ui);
}

/// Keeps `base` for `generation`, and lets the places that read it know.
pub(super) fn store(ui: &MainWindow, generation: u64, base: SensedBase) {
    let sense = Arc::clone(&base.sense);
    let stone = base.stone.clone();
    with_panel(|panel| panel.sense = Some(StoredSense { generation, base }));
    let center = &sense.inputs.figures.pattern.center;
    crate::bridge::center_card::show(ui, Some((center, &stone)));
    super::super::verdict::apply_sense(ui);
}

/// Drops the kept sensing: the design changed.
pub(super) fn drop_sense(ui: &MainWindow) {
    let had = with_panel(|panel| panel.sense.take().is_some());
    crate::bridge::center_card::show(ui, None);
    if had {
        super::super::verdict::apply_sense(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::{LookEnd, finish, look_end};
    use crate::{
        GuideModel, PathsModel,
        gui::{
            editor::explore::{
                actions, deps, design_moved,
                staged::PathsBench,
                state::{About, Status, with_panel},
                view,
            },
            long_jobs,
        },
        harness_support::refuse_next_thread,
    };
    use pleochroma::observation::{ObservationReason, ObservationStatus};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_editor::guide::solving_events::PATHS_SENSED;
    use slint::{ComponentHandle, SharedString};

    /// The sentence of a look that found no sample on the stone.
    const NO_HITS: &str = "Base observation unavailable (no samples hit the stone).";

    #[test]
    fn cancelling_a_look_leaves_no_message() {
        on_ui_thread(|| {
            assert_eq!(
                look_end(ObservationStatus::Cancelled(
                    ObservationReason::CallerStopped
                )),
                LookEnd::Cancelled
            );
            assert_eq!(
                look_end(ObservationStatus::Unavailable(ObservationReason::NoHits)),
                LookEnd::Problem(NO_HITS.to_owned())
            );

            let events = Calls::<SharedString>::default();
            let bench = PathsBench::new();
            let guide = bench.ui.global::<GuideModel>();
            guide.set_open(true);
            guide.on_event(events.sink());
            let model = bench.ui.global::<PathsModel>();
            let _ = bench.said();
            let origin = || deps().and_then(|deps| deps.origin()).expect("an open design");
            let looking = || {
                with_panel(|panel| {
                    panel.in_flight.looking = true;
                    panel.epoch = 4;
                    panel.status = None;
                });
            };
            let problem = || Err(LookEnd::Problem(NO_HITS.to_owned()));
            let still_looking = || with_panel(|panel| panel.in_flight.looking);
            let status = || with_panel(|panel| panel.status_text());

            looking();
            finish(&bench.ui, 4, origin(), Err(LookEnd::Cancelled));
            assert!(!still_looking());
            assert_eq!(status(), "");
            assert_eq!(bench.said(), "");

            looking();
            finish(&bench.ui, 4, origin(), problem());
            assert!(!still_looking());
            assert_eq!(model.get_status().as_str(), NO_HITS);

            looking();
            finish(&bench.ui, 3, origin(), problem());
            assert!(still_looking(), "an old look's end is not this one's");
            assert_eq!(status(), "");

            let before = origin();
            let nudged = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
            assert!(nudged.is_ok(), "the nudge was refused");
            looking();
            finish(&bench.ui, 4, before, problem());
            assert!(!still_looking());
            assert_eq!(status(), "");

            let _ = events.take();
            looking();
            finish(&bench.ui, 4, origin(), Ok(PathsBench::base()));
            assert!(model.get_has_sensing());
            assert_eq!(events.take(), [SharedString::from(PATHS_SENSED)]);
        });
    }

    #[test]
    fn a_refused_look_says_why() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            let model = bench.ui.global::<PathsModel>();

            let fault = refuse_next_thread("paths-sense");
            model.invoke_look_at_design();
            assert!(fault.reached());
            assert!(model.get_status().starts_with(
                "The design could not be looked at: the worker thread could not be created ("
            ));
            assert!(!model.get_looking());
            assert_eq!(long_jobs::running(), [] as [pleochroma_editor::long_jobs::LongJob; 0]);
        });
    }

    #[test]
    fn the_red_box_is_gone_when_the_design_is_fixed() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            let model = bench.ui.global::<PathsModel>();

            let fault = refuse_next_thread("paths-sense");
            model.invoke_look_at_design();
            assert!(fault.reached());
            assert!(!model.get_status().is_empty());
            assert!(!model.get_looking());

            let nudged = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
            assert!(nudged.is_ok(), "the nudge was refused");
            let id = bench.state.borrow().current_design_id();
            bench.quietly(|ui| design_moved(ui, &id));
            assert_eq!(model.get_status().as_str(), "");

            bench.show(1, false);
            with_panel(|panel| {
                panel.status = Some(Status {
                    text: "t".to_owned(),
                    about: About::Pictures,
                });
            });
            bench.quietly(actions::start_pictures);
            view::push_all(&bench.ui);
            assert_eq!(model.get_status().as_str(), "");
        });
    }
}
