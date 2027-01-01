//! What one look at the Trials view compares before it does any work: the editor's [`Moment`],
//! the [`Snap`] taken for it and the [`ViewSeen`] inputs of the view. With nothing changed, a
//! look reads no history, builds no key and builds no row.

use super::{Hub, default_axis::Catalogue, record};
use crate::{
    BaselineModel, MainWindow,
    gui::editor::{baseline, callbacks::baseline_marker, state::EditorState},
};
use pleochroma_editor::{sweep::RowMetrics, trials::revisions_of};
use pleochroma_vault::db::sqlite::MaterialsRevision;
use slint::{ComponentHandle, SharedString};
use std::{cell::RefCell, rc::Rc, sync::atomic::Ordering};

/// What a look at the editor compares before it reads anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moment {
    /// The design epoch (another one is another design).
    pub(super) epoch: u64,
    /// The design generation.
    pub(super) generation: u64,
    /// Whether a design is open.
    pub(super) has_design: bool,
    /// The revision of the custom materials the keys are built from.
    pub(super) materials: Option<MaterialsRevision>,
}

impl Moment {
    fn of(state: &EditorState, materials: Option<MaterialsRevision>) -> Self {
        Self {
            epoch: state.design_epoch.load(Ordering::Relaxed),
            generation: state.current_generation(),
            has_design: state.has_design,
            materials,
        }
    }
}

/// The editor as one look at it found it.
pub(super) struct Snap {
    /// The design epoch (another one is another design).
    pub(super) epoch: u64,
    pub(super) generation: u64,
    /// The material key of the design now.
    pub(super) key: String,
    /// The history's `(revision, undone)` pairs.
    pub(super) revisions: Vec<(u64, bool)>,
    pub(super) has_design: bool,
}

impl Snap {
    pub(super) fn of(state: &EditorState, catalogue: &Catalogue) -> Self {
        Self {
            epoch: state.design_epoch.load(Ordering::Relaxed),
            generation: state.current_generation(),
            key: record::key_of_design(catalogue, &state.design),
            revisions: revisions_of(&state.session),
            has_design: state.has_design,
        }
    }
}

/// Everything the view is built from besides the book.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ViewSeen {
    /// The moment of the snapshot the view reads.
    pub(super) moment: Option<Moment>,
    /// The Baseline's marker.
    pub(super) baseline: (u64, bool),
    /// The Baseline's label; empty without a Baseline.
    pub(super) label: SharedString,
    /// The Baseline's key and figures.
    pub(super) figures: Option<(String, Option<RowMetrics>)>,
    /// Whether a re-score is under way.
    pub(super) rescoring: bool,
    /// Whether a pattern measurement is under way.
    pub(super) measuring: bool,
}

impl Hub {
    /// The snapshot of `state` as it is: the kept one while the [`Moment`] is the same, else a
    /// new one.
    pub(super) fn snap_now(
        &mut self,
        state: &EditorState,
        materials: Option<MaterialsRevision>,
    ) -> Rc<Snap> {
        let moment = Moment::of(state, materials);
        if let Some((_, snap)) = self.seen.as_ref().filter(|(seen, _)| *seen == moment) {
            return Rc::clone(snap);
        }
        let snap = Rc::new(Snap::of(state, &self.catalogue));
        self.seen = Some((moment, Rc::clone(&snap)));
        #[cfg(test)]
        {
            self.snaps += 1;
        }
        snap
    }

    /// [`Self::snap_now`] of the editor state; while it is held elsewhere, the kept snapshot
    /// (`None` before the first look).
    pub(super) fn snap_of(
        &mut self,
        state: &RefCell<EditorState>,
        materials: Option<MaterialsRevision>,
    ) -> Option<Rc<Snap>> {
        match state.try_borrow() {
            Ok(state) => Some(self.snap_now(&state, materials)),
            Err(_) => self.seen.as_ref().map(|(_, snap)| Rc::clone(snap)),
        }
    }

    /// The inputs of the view as the Baseline strip and the runs stand now.
    pub(super) fn view_seen(&self, ui: &MainWindow) -> ViewSeen {
        let strip = ui.global::<BaselineModel>();
        ViewSeen {
            moment: self.seen.as_ref().map(|(moment, _)| *moment),
            baseline: baseline_marker(),
            label: if strip.get_has_baseline() {
                strip.get_label()
            } else {
                SharedString::new()
            },
            figures: baseline::baseline_figures(),
            rescoring: self.rescoring.is_some(),
            measuring: self.pattern_run.is_some(),
        }
    }

    /// Whether the view is to be built: it is on screen, and the list changed, an input differs
    /// from the last build, or it was hidden at the last look.
    pub(super) fn view_due(&self, showing: bool, now: &ViewSeen) -> bool {
        showing && (self.book_changed || self.seen_view.as_ref() != Some(now))
    }

    /// The view was built from `now`.
    pub(super) fn view_built(&mut self, now: ViewSeen) {
        self.seen_view = Some(now);
        self.book_changed = false;
        #[cfg(test)]
        {
            self.views += 1;
        }
    }
}
