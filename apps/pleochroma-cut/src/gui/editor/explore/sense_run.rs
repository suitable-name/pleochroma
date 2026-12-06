//! "Look at This Design": the sensing alone, and the sensing result the app keeps.
//!
//! The sensing runs on a worker thread (stage 1 of a run does the same work). The result is kept
//! for the design generation it describes and dropped on the next edit. While it is kept it also
//! feeds the Checks note ([`super::super::verdict::apply_sense`], and the verdict's own worker reads
//! [`super::current_sense`]) and the Center card of the live figures.

use super::{
    deps,
    run::sized_material,
    state::{RunProgress, StoredSense, form_from_values, with_panel},
    view::{self, read_form},
};
use crate::{
    EditorModel, MainWindow, PathsModel,
    gui::{show_toast, tutorial_events::raise},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::explore::{ExploreProgress, ExploreStage, SenseResult, sense_design};
use pleochroma_editor::{explore_view::RunForm, guide::solving_events::PATHS_SENSED};
use slint::ComponentHandle;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Said when the sensing gives nothing.
const NOT_LOOKED_AT: &str = "This design could not be looked at.";

/// Another long action is running (Solve, Deep Solve, Optimize): the sentence for the toast, or
/// `None`.
#[must_use]
pub(super) fn other_action_running(ui: &MainWindow) -> Option<String> {
    let editor = ui.global::<EditorModel>();
    let busy = editor.get_busy_action();
    (!busy.is_empty()).then(|| format!("Disabled while {busy} is running."))
}

/// The form of the main window's model, or the toast for a field that cannot be read.
#[must_use]
pub(super) fn form_or_toast(ui: &MainWindow) -> Option<RunForm> {
    match form_from_values(&read_form(&ui.global::<PathsModel>())) {
        Ok(form) => Some(form),
        Err(message) => {
            show_toast(ui, &message, "error");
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
    if let Some(reason) = other_action_running(ui) {
        show_toast(ui, &reason, "info");
        return;
    }
    let Some(form) = form_or_toast(ui) else {
        return;
    };
    let Some((design, generation)) = deps.open_design() else {
        show_toast(ui, "The editor is busy. Try again in a moment.", "info");
        return;
    };
    let custom = deps.custom_materials();
    let mut selection = design.material.clone();
    let _ = pleochroma_editor::optimize_view::default_optimize_material_ri(
        &design,
        &mut selection,
        &custom,
    );
    let range = form.tilt_rating.degrees();
    let cancel = Arc::new(AtomicBool::new(false));
    let epoch = with_panel(|panel| {
        panel.epoch += 1;
        panel.looking = true;
        panel.cancelling = false;
        panel.cancel = Some(Arc::clone(&cancel));
        panel.status.clear();
        panel.progress = RunProgress::default();
        panel.progress.apply(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 0,
            total: 1,
            step: 1,
            steps: 1,
        });
        panel.epoch
    });
    view::push_all(ui);
    let ui_weak = ui.as_weak();
    let spawned = std::thread::Builder::new()
        .name("paths-sense".to_owned())
        .spawn(move || {
            let material: GemMaterial = sized_material(&design, &selection, &custom);
            let flag = Arc::clone(&cancel);
            let cancelled = move || flag.load(Ordering::Relaxed);
            let sense = sense_design(&design, &material, range, None, &cancelled);
            let stopped = cancel.load(Ordering::Relaxed);
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                finish(&ui, epoch, generation, sense.map(Arc::new), stopped);
            });
        });
    if spawned.is_err() {
        finish(ui, epoch, generation, None, false);
    }
}

/// The sensing ended: keeps it for its generation and shows it, or says it failed.
fn finish(
    ui: &MainWindow,
    epoch: u64,
    generation: u64,
    sense: Option<Arc<SenseResult>>,
    stopped: bool,
) {
    let current = with_panel(|panel| {
        if panel.epoch != epoch {
            return false;
        }
        panel.looking = false;
        panel.cancelling = false;
        panel.cancel = None;
        panel.progress = RunProgress::default();
        true
    });
    if !current {
        return;
    }
    let fresh = deps().is_none_or(|deps| deps.generation().is_none_or(|now| now == generation));
    match sense {
        Some(sense) if fresh => {
            store(ui, generation, &sense);
            raise(ui, PATHS_SENSED);
        }
        None if !stopped => with_panel(|panel| {
            NOT_LOOKED_AT.clone_into(&mut panel.status);
            panel.status_tone = 2;
        }),
        Some(_) | None => {}
    }
    view::push_all(ui);
}

/// Keeps `sense` for `generation`, and lets the places that read it know.
pub(super) fn store(ui: &MainWindow, generation: u64, sense: &Arc<SenseResult>) {
    with_panel(|panel| {
        panel.sense = Some(StoredSense {
            generation,
            sense: Arc::clone(sense),
        });
    });
    crate::gui::editor::center_figures::show(ui, Some(&sense.inputs.figures.pattern.center));
    super::super::verdict::apply_sense(ui);
}

/// Drops the kept sensing: the design changed.
pub(super) fn drop_sense(ui: &MainWindow) {
    let had = with_panel(|panel| panel.sense.take().is_some());
    crate::gui::editor::center_figures::show(ui, None);
    if had {
        super::super::verdict::apply_sense(ui);
    }
}
