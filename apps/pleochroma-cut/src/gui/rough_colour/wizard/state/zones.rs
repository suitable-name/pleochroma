//! The zone edits of the wizard state: the 3D handles, Undo, the handle drag and its origin.

use super::{State, Step, ZONE_UNDO_DEPTH, ZoneSnapshot};
use crate::gui::rough_colour::{
    handles::{Handle, RoughReach, handles_for},
    wizard::{host::STEP_RUNNING, zone_rows},
};
use glam::DVec3;
use pleochroma::optics::zoning::{MAX_ZONES, ZoneShape, ZonedAbsorption};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{
    ZoneEdit, ZoneEditError, apply_with_locks,
};
use std::fmt;

// The sentence of `State::zones_full` names the limit.
const _: () = assert!(MAX_ZONES == 4, "the sentence says four");

/// Why a move of a zone handle was not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DragRefusal {
    /// A step works on the zones.
    StepRunning,
    /// No drag is under way (a step that has ended meanwhile took it).
    NoDrag,
    /// The edit itself is refused: a locked number, an invalid shape.
    Edit(ZoneEditError),
}

impl fmt::Display for DragRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StepRunning => f.write_str(STEP_RUNNING),
            Self::NoDrag => f.write_str("The drag was ended by a step. Press the handle again."),
            Self::Edit(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl State {
    /// The zone geometry or an empty one (the base zone only).
    #[must_use]
    pub fn geometry_or_empty(&self) -> ZonedAbsorption {
        self.geometry.clone().unwrap_or_else(|| {
            ZonedAbsorption::new(
                zone_rows::placeholder_zone(zone_rows::default_shape(
                    zone_rows::ShapeKind::HalfSpace,
                    DVec3::ZERO,
                    1.0,
                ))
                .absorption,
            )
        })
    }

    /// Applies `edit` as one Undo step; the outlines and the fit are forgotten. `Ok(false)`: the
    /// edit gives what is there already, so nothing changes and no Undo step is made.
    ///
    /// # Errors
    ///
    /// The edit is refused; nothing changes.
    pub fn apply_zone_edit(&mut self, edit: &ZoneEdit) -> Result<bool, ZoneEditError> {
        let before = self.geometry_or_empty();
        let (zoned, locks) = apply_with_locks(&before, &self.locks, edit)?;
        if zoned == before && locks == self.locks {
            return Ok(false);
        }
        self.push_zone_undo();
        self.geometry = Some(zoned);
        self.locks = locks;
        self.forget_overlay();
        self.forget_fit();
        Ok(true)
    }

    /// Adds a zone of `shape` and selects it.
    ///
    /// # Errors
    ///
    /// The list is full or the shape does not validate; nothing changes.
    pub fn add_zone(&mut self, shape: ZoneShape) -> Result<(), ZoneEditError> {
        self.apply_zone_edit(&ZoneEdit::Add {
            zone: zone_rows::placeholder_zone(shape),
            position: None,
        })?;
        self.selected_zone = self.geometry.as_ref().map_or(0, |g| g.zones.len());
        Ok(())
    }

    /// Adds the zone located from the marks. The marks are spent only when it was added.
    ///
    /// # Errors
    ///
    /// As [`add_zone`](Self::add_zone); the marks stay.
    pub fn take_marked_zone(&mut self, shape: ZoneShape) -> Result<(), ZoneEditError> {
        self.add_zone(shape)?;
        self.commit_boundary();
        Ok(())
    }

    /// Adds suggestion `index` as a zone and takes it off the list; the others of the same run
    /// stay. `Ok(false)`: no such entry.
    ///
    /// # Errors
    ///
    /// As [`add_zone`](Self::add_zone); the list stays as it was.
    pub fn accept_suggestion(&mut self, index: usize) -> Result<bool, ZoneEditError> {
        let Some(shape) = self.suggestions.get(index).map(|s| s.shape.clone()) else {
            return Ok(false);
        };
        // Adding the zone drops the fit and the list with it, so the list is held aside.
        let mut list = std::mem::take(&mut self.suggestions);
        let added = self.add_zone(shape);
        if added.is_ok() {
            list.remove(index);
        }
        self.suggestions = list;
        added.map(|()| true)
    }

    /// Why no further zone can be added, or `None`.
    #[must_use]
    pub fn zones_full(&self) -> Option<&'static str> {
        self.geometry
            .as_ref()
            .is_some_and(|g| g.zones.len() >= MAX_ZONES)
            .then_some(
                "The stone has four zones already, the most a fit can take. Remove one first.",
            )
    }

    /// Where the rough is and how large: the middle and the longest side of its box; 10 mm about
    /// the origin without a mesh.
    #[must_use]
    pub fn rough_reach(&self) -> RoughReach {
        self.context.as_ref().map_or(
            RoughReach {
                anchor: DVec3::ZERO,
                extent_mm: 10.0,
            },
            |context| {
                let (lo, hi) = context.mesh.bounds();
                RoughReach {
                    anchor: (lo + hi) * 0.5,
                    extent_mm: (hi - lo).max_element(),
                }
            },
        )
    }

    /// The width of the rough along its longest side, mm (10 mm without a mesh).
    #[must_use]
    pub fn extent_mm(&self) -> f64 {
        self.rough_reach().extent_mm
    }

    /// The 3D handles of the selected zone: only in the Fit step, with a zone selected. While a
    /// plane is being turned, its arrow stays on the foot the drag started on. None while a step
    /// runs: it works on the zones as they were when it started.
    #[must_use]
    pub fn zone_handles(&self) -> Vec<Handle> {
        if self.job.is_some() {
            return Vec::new();
        }
        match (&self.geometry, self.step) {
            (Some(geometry), Step::Fit) if self.selected_zone > 0 => {
                let reach = self.rough_reach();
                let anchor = self.turning_about.unwrap_or(reach.anchor);
                handles_for(
                    geometry,
                    &self.locks,
                    self.selected_zone,
                    RoughReach { anchor, ..reach },
                )
            }
            _ => Vec::new(),
        }
    }

    /// The zones as they are now.
    #[must_use]
    pub fn snapshot_zones(&self) -> ZoneSnapshot {
        ZoneSnapshot {
            geometry: self.geometry.clone(),
            locks: self.locks.clone(),
            selected_zone: self.selected_zone,
        }
    }

    /// Remembers the zones as they are now, for Undo (an edit is about to change them).
    pub fn push_zone_undo(&mut self) {
        let snapshot = self.snapshot_zones();
        self.remember_zones(snapshot);
    }

    fn remember_zones(&mut self, snapshot: ZoneSnapshot) {
        if self.zone_undo.len() >= ZONE_UNDO_DEPTH {
            self.zone_undo.remove(0);
        }
        self.zone_undo.push(snapshot);
    }

    /// Takes back the newest zone edit. Returns whether there was one.
    pub fn undo_zone_edit(&mut self) -> bool {
        let Some(previous) = self.zone_undo.pop() else {
            return false;
        };
        self.geometry = previous.geometry;
        self.locks = previous.locks;
        self.selected_zone = previous.selected_zone;
        self.drag_origin = None;
        self.turning_about = None;
        self.forget_overlay();
        self.forget_fit();
        true
    }

    /// A 3D handle drag starts: the zones as they are become the origin every edit of the drag is
    /// applied to. A drag already under way keeps its origin.
    ///
    /// While a step runs on the zones no drag starts: its result would be paired with
    /// different zones, and the drag's edits are refused for want of an origin.
    pub fn begin_zone_drag(&mut self) {
        if self.job.is_none() && self.drag_origin.is_none() {
            self.drag_origin = Some(self.snapshot_zones());
        }
    }

    /// Applies `edit` to the zones as they were when the drag started (through
    /// `apply_with_locks`, so a locked parameter refuses). The geometry follows the pointer; the
    /// fit and the outlines are forgotten.
    ///
    /// Nothing changes when the edit is refused. Returns whether this move dropped the fit.
    ///
    /// # Errors
    ///
    /// A step is running, no drag is under way, or the edit is refused (a locked parameter, an
    /// invalid result).
    pub fn drag_zone(&mut self, edit: &ZoneEdit) -> Result<bool, DragRefusal> {
        let Some(origin) = self.drag_origin.as_ref() else {
            return Err(if self.job.is_some() {
                DragRefusal::StepRunning
            } else {
                DragRefusal::NoDrag
            });
        };
        let base = origin
            .geometry
            .clone()
            .unwrap_or_else(|| self.geometry_or_empty());
        let (zoned, locks) =
            apply_with_locks(&base, &origin.locks, edit).map_err(DragRefusal::Edit)?;
        if let ZoneEdit::TurnPlane { about, .. } = edit {
            self.turning_about = Some(*about);
        }
        self.geometry = Some(zoned);
        self.locks = locks;
        self.forget_overlay();
        Ok(self.forget_fit())
    }

    /// The drag ended: one undo step if the zones changed, none if the pointer came back to
    /// where it started. Returns whether the zones changed.
    pub fn end_zone_drag(&mut self) -> bool {
        self.turning_about = None;
        let Some(origin) = self.drag_origin.take() else {
            return false;
        };
        let changed = origin.geometry != self.geometry || origin.locks != self.locks;
        if changed {
            self.remember_zones(origin);
        }
        changed
    }
}
