//! The confirm step's "Picture Quality" sliders: what changing one does to an open offer.
//!
//! The offer's list of designs was computed for the preview size and samples in force when
//! it opened (the stored pictures' fingerprint includes both). When the user moves a slider
//! while a startup or Regenerate offer is open, the list is stale, so this module counts again
//! with the new values: [`OfferRecount::quality_changed`] switches the dialog to "counting"
//! (Generate off) at once, and about [`RECOUNT_DELAY`] after the LAST change a background
//! scan (`spawn_missing_preview_scan`, the one the startup offer and the Regenerate path
//! already use) replaces the offer's ids and count. An import offer holds exactly the imported
//! designs and is never re-counted.
//!
//! The values themselves are persisted by the same `SettingsModel` callbacks the Render &
//! Output tab uses (registered in `quality_controls::setup`), and `start_batch` reads the
//! settings snapshot when Generate is pressed, so the batch always uses the values on screen.

use super::{
    scan::{WantedPictures, spawn_missing_preview_scan},
    wiring::{land_regeneration, slint_len},
};
use crate::{
    BatchModel, MainWindow,
    gui::batch::regenerate_all::{
        Counted, OfferScope, ScopeKind, missing_choice_label, next_scope_generation, offered_ids,
        scope_is_current, set_offered_ids,
    },
    settings::SettingsPersister,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Timer, TimerMode, Weak};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// How long after the last slider change the re-count starts.
pub(super) const RECOUNT_DELAY: Duration = Duration::from_millis(400);

/// Which trigger opened the confirm step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OfferKind {
    /// The once-per-session scan of the whole library: the offer IS the scan result.
    Startup,
    /// A Regenerate command: the offer holds every chosen design and the scan result is
    /// restricted to them ("missing or outdated only").
    Regenerate,
    /// An import: exactly the imported designs, whatever the settings.
    Import,
}

impl OfferKind {
    /// The kind of an open offer from the two flags `BatchModel` carries.
    pub(super) const fn of(from_import: bool, regenerate: bool) -> Self {
        if from_import {
            Self::Import
        } else if regenerate {
            Self::Regenerate
        } else {
            Self::Startup
        }
    }

    /// Whether a quality change makes this offer's list stale.
    pub(super) const fn recounts(self) -> bool {
        !matches!(self, Self::Import)
    }
}

/// The designs a new count lists. A regeneration whose list has landed counts that list again;
/// everything else lists the library, so a count that replaces the first one still finds it.
fn recount_scope(kind: OfferKind, offer_count: i32, offered: Vec<i64>) -> OfferScope {
    if kind == OfferKind::Regenerate && offer_count >= 0 {
        OfferScope::Designs(offered)
    } else {
        OfferScope::Library
    }
}

/// The kind of the confirm step that is open right now, if one is.
fn open_kind(ui: &MainWindow) -> Option<OfferKind> {
    let model = ui.global::<BatchModel>();
    (model.get_preview_visible() && model.get_preview_confirming()).then(|| {
        OfferKind::of(
            model.get_preview_offer_from_import(),
            model.get_preview_offer_regenerate(),
        )
    })
}

/// Writes a finished re-count into the dialog and ends its "counting" state.
fn publish(ui: &MainWindow, kind: OfferKind, counted: &Counted) {
    match kind {
        OfferKind::Regenerate => land_regeneration(ui, counted),
        OfferKind::Startup => {
            set_offered_ids(ui, ScopeKind::Preview, &counted.missing);
            let model = ui.global::<BatchModel>();
            model.set_preview_offer_count(slint_len(counted.missing.len()));
            model.set_preview_offer_counting(false);
        }
        // An import offer is exact and never counted again.
        OfferKind::Import => {}
    }
}

/// Starts the background count with the settings as they are NOW.
fn start_scan(
    ui_weak: &Weak<MainWindow>,
    db: &Arc<Mutex<Database>>,
    settings_store: &SettingsPersister,
) {
    let Some(ui) = ui_weak.upgrade() else {
        return;
    };
    let Some(kind) = open_kind(&ui) else {
        return;
    };
    if !kind.recounts() {
        return;
    }
    let scope = recount_scope(
        kind,
        ui.global::<BatchModel>().get_preview_offer_count(),
        offered_ids(&ui, ScopeKind::Preview).0,
    );
    let generation = next_scope_generation(&ui, ScopeKind::Preview);
    let settings = settings_store.snapshot().settings;
    spawn_missing_preview_scan(
        ui_weak.clone(),
        Arc::clone(db),
        WantedPictures::of(&settings),
        scope,
        Some(generation),
        move |ui, counted| {
            // Dropped when a newer change or a newer dialog superseded this count, or the
            // question was answered meanwhile.
            if !scope_is_current(ui, ScopeKind::Preview, generation) || open_kind(ui) != Some(kind)
            {
                return;
            }
            publish(ui, kind, &counted);
        },
    );
}

/// The debounced re-count of an open confirm step. One per main window, shared by the two
/// slider callbacks.
pub(super) struct OfferRecount {
    ui_weak: Weak<MainWindow>,
    db: Arc<Mutex<Database>>,
    settings_store: Arc<SettingsPersister>,
    timer: Timer,
}

impl OfferRecount {
    pub(super) fn new(
        ui: &MainWindow,
        db: &Arc<Mutex<Database>>,
        settings_store: &Arc<SettingsPersister>,
    ) -> Rc<Self> {
        Rc::new(Self {
            ui_weak: ui.as_weak(),
            db: Arc::clone(db),
            settings_store: Arc::clone(settings_store),
            timer: Timer::default(),
        })
    }

    /// Called after a picture-quality slider's new value was stored. Does nothing unless a
    /// startup or Regenerate offer is open.
    pub(super) fn quality_changed(&self) {
        let Some(ui) = self.ui_weak.upgrade() else {
            return;
        };
        let Some(kind) = open_kind(&ui) else {
            return;
        };
        if !kind.recounts() {
            return;
        }
        // The list on screen is stale from this moment: a count still running was made with
        // older values, and Generate stays off until the new count lands.
        let _ = next_scope_generation(&ui, ScopeKind::Preview);
        let model = ui.global::<BatchModel>();
        model.set_preview_offer_counting(true);
        if kind == OfferKind::Regenerate {
            model.set_preview_offer_missing_count(-1);
            model.set_preview_offer_missing_label(missing_choice_label(None).into());
        }
        let ui_weak = self.ui_weak.clone();
        let db = Arc::clone(&self.db);
        let settings_store = Arc::clone(&self.settings_store);
        // Restarting a running timer is the debounce: only the last change gets to fire.
        self.timer
            .start(TimerMode::SingleShot, RECOUNT_DELAY, move || {
                start_scan(&ui_weak, &db, &settings_store);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::preview::wiring::open_offer;
    use pleochroma_cut_ui_units::on_ui_thread;

    #[test]
    fn a_recount_replaces_the_offer_of_its_kind() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BatchModel>();
            let recounted = |kind: OfferKind, missing: Vec<i64>| {
                open_offer(&ui, &[1, 2, 3], false);
                model.set_preview_offer_regenerate(kind == OfferKind::Regenerate);
                model.set_preview_offer_counting(true);
                let counted = Counted {
                    all: vec![5, 6, 7],
                    missing,
                };
                publish(&ui, kind, &counted);
                offered_ids(&ui, ScopeKind::Preview)
            };

            assert_eq!(
                recounted(OfferKind::Startup, vec![7, 5]),
                (vec![7, 5], vec![])
            );
            assert_eq!(model.get_preview_offer_count(), 2);
            assert!(!model.get_preview_offer_counting());

            recounted(OfferKind::Startup, Vec::new());
            assert_eq!(model.get_preview_offer_count(), 0);
            assert!(!model.get_preview_offer_counting());

            assert_eq!(
                recounted(OfferKind::Regenerate, vec![7, 5]),
                (vec![5, 6, 7], vec![7, 5])
            );
            assert_eq!(model.get_preview_offer_count(), 3);
            assert_eq!(model.get_preview_offer_missing_count(), 2);
            assert!(!model.get_preview_offer_counting());

            assert_eq!(
                recounted(OfferKind::Import, vec![7, 5]),
                (vec![1, 2, 3], vec![])
            );
            assert!(model.get_preview_offer_counting());
        });
    }

    #[test]
    fn a_quality_change_during_the_count_still_lists_the_library() {
        use OfferKind::{Regenerate, Startup};
        assert_eq!(
            recount_scope(Regenerate, -1, Vec::new()),
            OfferScope::Library
        );
        assert_eq!(
            recount_scope(Regenerate, 2, vec![5, 6]),
            OfferScope::Designs(vec![5, 6])
        );
        assert_eq!(
            recount_scope(Regenerate, 0, Vec::new()),
            OfferScope::Designs(Vec::new())
        );
        assert_eq!(
            recount_scope(Startup, 4, vec![1, 2, 3, 4]),
            OfferScope::Library
        );
    }

    #[test]
    fn the_kind_follows_the_dialog_flags() {
        assert_eq!(OfferKind::of(false, false), OfferKind::Startup);
        assert_eq!(OfferKind::of(false, true), OfferKind::Regenerate);
        assert_eq!(OfferKind::of(true, false), OfferKind::Import);
        assert!(OfferKind::Startup.recounts());
        assert!(OfferKind::Regenerate.recounts());
        assert!(!OfferKind::Import.recounts(), "an import offer is exact");
    }
}
