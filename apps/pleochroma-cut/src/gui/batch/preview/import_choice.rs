//! The question asked after an import -- generate previews now, and how -- and the
//! remembered answer that skips it.

use super::wiring::open_offer;
use crate::{
    BatchModel, MainWindow,
    settings::{ImportPreviewChoice, SettingsPersister},
};
use slint::ComponentHandle;
use std::sync::Arc;

/// The code `BatchModel::preview_import_choice` carries for `choice`.
#[must_use]
pub const fn choice_code(choice: ImportPreviewChoice) -> i32 {
    match choice {
        ImportPreviewChoice::Ask => 0,
        ImportPreviewChoice::Full => 1,
        ImportPreviewChoice::Solid => 2,
        ImportPreviewChoice::Skip => 3,
        ImportPreviewChoice::Ray => 4,
    }
}

/// The choice [`choice_code`] gave `code`; an unknown code is `Ask`.
const fn choice_from_code(code: i32) -> ImportPreviewChoice {
    match code {
        1 => ImportPreviewChoice::Full,
        2 => ImportPreviewChoice::Solid,
        3 => ImportPreviewChoice::Skip,
        4 => ImportPreviewChoice::Ray,
        _ => ImportPreviewChoice::Ask,
    }
}

/// Shows the saved choice and takes a choice picked in Preferences back into the settings.
/// Called once, with the other Preferences handlers.
pub(in crate::gui) fn setup_import_choice(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    show_saved_choice(ui, settings_store);
    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    ui.global::<BatchModel>()
        .on_import_choice_picked(move |code| {
            if let Some(ui) = ui_weak.upgrade() {
                remember_choice(&ui, &store, choice_from_code(code));
            }
        });
}

/// Shows the saved choice to the UI.
fn show_saved_choice(ui: &MainWindow, settings_store: &Arc<SettingsPersister>) {
    let choice = settings_store.snapshot().settings.import_preview_choice;
    ui.global::<BatchModel>()
        .set_preview_import_choice(choice_code(choice));
}

/// Stores `choice` as the answer to every later import and tells the UI.
pub fn remember_choice(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
    choice: ImportPreviewChoice,
) {
    settings_store.update(|s| s.settings.import_preview_choice = choice);
    ui.global::<BatchModel>()
        .set_preview_import_choice(choice_code(choice));
}

/// What to do for the `ids` an import just created, following the remembered choice:
/// ask (opening the question with the quick and remember options), start the full
/// batch, start the solid batch, or do nothing. A no-op for an empty `ids`.
pub fn offer_import_previews(ui: &MainWindow, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    let model = ui.global::<BatchModel>();
    match model.get_preview_import_choice() {
        1 | 2 | 4 => {
            open_offer(ui, ids, true);
            // The answer is already stored; do not store it again.
            model.set_preview_remember_choice(false);
            if model.get_preview_import_choice() == 1 {
                model.invoke_preview_generate_confirmed();
            } else if model.get_preview_import_choice() == 4 {
                model.invoke_preview_generate_ray_confirmed();
            } else {
                model.invoke_preview_generate_solid_confirmed();
            }
        }
        3 => {}
        _ => {
            open_offer(ui, ids, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::SettingsFile;
    use pleochroma_cut_test_support::{app_source::source, markdown::flat};
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn every_import_answer_survives_its_code() {
        for choice in [
            ImportPreviewChoice::Ask,
            ImportPreviewChoice::Full,
            ImportPreviewChoice::Solid,
            ImportPreviewChoice::Skip,
            ImportPreviewChoice::Ray,
        ] {
            assert_eq!(choice_from_code(choice_code(choice)), choice);
        }
        for unknown in [5, 9, -1] {
            assert_eq!(choice_from_code(unknown), ImportPreviewChoice::Ask);
        }
    }

    #[test]
    fn a_remembered_skip_is_taken_back_in_preferences() {
        on_ui_thread(|| {
            let dir = tempfile::tempdir().expect("a scratch directory");
            let mut file = SettingsFile::default();
            file.settings.import_preview_choice = ImportPreviewChoice::Skip;
            let path = dir.path().join("settings.toml");
            let store = Arc::new(SettingsPersister::spawn(path, file));
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BatchModel>();

            setup_import_choice(&ui, &store);
            assert_eq!(model.get_preview_import_choice(), 3);
            offer_import_previews(&ui, &[1]);
            assert!(!model.get_preview_confirming());

            model.invoke_import_choice_picked(0);
            assert_eq!(
                store.snapshot().settings.import_preview_choice,
                ImportPreviewChoice::Ask
            );
            assert_eq!(model.get_preview_import_choice(), 0);
            offer_import_previews(&ui, &[1]);
            assert!(model.get_preview_confirming());
            assert!(model.get_preview_offer_from_import());
        });
    }

    #[test]
    fn every_choice_has_its_own_code() {
        let codes = [
            ImportPreviewChoice::Ask,
            ImportPreviewChoice::Full,
            ImportPreviewChoice::Solid,
            ImportPreviewChoice::Skip,
            ImportPreviewChoice::Ray,
        ]
        .map(choice_code);
        assert_eq!(codes, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_model_comment_lists_every_code_of_the_choice() {
        let listed = [
            ImportPreviewChoice::Ask,
            ImportPreviewChoice::Full,
            ImportPreviewChoice::Solid,
            ImportPreviewChoice::Skip,
            ImportPreviewChoice::Ray,
        ]
        .map(|choice| format!("{} {}", choice_code(choice), choice.word()))
        .join(", ");
        let lines: Vec<String> = source("ui/models/batch.slint")
            .comments()
            .into_iter()
            .map(|comment| comment.text)
            .collect();
        assert!(flat(&lines.join(" ")).contains(&listed), "{listed}");
    }
}
