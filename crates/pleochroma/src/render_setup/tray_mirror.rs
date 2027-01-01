//! Resolves the Tray Reflection of a render: the glossy plane under the stone.
//!
//! The mirror sits on the Stone Shadow's plane (at the culet, see [`tray_plane_y`]) and has the
//! Stone Shadow's scope ([`tray_scope`]): an analytic light with a lit backdrop, under a preset
//! that [`LightingPreset::tray_options_apply`] accepts. The plane is fixed to the stone, so a
//! light that stays with the viewer has no place for it. Unlike the shadow there is nothing to
//! precompute, so resolving is cheap, needs no cancellation or progress, and is available on
//! every build.

use crate::{
    geometry::tool::StoneGeometry,
    optics::raytracer::{
        EnvironmentSource, LightingPreset,
        environment::{TrayMirror, tray_plane_y},
    },
};

/// Why a requested tray reflection is not available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMirrorOff {
    /// The scene is outside the tray's scope (see [`tray_scope`]).
    NeedsStudioBackdrop,
    /// The geometry does not bound a usable stone.
    DegenerateStone,
}

impl TrayMirrorOff {
    /// Sentence shown when the requested reflection is unavailable.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NeedsStudioBackdrop => "Tray reflection needs a studio light with a backdrop.",
            Self::DegenerateStone => "Tray reflection needs a closed, nondegenerate stone.",
        }
    }
}

/// Why a scene is outside the tray's scope (shared by the Stone Shadow and the Tray Reflection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayScopeOff {
    /// An HDR panorama.
    Hdr,
    /// A preset that [`LightingPreset::stays_with_viewer`]: the light follows the camera, and
    /// the plane of the shadow and the reflection is fixed to the stone.
    StaysWithViewer,
    /// A UV lamp.
    UvLamp,
    /// A studio light without a lit backdrop (As Lit).
    NoBackdrop,
}

/// Checks that the scene is in the tray's scope, in the order the scope is judged.
///
/// The scope is an analytic light with a lit backdrop, under a preset that
/// [`LightingPreset::tray_options_apply`] accepts. The plane of the shadow and the reflection
/// is fixed to the stone, so it has no place under a light that turns with the camera.
///
/// # Errors
/// Returns the first restriction the scene hits: not a studio light, a preset
/// [`LightingPreset::tray_options_apply`] refuses (a UV lamp, or a light that stays with the
/// viewer), or a backdrop that is NaN or not above 0.
pub fn tray_scope(environment: EnvironmentSource<'_>) -> Result<(), TrayScopeOff> {
    let light = match environment {
        EnvironmentSource::Studio {
            preset, backdrop, ..
        } => TrayLight {
            hdr: false,
            preset,
            backdrop,
        },
        // The panorama is judged first, so the preset and the backdrop are never read.
        EnvironmentSource::HdrMap { .. } => TrayLight {
            hdr: true,
            preset: LightingPreset::default(),
            backdrop: 0.0,
        },
    };
    light.scope()
}

/// The lighting facts that decide whether a scene has a lit tray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrayLight {
    /// An HDR panorama lights the scene.
    pub hdr: bool,
    /// The lighting preset.
    pub preset: LightingPreset,
    /// The resolved backdrop radiance.
    pub backdrop: f32,
}

impl TrayLight {
    /// [`tray_scope`] for a caller that holds the parts of a scene, not its lighting.
    ///
    /// # Errors
    /// Returns the first restriction the scene hits: not a studio light, a preset
    /// [`LightingPreset::tray_options_apply`] refuses (a UV lamp, or a light that stays with
    /// the viewer), or a backdrop that is NaN or not above 0.
    pub const fn scope(self) -> Result<(), TrayScopeOff> {
        if self.hdr {
            return Err(TrayScopeOff::Hdr);
        }
        if !self.preset.tray_options_apply() {
            return Err(if self.preset.is_uv_lamp() {
                TrayScopeOff::UvLamp
            } else {
                TrayScopeOff::StaysWithViewer
            });
        }
        if self.backdrop.is_nan() || self.backdrop <= 0.0 {
            return Err(TrayScopeOff::NoBackdrop);
        }
        Ok(())
    }

    /// Whether the scene has a lit tray.
    #[must_use]
    pub const fn is_lit(self) -> bool {
        self.scope().is_ok()
    }
}

/// The mirror for this stone at head-on reflectance `reflection`.
///
/// `Ok(None)` when `reflection` is 0 (or not above 0, NaN included): the reflection is off and
/// nothing about `environment` or `geom` is checked.
///
/// A value above 1 clamps to 1 (a perfect mirror). Callers attach the result with
/// [`EnvironmentSource::with_tray_mirror`]. The plane is the Stone Shadow's, so a render with
/// both has one tray.
///
/// # Errors
/// Returns the lighting restriction (a scene outside [`tray_scope`]) or the geometry
/// restriction.
pub fn tray_mirror_for(
    reflection: f32,
    environment: EnvironmentSource<'_>,
    geom: StoneGeometry<'_>,
) -> Result<Option<TrayMirror>, TrayMirrorOff> {
    if reflection.is_nan() || reflection <= 0.0 {
        return Ok(None);
    }
    tray_scope(environment).map_err(|_| TrayMirrorOff::NeedsStudioBackdrop)?;
    let plane_y = tray_plane_y(geom).ok_or(TrayMirrorOff::DegenerateStone)?;
    TrayMirror::new(plane_y, reflection)
        .map(Some)
        .ok_or(TrayMirrorOff::DegenerateStone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::cuts::StandardGemCuts, renderer::env_map::EnvironmentMap};

    fn studio(preset: LightingPreset, backdrop: f32) -> EnvironmentSource<'static> {
        preset.studio(1.0, 0.3, 0.9).with_backdrop(backdrop)
    }

    /// The form with the parts and the form with the environment are one rule.
    #[test]
    fn the_parts_and_the_environment_give_one_answer() {
        for preset in LightingPreset::ALL {
            for backdrop in [f32::NAN, -0.1, 0.0, 0.23] {
                let light = TrayLight {
                    hdr: false,
                    preset,
                    backdrop,
                };
                assert_eq!(
                    light.scope(),
                    tray_scope(studio(preset, backdrop)),
                    "{preset:?} {backdrop}"
                );
                assert_eq!(light.is_lit(), light.scope().is_ok());
                let panorama = TrayLight { hdr: true, ..light };
                assert_eq!(panorama.scope(), Err(TrayScopeOff::Hdr));
            }
        }
        for (preset, backdrop, expected) in [
            (LightingPreset::LightTent, 0.23, Ok(())),
            (
                LightingPreset::Aset,
                0.23,
                Err(TrayScopeOff::StaysWithViewer),
            ),
            (LightingPreset::UvLamp365, 0.23, Err(TrayScopeOff::UvLamp)),
            (
                LightingPreset::LightTent,
                0.0,
                Err(TrayScopeOff::NoBackdrop),
            ),
        ] {
            let light = TrayLight {
                hdr: false,
                preset,
                backdrop,
            };
            assert_eq!(light.scope(), expected, "{preset:?} {backdrop}");
        }
    }

    #[test]
    fn zero_is_off_whatever_the_scene() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let geom = StoneGeometry::planes_only(&planes);
        let map = EnvironmentMap::from_rgb(4, 2, vec![[0.5; 3]; 8]).expect("valid map");
        for reflection in [0.0, -0.5, f32::NAN] {
            assert_eq!(
                tray_mirror_for(reflection, studio(LightingPreset::LightTent, 0.23), geom),
                Ok(None)
            );
            // Not even the scope is checked while the reflection is off.
            assert_eq!(
                tray_mirror_for(reflection, EnvironmentSource::hdr(&map), geom),
                Ok(None)
            );
            assert_eq!(
                tray_mirror_for(reflection, studio(LightingPreset::Aset, 0.0), geom),
                Ok(None)
            );
        }
    }

    /// A NaN or non-positive backdrop is "no backdrop" for the scope, never a lit one.
    #[test]
    fn a_nan_or_unlit_backdrop_is_out_of_scope() {
        for backdrop in [f32::NAN, 0.0, -0.1] {
            assert_eq!(
                tray_scope(studio(LightingPreset::LightTent, backdrop)),
                Err(TrayScopeOff::NoBackdrop),
                "{backdrop}"
            );
        }
        assert_eq!(tray_scope(studio(LightingPreset::LightTent, 0.23)), Ok(()));
    }

    /// A light that stays with the viewer has no tray, with a lit backdrop too. Fails if
    /// the scope still names only the contrast view.
    #[test]
    fn the_grading_tray_is_outside_the_tray_scope() {
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
            assert_eq!(
                tray_scope(studio(preset, 0.23)),
                Err(TrayScopeOff::StaysWithViewer),
                "{preset:?}"
            );
        }
        assert_eq!(
            tray_scope(studio(LightingPreset::UvLamp365, 0.23)),
            Err(TrayScopeOff::UvLamp)
        );
        assert_eq!(tray_scope(studio(LightingPreset::LightTent, 0.23)), Ok(()));
        let planes = StandardGemCuts::standard_round_brilliant();
        assert_eq!(
            tray_mirror_for(
                0.04,
                studio(LightingPreset::IsoHemisphere, 0.23),
                StoneGeometry::planes_only(&planes)
            ),
            Err(TrayMirrorOff::NeedsStudioBackdrop)
        );
    }

    #[test]
    fn scope_checks_match_the_stone_shadow() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let geom = StoneGeometry::planes_only(&planes);
        let map = EnvironmentMap::from_rgb(4, 2, vec![[0.5; 3]; 8]).expect("valid map");
        let off = Err(TrayMirrorOff::NeedsStudioBackdrop);
        assert_eq!(
            tray_mirror_for(0.04, EnvironmentSource::hdr(&map), geom),
            off
        );
        assert_eq!(
            tray_mirror_for(0.04, studio(LightingPreset::Aset, 0.23), geom),
            off
        );
        assert_eq!(
            tray_mirror_for(0.04, studio(LightingPreset::UvLamp365, 0.23), geom),
            off
        );
        assert_eq!(
            tray_mirror_for(0.04, studio(LightingPreset::UvLamp395, 0.23), geom),
            off
        );
        assert_eq!(
            tray_mirror_for(0.04, studio(LightingPreset::LightTent, 0.0), geom),
            off
        );
    }

    #[test]
    fn a_degenerate_stone_is_declined() {
        assert_eq!(
            tray_mirror_for(
                0.04,
                studio(LightingPreset::LightTent, 0.23),
                StoneGeometry::planes_only(&[])
            ),
            Err(TrayMirrorOff::DegenerateStone)
        );
    }

    #[test]
    fn a_lit_scene_gets_the_shadow_plane_and_the_clamped_reflectance() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let geom = StoneGeometry::planes_only(&planes);
        let plane = tray_plane_y(geom).expect("valid stone");
        for preset in [LightingPreset::LightTent, LightingPreset::DaylightSun] {
            let mirror = tray_mirror_for(0.04, studio(preset, 0.23), geom)
                .expect("studio with backdrop")
                .expect("reflection above zero");
            assert_eq!(mirror.plane_y().to_bits(), plane.to_bits());
            assert_eq!(mirror.reflectance().to_bits(), 0.04_f32.to_bits());
        }
        let full = tray_mirror_for(7.0, studio(LightingPreset::LightTent, 0.23), geom)
            .expect("ok")
            .expect("on");
        assert_eq!(full.reflectance().to_bits(), 1.0_f32.to_bits());
    }

    #[test]
    fn the_messages_are_exact() {
        assert_eq!(
            TrayMirrorOff::NeedsStudioBackdrop.message(),
            "Tray reflection needs a studio light with a backdrop."
        );
        assert_eq!(
            TrayMirrorOff::DegenerateStone.message(),
            "Tray reflection needs a closed, nondegenerate stone."
        );
    }
}
