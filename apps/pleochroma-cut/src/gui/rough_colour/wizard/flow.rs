//! The state changes of the wizard's edits that must stay recoverable and consistent.
//!
//! They are: lock changes and refinement in the Undo list, boundary marks that are only taken once the
//! setup worked, suggestions that never outlive a failure, masks that survive a new prepare, the
//! choice of the LED kind, and the check at close. Window-free, so each rule has a test.

use super::{
    fitwork::FitSetup,
    state::{Job, LoadedColour, State, StoredOffer},
    steps,
    work::{BacklightChoice, PreparedView, SceneData, ViewFiles},
};
use pleochroma::{color::led::LedKind, optics::zoning::ZonedAbsorption};
use pleochroma_cut_core::rough_plan::{
    colour_fit::{
        solve::{FitSetupRecord, FitSurface},
        zones::{ZoneEdit, ZoneEditError, ZoneSuggestion, apply_with_locks},
    },
    locate::ViewPolyline,
    photometry::{PixelMask, WorkingGrid},
};
use pleochroma_vault::model::zoning::ColourRevision;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The commit point of a job that writes something durable (the vault, a report folder).
///
/// Once the cancel flag is raised before it, the work stops with "Cancelled." and nothing is
/// written. After the write began, the result is delivered as what it is.
///
/// # Errors
///
/// "Cancelled." when the flag is raised.
pub fn commit_point(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled.".to_owned())
    } else {
        Ok(())
    }
}

/// The phases of a job that ends in a durable write (the Accept store job).
///
/// `prepare`, then `verify` the prepared value (under the lock `prepare`
/// took), then `write` it. A raised cancel flag stops the job before every phase, so a Cancel
/// reaches into the work and the write is never started after it.
///
/// # Errors
///
/// "Cancelled." or the failing phase's message.
pub fn staged_commit<T, E: From<String>>(
    cancel: &AtomicBool,
    prepare: impl FnOnce() -> Result<T, E>,
    verify: impl FnOnce(&T) -> Result<(), E>,
    write: impl FnOnce(T) -> Result<(), E>,
) -> Result<(), E> {
    commit_point(cancel)?;
    let prepared = prepare()?;
    commit_point(cancel)?;
    verify(&prepared)?;
    commit_point(cancel)?;
    write(prepared)
}

/// The record of how a fit was made as report lines for the Setup section.
#[must_use]
pub fn setup_lines(setup: &FitSetupRecord) -> Vec<String> {
    let surface = match setup.surface {
        FitSurface::Polished => "polished".to_owned(),
        FitSurface::Frosted { alpha } => format!("frosted, GGX alpha {alpha:.3}"),
        FitSurface::FrostedSearched => "frosted, roughness searched".to_owned(),
    };
    let mut lines = vec![
        format!("Surface: {surface}"),
        format!(
            "Backlight panel: {:.1} mm wide, {:.1} mm behind the stone",
            setup.panel_size_mm, setup.panel_setback_mm
        ),
        format!("Edge band: {} px", setup.edge_band_px),
    ];
    lines.extend(setup.coverage_notes.iter().cloned());
    lines
}

/// What the marks give for one "Fit Zone" press (see [`State::boundary_marks`]).
#[derive(Debug, Clone, PartialEq)]
pub enum BoundaryMarks {
    /// Fewer than two views are marked.
    TooFew,
    /// A slab or sector: this is the first boundary, the second is still to be marked.
    NeedSecond(Vec<ViewPolyline>),
    /// The boundaries to locate (`second` is empty for a one-boundary shape).
    Ready {
        /// The first boundary.
        first: Vec<ViewPolyline>,
        /// The second boundary.
        second: Vec<ViewPolyline>,
    },
}

/// What a new edge band asks for.
#[derive(Debug)]
pub enum BandChange {
    /// Nothing: it is the band in effect, or the masks there are cannot be made again.
    Unchanged,
    /// No view has a mask of its own: the band is stored for the next Prepare.
    Stored,
    /// The masks of these views are made again; the band is stored together with them.
    Recompute {
        /// The mesh, rig and alignment.
        data: Arc<SceneData>,
        /// `(view, name, working grid)` of every view prepared from original photos.
        views: Vec<(usize, String, WorkingGrid)>,
    },
}

impl State {
    /// Says what the typed edge band needs. It is stored here only when no view has a mask.
    pub fn change_band(&mut self, edge_band_px: usize) -> BandChange {
        if edge_band_px == self.edge_band_px {
            return BandChange::Unchanged;
        }
        // A view restored from the plan's cache keeps its stored masks.
        let views: Vec<(usize, String, WorkingGrid)> = self
            .prepared
            .iter()
            .flatten()
            .filter(|v| !v.is_cached())
            .map(|v| (v.view, v.name.clone(), v.grid))
            .collect();
        if views.is_empty() {
            self.edge_band_px = edge_band_px;
            return BandChange::Stored;
        }
        self.scene_data()
            .map_or(BandChange::Unchanged, |data| BandChange::Recompute {
                data,
                views,
            })
    }

    /// Takes the recomputed masks and the band they were made with. A view that is no longer
    /// there is passed over.
    pub fn take_masks(&mut self, edge_band_px: usize, masks: Vec<(usize, PixelMask)>) {
        self.edge_band_px = edge_band_px;
        for (view, mask) in masks {
            if let Some(Some(prepared)) = self.prepared.get_mut(view) {
                let prepared = Arc::make_mut(prepared);
                prepared.masks.set_auto(&prepared.observed.mask, mask);
            }
        }
        self.forget_fit();
    }

    /// A lock or unlock, with one Undo step when it changed something.
    /// The geometry stays, so the fit stays.
    ///
    /// Returns whether the locks changed.
    ///
    /// # Errors
    ///
    /// The edit is refused; nothing changes and no Undo step is made.
    pub fn apply_lock_change(&mut self, edit: &ZoneEdit) -> Result<bool, ZoneEditError> {
        let (_, locks) = apply_with_locks(&self.geometry_or_empty(), &self.locks, edit)?;
        if locks == self.locks {
            return Ok(false);
        }
        self.push_zone_undo();
        self.locks = locks;
        Ok(true)
    }

    /// The color of plan `plan_id` was written with `revision`: while the window still shows that
    /// plan, a later Accept may replace it.
    pub fn note_stored(&mut self, plan_id: i64, revision: ColourRevision) {
        if self.context.as_ref().and_then(|c| c.plan_id) != Some(plan_id) {
            return;
        }
        self.loaded_colour = Some(LoadedColour {
            revision,
            plan_saved: false,
        });
        self.colour_conflict = false;
        self.stored_offer = StoredOffer::Settled;
    }

    /// Takes a refined geometry, after one Undo step with the geometry it replaces.
    pub fn adopt_refined(&mut self, zoned: ZonedAbsorption) {
        self.push_zone_undo();
        self.geometry = Some(zoned);
        self.forget_overlay();
        self.forget_fit();
    }

    /// Takes the result of a suggestion run. The earlier list goes first, so a failed or empty
    /// run never leaves suggestions of an older fit on offer. Returns how many are offered.
    ///
    /// # Errors
    ///
    /// The run's own message.
    pub fn replace_suggestions(
        &mut self,
        result: Result<Vec<ZoneSuggestion>, String>,
    ) -> Result<usize, String> {
        self.suggestions.clear();
        let list = result?;
        let count = list.len();
        self.suggestions = list;
        Ok(count)
    }

    /// What a "Fit Zone" press would use. Reads only: nothing is taken until
    /// [`commit_boundary`](Self::commit_boundary), so a failed setup or run loses no mark.
    #[must_use]
    pub fn boundary_marks(&self, needs_second: bool) -> BoundaryMarks {
        let lines = self.marks.polylines();
        if lines.len() < 2 {
            return BoundaryMarks::TooFew;
        }
        if !needs_second {
            return BoundaryMarks::Ready {
                first: lines,
                second: Vec::new(),
            };
        }
        match &self.pending_first {
            None => BoundaryMarks::NeedSecond(lines),
            Some(first) => BoundaryMarks::Ready {
                first: first.clone(),
                second: lines,
            },
        }
    }

    /// The first boundary of a slab or sector is kept and the marks start again.
    pub fn keep_first_boundary(&mut self, lines: Vec<ViewPolyline>) {
        self.pending_first = Some(lines);
        self.marks.clear();
    }

    /// The boundaries were located: the marks and the kept first boundary are spent.
    pub fn commit_boundary(&mut self) {
        self.marks.clear();
        self.pending_first = None;
    }

    /// Puts a prepared view into its slot. The brush work of the view it replaces is carried
    /// over where the grid is the same. Returns `false` when the slot no longer exists
    /// (the rig shrank while the step ran): nothing is written.
    pub fn install_prepared(&mut self, view: usize, mut prepared: PreparedView) -> bool {
        let Some(slot) = self.prepared.get_mut(view) else {
            return false;
        };
        if let Some(old) = slot.as_ref() {
            prepared
                .masks
                .carry_user_from(&prepared.observed.mask, old.masks.user());
        }
        *slot = Some(Arc::new(prepared));
        self.forget_compare();
        true
    }

    /// Changes the files of `view`. A running step read the old ones and is retired; the prepared
    /// view, the calibration and the fit made from them go. `false`: the rig has no such view.
    pub fn change_files(&mut self, view: usize, change: impl FnOnce(&mut ViewFiles)) -> bool {
        let Some(files) = self.files.get_mut(view) else {
            return false;
        };
        let before = files.clone();
        change(files);
        if *files == before {
            return true;
        }
        self.retire_inputs();
        // A view restored from the saved plan stays until its original is prepared (the original
        // is preferred then); a file alone does not throw the cached photo away.
        if let Some(slot) = self.prepared.get_mut(view)
            && slot.as_ref().is_none_or(|p| !p.is_cached())
        {
            *slot = None;
        }
        self.calibration = None;
        self.forget_fit();
        self.forget_overlay();
        self.step = steps::settle(self.step, &self.facts());
        true
    }

    /// The camera or backlight choice changed: the calibration and the fit made with it go, and a
    /// calibration job that is still running is retired (its result would be for the old choice).
    pub fn forget_calibration(&mut self) {
        self.retire_inputs();
        self.calibration = None;
        self.forget_fit();
    }

    /// Takes the LED kind picked in the list. Returns whether it is another one than before. A
    /// calibration that used the old kind goes.
    pub fn choose_led(&mut self, kind: LedKind) -> bool {
        if self.led == kind {
            return false;
        }
        self.led = kind;
        if matches!(self.backlight, BacklightChoice::Led(_)) {
            self.backlight = BacklightChoice::Led(kind);
            self.forget_calibration();
        }
        true
    }

    /// A job starts, one step at a time: with a job already running nothing changes and this
    /// returns `false`. Otherwise a 3D handle drag under way ends first (its edits would change
    /// the zones the job reads), and the job is recorded with the input epoch it starts against.
    pub fn begin_job(&mut self, ticket: u64, cancel: Arc<AtomicBool>) -> bool {
        if self.job.is_some() {
            return false;
        }
        self.end_zone_drag();
        let epoch = self.input_epoch;
        self.job = Some(Job {
            ticket,
            cancel,
            epoch,
        });
        true
    }

    /// The settings a fit about to start is made with: the names, the masks of the views it fits
    /// and the setup's surface and panel. It is captured now so a later change of the planner,
    /// the masks or the fields never rewrites it; the planned width is not here, the
    /// predictions of the fit carry it. `None` without a planner context.
    #[must_use]
    pub fn capture_fit_settings(&self, setup: &FitSetup) -> Option<FitSetupRecord> {
        let context = self.context.as_ref()?;
        Some(FitSetupRecord {
            rough_name: context.rough_name.clone(),
            rig_name: self.rig().map_or_else(String::new, |r| r.name.clone()),
            view_names: (0..self.view_count()).map(|v| self.view_name(v)).collect(),
            mask_notes: setup.views.iter().map(|view| view.mask_note()).collect(),
            surface: setup.surface.into(),
            panel_setback_mm: setup.panel_setback_mm,
            panel_size_mm: setup.panel_size_mm,
            edge_band_px: self.edge_band_px,
            coverage_notes: setup.calibration.coverage_notes.clone(),
        })
    }

    /// Whether the window holds work a close would lose without it being stored: brush marks or
    /// zones, and no accepted fit that covers them.
    #[must_use]
    pub fn unaccepted_edits(&self) -> bool {
        let zoned = self.geometry.as_ref().is_some_and(|g| !g.zones.is_empty());
        (self.has_brush_marks() || zoned) && !self.fit_accepted()
    }

    /// Whether a prepared view carries marks of the brush.
    pub(super) fn has_brush_marks(&self) -> bool {
        self.prepared
            .iter()
            .flatten()
            .any(|p| p.masks.shares().user > 0.0)
    }
}

#[cfg(test)]
mod tests;
