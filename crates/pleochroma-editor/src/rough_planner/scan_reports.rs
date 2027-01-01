//! What a planner keeps of the scans read this session.
//!
//! It keeps one report per scan and the file that was refused. The desktop window and the browser screen share it; only the kind of file
//! differs, so it is the type parameter `F`.
//!
//! A report is stored under the identity of its scan (`ScanLayers::scale_for`), so the rough
//! decides which one is shown, and Undo and Redo need no code of their own.

use super::history::UNDO_CAP;
use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel,
    mesh_io::{ImportReport, LEVEL_REPAIRED, MeshUnit, ScanLayers, ScanVerdict},
};
use std::sync::Arc;

/// The most records kept: every scan that Undo and Redo can reach.
pub const KEPT_SCANS: usize = UNDO_CAP + 1;

/// What the import, or the saved plan, says of one scan.
#[derive(Debug)]
pub struct ScanRecord<F> {
    /// The file it was read from; `None` for a scan that came with a saved plan.
    pub file: Option<F>,
    /// The unit the file was read in; never read for a scan that came with a saved plan.
    pub unit: MeshUnit,
    /// What the import, or the saved plan, told.
    pub report: ImportReport,
    /// What the view draws.
    pub layers: Arc<ScanLayers>,
}

/// A file the planner did not take, and the rough it was tried on.
#[derive(Debug)]
struct RefusedFile<F> {
    file: F,
    unit: MeshUnit,
    reason: String,
    model: RoughModel,
}

/// Which file the card and its unit box speak of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Subject {
    /// No scan and no refused file.
    #[default]
    Nothing,
    /// The record of this scan.
    Scan(u64),
    /// The refused file.
    Refused,
}

/// What [`ScanReports::follow`] saw change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Followed {
    /// Another scan is the rough's now, or none: the layer switches are set again.
    pub scan: bool,
    /// The card speaks of another file now: the unit box is set again.
    pub file: bool,
}

/// The records of the scans read this session and the refused file.
#[derive(Debug)]
pub struct ScanReports<F> {
    /// One record per scan, the newest last.
    records: Vec<ScanRecord<F>>,
    /// The file that was refused, until Dismiss, a successful import or a change of the rough.
    refused: Option<RefusedFile<F>>,
    /// Which file the card speaks of.
    subject: Subject,
    /// The scan whose layer switches were set last.
    shown_scan: Option<u64>,
}

// Written by hand: a derive would ask `Default` of `F`.
impl<F> Default for ScanReports<F> {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            refused: None,
            subject: Subject::Nothing,
            shown_scan: None,
        }
    }
}

impl<F> ScanReports<F> {
    /// The record of the scan `base` is made of, `None` for a rough that is no scan.
    #[must_use]
    pub fn record_of(&self, base: &RoughBase) -> Option<&ScanRecord<F>> {
        if !matches!(base, RoughBase::Hull { .. }) {
            return None;
        }
        self.records
            .iter()
            .rev()
            .find(|record| record.layers.scale_for(base).is_some())
    }

    /// The records, the oldest first.
    #[must_use]
    pub fn records(&self) -> &[ScanRecord<F>] {
        &self.records
    }

    /// Which file the card speaks of, as of the last [`Self::follow`].
    #[must_use]
    pub const fn subject(&self) -> Subject {
        self.subject
    }

    /// Keeps `record` in place of the one of the same scan, and drops the oldest over
    /// [`KEPT_SCANS`].
    pub fn keep(&mut self, record: ScanRecord<F>) {
        self.records
            .retain(|kept| kept.layers.scan != record.layers.scan);
        self.records.push(record);
        if self.records.len() > KEPT_SCANS {
            self.records.remove(0);
        }
    }

    /// Takes in a file that was read: it is kept and a refusal ends.
    pub fn install(&mut self, record: ScanRecord<F>) {
        self.keep(record);
        self.refused = None;
    }

    /// Notes that `file` was refused while the rough was `model`. The records stay.
    pub fn refuse(&mut self, file: F, unit: MeshUnit, reason: String, model: RoughModel) {
        self.refused = Some(RefusedFile {
            file,
            unit,
            reason,
            model,
        });
    }

    /// Whether the scan card is shown: for a rough that is a scan, while a scan file is read
    /// (`reading`) and while a refused file waits for another unit.
    #[must_use]
    pub const fn card_shown(&self, base: &RoughBase, reading: bool) -> bool {
        matches!(base, RoughBase::Hull { .. }) || reading || self.refused.is_some()
    }

    /// Takes the refusal away.
    pub fn dismiss(&mut self) {
        self.refused = None;
    }

    /// The refused file and the reason.
    #[must_use]
    pub fn refusal(&self) -> Option<(&F, &str)> {
        self.refused
            .as_ref()
            .map(|refused| (&refused.file, refused.reason.as_str()))
    }

    /// Follows the rough to `model`: a refusal of another rough ends, and the scan and the file
    /// that are shown are worked out. Says for each whether it changed.
    pub fn follow(&mut self, model: &RoughModel) -> Followed {
        if self
            .refused
            .as_ref()
            .is_some_and(|refused| refused.model != *model)
        {
            self.refused = None;
        }
        let shown = self.record_of(&model.base).map(|record| record.layers.scan);
        let subject = if self.refused.is_some() {
            Subject::Refused
        } else {
            shown.map_or(Subject::Nothing, Subject::Scan)
        };
        let followed = Followed {
            scan: shown != self.shown_scan,
            file: subject != self.subject,
        };
        self.shown_scan = shown;
        self.subject = subject;
        followed
    }

    /// The file to read again in another unit and the unit it was read in: the refused one,
    /// else the one of the record of `base`.
    #[must_use]
    pub fn file(&self, base: &RoughBase) -> Option<(&F, MeshUnit)> {
        self.refused.as_ref().map_or_else(
            || {
                self.record_of(base)
                    .and_then(|record| record.file.as_ref().map(|file| (file, record.unit)))
            },
            |refused| Some((&refused.file, refused.unit)),
        )
    }

    /// The unit the box shows for [`Self::file`], `None` when there is no file.
    #[must_use]
    pub fn unit_shown(&self, base: &RoughBase) -> Option<MeshUnit> {
        self.file(base).map(|(_, unit)| unit)
    }

    /// The files of all records but the newest `kept`, so that their content can be let go.
    pub fn old_files(&mut self, kept: usize) -> impl Iterator<Item = &mut F> {
        let old = self.records.len().saturating_sub(kept);
        self.records[..old]
            .iter_mut()
            .filter_map(|record| record.file.as_mut())
    }
}

/// The Problems and Outline switches a scan starts with.
///
/// A scan read from a file gets Problems when something was repaired or found and Outline when
/// its convex outline stands in for the mesh. A scan of a saved plan, and no scan, get both off.
#[must_use]
pub fn switches_of<F>(record: Option<&ScanRecord<F>>) -> (bool, bool) {
    record
        .filter(|record| record.file.is_some())
        .map_or((false, false), |record| {
            (
                record.report.highest_level() >= LEVEL_REPAIRED,
                record.report.verdict == ScanVerdict::ConvexOutline,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::{RoughCut, mesh_io::ImportNotes};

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
    fn record<F>(scan: u64) -> ScanRecord<F> {
        let triangles = usize::try_from(scan).expect("small");
        ScanRecord {
            file: None,
            unit: MeshUnit::Millimetre,
            report: ImportReport::saved(true, 6, triangles, 0),
            layers: Arc::new(layers(scan)),
        }
    }

    fn read(scan: u64, file: &str) -> ScanRecord<String> {
        ScanRecord {
            file: Some(file.to_owned()),
            ..record(scan)
        }
    }

    const HULL: RoughBase = RoughBase::Hull {
        id: 7,
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    const REASON: &str = "The file has no triangles.";

    fn scan_file_of(reports: &ScanReports<String>, base: &RoughBase) -> Option<String> {
        reports
            .record_of(base)
            .and_then(|record| record.file.clone())
    }

    fn file_and_unit(
        reports: &ScanReports<String>,
        base: &RoughBase,
    ) -> Option<(String, MeshUnit)> {
        reports.file(base).map(|(file, unit)| (file.clone(), unit))
    }

    fn refuse(reports: &mut ScanReports<String>, model: &RoughModel) {
        reports.refuse(
            "b.obj".to_owned(),
            MeshUnit::Inch,
            REASON.to_owned(),
            model.clone(),
        );
    }

    #[test]
    fn a_refusal_stands_beside_the_record_and_goes_with_the_next_change() {
        let mut reports = ScanReports::<String>::default();
        let mut model = RoughModel::new(HULL, Vec::new());
        let own = Some(("first.obj".to_owned(), MeshUnit::Millimetre));
        reports.install(read(7, "first.obj"));
        reports.follow(&model);

        refuse(&mut reports, &model);
        let followed = reports.follow(&model);
        assert_eq!(
            followed,
            Followed {
                scan: false,
                file: true
            }
        );
        assert_eq!(
            scan_file_of(&reports, &HULL),
            Some("first.obj".to_owned())
        );
        assert_eq!(
            reports.refusal().map(|(file, why)| (file.as_str(), why)),
            Some(("b.obj", REASON))
        );
        assert_eq!(
            file_and_unit(&reports, &HULL),
            Some(("b.obj".to_owned(), MeshUnit::Inch))
        );
        assert_eq!(reports.unit_shown(&HULL), Some(MeshUnit::Inch));

        reports.dismiss();
        reports.follow(&model);
        assert_eq!(reports.refusal(), None);
        assert_eq!(file_and_unit(&reports, &HULL), own);

        refuse(&mut reports, &model);
        model.cuts.push(RoughCut::Face {
            normal: [1.0, 0.0, 0.0],
            depth_mm: 1.0,
        });
        reports.follow(&model);
        assert_eq!(reports.refusal(), None);
        assert_eq!(file_and_unit(&reports, &HULL), own);

        refuse(&mut reports, &model);
        reports.install(read(8, "other.obj"));
        assert_eq!(reports.refusal(), None);
        assert_eq!(file_and_unit(&reports, &HULL), own);

        let block = RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        assert!(reports.record_of(&block).is_none());
        assert_eq!(file_and_unit(&reports, &block), None);
        assert_eq!(reports.unit_shown(&block), None);
        refuse(&mut reports, &RoughModel::new(block, Vec::new()));
        assert_eq!(
            file_and_unit(&reports, &block),
            Some(("b.obj".to_owned(), MeshUnit::Inch))
        );
    }

    #[test]
    fn the_scan_card_is_shown_for_a_scan_a_read_and_a_refusal() {
        let block = RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        };
        let mut reports = ScanReports::<String>::default();
        assert!(!reports.card_shown(&block, false));
        assert!(reports.card_shown(&block, true));
        assert!(reports.card_shown(&HULL, false));
        assert!(reports.card_shown(&HULL, true));
        refuse(&mut reports, &RoughModel::new(block, Vec::new()));
        assert!(reports.card_shown(&block, false));
        assert!(reports.card_shown(&block, true));
        assert!(reports.card_shown(&HULL, false));
        reports.dismiss();
        assert!(!reports.card_shown(&block, false));
        assert!(reports.card_shown(&HULL, false));
    }

    #[test]
    fn each_scan_of_the_history_keeps_its_record_and_the_oldest_goes() {
        assert_eq!(KEPT_SCANS, UNDO_CAP + 1);
        let limit = u64::try_from(KEPT_SCANS).expect("small");
        let mut reports = ScanReports::<String>::default();
        for scan in 1..=limit + 2 {
            reports.keep(record(scan));
        }
        let mut again = record(5);
        again.report.triangles = 999;
        reports.keep(again);
        assert_eq!(reports.records().len(), KEPT_SCANS);
        let has = |scan: u64| reports.records().iter().any(|kept| kept.layers.scan == scan);
        assert!(!has(1) && !has(2) && has(3));
        let fives: Vec<usize> = reports
            .records()
            .iter()
            .filter(|kept| kept.layers.scan == 5)
            .map(|kept| kept.report.triangles)
            .collect();
        assert_eq!(fives, [999]);
    }

    #[test]
    fn only_the_newest_files_keep_their_content() {
        type File = (String, Option<Vec<u8>>);
        let mut reports = ScanReports::<File>::default();
        for scan in 1..=5_u64 {
            reports.keep(ScanRecord {
                file: (scan != 3).then(|| (format!("{scan}.obj"), Some(vec![1]))),
                ..record(scan)
            });
        }
        for file in reports.old_files(4) {
            file.1 = None;
        }
        let kept: Vec<Option<(&str, bool)>> = reports
            .records()
            .iter()
            .map(|record| {
                record
                    .file
                    .as_ref()
                    .map(|(name, bytes)| (name.as_str(), bytes.is_some()))
            })
            .collect();
        assert_eq!(
            kept,
            [
                Some(("1.obj", false)),
                Some(("2.obj", true)),
                None,
                Some(("4.obj", true)),
                Some(("5.obj", true)),
            ]
        );
        assert_eq!(reports.old_files(9).count(), 0);
    }

    #[test]
    fn a_subject_sets_the_switches_once() {
        let from = |notes: &ImportNotes<'_>| ScanRecord {
            report: ImportReport::from_notes(notes),
            ..read(1, "a.obj")
        };
        let saved: ScanRecord<String> = ScanRecord {
            report: ImportReport::saved(false, 6, 0, 0),
            ..record(1)
        };
        let repaired = ImportNotes {
            repair_note: Some(
                "The mesh was repaired: closed gaps by joining 12 vertices closer than 0.010 mm.",
            ),
            ..ImportNotes::default()
        };
        let no_faces = ImportNotes {
            no_faces: true,
            ..ImportNotes::default()
        };
        let unusable = ImportNotes {
            import_note: Some(
                "The mesh could not be used as it is (the mesh crosses itself in 3 places); its \
                 convex outline is used instead.",
            ),
            ..ImportNotes::default()
        };
        let rows = [
            (None, (false, false)),
            (Some(saved), (false, false)),
            (Some(from(&ImportNotes::default())), (false, false)),
            (Some(from(&repaired)), (true, false)),
            (Some(from(&no_faces)), (false, true)),
            (Some(from(&unusable)), (true, true)),
        ];
        for (index, (given, expected)) in rows.iter().enumerate() {
            assert_eq!(switches_of(given.as_ref()), *expected, "row {index}");
        }
    }
}
