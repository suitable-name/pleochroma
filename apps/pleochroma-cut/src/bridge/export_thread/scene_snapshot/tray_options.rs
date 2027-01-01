//! [`TrayOptions`]: the Stone Shadow, the Tray Reflection and whether the stone can have them.

use pleochroma::{
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::raytracer::environment::tray_plane_y,
};

/// Whether a stone bounds a closed solid: the answer of one look, for every scene that shows
/// this stone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoneLook(bool);

impl StoneLook {
    /// Builds the solid of the stone of `planes` and `tools`.
    #[must_use]
    pub fn at(planes: &[GpuFacetPlane], tools: &[ToolPrimitive]) -> Self {
        Self(tray_plane_y(StoneGeometry { planes, tools }).is_some())
    }
}

/// What the tray under a stone shows, and whether that stone can have it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrayOptions {
    stone_shadow: bool,
    reflection: f32,
    stone_closed: bool,
}

impl TrayOptions {
    /// No shadow and no reflection.
    pub const NONE: Self = Self {
        stone_shadow: false,
        reflection: 0.0,
        stone_closed: true,
    };

    /// The two options for the stone of `planes` and `tools`. Looks at the stone only when one of
    /// them is asked for: the tray plane is the one both build on, so a stone without it has
    /// neither.
    #[must_use]
    pub fn of(
        stone_shadow: bool,
        reflection: f32,
        planes: &[GpuFacetPlane],
        tools: &[ToolPrimitive],
    ) -> Self {
        if Self::asks(stone_shadow, reflection) {
            Self::seen(stone_shadow, reflection, StoneLook::at(planes, tools))
        } else {
            Self {
                stone_shadow,
                reflection,
                stone_closed: true,
            }
        }
    }

    /// [`Self::of`] with a look that was made before.
    #[must_use]
    pub const fn seen(stone_shadow: bool, reflection: f32, look: StoneLook) -> Self {
        Self {
            stone_shadow,
            reflection,
            stone_closed: !Self::asks(stone_shadow, reflection) || look.0,
        }
    }

    /// Whether a scene with these options has to look at its stone.
    #[must_use]
    pub const fn asks(stone_shadow: bool, reflection: f32) -> bool {
        stone_shadow || reflection > 0.0
    }

    /// Whether the stone casts its spectral shadow onto the backdrop paper.
    #[must_use]
    pub const fn stone_shadow(self) -> bool {
        self.stone_shadow
    }

    /// Head-on reflectance of the glossy tray under the stone (`0.0` = off).
    #[must_use]
    pub const fn reflection(self) -> f32 {
        self.reflection
    }

    /// Whether the stone is a closed, nondegenerate solid; `true` also when nothing was asked
    /// for.
    #[must_use]
    pub const fn stone_closed(self) -> bool {
        self.stone_closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::cuts::StandardGemCuts;

    /// The closed answer follows the options and the stone.
    #[test]
    fn switching_a_tray_option_on_looks_at_the_stone_again() {
        let brilliant = StandardGemCuts::standard_round_brilliant();
        for (shadow, reflection, open, closed) in [
            (false, 0.0_f32, true, true),
            (true, 0.0, false, true),
            (false, 0.04, false, true),
            (false, f32::NAN, true, true),
        ] {
            let of = |planes: &[GpuFacetPlane]| TrayOptions::of(shadow, reflection, planes, &[]);
            assert_eq!(of(&[]).stone_closed(), open, "{shadow} {reflection}");
            assert_eq!(of(&brilliant).stone_closed(), closed, "{shadow} {reflection}");
        }
        assert_eq!(TrayOptions::of(false, 0.0, &[], &[]), TrayOptions::NONE);
        let both = TrayOptions::of(true, 0.04, &brilliant, &[]);
        assert!(both.stone_shadow());
        assert_eq!(both.reflection().to_bits(), 0.04_f32.to_bits());
    }

    /// A scene that takes a look made before has the tray it would have from its own look.
    #[test]
    fn a_scene_that_shares_a_look_has_the_tray_of_its_own_look() {
        let brilliant = StandardGemCuts::standard_round_brilliant();
        for (shadow, reflection) in [(false, 0.0_f32), (true, 0.0), (false, 0.04)] {
            for planes in [&[][..], &brilliant[..]] {
                let look = StoneLook::at(planes, &[]);
                assert_eq!(
                    TrayOptions::seen(shadow, reflection, look),
                    TrayOptions::of(shadow, reflection, planes, &[]),
                    "{shadow} {reflection}"
                );
            }
        }
    }
}
