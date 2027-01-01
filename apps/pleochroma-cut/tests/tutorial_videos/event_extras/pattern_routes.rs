//! Filmed steps of the Watermelon Tourmaline lesson. What each step does is the shared route of
//! its events (`harness_routes::materials`); the Color Pattern window's captions are added around
//! them in `rough_routes.rs`, with the other hooks of the routes.

use crate::director::Film;
use pleochroma_editor::guide::viewing_events::{
    CUSTOM_MATERIAL_SAVED, PATTERN_EDITOR_OPENED, PATTERN_TEMPLATE_PICKED, PATTERN_WATERMELON_SAVED,
};

impl Film<'_> {
    /// Step "Make a material with a color".
    pub(crate) fn film_pattern_material(&mut self, step: usize) -> Result<(), String> {
        self.drive_event(step, CUSTOM_MATERIAL_SAVED)
    }

    /// Step "Add the Watermelon pattern".
    pub(crate) fn film_pattern_watermelon(&mut self, step: usize) -> Result<(), String> {
        for event in [
            PATTERN_EDITOR_OPENED,
            PATTERN_TEMPLATE_PICKED,
            PATTERN_WATERMELON_SAVED,
        ] {
            self.drive_event(step, event)?;
        }
        Ok(())
    }
}
