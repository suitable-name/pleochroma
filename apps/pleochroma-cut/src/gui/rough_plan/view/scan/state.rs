//! What the view keeps of the scans read this session: the shared reports (one per scan and
//! the file that was refused), the read under way and the wait for the report of a saved plan.
//!
//! A report is stored under the identity of its scan (`ScanLayers::scale_for`), so the rough
//! decides which one is shown, and Undo and Redo need no code of their own.

use super::super::scan_overlay::ScanOverlay;
use glam::DVec3;
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel,
    mesh_io::{ImportReport, MeshUnit, ReadProgress, ScanLayers},
};
use pleochroma_editor::rough_planner::scan_reports::{Followed, ScanRecord, ScanReports};
use slint::Timer;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What the view knows about the scans the roughs were imported from.
#[derive(Default)]
pub(in crate::gui::rough_plan::view) struct ScanState {
    /// The records of the scans, the refused file and which of them is shown.
    pub(super) reports: ScanReports<PathBuf>,
    /// The scan a finding's Show turned to and the place, in that rough's frame at the
    /// import's size.
    pub(super) focus: Option<(u64, DVec3)>,
    /// Ticket and rough of the saved-plan report under way.
    pub(super) pending: Option<(u64, RoughBase)>,
    /// The ticket of the newest saved-plan report asked of the scan thread.
    pub(super) ticket: u64,
    /// The progress of the read under way.
    pub(super) progress: Option<Arc<ReadProgress>>,
    /// Looks at that progress while the read runs.
    pub(super) timer: Timer,
}

impl ScanState {
    /// Whether a scan file is being read (its progress is being looked at).
    #[must_use]
    pub(super) const fn is_reading(&self) -> bool {
        self.progress.is_some()
    }

    /// Whether the scan card is shown: for a rough that is a scan, while a scan is read
    /// (`reading`) and while a refused file waits for another unit.
    #[must_use]
    pub(super) const fn card_shown(&self, base: &RoughBase, reading: bool) -> bool {
        self.reports.card_shown(base, reading)
    }

    /// The record of the scan `base` is made of, `None` for a rough that is no scan.
    #[must_use]
    pub(super) fn record_of(&self, base: &RoughBase) -> Option<&ScanRecord<PathBuf>> {
        self.reports.record_of(base)
    }

    /// Keeps `record` in place of the one of the same scan.
    pub(super) fn keep(&mut self, record: ScanRecord<PathBuf>) {
        self.reports.keep(record);
    }

    /// Takes in the file at `path`, read in `unit`: a refusal and the progress end.
    pub(super) fn install(
        &mut self,
        path: PathBuf,
        unit: MeshUnit,
        report: ImportReport,
        layers: ScanLayers,
    ) {
        self.reports.install(ScanRecord {
            file: Some(path),
            unit,
            report,
            layers: Arc::new(layers),
        });
        self.progress = None;
    }

    /// Notes that the file at `path` was refused while the rough was `model`. The records and a
    /// report under way stay.
    pub(super) fn refuse(
        &mut self,
        path: PathBuf,
        unit: MeshUnit,
        reason: String,
        model: RoughModel,
    ) {
        self.reports.refuse(path, unit, reason, model);
        self.progress = None;
    }

    /// Takes the refused file's block away.
    pub(super) fn dismiss(&mut self) {
        self.reports.dismiss();
    }

    /// Follows the rough to `model`: a refusal of another rough ends, and the scan and the file
    /// that are shown are worked out. Says for each whether it changed.
    pub(super) fn follow(&mut self, model: &RoughModel) -> Followed {
        self.reports.follow(model)
    }

    /// The path and the reason of the refused file.
    #[must_use]
    pub(super) fn refusal(&self) -> Option<(&Path, &str)> {
        self.reports
            .refusal()
            .map(|(path, reason)| (path.as_path(), reason))
    }

    /// The file to read again in another unit: the refused one, else the one of the record of
    /// `base`.
    #[must_use]
    pub(in crate::gui::rough_plan::view) fn file(&self, base: &RoughBase) -> Option<PathBuf> {
        self.reports.file(base).map(|(path, _)| path.clone())
    }

    /// The unit the box shows for [`Self::file`], `None` when there is no file.
    #[must_use]
    pub(super) fn unit_shown(&self, base: &RoughBase) -> Option<MeshUnit> {
        self.reports.unit_shown(base)
    }

    /// Starts waiting for the saved-plan report of `base`. Returns the ticket to ask it with,
    /// or `None` when there is a record of it or it is on its way.
    pub(super) fn ask_report(&mut self, base: &RoughBase) -> Option<u64> {
        if self.record_of(base).is_some() || self.pending.is_some_and(|(_, asked)| asked == *base) {
            return None;
        }
        self.ticket += 1;
        self.pending = Some((self.ticket, *base));
        Some(self.ticket)
    }

    /// The report asked for with `ticket` arrived: it is kept for its scan, and nothing waits
    /// for it. The report of a file read meanwhile says more and stays.
    pub(super) fn report_arrived(&mut self, ticket: u64, record: ScanRecord<PathBuf>) {
        let read = self
            .reports
            .records()
            .iter()
            .any(|kept| kept.layers.scan == record.layers.scan && kept.file.is_some());
        if !read {
            self.keep(record);
        }
        self.report_failed(ticket);
    }

    /// The wait for the report of `ticket` ends, so that a later sync may ask again. A report
    /// of a newer ticket that is still on its way stays awaited.
    pub(super) const fn report_failed(&mut self, ticket: u64) {
        if matches!(self.pending, Some((asked, _)) if asked == ticket) {
            self.pending = None;
        }
    }

    /// The snapshot the render thread draws into a frame of the model view.
    ///
    /// It carries the layers of the scan of `base` and the card's layer switches when the rough
    /// view shows it and something of it is on; `None` otherwise.
    #[must_use]
    pub(in crate::gui::rough_plan::view) fn overlay(
        &self,
        base: RoughBase,
        model_view: bool,
        problems: bool,
        outline: bool,
    ) -> Option<ScanOverlay> {
        if !(model_view && (problems || outline)) {
            return None;
        }
        let record = self.record_of(&base)?;
        let factor = record.layers.scale_for(&base)?;
        let focus = self
            .focus
            .filter(|&(scan, _)| scan == record.layers.scan)
            .map(|(_, at)| at);
        Some(ScanOverlay {
            layers: Arc::clone(&record.layers),
            base,
            factor,
            focus,
            problems,
            outline,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::obj_import::{C_SHAPE_OBJ, mesh_base_of};

    const A: RoughBase = RoughBase::Hull {
        id: 7,
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    const B: RoughBase = RoughBase::Hull {
        id: 8,
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };

    fn layers(scan: u64) -> ScanLayers {
        ScanLayers {
            scan,
            scale: 1.0,
            extents_mm: [1.0; 3],
            outline: Vec::new(),
            repaired: Vec::new(),
            crossings: Vec::new(),
        }
    }

    /// The record of a saved plan's scan `scan`, with `scan` triangles.
    fn record(scan: u64) -> ScanRecord<PathBuf> {
        let triangles = usize::try_from(scan).expect("small");
        ScanRecord {
            file: None,
            unit: MeshUnit::Millimetre,
            report: ImportReport::saved(true, 6, triangles, 0),
            layers: Arc::new(layers(scan)),
        }
    }

    fn triangles_of(state: &ScanState, base: &RoughBase) -> Option<usize> {
        state.record_of(base).map(|record| record.report.triangles)
    }

    #[test]
    fn the_card_is_shown_for_a_scan_a_read_and_a_refused_file() {
        let block = RoughBase::Block {
            x_mm: 40.0,
            y_mm: 30.0,
            z_mm: 25.0,
        };
        let mut state = ScanState::default();
        assert!(!state.card_shown(&block, false));
        assert!(state.card_shown(&block, true));
        assert!(!state.is_reading());
        state.progress = Some(Arc::default());
        assert!(state.is_reading());
        state.refuse(
            "b.obj".into(),
            MeshUnit::Millimetre,
            "The file is too large.".to_owned(),
            RoughModel::new(block, Vec::new()),
        );
        assert!(state.card_shown(&block, false));
        let hull = mesh_base_of(C_SHAPE_OBJ);
        assert!(ScanState::default().card_shown(&hull, false));
    }

    #[test]
    fn a_saved_scan_has_no_file_and_a_refused_one_has() {
        let base = mesh_base_of(C_SHAPE_OBJ);
        let mut state = ScanState::default();
        assert_eq!(state.file(&base), None, "no record");
        let ticket = state.ask_report(&base).expect("asked");
        let saved = ScanRecord {
            layers: Arc::new(ScanLayers::outline_only(&base)),
            ..record(1)
        };
        state.report_arrived(ticket, saved);
        assert_eq!(state.file(&base), None, "a saved plan names no file");
        state.install(
            "a.obj".into(),
            MeshUnit::Millimetre,
            ImportReport::saved(true, 6, 28, 0),
            ScanLayers::outline_only(&base),
        );
        assert_eq!(state.file(&base), Some(PathBuf::from("a.obj")));
        state.refuse(
            "b.obj".into(),
            MeshUnit::Inch,
            "The file is too large.".to_owned(),
            RoughModel::new(base, Vec::new()),
        );
        assert_eq!(state.file(&base), Some(PathBuf::from("b.obj")));
    }

    #[test]
    fn the_report_of_a_scan_is_asked_for_once() {
        let mut state = ScanState::default();
        assert_eq!(state.ask_report(&A), Some(1));
        assert_eq!(state.ask_report(&A), None);
        assert_eq!(state.ask_report(&B), Some(2));

        state.progress = Some(Arc::default());
        state.refuse(
            "b.obj".into(),
            MeshUnit::Inch,
            "The file is too large.".to_owned(),
            RoughModel::new(A, Vec::new()),
        );
        assert!(state.progress.is_none());
        assert_eq!(state.pending, Some((2, B)));

        state.progress = Some(Arc::default());
        state.install(
            "a.obj".into(),
            MeshUnit::Millimetre,
            ImportReport::saved(true, 6, 28, 0),
            layers(7),
        );
        assert!(state.progress.is_none() && state.refusal().is_none());
        assert_eq!(state.ask_report(&A), None);
    }

    #[test]
    fn a_report_that_arrives_for_another_rough_is_kept_and_ends_the_wait() {
        let mut state = ScanState::default();
        let ticket = state.ask_report(&A).expect("asked");
        state.follow(&RoughModel::new(B, Vec::new()));
        state.report_arrived(ticket, record(7));
        state.follow(&RoughModel::new(A, Vec::new()));
        assert_eq!(state.pending, None);
        assert!(state.record_of(&A).is_some());
        assert_eq!(state.ask_report(&A), None);
        assert!(state.ask_report(&B).is_some());
    }

    #[test]
    fn a_panicked_saved_plan_report_does_not_wedge_its_hull() {
        let mut state = ScanState::default();
        let first = state.ask_report(&A).expect("asked");
        let second = state.ask_report(&B).expect("asked");
        state.report_failed(first);
        assert_eq!(state.pending, Some((second, B)), "a newer request stays pending");
        state.report_failed(second);
        assert_eq!(state.pending, None, "the wait for the hull ended");
        let third = state.ask_report(&B).expect("asked again");
        assert!(third > second);
        state.report_failed(second);
        assert_eq!(state.pending, Some((third, B)), "a late failure leaves the new wait");
    }

    #[test]
    fn a_file_read_meanwhile_wins_over_the_report_of_the_saved_plan() {
        let mut state = ScanState::default();
        let ticket = state.ask_report(&A).expect("asked");
        state.install(
            "a.obj".into(),
            MeshUnit::Millimetre,
            ImportReport::saved(true, 6, 28, 0),
            layers(7),
        );
        state.report_arrived(ticket, record(7));
        let path = state.record_of(&A).and_then(|kept| kept.file.clone());
        assert_eq!(path, Some(PathBuf::from("a.obj")));
        assert_eq!(triangles_of(&state, &A), Some(28));
        assert_eq!(state.pending, None);

        let mut saved = ScanState::default();
        saved.keep(record(7));
        assert_eq!(saved.file(&A), None, "a saved plan names no file");
        assert_eq!(saved.unit_shown(&A), None);
        let mut newer = record(7);
        newer.report.triangles = 99;
        saved.report_arrived(0, newer);
        assert_eq!(triangles_of(&saved, &A), Some(99));

        let mut two = ScanState::default();
        let first = two.ask_report(&A).expect("asked");
        let second = two.ask_report(&B).expect("asked");
        two.report_arrived(first, record(7));
        assert!(two.record_of(&A).is_some());
        assert_eq!(two.pending, Some((second, B)));
    }

    /// The scan overlay snapshot travels with a render request only
    /// while the model view shows a scan with a layer switch on; a result view, a scan with
    /// both switches off or one without a record draws nothing.
    #[test]
    fn a_scan_overlay_is_taken_only_for_the_model_view_with_a_layer_switched_on() {
        let base = mesh_base_of(C_SHAPE_OBJ);
        let mut state = ScanState::default();
        assert!(
            state.overlay(base, true, true, false).is_none(),
            "no record yet"
        );
        state.keep(ScanRecord {
            layers: Arc::new(ScanLayers::outline_only(&base)),
            ..record(1)
        });
        let scan = state.record_of(&base).expect("kept").layers.scan;
        let at = DVec3::new(1.0, 2.0, 3.0);
        state.focus = Some((scan, at));
        let overlay = state
            .overlay(base, true, true, false)
            .expect("the model view with Problems on");
        assert!((overlay.factor - 1.0).abs() < f64::EPSILON);
        assert!(overlay.problems && !overlay.outline);
        assert_eq!(overlay.focus, Some(at));
        assert!(
            state.overlay(base, true, false, true).is_some(),
            "Outline on"
        );
        assert!(
            state.overlay(base, true, false, false).is_none(),
            "both switches off"
        );
        assert!(
            state.overlay(base, false, true, true).is_none(),
            "a result view draws no scan overlay"
        );
        state.focus = Some((scan.wrapping_add(1), at));
        let other = state.overlay(base, true, true, false).expect("still drawn");
        assert_eq!(other.focus, None, "the ring belongs to another scan");
    }
}
