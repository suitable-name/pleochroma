//! Everything the wizard remembers between steps, on the UI thread, and the pictures it derives
//! from it. No window types here: [`super::view_model`] pushes it, [`super::actions`] changes it.

mod forget;
mod images;
mod inputs;
mod outlines;
mod paint;
#[cfg(any(test, feature = "ui-harness"))]
mod stage;
mod stored;
#[cfg(test)]
mod tests;
mod zones;

pub use images::{ComparePictures, comparable, compare_pictures, space_note};
pub use inputs::{LocateFacts, LocateOffer, PlanSync, plan_binding_replaced};
pub use outlines::{OutlineJob, ViewOutlines};
#[cfg(feature = "ui-harness")]
pub use stage::FitStage;
pub use stored::{LoadedColour, RestoreSummary, RestoredColour, StoredOffer};
pub use zones::DragRefusal;

use super::{
    context::{AlignmentSnapshot, PlannerContext},
    fitwork::{FitOutput, FitSetup, SurfaceChoice},
    question::Question,
    steps::{FitState, MIN_VIEWS, RigState, Step, StepFacts},
    typed::TypedInputs,
    work::{BacklightChoice, Calibration, CameraChoice, PreparedView, SceneData, ViewFiles},
};
use crate::gui::rough_colour::mesh_paint::PickIndex;
use pleochroma::{color::led::LedKind, optics::zoning::ZonedAbsorption};
use pleochroma_cut_core::rough_plan::{
    colour_fit::zones::{ZoneLocks, ZoneSuggestion},
    locate::{RigProfile, ViewPolyline},
    photometry::CameraColour,
    shape::hull,
};
use pleochroma_editor::material_reference::text::count_text;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::AtomicBool},
};

/// The default width of the mesh edge band in working pixels.
pub const DEFAULT_EDGE_BAND_PX: usize = 3;

/// The number of views assumed before a rig is picked.
pub const DEFAULT_VIEWS: usize = 8;

/// The colors of the zone outlines, by zone number.
const ZONE_COLOURS: [[u8; 3]; 5] = [
    [255, 255, 255],
    [0, 255, 255],
    [255, 200, 0],
    [255, 80, 200],
    [120, 255, 120],
];

/// The outline color of zone number `zone`; a number beyond the last color takes the last one.
#[must_use]
pub fn zone_colour(zone: usize) -> [u8; 3] {
    ZONE_COLOURS[zone.min(ZONE_COLOURS.len() - 1)]
}

/// How many zone edits the Undo button remembers.
pub const ZONE_UNDO_DEPTH: usize = 50;

/// The zones as they were before an edit: what the Undo button restores.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneSnapshot {
    /// The geometry.
    pub geometry: Option<ZonedAbsorption>,
    /// The locked parameters.
    pub locks: ZoneLocks,
    /// The selected zone.
    pub selected_zone: usize,
}

/// A running job.
pub struct Job {
    /// The ticket: a result with another ticket is dropped.
    pub ticket: u64,
    /// Raised by the Cancel button.
    pub cancel: Arc<AtomicBool>,
    /// The [`State::input_epoch`] the job started against: a result delivered after the inputs
    /// changed (a rig, plan, geometry or calibration) is dropped.
    pub epoch: u64,
}

/// The marks of a zone boundary, per view, in full-resolution photo pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    /// One list of clicked points per view.
    pub views: Vec<Vec<[f64; 2]>>,
}

impl Marks {
    /// Makes room for `count` views.
    pub fn resize(&mut self, count: usize) {
        self.views.resize_with(count, Vec::new);
    }

    /// Adds a point to a view.
    pub fn click(&mut self, view: usize, pixel: [f64; 2]) {
        if let Some(points) = self.views.get_mut(view) {
            points.push(pixel);
        }
    }

    /// Removes the last point of a view.
    pub fn undo(&mut self, view: usize) {
        if let Some(points) = self.views.get_mut(view) {
            points.pop();
        }
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        for points in &mut self.views {
            points.clear();
        }
    }

    /// The marked views as polylines for the locator.
    #[must_use]
    pub fn polylines(&self) -> Vec<ViewPolyline> {
        self.views
            .iter()
            .enumerate()
            .filter(|(_, points)| !points.is_empty())
            .map(|(view, points)| ViewPolyline {
                view,
                pixels: points.clone(),
            })
            .collect()
    }

    /// A line for the window: how many views have points and how many in total.
    #[must_use]
    pub fn summary(&self) -> String {
        let marked = self.views.iter().filter(|p| !p.is_empty()).count();
        let total: usize = self.views.iter().map(Vec::len).sum();
        let points = count_text(total, "point", "points");
        match marked {
            0 => "No marks yet.".to_owned(),
            1 => format!("{points} in 1 view. Mark the same boundary in at least one more view."),
            n => format!("{points} in {n} views."),
        }
    }
}

/// The fit on show, with everything that was recorded with it.
pub struct ShownFit {
    /// The result and its renders. How it was made is in `output.fit.setup`.
    pub output: Arc<FitOutput>,
    /// Whether it is stored with the saved plan. One that is not is lost when the planner
    /// closes.
    pub accepted: bool,
}

/// The wizard's state.
pub struct State {
    /// The stored rigs.
    pub rigs: Vec<RigProfile>,
    /// The picked rig.
    pub rig_index: Option<usize>,
    /// The planner's rough.
    pub context: Option<PlannerContext>,
    /// The locate window's alignment.
    pub alignment: Option<AlignmentSnapshot>,
    /// The step shown.
    pub step: Step,
    /// The view on the picture.
    pub active_view: usize,
    /// The files of every view.
    pub files: Vec<ViewFiles>,
    /// The prepared views.
    pub prepared: Vec<Option<Arc<PreparedView>>>,
    /// The camera choice.
    pub camera: CameraChoice,
    /// The backlight choice.
    pub backlight: BacklightChoice,
    /// The LED kind for the LED choice.
    pub led: LedKind,
    /// The calibration in effect.
    pub calibration: Option<Calibration>,
    /// The edge band in working pixels: that of the masks this window holds, and of the next
    /// Prepare.
    pub edge_band_px: usize,
    /// The surface model.
    pub surface: SurfaceChoice,
    /// The typed numbers a job reads.
    pub inputs: TypedInputs,
    /// Triangles painted polished.
    pub windows: BTreeSet<u32>,
    /// The zone geometry (mesh frame, mm).
    pub geometry: Option<ZonedAbsorption>,
    /// The locked zone parameters.
    pub locks: ZoneLocks,
    /// The selected zone: 0 = the base zone, which has no numbers.
    pub selected_zone: usize,
    /// The boundary marks.
    pub marks: Marks,
    /// The first boundary of a slab or sector while the second is being marked.
    pub pending_first: Option<Vec<ViewPolyline>>,
    /// The last suggestions.
    pub suggestions: Vec<ZoneSuggestion>,
    /// The fit on show.
    pub fit: Option<ShownFit>,
    /// Where the offer of the color stored with the shown plan stands.
    pub stored_offer: StoredOffer,
    /// A change of the Locate window came while a step ran; it is looked at when the step has
    /// ended.
    pub locate_waiting: bool,
    /// The stored color and photos this window loaded or wrote last: Accept replaces only
    /// these. `None` expects a plan with no stored color.
    pub loaded_colour: Option<LoadedColour>,
    /// Whether Accept found newer stored data; the window then offers to reload it.
    pub colour_conflict: bool,
    /// The centre of the compare zoom, as fractions.
    pub compare_centre: [f64; 2],
    /// The running job.
    pub job: Option<Job>,
    /// The question the window has open.
    pub(in crate::gui::rough_colour) question: Option<Question>,
    /// Counts every change of what a job reads: the rig, the plan, the geometry, the views, the
    /// photo files.
    pub input_epoch: u64,
    /// Counts every time the Compare pictures were dropped: a picture of an earlier count is
    /// refused.
    pub(super) compare_epoch: u64,
    /// What the Compare step has of each view, so going back or zooming only crops.
    compared: BTreeMap<usize, images::Compared>,
    /// The 3D brush's triangle index of the rough, with the rough it was built for.
    pick_index: Option<(u64, Arc<PickIndex>)>,
    /// The zones before the 3D handle drag that is under way, if one is.
    pub drag_origin: Option<ZoneSnapshot>,
    /// The foot of the plane that a handle drag turns: it holds the arrow in place until the
    /// drag ends.
    pub turning_about: Option<glam::DVec3>,
    /// The zones before each earlier edit, newest last (at most [`ZONE_UNDO_DEPTH`]).
    pub zone_undo: Vec<ZoneSnapshot>,
    /// The scene data, built from the context, rig and alignment.
    scene: Option<Arc<SceneData>>,
    /// The outlines of the zones in every view and the trace they wait for.
    outlines: outlines::Outlines,
}

impl State {
    /// A fresh state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rigs: Vec::new(),
            rig_index: None,
            context: None,
            alignment: None,
            step: Step::Checklist,
            active_view: 0,
            files: vec![ViewFiles::default(); DEFAULT_VIEWS],
            prepared: (0..DEFAULT_VIEWS).map(|_| None).collect(),
            camera: CameraChoice::Fallback,
            backlight: BacklightChoice::Auto,
            led: LedKind::B3,
            calibration: None,
            edge_band_px: DEFAULT_EDGE_BAND_PX,
            surface: SurfaceChoice::Polished,
            inputs: TypedInputs::default(),
            windows: BTreeSet::new(),
            geometry: None,
            locks: ZoneLocks::new(),
            selected_zone: 0,
            marks: Marks::default(),
            pending_first: None,
            suggestions: Vec::new(),
            fit: None,
            stored_offer: StoredOffer::Due,
            locate_waiting: false,
            loaded_colour: None,
            colour_conflict: false,
            compare_centre: [0.5, 0.5],
            job: None,
            question: None,
            input_epoch: 0,
            compare_epoch: 0,
            compared: BTreeMap::new(),
            pick_index: None,
            drag_origin: None,
            turning_about: None,
            zone_undo: Vec::new(),
            scene: None,
            outlines: outlines::Outlines::default(),
        }
    }

    /// The picked rig.
    #[must_use]
    pub fn rig(&self) -> Option<&RigProfile> {
        self.rig_index.and_then(|i| self.rigs.get(i))
    }

    /// The number of views.
    #[must_use]
    pub fn view_count(&self) -> usize {
        self.rig().map_or(DEFAULT_VIEWS, |rig| rig.views.len())
    }

    /// The name of a view.
    #[must_use]
    pub fn view_name(&self, view: usize) -> String {
        self.rig()
            .and_then(|rig| rig.views.get(view))
            .map_or_else(|| format!("View {}", view + 1), |pose| pose.name.clone())
    }

    /// Makes every per-view list match the rig's view count.
    pub fn sync_views(&mut self) {
        let count = self.view_count();
        if count < self.prepared.len() {
            // A running prepare or fit indexes slots that no longer exist.
            self.retire_inputs();
        }
        self.files.resize_with(count, ViewFiles::default);
        self.prepared.resize_with(count, || None);
        self.marks.resize(count);
        self.active_view = self.active_view.min(count.saturating_sub(1));
    }

    // What the wizard forgets is in `forget.rs`.

    /// Shows `fit` in place of any other, with the Compare pictures drawn anew.
    pub fn show_fit(&mut self, fit: ShownFit) {
        self.fit = Some(fit);
        self.forget_compare();
        self.compare_centre = [0.5, 0.5];
    }

    /// The result and renders of the fit on show.
    #[must_use]
    pub fn fit_output(&self) -> Option<&Arc<FitOutput>> {
        self.fit.as_ref().map(|fit| &fit.output)
    }

    /// Whether a fit is shown and stored with the saved plan.
    #[must_use]
    pub fn fit_accepted(&self) -> bool {
        self.fit.as_ref().is_some_and(|fit| fit.accepted)
    }

    /// The fit on show is stored with the saved plan now; nothing without a fit.
    pub const fn mark_accepted(&mut self) {
        if let Some(fit) = &mut self.fit {
            fit.accepted = true;
        }
    }

    /// Whether the locate alignment belongs to the picked rig and the planner's rough.
    #[must_use]
    pub fn aligned(&self) -> bool {
        match (&self.alignment, &self.context, self.rig()) {
            (Some(alignment), Some(context), Some(rig)) => {
                let same_rough = alignment
                    .scan
                    .same_surface(hull::scan_of(context.mesh_id));
                let same_rig = alignment.rig_name == rig.name;
                same_rough && same_rig
            }
            _ => false,
        }
    }

    /// The scene data, built on first use.
    pub fn scene_data(&mut self) -> Option<Arc<SceneData>> {
        if self.scene.is_none() && self.aligned() {
            let (context, alignment, rig) = (
                self.context.as_ref()?,
                self.alignment.as_ref()?,
                self.rig()?.clone(),
            );
            self.scene = Some(Arc::new(SceneData::new(
                Arc::clone(&context.mesh),
                rig,
                alignment.transform,
            )));
        }
        self.scene.clone()
    }

    /// The facts the step state machine needs.
    #[must_use]
    pub fn facts(&self) -> StepFacts {
        let rig = if self.rig().is_none() {
            RigState::Missing
        } else if self.aligned() {
            RigState::Aligned
        } else {
            RigState::Picked
        };
        let fit = match self.fit_output() {
            None => FitState::NotDone,
            Some(output) if output.has_render() => FitState::Shown,
            Some(_) => FitState::Restored,
        };
        StepFacts {
            rig,
            views_total: self.view_count(),
            with_white_frame: self.files.iter().filter(|f| f.is_complete()).count(),
            prepared_views: self.prepared.iter().flatten().count(),
            calibration_applied: self.calibration.is_some(),
            fit,
            busy: self.job.is_some(),
        }
    }

    /// The mean white-frame color over the prepared views, for the automatic backlight.
    #[must_use]
    pub fn mean_white_rgb(&self) -> Option<[f64; 3]> {
        // A view restored from the plan's cache has no white frame and does not count.
        let views: Vec<[f64; 3]> = self
            .prepared
            .iter()
            .flatten()
            .filter_map(|v| v.white_rgb)
            .collect();
        if views.is_empty() {
            return None;
        }
        let mut sum = [0.0; 3];
        for v in &views {
            for (total, channel) in sum.iter_mut().zip(*v) {
                *total += channel;
            }
        }
        let n = views.len() as f64;
        Some([sum[0] / n, sum[1] / n, sum[2] / n])
    }

    /// The camera's own color data of the first prepared view that has some (a RAW stone
    /// photo), for the camera calibration.
    #[must_use]
    pub fn raw_camera_colour(&self) -> Option<CameraColour> {
        self.prepared
            .iter()
            .flatten()
            .find_map(|view| view.camera_colour.clone())
    }

    /// The setup for a fit, from the prepared views and the choices.
    ///
    /// # Errors
    ///
    /// A sentence when something is missing.
    pub fn fit_setup(
        &mut self,
        cache_dir: Option<std::path::PathBuf>,
        host_id: Option<String>,
    ) -> Result<FitSetup, String> {
        let data = self
            .scene_data()
            .ok_or_else(|| "Align the mesh to the rig first.".to_owned())?;
        let calibration = self
            .calibration
            .clone()
            .ok_or_else(|| "Apply the calibration first.".to_owned())?;
        // A view restored from the plan's cache cannot be fitted: its white frame is not cached.
        let views: Vec<Arc<PreparedView>> = self
            .prepared
            .iter()
            .flatten()
            .filter(|v| !v.is_cached())
            .cloned()
            .collect();
        if views.len() < MIN_VIEWS {
            let restored = self
                .prepared
                .iter()
                .flatten()
                .filter(|v| v.is_cached())
                .count();
            return Err(if restored > 0 {
                let cached = count_text(restored, "view comes", "views come");
                format!(
                    "Prepare at least two views from their original photos first ({cached} from the saved plan's cache and cannot be fitted again)."
                )
            } else {
                "Prepare at least two views first.".to_owned()
            });
        }
        let c_axis = self
            .context
            .as_ref()
            .and_then(|context| context.axis)
            .map(|axis| axis.direction);
        Ok(FitSetup {
            data,
            views,
            calibration,
            surface: self.surface,
            windows: self.windows.iter().copied().collect(),
            panel_setback_mm: self.inputs.panel_setback_mm,
            panel_size_mm: self.inputs.panel_size_mm,
            cache_dir,
            host_id,
            planned_mm: self.inputs.planned_mm,
            c_axis,
        })
    }

    // The zone edits (Undo, the 3D handle drag) are in `zones.rs`.

    /// The triangle index of the rough for the 3D brush, built on first use and kept while the
    /// same rough is shown: a click looks only at the triangles near the hit.
    pub fn pick_index(&mut self) -> Option<Arc<PickIndex>> {
        let context = self.context.as_ref()?;
        if self
            .pick_index
            .as_ref()
            .is_none_or(|(mesh_id, _)| *mesh_id != context.mesh_id)
        {
            self.pick_index = Some((context.mesh_id, Arc::new(PickIndex::new(&context.mesh))));
        }
        self.pick_index.as_ref().map(|(_, index)| Arc::clone(index))
    }

    /// Whether a click on the 3D mesh paints polished windows: the Surfaces step is shown and a
    /// paint or erase mode is on (`paint_mode` is the window's mode: 1 paint, 2 erase).
    #[must_use]
    pub fn paints_on_mesh(&self, paint_mode: i32) -> bool {
        self.step == Step::Surfaces && matches!(paint_mode, 1 | 2)
    }

    // --- Pictures ----------------------------------------------------------------------------

    /// The prepared view on the picture.
    #[must_use]
    pub fn active_prepared(&self) -> Option<&PreparedView> {
        self.prepared
            .get(self.active_view)
            .and_then(Option::as_deref)
    }

    // The zone outlines are in `outlines.rs`, the pictures in `images.rs`.
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}
