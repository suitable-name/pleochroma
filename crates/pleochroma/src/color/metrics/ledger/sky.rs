//! The skies and the head shadow of the optical figures.
//!
//! A [`Sky`] gives a leaf its relative light `L` (1 is the white of the model) and a [`Head`]
//! the visibility `V` of its direction past the viewer's head. A figure reads two numbers of
//! a leaf, `L` and `L V`, and [`Sky::light_toward`] is the one place that computes them. The
//! edges are the renderer's own: its horizon blend and its head shadow.
//!
//! The back is closed in every sky: light that leaves through a down-facing facet reads
//! nothing, whatever its direction. The picture lights such a ray by its direction.

use super::{Leaf, RigSky, rig_sky::picture_has_head};
use crate::{
    color::metrics::{Anchor, STANDARD_ANCHOR},
    optics::raytracer::{
        DEFAULT_HEAD_SHADOW_DEG, EnvironmentSource,
        environment::{
            MAX_HEAD_SHADOW_DEG, MIN_HEAD_SHADOW_DEG,
            rig::{horizon_blend_cos, observer_visibility},
        },
        head_shadow_cosines,
    },
};
use glam::Vec3;

/// How the light of a dome depends on the cosine `c` of a direction to the zenith.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// The same light over the whole upper half, with the renderer's horizon blend.
    Uniform,
    /// `max(c, 0)`.
    Cosine,
    /// `2 c sqrt(1 - c^2)`: brightest at 45 degrees, dark at the horizon and the zenith.
    MidHeight,
}

/// A sky that is a dome about one zenith, with a closed back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dome {
    law: Law,
    anchor: Anchor,
    /// Test skies only: the back is not closed.
    #[cfg(test)]
    open_back: bool,
}

impl Dome {
    /// The dome of `law` about the zenith of `anchor`, with the back closed.
    const fn closed(law: Law, anchor: Anchor) -> Self {
        Self {
            law,
            anchor,
            #[cfg(test)]
            open_back: false,
        }
    }

    /// The same dome without the closed back, for the comparison with the picture, which
    /// lights a ray by its direction alone. No figure uses it.
    #[cfg(test)]
    #[must_use]
    pub const fn open_back(law: Law, anchor: Anchor) -> Self {
        Self {
            law,
            anchor,
            open_back: true,
        }
    }

    /// The light of the dome along the unit direction `dir`, with the head removed.
    ///
    /// `down_facing` says that the light left through a facet of the back: it reads 0. `axis`
    /// is the zenith of a dome anchored to the viewer; a dome anchored to the stone has its
    /// zenith over the table and does not read it.
    #[must_use]
    pub fn radiance_toward(self, dir: Vec3, down_facing: bool, axis: Vec3) -> f32 {
        #[cfg(test)]
        let closed = down_facing && !self.open_back;
        #[cfg(not(test))]
        let closed = down_facing;
        if closed {
            return 0.0;
        }
        let zenith = match self.anchor {
            Anchor::Stone => Vec3::Y,
            Anchor::Viewer => axis,
        };
        let c = dir.dot(zenith);
        match self.law {
            Law::Uniform => horizon_blend_cos(c),
            Law::Cosine => c.max(0.0),
            Law::MidHeight if c > 0.0 => 2.0 * c * ((1.0 - c) * (1.0 + c)).max(0.0).sqrt(),
            Law::MidHeight => 0.0,
        }
    }
}

/// The two numbers a figure reads of a leaf.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LeafLight {
    /// `L`: the light of the leaf's direction with the head removed.
    pub open: f32,
    /// `L V`: the light the eye gets.
    pub seen: f32,
}

/// The lighting a figure is read under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sky {
    /// A dome.
    Dome(Dome),
    /// A studio rig or an HDR map against white paper; its head is part of its light.
    Rig(RigSky),
}

impl Sky {
    const fn dome(law: Law, anchor: Anchor) -> Self {
        Self::Dome(Dome::closed(law, anchor))
    }

    /// The rated standard: an even dome about [`STANDARD_ANCHOR`].
    #[must_use]
    pub const fn standard() -> Self {
        Self::dome(Law::Uniform, STANDARD_ANCHOR)
    }

    /// The second tilt motion: an even dome that turns with the stone, as for a viewer who
    /// walks around it.
    #[must_use]
    pub const fn other_motion() -> Self {
        Self::dome(Law::Uniform, Anchor::Stone)
    }

    /// The comparison sky with the same light over the whole dome.
    #[must_use]
    pub const fn even_dome() -> Self {
        Self::dome(Law::Uniform, Anchor::Viewer)
    }

    /// The comparison sky whose light fades with the cosine toward the horizon.
    #[must_use]
    pub const fn fading_dome() -> Self {
        Self::dome(Law::Cosine, Anchor::Viewer)
    }

    /// The comparison sky that is brightest at 45 degrees.
    #[must_use]
    pub const fn mid_dome() -> Self {
        Self::dome(Law::MidHeight, Anchor::Viewer)
    }

    /// The light of the unit direction `dir`, the one place `open` and `seen` are computed.
    ///
    /// `down_facing` says that the light left through a facet of the back. `axis` is what a
    /// dome anchored to the viewer is built around, and `eye` is where the head is. Both are
    /// unit vectors from the stone. A rig reads neither `axis` nor `head`: its light is fixed
    /// to the stone and its head is the picture's.
    #[must_use]
    pub fn light_toward(
        &self,
        dir: Vec3,
        down_facing: bool,
        axis: Vec3,
        eye: Vec3,
        head: Head,
    ) -> LeafLight {
        match self {
            Self::Dome(dome) => {
                let open = dome.radiance_toward(dir, down_facing, axis);
                LeafLight {
                    open,
                    seen: open * head.visibility(dir, eye),
                }
            }
            Self::Rig(rig) => rig.light_toward(dir, down_facing, eye),
        }
    }

    /// The light of `leaf`: [`Self::light_toward`] of its direction and facet flag.
    #[must_use]
    pub fn light(&self, leaf: &Leaf, axis: Vec3, eye: Vec3, head: Head) -> LeafLight {
        self.light_toward(leaf.dir, leaf.down_facing, axis, eye, head)
    }

    /// Whether the light budget is defined under this sky: under the even law, where `L` at
    /// most 1 reads "this direction is lit".
    #[must_use]
    pub const fn has_budget(&self) -> bool {
        matches!(
            self,
            Self::Dome(Dome {
                law: Law::Uniform,
                ..
            })
        )
    }
}

/// The shadow of the viewer's head: a cone about the eye direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    /// The outer and the inner cosine of a soft edge; both the edge of a hard one.
    cosines: [f32; 2],
    hard: bool,
}

impl Head {
    /// No head: every direction has the visibility 1.
    #[must_use]
    pub fn none() -> Self {
        Self::soft(0.0)
    }

    /// The picture's head of half-angle `deg`: its cosines ([`head_shadow_cosines`]) and its
    /// soft edge. 0 or less is no head.
    #[must_use]
    pub fn soft(deg: f32) -> Self {
        Self {
            cosines: head_shadow_cosines(deg),
            hard: false,
        }
    }

    /// A head with a hard edge at `deg`, for the comparison skies only.
    ///
    /// The angle is read as the soft head reads it: NaN is the default, 0 or less is no head,
    /// and any other size is clamped to the sizes the renderer accepts.
    #[must_use]
    pub fn hard(deg: f32) -> Self {
        let deg = if deg.is_nan() {
            DEFAULT_HEAD_SHADOW_DEG
        } else {
            deg
        };
        if deg <= 0.0 {
            return Self::none();
        }
        let edge = deg
            .clamp(MIN_HEAD_SHADOW_DEG, MAX_HEAD_SHADOW_DEG)
            .to_radians()
            .cos();
        Self {
            cosines: [edge, edge],
            hard: true,
        }
    }

    /// The share of the unit direction `dir` that passes the head at the unit direction `eye`.
    #[must_use]
    pub fn visibility(self, dir: Vec3, eye: Vec3) -> f32 {
        if !self.hard {
            return observer_visibility(dir, eye, self.cosines);
        }
        if dir.dot(eye) > self.cosines[0] {
            0.0
        } else {
            1.0
        }
    }
}

/// The sky and the head the figures of a viewed `environment` are scored under.
///
/// For the view card only; a rating uses [`Sky::standard`]. The two lightings that stay with
/// the viewer, the Grading tray and the Contrast view (`LightingPreset::stays_with_viewer`),
/// give the standard sky with the scene's head angle and the picture's edge. Every other
/// environment gives its own light against white paper ([`RigSky`]) and no head of the
/// figures'. `None` when that environment gives white paper no light, and a caller that gets
/// `None` reports no figures.
#[must_use]
pub fn metric_sky(environment: &EnvironmentSource<'_>) -> Option<(Sky, Head)> {
    if let EnvironmentSource::Studio {
        preset,
        head_shadow_deg,
        ..
    } = *environment
        && preset.stays_with_viewer()
    {
        return Some((Sky::standard(), Head::soft(head_shadow_deg)));
    }
    RigSky::new(environment).map(|rig| (Sky::Rig(rig), Head::none()))
}

/// The head-shadow angle in degrees that the figures of a viewed `environment` are scored with.
///
/// It is the scene's angle under the Grading tray and the Contrast view (whose figures have the
/// head of the standard sky, though the Contrast picture draws none) and under a lighting whose
/// picture has a head shadow. `None` where the figures have no head: a studio rig without one,
/// an HDR map, and a head that is switched off.
#[must_use]
pub fn figure_head_deg(environment: &EnvironmentSource<'_>) -> Option<f32> {
    if let EnvironmentSource::Studio {
        preset,
        head_shadow_deg,
        ..
    } = *environment
        && (preset.stays_with_viewer() || picture_has_head(preset))
    {
        return (head_shadow_deg > 0.0).then_some(head_shadow_deg);
    }
    None
}

#[cfg(test)]
mod tests;
