//! The claim one press of Start Export or Add to Queue holds on the export dialog while its
//! folder, HDR maps and finished stone are prepared.
//!
//! `ExportModel.preparing` says which button holds the dialog. The claim is a value: it goes
//! with whatever holds it, so every end of the preparation gives the dialog back. Cancel
//! withdraws the claim, and whatever still holds it then does nothing more.

use crate::{
    ExportModel, MainWindow,
    gui::{
        background::{Asked, Question},
        export_run,
        messages::MessageKind,
        show_toast,
        window_local::window_local,
    },
};
use slint::ComponentHandle;

/// The button that holds the dialog; its number in `ExportModel.preparing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum Preparing {
    /// Start Export.
    Start = 1,
    /// Add to Queue.
    Add = 2,
    /// Add to Queue is writing its jobs; Cancel does nothing any more.
    Store = 3,
}

/// Why a press starts nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum PressRefusal {
    /// Another press is still being prepared.
    Preparing(&'static str),
    /// An export runs.
    Running(&'static str),
}

const EXPORT_PREPARING: &str = "An export is being prepared. Wait for it or cancel it.";
const ADD_PREPARING: &str =
    "The pictures are still being added to the queue. Wait for that or cancel it.";
const ADD_STORING: &str = "The pictures are being written into the queue. Wait a moment.";

/// The dialog is held for one press until its pictures are started, stored or refused.
pub(in crate::gui) struct DialogClaim {
    ui: slint::Weak<MainWindow>,
    asked: Asked,
}

window_local! {
    /// The question of the press that holds the dialog.
    static PREPARING: Question, holds: |_| false;
}

/// Whether a press of `what` is refused, with `preparing` as `ExportModel.preparing` and
/// `running` as the refusal of a running export. Add to Queue only records jobs, so a running
/// export does not stop it.
const fn press_refusal(
    preparing: i32,
    what: Preparing,
    running: Option<&'static str>,
) -> Option<PressRefusal> {
    match preparing {
        1 => Some(PressRefusal::Preparing(EXPORT_PREPARING)),
        2 => Some(PressRefusal::Preparing(ADD_PREPARING)),
        3 => Some(PressRefusal::Preparing(ADD_STORING)),
        _ => match (what, running) {
            (Preparing::Start, Some(text)) => Some(PressRefusal::Running(text)),
            _ => None,
        },
    }
}

impl PressRefusal {
    /// Says why the press did nothing. While something is prepared the status line belongs to
    /// it, so only a running export is also written there.
    pub(in crate::gui) fn show(self, ui: &MainWindow) {
        let text = match self {
            Self::Preparing(text) => text,
            Self::Running(text) => {
                let model = ui.global::<ExportModel>();
                model.set_has_error(true);
                model.set_status_message(text.into());
                text
            }
        };
        show_toast(ui, text, MessageKind::Info);
    }
}

impl DialogClaim {
    /// Takes the dialog for one press of `what`.
    ///
    /// # Errors
    ///
    /// The reason the press starts nothing.
    pub(in crate::gui) fn take(ui: &MainWindow, what: Preparing) -> Result<Self, PressRefusal> {
        let model = ui.global::<ExportModel>();
        if let Some(refusal) =
            press_refusal(model.get_preparing(), what, export_run::busy_refusal(ui))
        {
            return Err(refusal);
        }
        let asked = PREPARING.with(Question::ask);
        model.set_preparing(what as i32);
        model.set_has_error(false);
        model.set_status_message("".into());
        if what == Preparing::Start {
            model.set_progress(0.0);
            // The header indicator reads these while the export is prepared.
            model.set_preset_index(0);
            model.set_preset_total(1);
        }
        Ok(Self {
            ui: ui.as_weak(),
            asked,
        })
    }

    /// Whether the press was not cancelled meanwhile.
    #[must_use]
    pub(in crate::gui) fn still_wanted(&self) -> bool {
        self.asked.still_wanted()
    }

    /// The jobs are written now; from here on Cancel does nothing. `false`: the press was
    /// cancelled before.
    #[must_use]
    pub(in crate::gui) fn begin_storing(&self, ui: &MainWindow) -> bool {
        if !self.still_wanted() {
            return false;
        }
        ui.global::<ExportModel>()
            .set_preparing(Preparing::Store as i32);
        true
    }
}

impl Drop for DialogClaim {
    fn drop(&mut self) {
        // A cancelled claim must not unlock the dialog of a newer one.
        if self.still_wanted()
            && let Some(ui) = self.ui.upgrade()
        {
            ui.global::<ExportModel>().set_preparing(0);
        }
    }
}

/// Cancels the preparation that holds the dialog; `false` when nothing is being prepared.
pub(in crate::gui) fn cancel_preparing(ui: &MainWindow) -> bool {
    let model = ui.global::<ExportModel>();
    let text = match model.get_preparing() {
        1 => "Export cancelled.",
        2 => "Nothing was added.",
        // The write has started: the jobs would be stored all the same.
        3 => return true,
        _ => return false,
    };
    PREPARING.with(Question::withdraw);
    model.set_preparing(0);
    model.set_has_error(false);
    model.set_status_message(text.into());
    if !model.get_is_open() {
        show_toast(ui, text, MessageKind::Info);
    }
    true
}

/// Writes a refusal into the dialog's status line, and as a message too when the dialog is
/// closed: a refusal may come long after the press.
pub(in crate::gui) fn refuse(ui: &MainWindow, text: &str) {
    let model = ui.global::<ExportModel>();
    model.set_has_error(true);
    model.set_status_message(text.into());
    if !model.get_is_open() {
        show_toast(ui, text, MessageKind::Error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RenderJobsModel, gui::export_run::BUSY_MESSAGE, gui::messages};
    use pleochroma_cut_ui_units::on_ui_thread;

    fn window() -> MainWindow {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        ui
    }

    #[test]
    fn a_press_is_refused_with_the_reason_that_holds_the_dialog() {
        use Preparing::{Add, Start};
        let running = Some(PressRefusal::Running("busy"));
        let export = Some(PressRefusal::Preparing(
            "An export is being prepared. Wait for it or cancel it.",
        ));
        let add = Some(PressRefusal::Preparing(
            "The pictures are still being added to the queue. Wait for that or cancel it.",
        ));
        for (preparing, what, busy, expected) in [
            (0, Start, None, None),
            (0, Start, Some("busy"), running),
            (0, Add, Some("busy"), None),
            (1, Start, Some("busy"), export),
            (1, Add, None, export),
            (2, Start, None, add),
            (2, Add, None, add),
        ] {
            assert_eq!(
                press_refusal(preparing, what, busy),
                expected,
                "{preparing} {what:?} {busy:?}"
            );
        }
    }

    #[test]
    fn the_dialog_is_held_from_the_press_until_the_claim_goes() {
        on_ui_thread(|| {
            let ui = window();
            let model = ui.global::<ExportModel>();
            model.set_has_error(true);
            model.set_status_message("old".into());
            model.set_progress(0.5);
            model.set_preset_index(1);
            model.set_preset_total(2);

            let claim = DialogClaim::take(&ui, Preparing::Start);
            assert!(claim.is_ok());
            assert_eq!(model.get_preparing(), 1);
            assert!(!model.get_has_error());
            assert_eq!(model.get_status_message(), "");
            assert!(model.get_progress().abs() < f32::EPSILON);
            assert_eq!((model.get_preset_index(), model.get_preset_total()), (0, 1));

            model.set_status_message("Checking the HDR maps...".into());
            let second = DialogClaim::take(&ui, Preparing::Start).err();
            let Some(refusal @ PressRefusal::Preparing(sentence)) = second else {
                panic!("a second press must be refused");
            };
            refusal.show(&ui);
            assert_eq!(ui.get_toast_message(), sentence);
            assert_eq!(ui.get_toast_type(), "info");
            assert_eq!(model.get_status_message(), "Checking the HDR maps...");
            assert!(!model.get_has_error());

            drop(claim);
            assert_eq!(model.get_preparing(), 0);

            ui.global::<RenderJobsModel>().set_job_running(true);
            let busy = DialogClaim::take(&ui, Preparing::Start).err();
            assert_eq!(busy, Some(PressRefusal::Running(BUSY_MESSAGE)));
            if let Some(refusal) = busy {
                refusal.show(&ui);
            }
            assert_eq!(model.get_status_message(), BUSY_MESSAGE);
            assert_eq!(ui.get_toast_message(), BUSY_MESSAGE);
            assert!(model.get_has_error());

            model.set_progress(0.5);
            model.set_preset_total(2);
            let add = DialogClaim::take(&ui, Preparing::Add);
            assert!(add.is_ok());
            assert_eq!(model.get_preparing(), 2);
            assert_eq!(model.get_preset_total(), 2);
            assert!((model.get_progress() - 0.5).abs() < f32::EPSILON);
        });
    }

    #[test]
    fn a_cancelled_press_says_so_and_does_not_unlock_the_next_one() {
        on_ui_thread(|| {
            let ui = window();
            let model = ui.global::<ExportModel>();
            model.set_status_message("kept".into());
            assert!(!cancel_preparing(&ui));
            assert_eq!(model.get_status_message(), "kept");

            model.set_is_open(true);
            let old =
                DialogClaim::take(&ui, Preparing::Start).expect("the dialog is free");
            assert!(cancel_preparing(&ui));
            assert_eq!(model.get_status_message(), "Export cancelled.");
            assert!(!model.get_has_error());
            assert_eq!(model.get_preparing(), 0);
            assert!(!ui.get_toast_visible());
            assert!(!old.still_wanted());

            let new =
                DialogClaim::take(&ui, Preparing::Start).expect("the dialog is free");
            drop(old);
            assert_eq!(model.get_preparing(), 1);
            assert!(new.still_wanted());

            drop(new);
            let add = DialogClaim::take(&ui, Preparing::Add);
            assert!(add.is_ok());
            model.set_is_open(false);
            assert!(cancel_preparing(&ui));
            assert_eq!(model.get_status_message(), "Nothing was added.");
            assert_eq!(ui.get_toast_message(), "Nothing was added.");
            assert_eq!(model.get_preparing(), 0);
        });
    }

    #[test]
    fn a_write_that_has_started_cannot_be_cancelled() {
        on_ui_thread(|| {
            let ui = window();
            let model = ui.global::<ExportModel>();
            let claim = DialogClaim::take(&ui, Preparing::Add).expect("the dialog is free");
            assert!(claim.begin_storing(&ui));
            assert!(cancel_preparing(&ui));
            assert_eq!(model.get_preparing(), 3);
            assert_eq!(model.get_status_message(), "");
            assert!(claim.still_wanted());
            assert_eq!(
                press_refusal(3, Preparing::Start, None),
                Some(PressRefusal::Preparing(
                    "The pictures are being written into the queue. Wait a moment."
                ))
            );
            drop(claim);
            assert_eq!(model.get_preparing(), 0);

            let claim = DialogClaim::take(&ui, Preparing::Add).expect("the dialog is free");
            assert!(cancel_preparing(&ui));
            assert_eq!(model.get_status_message(), "Nothing was added.");
            assert!(!claim.begin_storing(&ui));
            assert_eq!(model.get_preparing(), 0);
        });
    }

    #[test]
    fn a_refusal_after_the_dialog_was_closed_is_also_a_message() {
        on_ui_thread(|| {
            let ui = window();
            let model = ui.global::<ExportModel>();
            model.set_is_open(true);
            refuse(&ui, "No stone.");
            assert_eq!(model.get_status_message(), "No stone.");
            assert!(model.get_has_error());
            assert!(!ui.get_toast_visible());

            model.set_is_open(false);
            refuse(&ui, "No map.");
            assert_eq!(model.get_status_message(), "No map.");
            assert_eq!(ui.get_toast_message(), "No map.");
            assert_eq!(ui.get_toast_type(), "error");
        });
    }
}
