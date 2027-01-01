//! The pictures the wizard state derives from itself: the canvas of the active view and the
//! Compare step's three pictures.

use super::{State, zone_colour};
use crate::gui::rough_colour::wizard::{
    axis_line, brush, compare,
    fitwork::FitOutput,
    picture_jobs::CompareJob,
    raster::{self, Rgba},
    steps::Step,
    work::PreparedView,
};
use glam::DVec2;
use std::sync::Arc;

/// The full-size pictures of the Compare step for one view and its statistics line.
pub struct ComparePictures {
    /// The photo.
    pub photo: Rgba,
    /// The render.
    pub render: Rgba,
    /// The difference map.
    pub heat: Rgba,
    /// The statistics line.
    pub stats: String,
}

/// What the Compare step has of one view.
pub(super) enum Compared {
    /// A worker was asked.
    Asked,
    /// The pictures came.
    Ready(Box<ComparePictures>),
    /// The worker could not make them.
    Failed,
}

/// Whether the fit has a render for `prepared`, so [`compare_pictures`] can make its pictures.
#[must_use]
pub fn comparable(prepared: &PreparedView, fit: &FitOutput) -> bool {
    fit.predictions.iter().any(|p| p.view == prepared.view)
}

/// The short note a Compare view carries when its colors are only approximate.
///
/// The photo has no RAW color matrix, so it is read in the calibrated camera's space, or as sRGB
/// without one. `None` for a view with its own matrix.
#[must_use]
pub fn space_note(
    prepared: &PreparedView,
    calibrated: Option<&compare::CameraSpace>,
) -> Option<&'static str> {
    let own = prepared
        .camera_colour
        .as_ref()
        .and_then(|c| compare::CameraSpace::from_camera_to_xyz(&c.camera_to_xyz));
    if own.is_some() {
        None
    } else if calibrated.is_some() {
        Some(
            "Approximate colors: this photo has no RAW color matrix, so it is read in the calibrated camera's color space.",
        )
    } else {
        Some("Approximate colors: this photo has no RAW color matrix, so it is read as sRGB.")
    }
}

/// The photo, the render and the difference map of one view at full size.
///
/// They come with the statistics line. Free of the state, so a worker can make them. Each side
/// is in the space of its own camera: the photo in the native values of the camera that took
/// it, the prediction in those of the calibrated camera (`calibrated`). Without a matrix the
/// values are read as sRGB.
#[must_use]
pub fn compare_pictures(
    prepared: &PreparedView,
    fit: &FitOutput,
    calibrated: Option<&compare::CameraSpace>,
) -> Option<ComparePictures> {
    let prediction = fit.predictions.iter().find(|p| p.view == prepared.view)?;
    let gain = fit
        .gains
        .iter()
        .find(|(v, _)| *v == prepared.view)
        .map_or(1.0, |(_, g)| *g);
    let (w, h) = (prepared.grid.width, prepared.grid.height);
    let photo = Rgba::clone(prepared.picture());
    let render = raster::linear_image(&prediction.rgb, w, h, gain);
    let mask = prepared.combined_mask();
    let valid: Vec<bool> = (0..w * h)
        .map(|i| prediction.valid.get(i).copied().unwrap_or(false) && mask.is_clear(i % w, i / w))
        .collect();
    let own = prepared
        .camera_colour
        .as_ref()
        .and_then(|c| compare::CameraSpace::from_camera_to_xyz(&c.camera_to_xyz))
        .or_else(|| calibrated.copied());
    let (delta, used, stats) = compare::delta_e_map_in(
        &prepared.observed.values,
        own.as_ref(),
        &prediction.rgb,
        calibrated,
        &valid,
        gain,
    );
    Some(ComparePictures {
        photo,
        render,
        heat: raster::heat_image(&delta, &used, w, h),
        stats: space_note(prepared, calibrated).map_or_else(
            || compare::stats_text(&stats),
            |note| format!("{}\n{note}", compare::stats_text(&stats)),
        ),
    })
}

impl State {
    /// The rough's Crystal Axis in the working pixels of view `view`, when the rough has one and
    /// the alignment is known.
    fn axis_points(&mut self, view: usize) -> Option<Vec<[f64; 2]>> {
        let axis = self.context.as_ref()?.axis?;
        let grid = self.prepared.get(view)?.as_ref()?.grid;
        let data = self.scene_data()?;
        axis_line::axis_polyline(&data.rig, &data.alignment, view, &axis, &grid)
    }

    /// The picture of the active view for the current step: the transmittance photo with the
    /// mask (Masks step), the polished windows (Surfaces) or the zone outlines (Fit). `None` in
    /// a step that does not show the photo.
    pub fn canvas_image(&mut self) -> Option<Rgba> {
        if !self.step.shows_photo() {
            return None;
        }
        let mut image = {
            let prepared = self.active_prepared()?;
            let mut image = Rgba::clone(prepared.picture());
            match self.step {
                Step::Masks => {
                    raster::mask_overlay(&mut image, prepared.combined_mask(), 0.55);
                }
                Step::Surfaces => {
                    for (i, &t) in prepared.triangles.iter().enumerate() {
                        if t != u32::MAX && self.windows.contains(&t) {
                            image.blend(i % image.width, i / image.width, [0, 200, 255], 0.5);
                        }
                    }
                }
                _ => {}
            }
            image
        };
        if self.step == Step::Fit {
            self.draw_fit_lines(&mut image, self.active_view);
        }
        Some(image)
    }

    /// The zone outlines, the Crystal Axis and the marks of the Fit step over `image`.
    fn draw_fit_lines(&mut self, image: &mut Rgba, view: usize) {
        for (zone, points) in self.zone_outlines(view) {
            raster::draw_polyline(image, &points, false, zone_colour(zone));
        }
        if let Some(points) = self.axis_points(view) {
            raster::draw_polyline(image, &points, false, axis_line::AXIS_COLOUR);
        }
        if let Some(points) = self.marks.views.get(view)
            && let Some(prepared) = self.active_prepared()
        {
            let grid = prepared.grid;
            for p in points {
                raster::draw_disc(
                    image,
                    [
                        (p[0] - grid.origin[0]) / grid.scale,
                        (p[1] - grid.origin[1]) / grid.scale,
                    ],
                    2.0,
                    [255, 0, 255],
                    1.0,
                );
            }
        }
    }

    /// The working pixel (fractions of the picture to working coordinates) and the full-resolution
    /// photo pixel under a click on the active view.
    #[must_use]
    pub fn click_pixels(&self, fx: f32, fy: f32) -> Option<([f64; 2], [f64; 2])> {
        let prepared = self.active_prepared()?;
        let working = brush::working_position(fx, fy, prepared.grid.width, prepared.grid.height)?;
        let full = DVec2::new(
            working[0].mul_add(prepared.grid.scale, prepared.grid.origin[0]),
            working[1].mul_add(prepared.grid.scale, prepared.grid.origin[1]),
        );
        Some((working, [full.x, full.y]))
    }

    /// What a worker has to compare now: the active view in the Compare step, when the fit has
    /// a render of it and nothing is asked or kept for it.
    pub fn compare_request(&mut self) -> Option<CompareJob> {
        let view = self.active_view;
        if self.step != Step::Compare || self.compared.contains_key(&view) {
            return None;
        }
        let prepared = self.prepared.get(view).and_then(Option::as_ref)?;
        let fit = self.fit_output()?;
        if !comparable(prepared, fit) {
            return None;
        }
        let job = CompareJob {
            epoch: self.compare_epoch,
            view,
            prepared: Arc::clone(prepared),
            fit: Arc::clone(fit),
            calibrated: self.calibrated_space(),
        };
        self.compared.insert(view, Compared::Asked);
        Some(job)
    }

    /// Keeps the answer of a worker when it belongs to the pictures as they are; `None` says
    /// that they could not be made. Returns whether it was kept.
    pub fn take_compare(
        &mut self,
        epoch: u64,
        view: usize,
        pictures: Option<ComparePictures>,
    ) -> bool {
        if epoch != self.compare_epoch {
            return false;
        }
        let compared = pictures.map_or(Compared::Failed, |p| Compared::Ready(Box::new(p)));
        self.compared.insert(view, compared);
        true
    }

    /// Takes back a request that no worker will answer, so the next push asks again.
    pub fn withdraw_compare(&mut self, epoch: u64, view: usize) {
        if epoch == self.compare_epoch && matches!(self.compared.get(&view), Some(Compared::Asked))
        {
            self.compared.remove(&view);
        }
    }

    /// What is kept for the active view, in the Compare step only.
    fn shown_compared(&self) -> Option<&Compared> {
        (self.step == Step::Compare)
            .then(|| self.compared.get(&self.active_view))
            .flatten()
    }

    /// The three pictures of the Compare step for the active view, cropped to the zoom:
    /// photo, render and difference. `None` while another step is shown or they are not there.
    #[must_use]
    pub fn compare_images(&self, zoom: u32) -> Option<(Rgba, Rgba, Rgba)> {
        let Some(Compared::Ready(pictures)) = self.shown_compared() else {
            return None;
        };
        let centre = self.compare_centre;
        Some((
            raster::crop_zoom(&pictures.photo, centre, zoom),
            raster::crop_zoom(&pictures.render, centre, zoom),
            raster::crop_zoom(&pictures.heat, centre, zoom),
        ))
    }

    /// The line under the pictures of the Compare step.
    #[must_use]
    pub fn compare_line(&self) -> String {
        match self.shown_compared() {
            Some(Compared::Ready(pictures)) => pictures.stats.clone(),
            Some(Compared::Asked) => "Comparing this view...".to_owned(),
            Some(Compared::Failed) => "The comparison of this view could not be made.".to_owned(),
            None => self.missing_render_text(),
        }
    }

    /// The Compare step's line when it has no pictures: a fit restored from the saved plan has
    /// its report but no render.
    fn missing_render_text(&self) -> String {
        match self.fit_output() {
            Some(fit) if !fit.has_render() => {
                "The render is not stored with the plan. Load the photos, prepare them and run the fit again to see the render next to the photos."
                    .to_owned()
            }
            _ => String::new(),
        }
    }

    /// The color space of the calibrated camera (the first RAW photo's), the one the predictions
    /// are in; `None` without a matrix.
    #[must_use]
    pub fn calibrated_space(&self) -> Option<compare::CameraSpace> {
        self.raw_camera_colour()
            .and_then(|c| compare::CameraSpace::from_camera_to_xyz(&c.camera_to_xyz))
    }

    /// Drops the Compare pictures of every view (an input of them changed).
    pub fn forget_compare(&mut self) {
        self.compare_epoch += 1;
        self.compared.clear();
    }

    /// The combined masks of the views that came from the saved plan's cache, as notes for the
    /// report.
    #[must_use]
    pub fn cached_mask_notes(&self) -> Vec<String> {
        self.prepared
            .iter()
            .flatten()
            .filter(|view| view.is_cached())
            .map(|view| view.mask_note())
            .collect()
    }
}
