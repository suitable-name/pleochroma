//! Visible UI routes for the rendering, cutting, help, and rough-planning lessons.

mod color_variant_routes;
mod help;
mod material_routes;
mod panel_occlusion;
mod pattern_routes;
mod rough_routes;
mod stone_effect_routes;

pub use color_variant_routes::handles as handles_color_variants;

use crate::{director::Film, pacing, settle_rules::PictureWatch, targets};
use pleochroma_cut::{SolidPreviewModel, harness_routes::cutting};
use slint::ComponentHandle;

impl Film<'_> {
    /// Presses the side panel's control of `tab` (`"tiers"`, `"stone"`, `"lighting"`,
    /// `"render_output"`): the rail button while the panel is folded, the tab cell while it is
    /// open.
    pub(crate) fn extra_click_dock(&mut self, tab: &str) -> Result<(), String> {
        let spot = targets::dock_tab_button(&self.view(), tab)
            .ok_or_else(|| format!("the {tab} dock tab control is not visible"))?;
        self.click_and_invoke(&spot)
    }

    /// The shared Cut To drag (`harness_routes::cutting`), one position at a time: each has to
    /// change the stone's picture, which then settles and is held on screen.
    pub(crate) fn film_cut_slider(&mut self, name: &str) -> Result<(), String> {
        let steps = self.ui.global::<SolidPreviewModel>().get_cut_step_count();
        for target in cutting::cut_slider_targets(name, steps)? {
            let picture_before = self.readable_solid_picture()?;
            cutting::drag_cut_slider(self, target)?;
            // The slider's label and position change at once, but the stone is drawn by a worker:
            // wait until the picture has changed and then stopped changing.
            self.settle_solid_picture(picture_before)?;
            self.hold(pacing::RESULT_HOLD)?;
        }
        Ok(())
    }

    /// A hash of the pixels of the Solid view's picture; `None` when it is not readable on the CPU.
    fn solid_picture_hash(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let pixels = self
            .ui
            .global::<SolidPreviewModel>()
            .get_image()
            .to_rgba8()?;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        pixels.as_bytes().hash(&mut hasher);
        Some(hasher.finish())
    }

    /// The hash of the Solid view's picture, waiting (capped) for one that can be read: a
    /// slider action is judged against a picture, never against its absence.
    ///
    /// # Errors
    ///
    /// No picture could be read.
    fn readable_solid_picture(&self) -> Result<u64, String> {
        let mut picture = None;
        pacing::wait_real(std::time::Duration::from_secs(5), || {
            picture = self.solid_picture_hash();
            picture.is_some()
        });
        picture.ok_or_else(|| "the Solid view shows no readable picture".to_owned())
    }

    /// Waits in real time (capped) until the Solid view's picture differs from `before` and then
    /// stays, readable and unchanged, for the whole dwell ([`PictureWatch`]).
    ///
    /// # Errors
    ///
    /// The picture never changed, never stopped changing or stayed missing.
    fn settle_solid_picture(&self, before: u64) -> Result<(), String> {
        let mut watch = PictureWatch::new(before);
        let start = std::time::Instant::now();
        if pacing::wait_real(std::time::Duration::from_secs(13), || {
            watch.observe(self.solid_picture_hash(), start.elapsed())
        }) {
            Ok(())
        } else {
            Err(watch.failure().into())
        }
    }
}
