//! The wire form of an optical diagnostics image.
//!
//! `OpticalImage` and its pixel records are plain data without serde derives, so the messages
//! carry these mirrors. The conversions change no number. A facet index is stored as `u32`
//! because every facet id on either side of the wire is far below that range, and the
//! conversion saturates only an index that could not fit.
//!
//! An image that cannot be one is refused while it is decoded: a number that is not finite,
//! a count of poses other than none or five, a swing outside 0 to 1, classes that do not add
//! up to the hits, a pixel count other than the map's size and a swing in an image that says
//! it computed none.

use pleochroma::color::metrics::{ExtinctionReason, OpticalImage, OpticalPixel, RayDetail};
use serde::{Deserialize, Serialize};

/// The cameras of a computed scintillation swing: the image's own and its four turns.
const SWING_POSES: u8 = 5;

/// [`ExtinctionReason`] on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtinctionReasonData {
    /// A returned path.
    #[default]
    None,
    /// The exit ray met the observer's shadow.
    ObserverShadow,
    /// The exit ray looked at no light bright enough to qualify.
    InsufficientIllumination,
    /// The ray left through the side.
    SideExit,
    /// The ray met no surface.
    NoIntersection,
    /// The bounce budget ended the ray.
    BounceBudget,
    /// The entry was blocked.
    EntryBlocked,
    /// The ray was invalid.
    Invalid,
    /// Spectral Russian roulette killed the path.
    RussianRoulette,
    /// A scattering event absorbed the path.
    ScatterAbsorbed,
}

impl From<ExtinctionReason> for ExtinctionReasonData {
    fn from(reason: ExtinctionReason) -> Self {
        match reason {
            ExtinctionReason::None => Self::None,
            ExtinctionReason::ObserverShadow => Self::ObserverShadow,
            ExtinctionReason::InsufficientIllumination => Self::InsufficientIllumination,
            ExtinctionReason::SideExit => Self::SideExit,
            ExtinctionReason::NoIntersection => Self::NoIntersection,
            ExtinctionReason::BounceBudget => Self::BounceBudget,
            ExtinctionReason::EntryBlocked => Self::EntryBlocked,
            ExtinctionReason::Invalid => Self::Invalid,
            ExtinctionReason::RussianRoulette => Self::RussianRoulette,
            ExtinctionReason::ScatterAbsorbed => Self::ScatterAbsorbed,
        }
    }
}

impl From<ExtinctionReasonData> for ExtinctionReason {
    fn from(reason: ExtinctionReasonData) -> Self {
        match reason {
            ExtinctionReasonData::None => Self::None,
            ExtinctionReasonData::ObserverShadow => Self::ObserverShadow,
            ExtinctionReasonData::InsufficientIllumination => Self::InsufficientIllumination,
            ExtinctionReasonData::SideExit => Self::SideExit,
            ExtinctionReasonData::NoIntersection => Self::NoIntersection,
            ExtinctionReasonData::BounceBudget => Self::BounceBudget,
            ExtinctionReasonData::EntryBlocked => Self::EntryBlocked,
            ExtinctionReasonData::Invalid => Self::Invalid,
            ExtinctionReasonData::RussianRoulette => Self::RussianRoulette,
            ExtinctionReasonData::ScatterAbsorbed => Self::ScatterAbsorbed,
        }
    }
}

/// [`RayDetail`] on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RayDetailData {
    /// The entry facet; `None` when the centre ray hit none.
    pub entry_facet: Option<u32>,
    /// The exit facet; `None` when the centre ray made no exit.
    pub exit_facet: Option<u32>,
    /// The reflections the centre ray made.
    pub bounces: u32,
    /// Why the centre ray ended.
    pub reason: ExtinctionReasonData,
}

impl From<&RayDetail> for RayDetailData {
    fn from(detail: &RayDetail) -> Self {
        Self {
            entry_facet: detail.entry_facet.map(facet_to_wire),
            exit_facet: detail.exit_facet.map(facet_to_wire),
            bounces: detail.bounces,
            reason: detail.reason.into(),
        }
    }
}

impl From<&RayDetailData> for RayDetail {
    fn from(detail: &RayDetailData) -> Self {
        Self {
            entry_facet: detail.entry_facet.map(facet_from_wire),
            exit_facet: detail.exit_facet.map(facet_from_wire),
            bounces: detail.bounces,
            reason: detail.reason.into(),
        }
    }
}

fn facet_to_wire(id: usize) -> u32 {
    u32::try_from(id).unwrap_or(u32::MAX)
}

fn facet_from_wire(id: u32) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}

/// [`OpticalPixel`] on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct OpticalPixelData {
    /// Hit samples of this pixel.
    pub hits: u32,
    /// Windowing, extinction, brilliance and unclassified counts.
    pub classes: [u32; 4],
    /// Sum of the weighted angular separations of qualifying Fire traces.
    pub fire_sum_deg: f32,
    /// Qualifying Fire pairs.
    pub fire_qualified: u32,
    /// Rejected Fire pairs.
    pub fire_rejected: u32,
    /// The centre ray's attribution.
    pub centre: RayDetailData,
    /// Whether subpixel samples met different surfaces.
    pub mixed_facets: bool,
    /// The largest minus the smallest lightness, 0 to 1, of the centre ray over the cameras
    /// of [`Self::scint_poses`].
    pub scint_swing: f32,
    /// The cameras the swing was read under: 5, or 0 when it was not computed.
    pub scint_poses: u8,
    /// The light the eye gets through the stone, summed over the hit samples.
    pub energy_brilliance: f32,
    /// The light reflected off the outside of the stone, summed over the hit samples.
    pub energy_glare: f32,
}
checked_wire!(OpticalPixelData);

impl OpticalPixelData {
    /// Finite sums, the classes of the hits, and a swing from no camera or from five.
    fn check(&self) -> Result<(), &'static str> {
        let classified: u64 = self.classes.iter().map(|&count| u64::from(count)).sum();
        if classified != u64::from(self.hits) {
            return Err("the classes of a pixel do not add up to its hits");
        }
        if [self.fire_sum_deg, self.energy_brilliance, self.energy_glare]
            .iter()
            .any(|&sum| !(sum.is_finite() && sum >= 0.0))
        {
            return Err("a sum of a pixel is not a finite amount");
        }
        if self.scint_poses != 0 && self.scint_poses != SWING_POSES {
            return Err("a swing is read from five cameras or from none");
        }
        if !(0.0..=1.0).contains(&self.scint_swing) {
            return Err("a swing lies between 0 and 1");
        }
        Ok(())
    }
}

impl From<&OpticalPixel> for OpticalPixelData {
    fn from(pixel: &OpticalPixel) -> Self {
        let OpticalPixel {
            hits,
            classes,
            fire_sum_deg,
            fire_qualified,
            fire_rejected,
            centre,
            mixed_facets,
            scint_swing,
            scint_poses,
            energy_brilliance,
            energy_glare,
        } = pixel;
        Self {
            hits: *hits,
            classes: *classes,
            fire_sum_deg: *fire_sum_deg,
            fire_qualified: *fire_qualified,
            fire_rejected: *fire_rejected,
            centre: centre.into(),
            mixed_facets: *mixed_facets,
            scint_swing: *scint_swing,
            scint_poses: *scint_poses,
            energy_brilliance: *energy_brilliance,
            energy_glare: *energy_glare,
        }
    }
}

impl From<&OpticalPixelData> for OpticalPixel {
    fn from(pixel: &OpticalPixelData) -> Self {
        Self {
            hits: pixel.hits,
            classes: pixel.classes,
            fire_sum_deg: pixel.fire_sum_deg,
            fire_qualified: pixel.fire_qualified,
            fire_rejected: pixel.fire_rejected,
            centre: (&pixel.centre).into(),
            mixed_facets: pixel.mixed_facets,
            scint_swing: pixel.scint_swing,
            scint_poses: pixel.scint_poses,
            energy_brilliance: pixel.energy_brilliance,
            energy_glare: pixel.energy_glare,
        }
    }
}

/// [`OpticalImage`] on the wire.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct OpticalImageData {
    /// Map width in pixels.
    pub width: u32,
    /// Map height in pixels.
    pub height: u32,
    /// Samples per pixel of the pass.
    pub samples: u32,
    /// Whether the Fire companions were traced.
    pub fire_computed: bool,
    /// Whether the scintillation layer was requested and the pixels hold what was computed.
    pub scint_computed: bool,
    /// Whether the energy sums of the pixels hold what was computed.
    pub energy_computed: bool,
    /// The map's place in the projection frame.
    pub origin: [u32; 2],
    /// One pixel per map pixel, row-major.
    pub pixels: Vec<OpticalPixelData>,
    /// The image total.
    pub total: OpticalPixelData,
}
checked_wire!(OpticalImageData);

impl OpticalImageData {
    /// One pixel per map pixel, and no swing in an image that computed none.
    fn check(&self) -> Result<(), &'static str> {
        let count = u64::from(self.width) * u64::from(self.height);
        if u64::try_from(self.pixels.len()).ok() != Some(count) {
            return Err("the pixels do not fill the map");
        }
        if !self.scint_computed && self.pixels.iter().any(|pixel| pixel.scint_poses != 0) {
            return Err("a swing in an image without scintillation");
        }
        Ok(())
    }
}

impl From<&OpticalImage> for OpticalImageData {
    fn from(image: &OpticalImage) -> Self {
        Self {
            width: image.width,
            height: image.height,
            samples: image.samples,
            fire_computed: image.fire_computed,
            scint_computed: image.scint_computed,
            energy_computed: image.energy_computed,
            origin: image.origin,
            pixels: image.pixels.iter().map(OpticalPixelData::from).collect(),
            total: OpticalPixelData::from(&image.total),
        }
    }
}

impl From<OpticalImageData> for OpticalImage {
    fn from(image: OpticalImageData) -> Self {
        Self {
            width: image.width,
            height: image.height,
            samples: image.samples,
            fire_computed: image.fire_computed,
            scint_computed: image.scint_computed,
            energy_computed: image.energy_computed,
            origin: image.origin,
            pixels: image.pixels.iter().map(OpticalPixel::from).collect(),
            total: OpticalPixel::from(&image.total),
        }
    }
}

impl From<&OpticalImageData> for OpticalImage {
    fn from(image: &OpticalImageData) -> Self {
        Self {
            width: image.width,
            height: image.height,
            samples: image.samples,
            fire_computed: image.fire_computed,
            scint_computed: image.scint_computed,
            energy_computed: image.energy_computed,
            origin: image.origin,
            pixels: image.pixels.iter().map(OpticalPixel::from).collect(),
            total: OpticalPixel::from(&image.total),
        }
    }
}
