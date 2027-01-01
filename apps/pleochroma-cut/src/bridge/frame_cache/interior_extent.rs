//! Cached interior extent of the stone the viewport renders, for the play-of-color decline.
//!
//! `GpuSceneRef::interior_extent` carries the extent of the planes, so the GPU checks do not
//! enumerate every plane triple again on every pass. The viewport renders the same stone pass
//! after pass, so [`InteriorExtentCache`] measures when the planes differ from the last call.
//! The comparison is exact (the planes themselves, not a hash of them).

use pleochroma::{
    geometry::plane::GpuFacetPlane, optics::materials::GemMaterial,
    renderer::gpu_backend::InteriorExtent,
};

/// The planes last measured and their extent.
#[derive(Debug, Default)]
pub struct InteriorExtentCache {
    last: Option<InteriorExtent>,
}

impl InteriorExtentCache {
    /// Creates an empty instance.
    #[must_use]
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// The extent of `planes` for a material with a play-of-color structure; `None` for any other
    /// material, which no check measures. Measures only when `planes` differ from the last call.
    pub fn ensure(
        &mut self,
        planes: &[GpuFacetPlane],
        material: &GemMaterial,
    ) -> Option<InteriorExtent> {
        material
            .oriented_inclusions()
            .and_then(|inclusions| inclusions.structure())?;
        if let Some(extent) = self.last.as_ref().filter(|extent| extent.matches(planes)) {
            return Some(extent.clone());
        }
        let extent = InteriorExtent::measure(planes);
        self.last = Some(extent.clone());
        Some(extent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::inclusions::bragg::{BraggParams, BraggStructure},
    };

    fn opal() -> GemMaterial {
        GemMaterial::diamond().with_structure(BraggStructure::new(BraggParams {
            seed: 1,
            cell_size: 0.2,
            lambda_range_nm: (450.0, 680.0),
            purity: 0.05,
            coverage: 0.8,
            peak_reflectance: 0.6,
            mosaic: 0.03,
            normal: glam::Vec3::ZERO,
        }))
    }

    /// G11 thread-local sweep: the viewport owns the extent of its stone. A material without a
    /// structure gets none, and the extent of a stone with one follows the planes.
    #[test]
    fn the_extent_follows_the_planes_and_only_exists_for_a_structure() {
        let srb = StandardGemCuts::standard_round_brilliant();
        let emerald = StandardGemCuts::emerald_cut();
        let mut cache = InteriorExtentCache::new();
        assert_eq!(cache.ensure(&srb, &GemMaterial::diamond()), None);
        let opal = opal();
        let first = cache.ensure(&srb, &opal).expect("an opal has an extent");
        assert_eq!(first, InteriorExtent::measure(&srb));
        assert_eq!(cache.ensure(&srb, &opal), Some(first.clone()));
        let mut enlarged = srb.clone();
        for plane in &mut enlarged {
            plane.d *= 2.0;
        }
        let changed = cache
            .ensure(&enlarged, &opal)
            .expect("an opal has an extent");
        assert_eq!(changed, InteriorExtent::measure(&enlarged));
        assert_ne!(changed, first);
        assert!(changed.matches(&enlarged));
        assert!(!changed.matches(&srb));
        let second = cache
            .ensure(&emerald, &opal)
            .expect("an opal has an extent");
        assert_eq!(second, InteriorExtent::measure(&emerald));
        assert_ne!(first, second);
    }
}
