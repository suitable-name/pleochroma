//! Versioned, backend-independent analytical image diagnostics.
use crate::{
    geometry::tool::StoneGeometry,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, FacetFinish},
    },
};

/// Analytical model version; independent of persisted catalogue scores.
///
/// It is the model the image sampler produces, and the number stored with every picture,
/// companion text and render job that carries the diagnostics.
pub const OPTICAL_MODEL_VERSION: u32 = 2;
/// Hard memory bound for the result, checked before allocating (about 88 MiB).
pub const MAX_DIAGNOSTIC_PIXELS: usize = 1_048_576;
/// The poses of a pixel whose scintillation was computed: the image's own camera and its four
/// turns.
pub(super) const SCINTILLATION_POSES: u8 = 5;

/// Why a path did not qualify as returned light. Termination is not physical absorption.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExtinctionReason {
    #[default]
    None,
    ObserverShadow,
    InsufficientIllumination,
    /// Neither the image sampler of model 2 nor the spectral attribution of version 2 produces
    /// it: light that leaves sideways is judged by its direction like any other. Maps of the
    /// versions before hold it.
    SideExit,
    NoIntersection,
    BounceBudget,
    EntryBlocked,
    Invalid,
    /// Spectral attribution only: Russian roulette killed the path.
    RussianRoulette,
    /// Spectral attribution only: a scattering event absorbed the path.
    ScatterAbsorbed,
}
impl std::fmt::Display for ExtinctionReason {
    /// User-facing Title Case name. `None` (a path that was not extinguished) reads
    /// "Returned".
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "Returned",
            Self::ObserverShadow => "Observer Shadow",
            Self::InsufficientIllumination => "Insufficient Illumination",
            Self::SideExit => "Side Exit",
            Self::NoIntersection => "No Intersection",
            Self::BounceBudget => "Bounce Budget",
            Self::EntryBlocked => "Entry Blocked",
            Self::Invalid => "Invalid",
            Self::RussianRoulette => "Russian Roulette",
            Self::ScatterAbsorbed => "Scatter Absorbed",
        })
    }
}
/// Centre-sample attribution. Other subpixel samples can meet different surfaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct RayDetail {
    pub entry_facet: Option<usize>,
    pub exit_facet: Option<usize>,
    pub bounces: u32,
    pub reason: ExtinctionReason,
}
/// Counts retain unknown and entry-blocked observations rather than renormalising them away.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpticalPixel {
    pub hits: u32,
    /// Windowing, extinction, brilliance, unclassified: one count per sample that meets the
    /// stone, so they add up to [`Self::hits`]. A sample whose cell holds a number that is not
    /// finite is unclassified.
    pub classes: [u32; 4],
    /// The sum over the qualified samples of the dispersion of their main leaf, in degrees.
    pub fire_sum_deg: f32,
    pub fire_qualified: u32,
    pub fire_rejected: u32,
    pub centre: RayDetail,
    pub mixed_facets: bool,
    /// The largest minus the smallest lightness, 0 to 1, of the pixel's centre ray over the
    /// five cameras of the rock. Meaningful only when [`Self::scint_poses`] is 5.
    pub scint_swing: f32,
    /// The cameras [`Self::scint_swing`] was read under: 5, or 0 when the swing was not
    /// computed for this pixel (not requested, no white reference, or the centre ray misses
    /// the stone in one of the five).
    pub scint_poses: u8,
    /// The sum over the hit samples of the light the eye gets through the stone, as a share of
    /// the light on the sample. Meaningful only when [`OpticalImage::energy_computed`].
    pub energy_brilliance: f32,
    /// The same for the light reflected off the outside of the stone.
    pub energy_glare: f32,
}
impl OpticalPixel {
    /// The denominator of every share and mean of this pixel.
    const fn sample_count(&self) -> f32 {
        if self.hits == 0 {
            1.0
        } else {
            self.hits as f32
        }
    }
    /// Fractions of hit samples, including the separately represented unknown share.
    #[must_use]
    pub fn fractions(&self) -> [f32; 4] {
        let total = self.sample_count();
        self.classes.map(|n| n as f32 / total)
    }
    /// The color spread per hit sample, in degrees.
    #[must_use]
    pub fn fire_deg(&self) -> f32 {
        self.fire_sum_deg / self.sample_count()
    }
    /// How far the pixel's color spread fills the fixed scale of the Fire layer, 0 to 1: the
    /// color fill of the Fire figure for [`Self::fire_deg`].
    #[must_use]
    pub fn fire_fill(&self) -> f32 {
        super::ledger::color_fill(self.fire_deg())
    }
    /// The returned light through the stone per hit sample, `1` being all the light on it.
    #[must_use]
    pub fn brilliance_energy(&self) -> f32 {
        self.energy_brilliance / self.sample_count()
    }
    /// The light reflected off the outside per hit sample.
    #[must_use]
    pub fn glare_energy(&self) -> f32 {
        self.energy_glare / self.sample_count()
    }
    /// The swing of a computed pixel; `None` for any other count of poses than five and for
    /// a swing outside 0 to 1, a number that is none included.
    pub(super) fn scintillation_swing(&self) -> Option<f32> {
        (self.scint_poses == SCINTILLATION_POSES && (0.0..=1.0).contains(&self.scint_swing))
            .then_some(self.scint_swing)
    }
}
/// Owned counts; no full paths or per-redraw array copies.
#[derive(Debug)]
pub struct OpticalImage {
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub fire_computed: bool,
    /// Whether the scintillation layer was requested and the pixels hold what was computed.
    /// `false` for a map that came without it; it then has no swing to read.
    pub scint_computed: bool,
    /// Whether the energy fields of the pixels hold what was computed. `false` for a map that
    /// came without them; its zeros are then no measurement.
    pub energy_computed: bool,
    pub origin: [u32; 2],
    pub pixels: Vec<OpticalPixel>,
    pub total: OpticalPixel,
}
impl OpticalImage {
    /// The scintillation of the whole image, 0 to 100: the mean of
    /// [`scintillation_index_at`](super::scintillation_index_at) over the computed pixels;
    /// `None` without one, which is no figure of zero.
    #[must_use]
    pub fn scintillation_pct(&self) -> Option<f32> {
        super::image_scint::image_scintillation_pct(self)
    }
}
/// Validation/cancellation are explicit, never zero-valued valid maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpticalImageError {
    EmptyGeometry,
    InvalidInput,
    ResourceLimit,
    Cancelled,
}
impl std::fmt::Display for OpticalImageError {
    /// User-facing Title Case name.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EmptyGeometry => "Empty Geometry",
            Self::InvalidInput => "Invalid Input",
            Self::ResourceLimit => "Resource Limit",
            Self::Cancelled => "Cancelled",
        })
    }
}
/// Borrowed immutable snapshot. Call only on a bounded background worker.
pub struct OpticalImageRequest<'a> {
    pub camera: &'a Camera,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    /// Original beauty dimensions, preserving its exact aspect when sampling a draft.
    pub projection_size: Option<[u32; 2]>,
    /// Export tile origin in projection pixels; None samples the entire projection.
    pub tile_origin: Option<[u32; 2]>,
    pub geometry: StoneGeometry<'a>,
    /// The finish of each facet (plane `i`, tool `k` at `planes.len() + k`; a missing entry is
    /// polished), like [`FinishedStone::finishes`](super::FinishedStone). An empty list, and a
    /// list with no frosted facet, both trace the polished stone, bit for bit.
    pub finishes: &'a [FacetFinish],
    pub material: &'a GemMaterial,
    pub environment: EnvironmentSource<'a>,
    pub want_fire: bool,
    /// Also trace the scintillation layer (the swing of each pixel's lightness over the five
    /// cameras of the rock, centre ray).
    pub want_scintillation: bool,
    /// The orbit pose `[yaw, pitch, distance]` [`Self::camera`] was built from, before any
    /// roll or pan. Required (and checked) when `want_scintillation` is set, although the rock
    /// turns [`Self::camera`] itself; otherwise unused.
    pub pose: Option<[f32; 3]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_are_title_case() {
        let reasons = [
            (ExtinctionReason::None, "Returned"),
            (ExtinctionReason::ObserverShadow, "Observer Shadow"),
            (
                ExtinctionReason::InsufficientIllumination,
                "Insufficient Illumination",
            ),
            (ExtinctionReason::SideExit, "Side Exit"),
            (ExtinctionReason::NoIntersection, "No Intersection"),
            (ExtinctionReason::BounceBudget, "Bounce Budget"),
            (ExtinctionReason::EntryBlocked, "Entry Blocked"),
            (ExtinctionReason::Invalid, "Invalid"),
            (ExtinctionReason::RussianRoulette, "Russian Roulette"),
            (ExtinctionReason::ScatterAbsorbed, "Scatter Absorbed"),
        ];
        for (reason, text) in reasons {
            assert_eq!(reason.to_string(), text);
        }
        let errors = [
            (OpticalImageError::EmptyGeometry, "Empty Geometry"),
            (OpticalImageError::InvalidInput, "Invalid Input"),
            (OpticalImageError::ResourceLimit, "Resource Limit"),
            (OpticalImageError::Cancelled, "Cancelled"),
        ];
        for (error, text) in errors {
            assert_eq!(error.to_string(), text);
        }
    }
}
