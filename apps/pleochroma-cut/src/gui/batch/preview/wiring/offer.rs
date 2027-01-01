//! The confirm step of the preview batch: the question every trigger opens, as a plain offer or
//! as a regeneration with its background count.

use crate::{
    BatchModel, MainWindow,
    gui::{
        batch::{
            preview::scan::{WantedPictures, spawn_missing_preview_scan},
            regenerate_all::{
                Counted, NO_DESIGNS, OfferEnv, OfferScope, ScopeKind, all_choice_label,
                missing_choice_label, next_scope_generation, offer_blocked, scope_is_current,
                set_offered_ids, set_offered_missing, set_pending_tilt,
            },
        },
        messages::MessageKind,
        show_toast,
    },
};
use slint::ComponentHandle;
use std::sync::Arc;

/// Opens the confirm step as a REGENERATION of `scope` (the Library menu's whole-catalogue
/// commands, the filter panel's filtered set): the dialog offers "missing or outdated
/// only" and "all". The missing set is the same scan the startup offer runs
/// (`spawn_missing_preview_scan`), done off the UI thread and restricted to the scope; until
/// it lands the pills read "counting...". The answer is whether a question opened: none does
/// for an empty set of designs or while a batch runs.
pub fn offer_regeneration(ui: &MainWindow, env: &OfferEnv, scope: OfferScope) -> bool {
    if matches!(&scope, OfferScope::Designs(ids) if ids.is_empty()) {
        return false;
    }
    let Some(generation) = open_question(ui, scope.known_count(), false) else {
        return false;
    };
    set_offered_ids(ui, ScopeKind::Preview, scope.known_ids());
    let model = ui.global::<BatchModel>();
    model.set_preview_offer_regenerate(true);
    model.set_preview_offer_missing_only(true);
    model.set_preview_offer_missing_count(-1);
    model.set_preview_offer_missing_label(missing_choice_label(None).into());
    model.set_preview_offer_all_label(all_choice_label(scope.known_count()).into());

    let settings = env.settings.snapshot().settings;
    spawn_missing_preview_scan(
        ui.as_weak(),
        Arc::clone(&env.db),
        WantedPictures::of(&settings),
        scope,
        Some(generation),
        move |ui, counted| {
            if scope_is_current(ui, ScopeKind::Preview, generation) {
                land_regeneration(ui, &counted);
            }
        },
    );
    true
}

/// Fills the open regeneration question with what the count found, or closes it for a library
/// without designs.
pub(in crate::gui::batch::preview) fn land_regeneration(ui: &MainWindow, counted: &Counted) {
    let model = ui.global::<BatchModel>();
    if counted.all.is_empty() {
        model.set_preview_confirming(false);
        model.set_preview_visible(false);
        set_pending_tilt(ui, false);
        show_toast(ui, NO_DESIGNS, MessageKind::Info);
        return;
    }
    set_offered_ids(ui, ScopeKind::Preview, &counted.all);
    set_offered_missing(ui, ScopeKind::Preview, &counted.missing);
    model.set_preview_offer_count(slint_len(counted.all.len()));
    model.set_preview_offer_missing_count(slint_len(counted.missing.len()));
    model.set_preview_offer_all_label(all_choice_label(Some(counted.all.len())).into());
    model.set_preview_offer_missing_label(missing_choice_label(Some(counted.missing.len())).into());
    model.set_preview_offer_counting(false);
}

/// A length as the `int` a Slint property holds, saturating instead of wrapping.
pub(in crate::gui::batch::preview) fn slint_len(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

/// Opens the confirm step for `ids`; `from_import` adds the quick solid option and the remember
/// box. The ids are kept as text in `preview_offer_exact_ids`, because an `int` cannot hold
/// every row id; the batch starts exactly these. The answer is the offer's ticket, `None` when
/// nothing opened.
pub(in crate::gui::batch::preview) fn open_offer(
    ui: &MainWindow,
    ids: &[i64],
    from_import: bool,
) -> Option<u64> {
    if ids.is_empty() {
        return None;
    }
    let ticket = open_question(ui, Some(ids.len()), from_import)?;
    set_offered_ids(ui, ScopeKind::Preview, ids);
    Some(ticket)
}

/// Opens the question for `count` designs (`None` while they are still being counted), without
/// their ids. The answer is its ticket, `None` when a batch runs.
fn open_question(ui: &MainWindow, count: Option<usize>, from_import: bool) -> Option<u64> {
    if offer_blocked(ui, ScopeKind::Preview) {
        return None;
    }
    let ticket = next_scope_generation(ui, ScopeKind::Preview);
    ui.global::<BatchModel>()
        .set_preview_offer_count(count.map_or(-1, slint_len));
    ui.global::<BatchModel>()
        .set_preview_offer_regenerate(false);
    ui.global::<BatchModel>()
        .set_preview_offer_from_import(from_import);
    ui.global::<BatchModel>().set_preview_remember_choice(false);
    ui.global::<BatchModel>().set_preview_offer_counting(false);
    // A new question: the result of the batch or count before it is not this one's.
    ui.global::<BatchModel>().set_preview_done(false);
    ui.global::<BatchModel>()
        .set_preview_summary(String::new().into());
    ui.global::<BatchModel>().set_preview_confirming(true);
    ui.global::<BatchModel>().set_preview_visible(true);
    Some(ticket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::{
            batch::regenerate_all::{confirmed_ids, offered_ids},
            long_jobs::{self, JobSpec},
        },
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::long_jobs::LongJob;
    use pleochroma_vault::db::sqlite::Database;
    use std::sync::Mutex;

    /// A landed count fills the question; a library without designs closes it; an exact set
    /// is known before the count; an empty set and a running batch open nothing.
    #[test]
    fn a_landed_count_fills_the_question_or_closes_an_empty_one() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a temporary folder");
            let env = OfferEnv {
                db: Arc::new(Mutex::new(
                    Database::new(Some(":memory:")).expect("the library opens"),
                )),
                settings: Arc::new(SettingsPersister::spawn(
                    folder.path().join("settings.toml"),
                    SettingsFile::default(),
                )),
            };

            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BatchModel>();
            assert!(offer_regeneration(&ui, &env, OfferScope::Library));
            land_regeneration(
                &ui,
                &Counted {
                    all: vec![5, 6, 7],
                    missing: vec![6],
                },
            );
            assert_eq!(model.get_preview_offer_count(), 3);
            assert_eq!(model.get_preview_offer_missing_count(), 1);
            assert_eq!(model.get_preview_offer_all_label(), "All Designs (3)");
            assert_eq!(
                model.get_preview_offer_missing_label(),
                "Missing or Outdated Only (1 design)"
            );
            assert_eq!(
                offered_ids(&ui, ScopeKind::Preview),
                (vec![5, 6, 7], vec![6])
            );
            assert!(!model.get_preview_offer_counting());

            assert!(offer_regeneration(&ui, &env, OfferScope::Library));
            model.set_pending_tilt(true);
            land_regeneration(&ui, &Counted::default());
            assert!(!model.get_preview_confirming());
            assert!(!model.get_preview_visible());
            assert_eq!(ui.get_toast_message(), "The library has no designs yet.");
            assert!(!model.get_pending_tilt());

            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BatchModel>();
            assert!(offer_regeneration(
                &ui,
                &env,
                OfferScope::Designs(vec![8, 9])
            ));
            assert_eq!(model.get_preview_offer_count(), 2);
            assert_eq!(model.get_preview_offer_all_label(), "All Designs (2)");
            assert_eq!(model.get_preview_offer_missing_count(), -1);
            assert_eq!(offered_ids(&ui, ScopeKind::Preview), (vec![8, 9], vec![]));

            let ui = MainWindow::new().expect("the window builds");
            assert!(!offer_regeneration(
                &ui,
                &env,
                OfferScope::Designs(vec![])
            ));
            assert!(!ui.global::<BatchModel>().get_preview_visible());

            let _held = long_jobs::enter(&ui, JobSpec::plain(LongJob::TiltBatch));
            assert!(!offer_regeneration(&ui, &env, OfferScope::Library));
            assert!(!ui.global::<BatchModel>().get_preview_visible());
            assert!(ui.get_toast_message().contains("running"));
        });
    }

    /// Each offer has a ticket of its own, so the count of a replaced offer is dropped; a call
    /// that opens nothing takes none.
    #[test]
    fn a_count_of_a_replaced_offer_is_dropped() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let first = open_offer(&ui, &[1, 2], false).expect("the first offer opens");
            let second = open_offer(&ui, &[3], true).expect("the second offer opens");
            assert!(!scope_is_current(&ui, ScopeKind::Preview, first));
            assert!(scope_is_current(&ui, ScopeKind::Preview, second));

            assert_eq!(open_offer(&ui, &[], false), None);
            let _held = long_jobs::enter(&ui, JobSpec::plain(LongJob::PreviewBatch));
            assert_eq!(open_offer(&ui, &[4], false), None);
            assert!(scope_is_current(&ui, ScopeKind::Preview, second));
            assert_eq!(confirmed_ids(&ui, ScopeKind::Preview), [3]);

            // The tilt dialog counts on its own: its ticket leaves this offer's current.
            let tilt = next_scope_generation(&ui, ScopeKind::Tilt);
            assert!(scope_is_current(&ui, ScopeKind::Tilt, tilt));
            assert!(scope_is_current(&ui, ScopeKind::Preview, second));
        });
    }

    #[test]
    fn an_offer_holds_the_exact_ids_it_was_opened_for() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BatchModel>();

            open_offer(&ui, &[], true);
            assert!(!model.get_preview_confirming());

            open_offer(&ui, &[5_000_000_000, 7], true);
            assert_eq!(
                confirmed_ids(&ui, ScopeKind::Preview),
                [5_000_000_000, 7]
            );
            assert_eq!(model.get_preview_offer_count(), 2);
            assert!(model.get_preview_offer_from_import());

            let _held = long_jobs::enter(&ui, JobSpec::plain(LongJob::PreviewBatch));
            open_offer(&ui, &[9], false);
            assert_eq!(
                confirmed_ids(&ui, ScopeKind::Preview),
                [5_000_000_000, 7]
            );
        });
    }
}
