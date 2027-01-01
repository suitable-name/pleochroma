//! An accepted choice of the HDR map: the one thing that replaces an earlier one.

use super::design_lighting::{Arrival, arrival_of, opening_mark};
use crate::{MainWindow, gui::render_jobs::view::session};

/// The newest map choice at the moment it was made. Made only for a choice that counts.
pub(in crate::gui) struct MapChoice {
    stamp: (u64, u64),
    opening: u64,
}

impl MapChoice {
    /// Makes the newest map choice.
    #[must_use]
    pub(in crate::gui) fn take() -> Self {
        let stamp = session::next_map_choice();
        #[cfg(feature = "ui-harness")]
        crate::harness_support::HDR_ANSWERS.opened(stamp.1);
        Self {
            stamp,
            opening: opening_mark(),
        }
    }

    /// Runs `apply` when no newer choice was made since; an older answer is dropped without a
    /// word.
    pub(in crate::gui) fn land(
        self,
        ui: &MainWindow,
        apply: impl FnOnce(&MainWindow, Arrival) + 'static,
    ) {
        let Self { stamp, opening } = self;
        // The question is asked inside: the harness can hold the answer while a newer choice
        // is made.
        let land = move |ui: &MainWindow| {
            let current = session::map_choice_is_current(stamp);
            if current {
                apply(ui, arrival_of(opening));
            }
            current
        };
        #[cfg(feature = "ui-harness")]
        crate::harness_support::HDR_ANSWERS.deliver(stamp.1, ui, land);
        #[cfg(not(feature = "ui-harness"))]
        land(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::MapChoice;
    use crate::{
        MainWindow,
        bridge::render_thread::RenderContext,
        gui::{
            render::design_lighting::{
                Arrival, design_opened, hold_for_job_view, setup_design_lighting_callbacks,
            },
            render_jobs::view::session,
        },
        settings::{SettingsFile, SettingsPersister},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    /// Lands `choice` and returns what its answer was told, if it ran.
    fn landed(ui: &MainWindow, choice: MapChoice) -> Option<Arrival> {
        let landed = Rc::new(Cell::new(None));
        let sink = Rc::clone(&landed);
        choice.land(ui, move |_, arrival| sink.set(Some(arrival)));
        landed.get()
    }

    #[test]
    fn a_choice_lands_only_while_it_is_the_newest() {
        on_ui_thread(|| {
            let folder = tempfile::tempdir().expect("a folder");
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let store = Arc::new(SettingsPersister::spawn(
                folder.path().join("settings.toml"),
                SettingsFile::default(),
            ));
            setup_design_lighting_callbacks(&ui, &ctx, &store);

            let choice = MapChoice::take();
            assert_eq!(landed(&ui, choice), Some(Arrival::Newest));

            let older = MapChoice::take();
            let newer = MapChoice::take();
            assert_eq!(landed(&ui, older), None);
            assert_eq!(landed(&ui, newer), Some(Arrival::Newest));

            let choice = MapChoice::take();
            session::hdr_chosen(&ui, false);
            assert_eq!(landed(&ui, choice), None);

            let choice = MapChoice::take();
            design_opened(&ui, "", false);
            assert_eq!(landed(&ui, choice), Some(Arrival::Uncovered));

            let choice = MapChoice::take();
            design_opened(&ui, "", false);
            assert!(hold_for_job_view(&ui));
            assert_eq!(landed(&ui, choice), Some(Arrival::Covered));
        });
    }
}
