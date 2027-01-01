//! Labels one spectral sample by what its hero path did, under the sky and head of its lighting.
//!
//! The spectral renderer's [`PathEvents`] record says where a path met the stone and where it
//! went; this module turns that into the words the analytical map uses (windowed, returned,
//! extinct with a reason) so the overlay can show either source in one palette.
//!
//! A path that left the stone is judged by its final escape alone: the surface it left last,
//! that surface's outward normal and the direction it went. The rules are those of a cell that
//! holds this one direction as a leaf through the stone with the whole of its light, so a path
//! and a cell made of it never disagree. A cell of several leaves has one class for all of them,
//! which no single path has to share.

use glam::Vec3;

use super::{
    image_types::ExtinctionReason,
    ledger::{Head, Sky, metric_sky},
    model::{DARK_LUMINANCE_FACTOR, DOWN_FACING_Y},
};
use crate::{
    cast::f64_to_f32,
    optics::raytracer::{EnvironmentSource, ExitEvent, PathEvents, PathTermination, StoneStay},
};

/// Version of the spectral attribution labelling; an attribution map stores it with its labels.
pub const SPECTRAL_ATTRIBUTION_VERSION: u32 = 2;

/// What one spectral sample did, as a class of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpectralClass {
    /// The ray was reflected off the outside of the stone and never entered it.
    SurfaceGlare,
    /// The path left for good through a facet that faces down.
    Windowed,
    /// The path left for good toward light the observer's head does not take.
    Returned,
    /// Everything else, with the reason.
    Extinct(ExtinctionReason),
}

/// The sky, head and dome axis of one environment.
///
/// Building it may probe the environment; share one instance across a frame's samples.
#[derive(Clone)]
pub struct AttributionLighting {
    /// `None` when the environment gives white paper no light.
    scored: Option<(Sky, Head)>,
    /// What a dome that stays with the viewer is built about.
    axis: Vec3,
}

impl AttributionLighting {
    /// The lighting of `environment`: [`metric_sky`] and its sky axis.
    #[must_use]
    pub fn new(environment: EnvironmentSource<'_>) -> Self {
        Self {
            scored: metric_sky(&environment),
            axis: environment.sky_axis(),
        }
    }

    /// The class of a path whose final escape is `exit`, seen from the unit direction
    /// `observer`.
    fn escaped(&self, exit: &ExitEvent, observer: Vec3) -> SpectralClass {
        if exit.normal.y < DOWN_FACING_Y {
            return SpectralClass::Windowed;
        }
        let unlit = SpectralClass::Extinct(ExtinctionReason::InsufficientIllumination);
        let Some((sky, head)) = &self.scored else {
            return unlit;
        };
        let light = sky.light_toward(exit.dir, false, self.axis, observer, *head);
        let (open, seen) = (light.open.clamp(0.0, 1.0), light.seen.clamp(0.0, 1.0));
        if seen >= DARK_LUMINANCE_FACTOR {
            return SpectralClass::Returned;
        }
        // The two shares as a cell of this one leaf rounds them.
        let blocked = f64_to_f32(f64::from(open) - f64::from(seen));
        let dark = f64_to_f32(1.0 - f64::from(open));
        if blocked >= dark {
            SpectralClass::Extinct(ExtinctionReason::ObserverShadow)
        } else {
            unlit
        }
    }
}

/// The reason a path that did not end outside the stone stopped.
const fn unexited_reason(termination: Option<PathTermination>) -> ExtinctionReason {
    match termination {
        Some(PathTermination::RussianRoulette) => ExtinctionReason::RussianRoulette,
        Some(PathTermination::ScatterAbsorbed) => ExtinctionReason::ScatterAbsorbed,
        Some(PathTermination::HitCap) => ExtinctionReason::BounceBudget,
        // `NoExit`: inside the stone every ray meets a facet, so a ray that finds none is the
        // analytical map's "no intersection". `Escaped` without an exit event: the camera ray,
        // or a ray from a cavity, left for the environment.
        Some(PathTermination::NoExit | PathTermination::Escaped) => {
            ExtinctionReason::NoIntersection
        }
        None => ExtinctionReason::Invalid,
    }
}

/// The class of the path `events` describes.
///
/// The path is seen by an observer in unit direction `observer` from the stone (the reverse
/// of the camera ray); `None` when the camera ray never met the stone (background or
/// backdrop).
#[must_use]
pub fn classify_path(
    events: &PathEvents,
    observer: Vec3,
    lighting: &AttributionLighting,
) -> Option<SpectralClass> {
    events.first_facet?;
    // A failed boundary field solve dropped a channel's energy; such a path is not a
    // measurement, so it is never labelled by what its remaining channels did (not even glare).
    if events.field_solve_failures > 0 {
        return Some(SpectralClass::Extinct(ExtinctionReason::Invalid));
    }
    if events.stay == StoneStay::Never {
        return Some(SpectralClass::SurfaceGlare);
    }
    Some(events.final_exit.as_ref().map_or_else(
        || SpectralClass::Extinct(unexited_reason(events.termination)),
        |exit| lighting.escaped(exit, observer),
    ))
}

#[cfg(test)]
mod tests;
