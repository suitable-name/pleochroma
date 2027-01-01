//! What the Locate window remembers, and the rules about it; no window here.

use super::super::photo::Photo;
use crate::gui::background::Question;
use crate::locate_io::{
    axes::NUDGE_LABELS,
    marks::{ClickMode, MarkLayer, MarkSet},
    overlay::on_picture,
    photo_fit::{misfit, same_shape},
    pipeline::{Found, Solution},
    record::LocatedRecord,
    report::{
        LINES_NOT_ADDED, Row, alignment_rows, alignment_summary, found_rows, found_summary,
    },
    rig_store,
};
use pleochroma_cut_core::rough_plan::{
    locate::{AlignResult, RigProfile, Rigid},
    shape::hull::ScanLineage,
};

/// The number of views before any rig is picked: the default eight-view layout.
pub(super) const DEFAULT_VIEWS: usize = 8;

/// What the window says when the camera rig changed under a running Align or Solve.
pub(super) const RIG_CHANGED_DURING_JOB: &str =
    "The camera rig changed while this ran, so its result was not used. Align and solve again.";

/// What the window says when there is no rig to pick.
const NO_RIG_YET: &str = "No camera rig yet. Press Edit Rigs... to create one.";

/// Why a record's alignment is not used when its rig differs from the picked one.
const RECORD_RIG_CHANGED: &str =
    "The earlier alignment is not used: the camera rig was changed since. Align the mesh to the rig again.";

/// Why a record's alignment is not used when the planner holds another surface.
const RECORD_OTHER_ROUGH: &str =
    "The earlier alignment is not used: this record was made for another rough. Align the mesh to the rig again.";

/// The line the window shows after the rigs were read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Notice {
    /// For the error line.
    Error(&'static str),
    /// For the status line.
    Status(&'static str),
}

/// What to say after the rigs were read again: that a running job was given up (`retired`),
/// else that the list is empty (`no_rigs`), else nothing.
#[must_use]
pub(super) const fn rigs_notice(retired: bool, no_rigs: bool) -> Option<Notice> {
    if retired {
        Some(Notice::Error(RIG_CHANGED_DURING_JOB))
    } else if no_rigs {
        Some(Notice::Status(NO_RIG_YET))
    } else {
        None
    }
}

/// The alignment of the mesh to the rig that the marks are solved with.
#[derive(Debug, Clone, Copy)]
pub(super) struct Alignment {
    /// The mesh-to-rig transform.
    pub(super) transform: Rigid,
    /// The scan and scale it was fitted to; another surface needs a new one.
    pub(super) scan: ScanLineage,
}

impl Alignment {
    /// The alignment `record` may bring back for the rig picked now and the planner's rough, or
    /// the sentence that says why it is made again.
    pub(super) fn of_record(
        record: &LocatedRecord,
        rig: &RigProfile,
        rough: ScanLineage,
    ) -> Result<Self, &'static str> {
        if record.rig != *rig {
            return Err(RECORD_RIG_CHANGED);
        }
        if !record.scan.same_surface(rough) {
            return Err(RECORD_OTHER_ROUGH);
        }
        Ok(Self {
            transform: record.alignment,
            scan: rough,
        })
    }
}

/// What a report shows: a headline and its lines.
#[derive(Default, Clone)]
pub(super) struct Report {
    pub(super) text: String,
    pub(super) rows: Vec<Row>,
}

/// Everything the window remembers.
pub(super) struct State {
    pub(super) rigs: Vec<RigProfile>,
    pub(super) rig_index: Option<usize>,
    pub(super) photos: Vec<Option<Photo>>,
    /// The newest photo read of each view. Never shorter than `photos`, and never shortened,
    /// so a late answer for a view that went and came back is still known as old.
    pub(super) photo_questions: Vec<Question>,
    pub(super) marks: MarkSet,
    pub(super) active: usize,
    pub(super) nudges: Vec<String>,
    pub(super) alignment: Option<Alignment>,
    pub(super) align_report: Report,
    pub(super) solution: Option<Solution>,
    pub(super) solve_report: Report,
    /// The radius and margin texts the shown solution was made with (stamped when it arrived):
    /// Accept refuses when the fields no longer hold them.
    pub(super) solved_fields: Option<(String, String)>,
    pub(super) records: Vec<LocatedRecord>,
    pub(super) job: Option<u64>,
    /// Whether the Outline tool is active; the other tools are the kind of `marks`.
    pub(super) outlining: bool,
    /// The rig, transform and scan the Rough Color wizard was last told of.
    told: Option<(RigProfile, Rigid, ScanLineage)>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            rigs: Vec::new(),
            rig_index: None,
            photos: (0..DEFAULT_VIEWS).map(|_| None).collect(),
            photo_questions: (0..DEFAULT_VIEWS).map(|_| Question::default()).collect(),
            marks: MarkSet::new(DEFAULT_VIEWS),
            active: 0,
            nudges: vec![String::new(); NUDGE_LABELS.len()],
            alignment: None,
            align_report: Report::default(),
            solution: None,
            solve_report: Report::default(),
            solved_fields: None,
            records: Vec::new(),
            job: None,
            outlining: false,
            told: None,
        }
    }

    /// The alignment with its rig as they are now; `None` without one of them.
    fn alignment_now(&self) -> Option<(RigProfile, Rigid, ScanLineage)> {
        let alignment = self.alignment?;
        Some((self.rig()?.clone(), alignment.transform, alignment.scan))
    }

    /// Whether the alignment differs from the one the wizard was last told of; the present one
    /// counts as told from now on.
    pub(super) fn take_news(&mut self) -> bool {
        let now = self.alignment_now();
        if now == self.told {
            return false;
        }
        self.told = now;
        true
    }

    /// The active tool: the outline, or the kind of inclusion that is drawn and solved.
    pub(super) const fn tool(&self) -> ClickMode {
        if self.outlining {
            ClickMode::Outline
        } else {
            ClickMode::Mark(self.marks.kind())
        }
    }

    /// Chooses the tool. Another kind of inclusion ends the solution of the old one. `false`
    /// (nothing changed) while the inputs are frozen.
    pub(super) fn choose_tool(&mut self, tool: ClickMode) -> bool {
        if self.inputs_frozen() {
            return false;
        }
        match tool {
            ClickMode::Outline => self.outlining = true,
            ClickMode::Mark(kind) => {
                self.outlining = false;
                if self.marks.set_kind(kind) {
                    self.forget_solution();
                }
            }
        }
        true
    }

    pub(super) fn rig(&self) -> Option<&RigProfile> {
        self.rig_index.and_then(|index| self.rigs.get(index))
    }

    pub(super) fn view_count(&self) -> usize {
        self.rig().map_or(DEFAULT_VIEWS, |rig| rig.views.len())
    }

    pub(super) fn view_name(&self, view: usize) -> String {
        self.rig()
            .and_then(|rig| rig.views.get(view))
            .map_or_else(|| format!("View {}", view + 1), |pose| pose.name.clone())
    }

    /// Makes the photos and marks match the rig's view count.
    pub(super) fn sync_views(&mut self) {
        let count = self.view_count();
        self.photos.resize_with(count, || None);
        if self.photo_questions.len() < count {
            self.photo_questions.resize_with(count, Question::default);
        }
        self.marks.resize(count);
        self.active = self.active.min(count.saturating_sub(1));
    }

    /// Takes the stored rigs, keeping the picked one by name. A picked rig that differs in
    /// anything (a new calibration under the same name too) ends the alignment, the solution and
    /// the running job, which were made with the old one. Returns whether it ended a running job.
    pub(super) fn adopt_rigs(&mut self, rigs: Vec<RigProfile>) -> bool {
        let before = self.rig().cloned();
        let name = before.as_ref().map(|rig| rig.name.clone());
        self.rigs = rigs;
        self.rig_index = name
            .as_deref()
            .and_then(|name| rig_store::position(&self.rigs, name))
            .or_else(|| (!self.rigs.is_empty()).then_some(0));
        let retired = if self.rig() == before.as_ref() {
            false
        } else {
            self.forget_results();
            // A job started with the old rig must not deliver into the new one.
            self.job.take().is_some()
        };
        self.sync_views();
        retired
    }

    /// Ends job `ticket` when it is the running one; `false` for an overtaken job.
    pub(super) fn take_job(&mut self, ticket: u64) -> bool {
        let running = self.job == Some(ticket);
        if running {
            self.job = None;
        }
        running
    }

    /// Installs an alignment fitted with `used` to the scan `scan`. `false` (nothing changed)
    /// when the picked rig is no longer exactly `used`.
    pub(super) fn install_alignment(
        &mut self,
        used: &RigProfile,
        scan: ScanLineage,
        result: &AlignResult,
    ) -> bool {
        if self.rig() != Some(used) {
            return false;
        }
        self.align_report = Report {
            text: alignment_summary(result),
            rows: alignment_rows(result, &used.views),
        };
        self.alignment = result.accepted.then_some(Alignment {
            transform: result.transform,
            scan,
        });
        self.forget_solution();
        true
    }

    /// Installs a solution traced with `used`. `false` (nothing changed) when the picked rig is
    /// no longer exactly `used`.
    pub(super) fn install_solution(&mut self, used: &RigProfile, solution: Solution) -> bool {
        if self.rig() != Some(used) {
            return false;
        }
        self.solve_report = Report {
            text: found_summary(&solution.found),
            rows: found_rows(&solution.found, &used.views),
        };
        self.solution = Some(solution);
        true
    }

    /// Whether Accept is offered, with its hint.
    pub(super) fn accept_offer(&self) -> (bool, &'static str) {
        match self.solution.as_ref().map(|solution| &solution.found) {
            None => (
                false,
                "Solve the marks first: Accept adds the point they agree on.",
            ),
            Some(Found::Line(_)) => (false, LINES_NOT_ADDED),
            Some(Found::Point(_)) => (
                true,
                "Add the point to the rough as a shell of this radius, with this margin. One undo step in the Rough Planner.",
            ),
        }
    }

    /// Forgets the alignment and the solution (the rig or the rough changed).
    pub(super) fn forget_results(&mut self) {
        self.alignment = None;
        self.align_report = Report::default();
        self.forget_solution();
    }

    /// Forgets the solution (a mark changed, so its overlay no longer fits).
    pub(super) fn forget_solution(&mut self) {
        self.solution = None;
        self.solve_report = Report::default();
        self.solved_fields = None;
    }

    /// Whether a job (an alignment or a solve) is running on the marks as they are now: the
    /// marks, the photos and the rig are frozen until it ends, so its result can never be
    /// paired with different input. The window disables the controls too; this is the check
    /// that holds for every other path.
    pub(super) const fn inputs_frozen(&self) -> bool {
        self.job.is_some()
    }

    /// Why Accept must not use the solution now, or `None`: a job still runs, or the planner's
    /// rough (`scan`) no longer has the surface the alignment (and so the solution) was computed
    /// for.
    pub(super) fn accept_refusal(
        &self,
        scan: ScanLineage,
        radius_text: &str,
        margin_text: &str,
    ) -> Option<&'static str> {
        if self.inputs_frozen() {
            return Some("Wait for the running task to finish, then accept.");
        }
        if let Some((radius, margin)) = &self.solved_fields
            && (radius != radius_text || margin != margin_text)
        {
            return Some(
                "The radius or the margin changed since the solve. Press Solve again, then accept.",
            );
        }
        match self.alignment {
            Some(alignment) if !alignment.scan.same_surface(scan) => Some(
                "The rough was scaled or replaced since the solve. Align and solve again.",
            ),
            _ => None,
        }
    }

    /// Why the photo of `view` cannot be used with the picked rig's camera; `None` without a
    /// photo or a rig.
    pub(super) fn photo_problem(&self, view: usize) -> Option<String> {
        let photo = self.photos.get(view)?.as_ref()?;
        let pose = self.rig()?.views.get(view)?;
        misfit(photo.size, pose.image_size)
    }

    /// The pixel grid the canvas of `view` draws in: the camera's image size when the photo
    /// fits it, else the photo's own, `[1, 1]` without a photo.
    pub(super) fn canvas_size(&self, view: usize) -> [u32; 2] {
        let Some(photo) = self.photos.get(view).and_then(Option::as_ref) else {
            return [1, 1];
        };
        self.rig()
            .and_then(|rig| rig.views.get(view))
            .filter(|pose| same_shape(photo.size, pose.image_size))
            .map_or(photo.size, |pose| pose.image_size)
    }

    /// The first view with a mark or an outline on a photo that does not fit it, and why.
    pub(super) fn marked_misfit(&self) -> Option<String> {
        (0..self.view_count()).find_map(|view| {
            let marks = self.marks.views.get(view)?;
            if marks.point.is_none() && marks.path.is_empty() && marks.outline.is_empty() {
                return None;
            }
            self.photo_problem(view)
                .map(|problem| format!("View \"{}\": {problem}", self.view_name(view)))
        })
    }

    /// Adds a click of the chosen tool at `fraction` of the shown view. `Ok(false)` (nothing
    /// changed) while the inputs are frozen or the view has no photo, `Err` (nothing changed)
    /// for a photo that does not fit the camera.
    pub(super) fn click_marks(&mut self, fraction: [f32; 2]) -> Result<bool, String> {
        if self.inputs_frozen() {
            return Ok(false);
        }
        let active = self.active;
        if self.photos.get(active).and_then(Option::as_ref).is_none() {
            return Ok(false);
        }
        if let Some(problem) = self.photo_problem(active) {
            return Err(problem);
        }
        let layer = self.tool().layer();
        self.marks.click(active, layer, on_picture(fraction));
        self.forget_for_edit(layer);
        Ok(true)
    }

    /// Undoes or clears the marks of the chosen tool on the shown view. `false` (nothing changed)
    /// while the inputs are frozen.
    pub(super) fn edit_marks_of(&mut self, edit: Edit) -> bool {
        if self.inputs_frozen() {
            return false;
        }
        let active = self.active;
        let layer = self.tool().layer();
        match edit {
            Edit::Undo => self.marks.undo(active, layer),
            Edit::Clear => self.marks.clear(active, layer),
        }
        self.forget_for_edit(layer);
        true
    }

    /// Forgets what an edit of `layer` made out of date: a mark of the inclusion ends the
    /// solution, a vertex of the stone's outline ends the alignment fitted to that outline too.
    fn forget_for_edit(&mut self, layer: MarkLayer) {
        match layer {
            MarkLayer::Inclusion => self.forget_solution(),
            MarkLayer::Outline => self.forget_results(),
        }
    }

    /// Brings the marks, the rig and, when neither the rig nor the rough's surface differs, the
    /// alignment of `record` back. The solution is not kept: it is solved again.
    pub(super) fn restore(&mut self, record: &LocatedRecord, rig: usize, rough: ScanLineage) {
        self.rig_index = Some(rig);
        self.sync_views();
        let count = self.view_count();
        self.marks = record.marks.clone();
        self.marks.resize(count);
        self.outlining = false;
        let found = self
            .rig()
            .map_or(Err(RECORD_RIG_CHANGED), |picked| {
                Alignment::of_record(record, picked, rough)
            });
        let (alignment, text) = match found {
            Ok(alignment) => (
                Some(alignment),
                "The alignment of the earlier solve is used again.",
            ),
            Err(reason) => (None, reason),
        };
        self.alignment = alignment;
        self.align_report = Report {
            text: text.to_owned(),
            rows: Vec::new(),
        };
        self.forget_solution();
    }
}

/// What the Undo and Clear buttons do to the chosen tool's marks in the shown view.
#[derive(Clone, Copy)]
pub(super) enum Edit {
    Undo,
    Clear,
}
