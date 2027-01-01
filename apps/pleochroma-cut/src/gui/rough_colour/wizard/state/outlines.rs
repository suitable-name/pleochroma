//! The outlines of the zones over the photos: what is on show and which trace it waits for. A
//! worker traces them (`super::super::picture_jobs`); here they only get their number.

use super::State;
use crate::gui::rough_colour::wizard::{steps::Step, work::SceneData};
use pleochroma::optics::zoning::ZonedAbsorption;
use std::sync::Arc;

/// The outlines of the zones in one view, in photo pixels: `(zone, polyline)`.
pub type ViewOutlines = Vec<(usize, Vec<[f64; 2]>)>;

/// The outlines on show and the number of the zones as they are now.
#[derive(Default)]
pub(super) struct Outlines {
    views: Vec<ViewOutlines>,
    epoch: u64,
    asked: Option<u64>,
}

/// What a trace reads.
pub struct OutlineJob {
    /// The number of the zones the trace is made from.
    pub epoch: u64,
    /// The zones.
    pub geometry: ZonedAbsorption,
    /// The mesh, rig and alignment.
    pub scene: Arc<SceneData>,
}

impl State {
    /// The zones changed: the lines on show stay until the new ones come, unless no zone is
    /// left.
    pub fn forget_overlay(&mut self) {
        self.outlines.epoch += 1;
        if self.geometry.as_ref().is_none_or(|g| g.zones.is_empty()) {
            self.outlines.views.clear();
        }
    }

    /// The zones, the rough or the rig were replaced as a whole: the lines go at once.
    pub fn drop_outlines(&mut self) {
        self.outlines.epoch += 1;
        self.outlines.views.clear();
    }

    /// The trace to start now: only in the Fit step, with at least one zone and a scene, and
    /// only once for the zones as they are.
    pub fn outline_request(&mut self) -> Option<OutlineJob> {
        if self.step != Step::Fit || self.outlines.asked == Some(self.outlines.epoch) {
            return None;
        }
        let geometry = self.geometry.clone().filter(|g| !g.zones.is_empty())?;
        let scene = self.scene_data()?;
        let epoch = self.outlines.epoch;
        self.outlines.asked = Some(epoch);
        Some(OutlineJob {
            epoch,
            geometry,
            scene,
        })
    }

    /// Keeps the traced lines when they belong to the zones as they are. Returns whether they
    /// were kept.
    pub fn take_outlines(&mut self, epoch: u64, views: Vec<ViewOutlines>) -> bool {
        let current = self.outlines_current(epoch);
        if current {
            self.outlines.views = views;
        }
        current
    }

    /// Whether `epoch` is the number of the zones as they are.
    #[must_use]
    pub const fn outlines_current(&self, epoch: u64) -> bool {
        self.outlines.epoch == epoch
    }

    /// Takes a request back that could not be started, so the next push asks again.
    pub const fn withdraw_outline_request(&mut self) {
        self.outlines.asked = None;
    }

    /// The zone outlines of view `view` in its working pixels; empty for a view that is not
    /// prepared.
    #[must_use]
    pub fn zone_outlines(&self, view: usize) -> ViewOutlines {
        let Some(prepared) = self.prepared.get(view).and_then(Option::as_ref) else {
            return Vec::new();
        };
        let grid = prepared.grid;
        let working = |p: &[f64; 2]| {
            [
                (p[0] - grid.origin[0]) / grid.scale,
                (p[1] - grid.origin[1]) / grid.scale,
            ]
        };
        self.outlines.views.get(view).map_or_else(Vec::new, |lines| {
            lines
                .iter()
                .map(|(zone, points)| (*zone, points.iter().map(working).collect()))
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{State, Step, ViewOutlines};
    use crate::gui::rough_colour::wizard::test_fixtures::{cylinder_state, ready_state};
    use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneEdit, ZoneParameter};
    use std::sync::Arc;

    fn zoned_state() -> State {
        let mut state = ready_state();
        state.geometry = cylinder_state().geometry;
        state.selected_zone = 1;
        state.step = Step::Fit;
        state
    }

    fn lines(to_y: f64) -> Vec<ViewOutlines> {
        vec![vec![(1, vec![[0.5, 0.5], [3.5, to_y]])], Vec::new()]
    }

    #[test]
    fn outlines_are_asked_for_once_per_change_and_a_late_answer_is_refused() {
        let mut state = zoned_state();
        let epoch = state.outline_request().expect("a job").epoch;
        assert!(state.outline_request().is_none());

        state.withdraw_outline_request();
        assert_eq!(state.outline_request().map(|job| job.epoch), Some(epoch));

        assert!(state.take_outlines(epoch, lines(0.5)));
        state.forget_overlay();
        assert!(!state.take_outlines(epoch, lines(2.5)));
        assert_eq!(state.zone_outlines(0), lines(0.5)[0]);
        let newer = state.outline_request().expect("a job").epoch;
        assert!(newer > epoch);
        assert!(state.take_outlines(newer, lines(2.5)));

        let mut masks = zoned_state();
        masks.step = Step::Masks;
        assert!(masks.outline_request().is_none());
        let mut bare = zoned_state();
        bare.geometry = None;
        assert!(bare.outline_request().is_none());
        let mut unaligned = zoned_state();
        unaligned.alignment = None;
        assert!(unaligned.outline_request().is_none());
    }

    #[test]
    fn an_edit_keeps_the_old_outlines_until_the_new_ones_come() {
        let traced = || {
            let mut state = zoned_state();
            let epoch = state.outline_request().expect("a job").epoch;
            assert!(state.take_outlines(epoch, lines(0.5)));
            state
        };
        let mut edited = traced();
        let radius = ZoneEdit::SetParameter {
            zone: 1,
            parameter: ZoneParameter::ROut,
            value: 4.0,
        };
        assert_eq!(edited.apply_zone_edit(&radius), Ok(true));
        assert_eq!(edited.zone_outlines(0), lines(0.5)[0]);

        let mut removed = traced();
        assert_eq!(
            removed.apply_zone_edit(&ZoneEdit::Remove { zone: 1 }),
            Ok(true)
        );
        assert_eq!(removed.zone_outlines(0), [] as [(usize, std::vec::Vec<[f64; 2]>); 0]);

        let mut zones = traced();
        zones.forget_zones();
        assert_eq!(zones.zone_outlines(0), [] as [(usize, std::vec::Vec<[f64; 2]>); 0]);

        let mut computed = traced();
        computed.forget_computed();
        assert_eq!(computed.zone_outlines(0), [] as [(usize, std::vec::Vec<[f64; 2]>); 0]);
    }

    #[test]
    fn lines_are_shown_in_the_pixels_of_the_view() {
        let mut state = zoned_state();
        let epoch = state.outline_request().expect("a job").epoch;
        if let Some(view) = state.prepared[0].as_mut().map(Arc::make_mut) {
            view.grid.origin = [50.0, 40.0];
            view.grid.scale = 2.0;
        }
        state.prepared[1] = None;
        let traced = vec![
            vec![(1, vec![[150.0, 100.0]])],
            vec![(1, vec![[1.0, 1.0]])],
        ];
        assert!(state.take_outlines(epoch, traced));
        assert_eq!(state.zone_outlines(0), vec![(1, vec![[50.0, 30.0]])]);
        assert_eq!(state.zone_outlines(1), [] as [(usize, std::vec::Vec<[f64; 2]>); 0]);
        assert_eq!(state.zone_outlines(9), [] as [(usize, std::vec::Vec<[f64; 2]>); 0]);
    }
}
