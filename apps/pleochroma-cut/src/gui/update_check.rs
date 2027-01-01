//! The new-version check: asks GitHub (through `pleochroma-update`) whether a newer release
//! exists and tells the user, after the user agreed once.
//!
//! The Slint side is `ui/models/update.slint` (`UpdateModel`), the question in `app.slint`, the
//! notice `ui/components/update_banner.slint` and the Preferences "Updates" section. This module
//! is the Rust half:
//!
//! - [`setup_update_check`] seeds the model from the saved [`UpdatePreferences`], wires every
//!   `UpdateModel` callback and starts the automatic check when one is due;
//! - the network request runs as a background job ([`start_check`]) and its answer lands on
//!   the window thread ([`land_check`]); nothing here blocks the UI thread, and no request is
//!   made before the user said yes;
//! - what an answer means (notice, status line, silence) is the pure [`presentation`].

use crate::gui::{
    background::{Lost, run_in_background},
    messages::MessageKind,
};
use crate::{MainWindow, UpdateModel, gui::show_toast, settings::SettingsPersister};
use pleochroma_update::{
    CheckError, GUI_TIMEOUT, Release, UpdatePreferences, notice_sentence, now_unix,
};
use slint::ComponentHandle;
use std::sync::Arc;
use tracing::{info, warn};

/// The name the request announces itself with (`pleochroma-cut/<version>` in the `User-Agent`).
const APP_NAME: &str = "pleochroma-cut";
/// This app's own version.
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// What could not be done when the check's job is lost.
const NOT_CHECKED: &str = "New versions could not be checked";

/// The answer of the check's job: when it ran and what it found.
type CheckAnswer = (u64, Result<Option<Release>, CheckError>);

crate::gui::window_local::window_local! {
    /// The release the notice on screen announces (UI thread only, like every Slint handle).
    static ANNOUNCED: Option<Release>, holds: |_| false;
}

/// What an answer of the check shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Presentation {
    /// Nothing (an automatic check that found nothing to announce, or failed).
    Nothing,
    /// The notice under the header, with its text.
    Notice(String, Release),
    /// A line under "Check Now" only (up to date, or the failure).
    Status(String),
}

/// What `result` shows. `manual` is "Check Now": it reports every outcome and announces a
/// skipped version again; an automatic check stays silent about failures and about the
/// version the user skipped.
fn presentation(
    prefs: &UpdatePreferences,
    manual: bool,
    current: &str,
    result: Result<Option<Release>, CheckError>,
) -> Presentation {
    match result {
        Ok(Some(release)) if manual || prefs.should_notify(&release) => {
            let text = format!("{}.", notice_sentence(&release, current));
            Presentation::Notice(text, release)
        }
        Ok(None) if manual => Presentation::Status(format!("Pleochroma {current} is up to date.")),
        Ok(Some(_) | None) => Presentation::Nothing,
        Err(error) if manual => Presentation::Status(capitalized(&error.to_string())),
        Err(error) => {
            warn!("The automatic check for a new version failed: {error}");
            Presentation::Nothing
        }
    }
}

/// `text` with its first letter in capitals (the error texts start in lower case).
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect::<String>() + "."
    })
}

/// The preferences after the user answered the question.
const fn answered(prefs: &mut UpdatePreferences, check_daily: bool) {
    prefs.enabled = Some(check_daily);
}

/// The preferences after the user skipped `release`.
fn skipped(prefs: &mut UpdatePreferences, release: &Release) {
    prefs.skipped_version = Some(release.version.to_string());
}

/// The saved update preferences.
fn saved(store: &SettingsPersister) -> UpdatePreferences {
    store.snapshot().settings.update_check
}

/// Seeds the model, wires the callbacks and starts the automatic check when it is due.
/// Called once from `build_main_window`, after the settings are loaded.
pub(super) fn setup_update_check(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let prefs = saved(settings_store);
    let model = ui.global::<UpdateModel>();
    model.set_consent_pending(prefs.needs_consent());
    model.set_check_enabled(prefs.enabled == Some(true));

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    model.on_consent_answered(move |check_daily: bool| {
        store.update(|s| answered(&mut s.settings.update_check, check_daily));
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let model = ui.global::<UpdateModel>();
        model.set_consent_pending(false);
        model.set_check_enabled(check_daily);
        if check_daily {
            start_check(&ui, false);
        }
    });

    let ui_weak = ui.as_weak();
    model.on_consent_dismissed(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<UpdateModel>().set_consent_pending(false);
        }
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    model.on_enabled_changed(move |on: bool| {
        store.update(|s| answered(&mut s.settings.update_check, on));
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        ui.global::<UpdateModel>().set_consent_pending(false);
        if on && saved(&store).is_due(now_unix()) {
            start_check(&ui, false);
        }
    });

    let ui_weak = ui.as_weak();
    model.on_check_now(move || {
        if let Some(ui) = ui_weak.upgrade() {
            start_check(&ui, true);
        }
    });

    let ui_weak = ui.as_weak();
    model.on_view_release(move || {
        let url = ANNOUNCED.with(|release| release.as_ref().map(|r| r.url.clone()));
        let (Some(url), Some(ui)) = (url, ui_weak.upgrade()) else {
            return;
        };
        if let Err(message) = super::external_links::open_external_url(&url) {
            warn!("{message}");
            show_toast(&ui, &message, MessageKind::Error);
        }
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    model.on_skip_release(move || {
        if let Some(release) = ANNOUNCED.take() {
            store.update(|s| skipped(&mut s.settings.update_check, &release));
        }
        hide_notice(&ui_weak);
    });

    let ui_weak = ui.as_weak();
    model.on_later(move || hide_notice(&ui_weak));

    if prefs.is_due(now_unix()) {
        start_check(ui, false);
    }
}

/// Hides the notice (the release stays remembered only while it is on screen).
fn hide_notice(ui_weak: &slint::Weak<MainWindow>) {
    ANNOUNCED.set(None);
    if let Some(ui) = ui_weak.upgrade() {
        ui.global::<UpdateModel>().set_notice_visible(false);
    }
}

/// Starts a check on a background thread. `manual` is "Check Now". A check that is already
/// running is not doubled.
fn start_check(ui: &MainWindow, manual: bool) {
    let model = ui.global::<UpdateModel>();
    if model.get_checking() {
        return;
    }
    model.set_checking(true);
    if manual {
        model.set_status_text("Checking...".into());
    }
    run_in_background(
        "update-check",
        ui,
        move || {
            (
                now_unix(),
                pleochroma_update::check(APP_NAME, CURRENT_VERSION, GUI_TIMEOUT),
            )
        },
        move |ui, answer| land_check(ui, manual, answer),
    );
}

/// Ends a check with its job's answer, or with the loss of the job (UI thread).
fn land_check(ui: &MainWindow, manual: bool, answer: Result<CheckAnswer, Lost>) {
    match answer {
        Ok((now, result)) => finish_check(ui, manual, now, result),
        Err(lost) => {
            // "Checking..." is replaced, the retry is enabled again.
            ui.global::<UpdateModel>().set_checking(false);
            warn!("{}", lost.sentence(NOT_CHECKED));
            show_presentation(ui, manual, lost_presentation(manual, &lost));
        }
    }
}

/// What a check without an answer shows: a manual one says so under "Check Now", a
/// background one stays silent, like every other failure of [`presentation`].
fn lost_presentation(manual: bool, lost: &Lost) -> Presentation {
    if manual {
        Presentation::Status(lost.sentence(NOT_CHECKED))
    } else {
        Presentation::Nothing
    }
}

/// Shows the answer of a finished check (UI thread) and records that it ran.
fn finish_check(
    ui: &MainWindow,
    manual: bool,
    now: u64,
    result: Result<Option<Release>, CheckError>,
) {
    let model = ui.global::<UpdateModel>();
    model.set_checking(false);
    let prefs = SettingsPersister::installed_for_this_thread().map_or_else(
        UpdatePreferences::default,
        |store| {
            store.update(|s| s.settings.update_check.last_check_unix = now);
            saved(&store)
        },
    );
    show_presentation(
        ui,
        manual,
        presentation(&prefs, manual, CURRENT_VERSION, result),
    );
}

/// Puts what a check shows on screen (UI thread).
fn show_presentation(ui: &MainWindow, manual: bool, shown: Presentation) {
    let model = ui.global::<UpdateModel>();
    match shown {
        Presentation::Nothing => {
            if manual {
                model.set_status_text(String::new().into());
            }
        }
        Presentation::Status(text) => model.set_status_text(text.into()),
        Presentation::Notice(text, release) => {
            info!("A newer version is available: {}", release.version);
            if manual {
                model.set_status_text(text.clone().into());
            }
            model.set_notice_text(text.into());
            model.set_notice_visible(true);
            ANNOUNCED.set(Some(release));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_update::{RELEASE_PAGE_PREFIX, parse_version};

    fn release(version: &str) -> Release {
        Release {
            version: parse_version(version).expect("a version"),
            tag: format!("v{version}"),
            url: format!("{RELEASE_PAGE_PREFIX}tag/v{version}"),
        }
    }

    fn enabled() -> UpdatePreferences {
        UpdatePreferences {
            enabled: Some(true),
            ..UpdatePreferences::default()
        }
    }

    #[test]
    fn a_failed_manual_start_says_so_and_a_background_one_is_silent() {
        for (lost, text) in [
            (
                Lost::NotStarted("no threads".into()),
                "New versions could not be checked: the worker thread could not be created \
                 (no threads).",
            ),
            (
                Lost::Panicked,
                "New versions could not be checked: the work stopped because of an internal \
                 error.",
            ),
        ] {
            assert_eq!(
                lost_presentation(true, &lost),
                Presentation::Status(text.to_owned())
            );
            assert_eq!(lost_presentation(false, &lost), Presentation::Nothing);
        }
    }

    #[test]
    fn every_end_of_a_check_ends_the_checking() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window");
            let model = ui.global::<UpdateModel>();
            let begin = || {
                model.set_checking(true);
                model.set_status_text("Checking...".into());
                model.set_notice_visible(false);
            };
            let lost_text = "New versions could not be checked: the work stopped because of an \
                             internal error.";
            let up_to_date = format!("Pleochroma {CURRENT_VERSION} is up to date.");

            begin();
            land_check(&ui, true, Ok((5, Ok(None))));
            assert!(!model.get_checking());
            assert_eq!(model.get_status_text().as_str(), up_to_date);

            begin();
            land_check(&ui, true, Err(Lost::Panicked));
            assert!(!model.get_checking());
            assert_eq!(model.get_status_text().as_str(), lost_text);

            begin();
            land_check(&ui, false, Err(Lost::Panicked));
            assert!(!model.get_checking());
            assert_eq!(model.get_status_text().as_str(), "Checking...");

            begin();
            land_check(&ui, true, Ok((5, Ok(Some(release("99.0.0"))))));
            assert!(!model.get_checking());
            let notice = format!(
                "Pleochroma 99.0.0 is available (this is {CURRENT_VERSION})."
            );
            assert_eq!(model.get_status_text().as_str(), notice);
            assert_eq!(model.get_notice_text().as_str(), notice);
            assert!(model.get_notice_visible());

            let folder = tempfile::tempdir().expect("a folder");
            let (store, _) = SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings open");
            let store = Arc::new(store);
            SettingsPersister::install_for_this_thread(&store);
            let before = saved(&store).last_check_unix;
            begin();
            land_check(&ui, true, Err(Lost::Panicked));
            assert!(!model.get_checking());
            assert_eq!(saved(&store).last_check_unix, before);
            begin();
            land_check(&ui, true, Ok((5, Ok(None))));
            assert!(!model.get_checking());
            assert_eq!(saved(&store).last_check_unix, 5);

            // A check that is running already is not doubled.
            model.set_checking(true);
            model.set_status_text("x".into());
            start_check(&ui, true);
            assert_eq!(model.get_status_text().as_str(), "x");
        });
    }

    #[test]
    fn a_newer_release_is_announced_with_both_versions() {
        let shown = presentation(&enabled(), false, "0.7.2", Ok(Some(release("0.7.3"))));
        assert_eq!(
            shown,
            Presentation::Notice(
                "Pleochroma 0.7.3 is available (this is 0.7.2).".to_owned(),
                release("0.7.3")
            )
        );
    }

    #[test]
    fn the_skipped_version_is_silent_automatically_but_not_for_check_now() {
        let mut prefs = enabled();
        skipped(&mut prefs, &release("0.7.3"));
        assert_eq!(prefs.skipped_version.as_deref(), Some("0.7.3"));
        let found = Ok(Some(release("0.7.3")));
        assert_eq!(
            presentation(&prefs, false, "0.7.2", found.clone()),
            Presentation::Nothing
        );
        assert!(matches!(
            presentation(&prefs, true, "0.7.2", found),
            Presentation::Notice(..)
        ));
        // A still newer version is announced again.
        assert!(matches!(
            presentation(&prefs, false, "0.7.2", Ok(Some(release("0.7.4")))),
            Presentation::Notice(..)
        ));
    }

    #[test]
    fn up_to_date_is_reported_only_by_check_now() {
        assert_eq!(
            presentation(&enabled(), true, "0.7.2", Ok(None)),
            Presentation::Status("Pleochroma 0.7.2 is up to date.".to_owned())
        );
        assert_eq!(
            presentation(&enabled(), false, "0.7.2", Ok(None)),
            Presentation::Nothing
        );
    }

    #[test]
    fn a_failure_is_reported_only_by_check_now() {
        let failed = Err(CheckError::RateLimited);
        assert_eq!(
            presentation(&enabled(), false, "0.7.2", failed.clone()),
            Presentation::Nothing
        );
        assert_eq!(
            presentation(&enabled(), true, "0.7.2", failed),
            Presentation::Status("GitHub's request limit is used up; try again later.".to_owned())
        );
    }

    #[test]
    fn the_announced_release_goes_with_its_window() {
        ANNOUNCED.set(Some(release("0.7.3")));
        assert_eq!(ANNOUNCED.with(Clone::clone), Some(release("0.7.3")));
        crate::gui::window_local::release_all();
        assert_eq!(ANNOUNCED.with(Clone::clone), None);
        assert_eq!(ANNOUNCED.take(), None);
    }

    #[test]
    fn the_answer_to_the_question_is_stored_and_ends_the_asking() {
        let mut prefs = UpdatePreferences::default();
        assert!(prefs.needs_consent());
        answered(&mut prefs, false);
        assert!(!prefs.needs_consent());
        assert!(!prefs.is_due(u64::MAX), "Don't Check never checks");
        answered(&mut prefs, true);
        assert!(prefs.is_due(now_unix()));
    }
}
