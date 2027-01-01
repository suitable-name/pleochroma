//! The render-time `Backdrop` mapping: the surface the stone lies on, as an albedo, a
//! resolved tray radiance and a settings-dialog pill index.
//!
//! The backdrop is a physical tray: a matte grey surface of albedo `rho` under the stone,
//! extending to the horizon and lit by the lighting rig, seen by every ray that leaves the
//! stone and by the camera alike (see `optics::raytracer::environment::tray`). Under a lighting
//! that stays with the viewer the horizon is that of the sky axis, so the tray stays behind the
//! stone.
//! [`Backdrop::resolve`] turns a choice into the radiance the scene carries.
//!
//! The enum carries the `serde` derives (this crate always depends on `serde`), so a settings
//! file can store it directly: the variant names are the stored names. The desktop's
//! `settings::model::Backdrop` and the mobile core's settings type both re-export this one
//! enum; there is no mirror.
use crate::optics::raytracer::{
    LightingPreset,
    environment::{TRAY_ALBEDO_BLACK, TRAY_ALBEDO_GREY, TRAY_ALBEDO_WHITE, tray_radiance},
};
use serde::{Deserialize, Serialize};

/// Default light yaw in degrees, the pose [`Backdrop::level`] resolves at.
const SHIM_LIGHT_YAW_DEG: f32 = 48.0;
/// Default light pitch in degrees.
const SHIM_LIGHT_PITCH_DEG: f32 = 72.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Backdrop {
    /// The lighting preset's own ground, as lit (nothing below the horizon of the sky axis
    /// for the grading dome: the ISO convention).
    AsLit,
    /// A photographic 18 % grey card.
    Grey,
    /// White paper (90 % reflectance), the default.
    #[default]
    White,
    /// Black velvet (2 % reflectance).
    Black,
}

impl Backdrop {
    /// The tray's albedo; `0.0` for [`Self::AsLit`] (the preset's own ground).
    #[must_use]
    pub const fn albedo(self) -> f32 {
        match self {
            Self::AsLit => 0.0,
            Self::Grey => TRAY_ALBEDO_GREY,
            Self::White => TRAY_ALBEDO_WHITE,
            Self::Black => TRAY_ALBEDO_BLACK,
        }
    }

    /// The tray radiance (at exposure 1) handed to `EnvironmentSource::with_backdrop`:
    /// `albedo * E_rig / pi` of `preset` at the light pose (radians), `0.0` for As Lit.
    #[must_use]
    pub fn resolve(self, preset: LightingPreset, light_yaw: f32, light_pitch: f32) -> f32 {
        tray_radiance(self.albedo(), preset, light_yaw, light_pitch)
    }

    /// Tray radiance at the default preset and light pose ([`Self::resolve`] with
    /// those fixed). Code that renders a scene should call `resolve` with that
    /// scene's own preset and pose.
    #[must_use]
    pub fn level(self) -> f32 {
        self.resolve(
            LightingPreset::default(),
            SHIM_LIGHT_YAW_DEG.to_radians(),
            SHIM_LIGHT_PITCH_DEG.to_radians(),
        )
    }

    /// Index into the settings dialog's pill row (`SettingsModel.backdrop_index`). Black is
    /// appended as 3 so persisted indices stay valid.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::AsLit => 0,
            Self::Grey => 1,
            Self::White => 2,
            Self::Black => 3,
        }
    }

    /// Inverse of [`Self::index`]; anything else is the default ([`Self::White`]).
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            0 => Self::AsLit,
            1 => Self::Grey,
            3 => Self::Black,
            _ => Self::White,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Stored {
        backdrop: Backdrop,
    }

    /// The module text says the enum stores itself through its own `serde` derives, under
    /// the variant names, and that the pill index stays as persisted.
    #[test]
    fn the_backdrop_stores_itself_under_its_variant_names() {
        for (backdrop, name, index) in [
            (Backdrop::AsLit, "AsLit", 0),
            (Backdrop::Grey, "Grey", 1),
            (Backdrop::White, "White", 2),
            (Backdrop::Black, "Black", 3),
        ] {
            let text = toml::to_string(&Stored { backdrop }).expect("a unit variant serializes");
            assert_eq!(text.trim(), format!("backdrop = \"{name}\""));
            let back: Stored = toml::from_str(&text).expect("the stored name reads back");
            assert_eq!(back.backdrop, backdrop);
            assert_eq!(backdrop.index(), index);
            assert_eq!(Backdrop::from_index(index), backdrop);
        }
    }
}
