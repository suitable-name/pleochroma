//! Test-only spellings of the constructor and the renderer for the crate's own tests: each is
//! the `try_` form with its error turned into a test failure (`expect`). They do not exist
//! outside test builds, so no production caller can get an empty `0 x 0` rasterizer or an empty
//! frame in place of a refusal.

use super::{SolidRasterizer, SolidStyle};
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

impl SolidRasterizer {
    /// [`Self::try_new`] that fails the test on a refused size.
    ///
    /// # Panics
    ///
    /// When `width x height` is not an allowed frame size.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self::try_new(width, height).expect("an allowed frame size")
    }

    /// [`Self::try_render`] that fails the test on a mesh with too many facets.
    ///
    /// # Panics
    ///
    /// When a facet id cannot number the mesh's facets.
    pub fn render(&mut self, mesh: &SolidMesh, camera: &Camera, style: &SolidStyle) {
        self.try_render(mesh, camera, style)
            .expect("a mesh whose facets a facet id can number");
    }
}
