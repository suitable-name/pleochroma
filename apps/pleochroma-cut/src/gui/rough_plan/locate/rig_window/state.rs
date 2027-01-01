//! What the rig window remembers: the rigs, the form being edited, the calibration photos,
//! marks and result, and the running job.

use super::question::RigQuestion;
use crate::{
    gui::{background::Question, rough_plan::locate::photo::Photo},
    locate_io::{
        calib_marks::{CalibMarks, CalibMode, CalibViewMarks},
        overlay::on_picture,
        photo_fit::{misfit, same_shape},
        report::Row,
        rig_form::{RigForm, ViewForm},
    },
};
use pleochroma_cut_core::rough_plan::locate::{Calibrated, RigProfile};

/// What the calibration tab shows of a result.
#[derive(Default, Clone)]
pub(super) struct CalibReport {
    pub(super) text: String,
    pub(super) rows: Vec<Row>,
}

/// The calibration fields of the window a calibration reads besides the rig form: the cube's
/// edge, tolerance and index, the focal sigma, the diagonal axis and whether it is mirrored.
pub(super) type CalibFields = [String; 6];

/// What a calibration was computed from: the rig form and the calibration fields.
#[derive(Clone, PartialEq)]
pub(super) struct CalibStamp {
    pub(super) form: RigForm,
    pub(super) fields: CalibFields,
}

/// Everything the window remembers.
pub(super) struct State {
    pub(super) rigs: Vec<RigProfile>,
    pub(super) rig_index: Option<usize>,
    /// The form being edited: the texts of the rig.
    pub(super) form: RigForm,
    /// The stored rig the form was opened from, for keeping its calibration.
    pub(super) original: Option<RigProfile>,
    /// The form as it was opened or last saved: an edit typed back counts as none.
    pub(super) opened: RigForm,
    /// The question on screen, if any.
    pub(super) question: Option<RigQuestion>,
    pub(super) photos: Vec<Option<Photo>>,
    /// The newest photo read of each view. Never shorter than `photos`, and never shortened,
    /// so a late answer for a view that went and came back is still known as old.
    pub(super) photo_questions: Vec<Question>,
    pub(super) marks: CalibMarks,
    pub(super) active: usize,
    pub(super) calibrated: Option<Calibrated>,
    /// What `calibrated` was computed from: Save Calibrated refuses when the form or a cube
    /// field no longer equals it.
    pub(super) calibrated_from: Option<CalibStamp>,
    pub(super) report: CalibReport,
    pub(super) job: Option<u64>,
}

impl State {
    pub(super) fn new(form: RigForm) -> Self {
        let views = form.views.len();
        Self {
            rigs: Vec::new(),
            rig_index: None,
            opened: form.clone(),
            question: None,
            form,
            original: None,
            photos: (0..views).map(|_| None).collect(),
            photo_questions: (0..views).map(|_| Question::default()).collect(),
            marks: CalibMarks::new(views),
            active: 0,
            calibrated: None,
            calibrated_from: None,
            report: CalibReport::default(),
            job: None,
        }
    }

    /// Makes the photos and marks match the form's view count.
    pub(super) fn sync_views(&mut self) {
        let count = self.form.views.len();
        self.photos.resize_with(count, || None);
        self.grow_questions(count);
        self.marks.resize(count);
        self.active = self.active.min(count.saturating_sub(1));
    }

    /// Makes sure each of `count` views has its question.
    fn grow_questions(&mut self, count: usize) {
        if self.photo_questions.len() < count {
            self.photo_questions.resize_with(count, Question::default);
        }
    }

    pub(super) fn view_name(&self, view: usize) -> String {
        self.form
            .views
            .get(view)
            .and_then(|form| form.fields.first())
            .filter(|name| !name.trim().is_empty())
            .map_or_else(
                || format!("View {}", view + 1),
                |name| name.trim().to_owned(),
            )
    }

    /// Whether a calibration job runs on the marks as they are now: they are frozen until it
    /// ends, so its result is never paired with different marks.
    pub(super) const fn inputs_frozen(&self) -> bool {
        self.job.is_some()
    }

    /// The photo of `view` and the image size its size fields hold, when there are both.
    fn photo_and_camera(&self, view: usize) -> Option<([u32; 2], Option<[u32; 2]>)> {
        let photo = self.photos.get(view)?.as_ref()?;
        let camera = self.form.views.get(view).and_then(ViewForm::image_size);
        Some((photo.size, camera))
    }

    /// Why the photo of `view` cannot be used with its view; `None` without a photo or while
    /// the size fields hold no size.
    pub(super) fn photo_problem(&self, view: usize) -> Option<String> {
        let (photo, camera) = self.photo_and_camera(view)?;
        misfit(photo, camera?)
    }

    /// The pixel grid the canvas of `view` draws in: the camera's image size when the photo
    /// fits it, else the photo's own, `[1, 1]` without a photo.
    pub(super) fn canvas_size(&self, view: usize) -> [u32; 2] {
        match self.photo_and_camera(view) {
            None => [1, 1],
            Some((photo, Some(camera))) if same_shape(photo, camera) => camera,
            Some((photo, _)) => photo,
        }
    }

    /// The first view with marks on a photo that does not fit it, and why.
    pub(super) fn marked_misfit(&self) -> Option<String> {
        let none = CalibViewMarks::default();
        (0..self.form.views.len()).find_map(|view| {
            if self.marks.views.get(view).is_none_or(|marks| *marks == none) {
                return None;
            }
            self.photo_problem(view)
                .map(|problem| format!("View \"{}\": {problem}", self.view_name(view)))
        })
    }

    /// Adds a click of `mode` at `fraction` of the shown view. `Ok(false)` (nothing changed)
    /// while the marks are frozen or the view has no photo, `Err` (nothing changed) for a photo
    /// that does not fit the view.
    pub(super) fn click_marks(
        &mut self,
        mode: CalibMode,
        fraction: [f32; 2],
    ) -> Result<bool, String> {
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
        self.marks.click(active, mode, on_picture(fraction));
        self.forget_calibration();
        Ok(true)
    }

    /// What opening another rig would lose: `Rig` for an edited form or a calibration that was
    /// not saved, `Marks` for marks alone. The name and the two indices must have been read
    /// from the window into the form first.
    pub(super) fn unsaved(&self) -> Option<Unsaved> {
        if self.form != self.opened || self.calibrated.is_some() {
            Some(Unsaved::Rig)
        } else if self.marks.is_empty() {
            None
        } else {
            Some(Unsaved::Marks)
        }
    }

    /// Whether Save in the question stores the calibrated rig: a calibration waits, and either
    /// it still fits the fields or nothing but the calibration would be lost (then its refusal
    /// says what to do).
    pub(super) fn saves_calibration(&self, fields: &CalibFields) -> bool {
        self.calibrated.is_some()
            && (self.form == self.opened || self.calibrated_to_save(fields).is_ok())
    }

    /// The calibrated rig was stored: its poses are the form now, and nothing waits to be
    /// saved. The figures of the calibration stay on screen.
    pub(super) fn calibration_saved(&mut self, rig: &RigProfile) {
        self.form = RigForm::from_profile(rig);
        self.opened = self.form.clone();
        self.sync_views();
        self.calibrated = None;
        self.calibrated_from = None;
        "The calibrated rig is saved.".clone_into(&mut self.report.text);
    }

    /// Undoes or clears the marks on the shown view. `false` (nothing changed) while frozen.
    pub(super) fn edit_marks_of(&mut self, mode: CalibMode, edit: Edit) -> bool {
        if self.inputs_frozen() {
            return false;
        }
        let active = self.active;
        match edit {
            Edit::Undo => self.marks.undo(active, mode),
            Edit::Clear => self.marks.clear(active),
        }
        self.forget_calibration();
        true
    }

    /// Forgets a calibration result (the marks, the cube or the rig changed).
    pub(super) fn forget_calibration(&mut self) {
        self.calibrated = None;
        self.calibrated_from = None;
        self.report = CalibReport::default();
    }

    /// The calibrated rig Save Calibrated may store: none while a calibration runs, and none
    /// when the form or a calibration field (`fields`: the cube's edge, tolerance and index, the
    /// focal sigma, the diagonal) was edited after the calibration was computed, because
    /// storing it would replace those edits with poses fitted to other input.
    pub(super) fn calibrated_to_save(&self, fields: &CalibFields) -> Result<Calibrated, String> {
        if self.inputs_frozen() {
            return Err("Wait for the calibration to finish.".to_owned());
        }
        let Some(calibrated) = &self.calibrated else {
            return Err("Calibrate first.".to_owned());
        };
        let now = CalibStamp {
            form: self.form.clone(),
            fields: fields.clone(),
        };
        if self.calibrated_from.as_ref() != Some(&now) {
            return Err(
                "The rig's fields changed after the calibration. Calibrate again, then save."
                    .to_owned(),
            );
        }
        Ok(calibrated.clone())
    }

    /// Opens `form` (a stored rig, or a new one) and forgets what belonged to the old one.
    pub(super) fn open_form(&mut self, form: RigForm, original: Option<RigProfile>) {
        self.opened = form.clone();
        self.form = form;
        self.original = original;
        let views = self.form.views.len();
        self.photos = (0..views).map(|_| None).collect();
        // A photo of the old rig that is still being read must not land in the new one.
        for question in &self.photo_questions {
            question.withdraw();
        }
        self.grow_questions(views);
        self.marks = CalibMarks::new(views);
        self.active = 0;
        self.forget_calibration();
    }
}

/// Work of the window that opening another rig would lose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unsaved {
    Rig,
    Marks,
}

/// What the Undo and Clear buttons do in the shown view.
#[derive(Clone, Copy)]
pub(super) enum Edit {
    Undo,
    Clear,
}
