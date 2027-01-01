//! The line under the Preferences tutorial buttons: it shows what the settings writer
//! answered, not what the click hoped for.

use crate::{
    MainWindow, PreferencesModel,
    gui::background::{Lost, run_in_background},
    settings::{SettingsPersister, persist::SettingsWriteError},
};
use slint::ComponentHandle;
use std::sync::Arc;

/// The text and error flag of the line once the settings writer has answered: the success text
/// only when the change reached the disk. A record that is held back does not count against
/// it: everything else was saved.
fn saved_feedback(
    done: &str,
    answer: Result<Result<(), SettingsWriteError>, Lost>,
) -> (String, bool) {
    match answer {
        Ok(Ok(()) | Err(SettingsWriteError::NotSaved(_))) => (done.to_owned(), false),
        Ok(Err(error)) => (format!("Could not save the change: {error}"), true),
        Err(lost) => (lost.sentence("Could not save the change"), true),
    }
}

/// Shows the feedback line of the tutorial buttons.
fn show_feedback(ui: &MainWindow, text: &str, is_error: bool) {
    let model = ui.global::<PreferencesModel>();
    model.set_tutorial_feedback(text.into());
    model.set_tutorial_feedback_is_error(is_error);
}

/// Waits for the settings writer on a thread, then shows [`saved_feedback`] on the Preferences
/// dialog; "Saving..." shows meanwhile. The click never claims success before the writer does.
pub(super) fn acknowledge_saved(
    ui_weak: &slint::Weak<MainWindow>,
    store: &Arc<SettingsPersister>,
    done: &'static str,
) {
    let Some(ui) = ui_weak.upgrade() else { return };
    show_feedback(&ui, "Saving...", false);
    let store = Arc::clone(store);
    run_in_background(
        "preferences-save-ack",
        &ui,
        move || store.try_flush(),
        move |ui, answer| {
            let (text, is_error) = saved_feedback(done, answer);
            show_feedback(ui, &text, is_error);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{
        Lost, SettingsPersister, SettingsWriteError, acknowledge_saved, saved_feedback,
    };
    use crate::{harness_support::refuse_next_thread, settings::model::SettingsFile};
    use std::sync::Arc;

    #[test]
    fn the_acknowledgement_follows_the_writer_or_says_that_it_was_lost() {
        assert_eq!(
            saved_feedback("Done.", Ok(Ok(()))),
            ("Done.".to_owned(), false)
        );
        let failed = SettingsWriteError::Io(std::io::Error::other("disk full"));
        assert_eq!(
            saved_feedback("Done.", Ok(Err(failed))),
            ("Could not save the change: disk full".to_owned(), true)
        );
        assert_eq!(
            saved_feedback("Done.", Err(Lost::Closed)),
            ("Could not save the change: the work was stopped before it ended.".to_owned(), true)
        );

        let scratch = tempfile::tempdir().expect("a temporary settings directory");
        let store = Arc::new(SettingsPersister::spawn(
            scratch.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let fault = refuse_next_thread("preferences-save-ack");
        acknowledge_saved(&slint::Weak::default(), &store, "Done.");
        assert!(!fault.reached());
        assert!(fault.withdraw());
    }

    /// The Reset Tutorial Progress line claims success only when the settings writer did; a
    /// failed write is shown as an error with its cause.
    #[test]
    fn the_reset_acknowledgement_follows_the_writers_answer() {
        let ok: Result<(), SettingsWriteError> = Ok(());
        assert_eq!(
            saved_feedback("Tutorial progress was reset.", Ok(ok)),
            ("Tutorial progress was reset.".to_owned(), false)
        );
        let failed: Result<(), SettingsWriteError> =
            Err(SettingsWriteError::Io(std::io::Error::other("disk full")));
        let (text, is_error) = saved_feedback("Tutorial progress was reset.", Ok(failed));
        assert!(is_error);
        assert!(
            text.contains("disk full") && !text.contains("was reset"),
            "{text}"
        );
    }

    #[test]
    fn a_held_rig_does_not_spoil_the_line_under_the_tutorial_buttons() {
        let held = SettingsWriteError::NotSaved(vec![
            "The camera rig \"Rig 1\" is not saved.".into(),
        ]);
        assert_eq!(
            saved_feedback("Tutorial progress was reset.", Ok(Err(held))),
            ("Tutorial progress was reset.".to_owned(), false)
        );
    }
}
