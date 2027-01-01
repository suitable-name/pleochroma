//! [`StoneRenderEffects`]: the per-design stone effects of the live and exported render.
//!
//! Inclusion haze (`sigma_s`), crystal-axis orientation, frosted girdle and facet-edge
//! rounding belong to the stone, so they live on the [`Design`] (`Design::render_effects`).
//! They travel in the native file's optional `[render_effects]` table and change only
//! through the undoable `Edit::SetRenderEffects`.
//!
//! # Compatibility
//!
//! A design without the table (an old file, an imported `.asc`) has
//! [`StoneRenderEffects::default`]: every effect off, which is the plain render. `.asc` has
//! no field for these, so a re-imported `.asc` gets the defaults.
//!
//! [`Design`]: super::Design

use super::effects_spec::{EdgeAbrasionEffects, InclusionEffects, StructureEffects};

/// Largest inclusion `sigma_s` the file may hold.
pub const MAX_INCLUSION_SIGMA_S: f64 = 3.0;

/// Largest facet-edge rounding radius, in model units, the file may hold.
pub const MAX_EDGE_ROUNDING_RADIUS: f64 = 0.03;

/// `v` rounded to six decimals, the precision of [`StoneRenderEffects::from_render_values`].
fn round6(v: f32) -> f64 {
    (f64::from(v) * 1e6).round() / 1e6
}

/// A finite `tilt` folded into `0..=90` degrees, with the turn of the azimuth (`0.0` or
/// `180.0`) that keeps the axis on the same line: the fold of
/// [`crate::crystal_axis::CrystalAxis::from_angles`]. A tilt already inside the range is
/// returned as it is, with no turn.
fn fold_tilt(tilt: f64) -> (f64, f64) {
    if (0.0..=90.0).contains(&tilt) {
        return (tilt, 0.0);
    }
    let mut tilt = tilt.rem_euclid(360.0);
    let mut turned = false;
    if tilt > 180.0 {
        tilt = 360.0 - tilt;
        turned = !turned;
    }
    if tilt > 90.0 {
        tilt = 180.0 - tilt;
        turned = !turned;
    }
    (tilt, if turned { 180.0 } else { 0.0 })
}

/// The per-design stone render effects. `Default` is "everything off".
///
/// The last three fields (oriented inclusions, play-of-color and abraded edges) are each
/// off by default and written to the file only when set. The renderer takes their specs
/// from [`Self::inclusion_spec`], [`Self::structure_spec`] and [`Self::edge_abrasion`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StoneRenderEffects {
    /// Inclusion / subsurface scattering `sigma_s`, per model unit. `0.0` is off.
    pub inclusion_sigma_s: f64,
    /// Whether the crystal-axis orientation override is on ("as cut" when off).
    pub c_axis_override_enabled: bool,
    /// Tilt of the override axis from the table normal, `0.0..=90.0` degrees.
    pub c_axis_tilt_deg: f64,
    /// Azimuth of the override axis around the table normal, `0.0..=360.0` degrees.
    pub c_axis_azimuth_deg: f64,
    /// Turn of the Second Axis (the alpha direction of a biaxial stone) about the Crystal
    /// Axis, `0.0..=180.0` degrees. `None` is "not set": the material's own completion.
    /// Written to the file only when `Some`.
    pub c_axis_second_azimuth_deg: Option<f64>,
    /// Bruted (frosted) girdle finish instead of polished.
    pub girdle_frosted: bool,
    /// Facet-edge rounding radius in model units, `0.0..=0.03`. `0.0` is off.
    pub edge_rounding_radius: f64,
    /// The oriented-inclusion choice (`[render_effects.inclusions]`); `None` is off.
    pub inclusions: Option<InclusionEffects>,
    /// The play-of-color choice (`[render_effects.structure]`); `None` is off.
    pub structure: Option<StructureEffects>,
    /// The abraded edges (`edge_abrasion_*`); the default is off.
    pub edge_abrasion: EdgeAbrasionEffects,
}

impl StoneRenderEffects {
    /// The inclusion spec the renderer takes, `None` when no preset is chosen.
    #[must_use]
    pub fn inclusion_spec(&self) -> Option<pleochroma::optics::inclusions::spec::InclusionSpec> {
        self.inclusions.as_ref().map(InclusionEffects::to_spec)
    }

    /// The play-of-color spec the renderer takes, `None` when none is chosen.
    #[must_use]
    pub fn structure_spec(&self) -> Option<pleochroma::optics::inclusions::bragg::StructureSpec> {
        self.structure.as_ref().map(StructureEffects::to_spec)
    }

    /// The abraded-edge setting the renderer takes (inactive for the default).
    #[must_use]
    pub fn edge_abrasion(&self) -> pleochroma::optics::raytracer::surface::EdgeAbrasion {
        self.edge_abrasion.to_abrasion()
    }

    /// These effects with the render-physics parts (inclusions, play-of-color, abraded edges)
    /// taken from `other`.
    ///
    /// [`Self::from_render_values`] builds the seven app-level values only, so a caller that
    /// rebuilds the effects from its controls uses this to keep what the controls do not carry.
    #[must_use]
    pub const fn with_physics_of(mut self, other: &Self) -> Self {
        self.inclusions = other.inclusions;
        self.structure = other.structure;
        self.edge_abrasion = other.edge_abrasion;
        self
    }

    /// These effects after the stone's material became the one called `material`, or `None`
    /// when nothing changes.
    ///
    /// A material whose look is an effect ([`MaterialLook::of`]: precious opal's play-of-color,
    /// labradorite's schiller, moonstone's adularescence, white opal's milky body, labradorite's
    /// translucent one) gets it switched on with the catalogue defaults when the design has none
    /// of it yet. Anything already chosen stays as it is. Called only on the change of material
    /// itself, so an effect switched off afterwards stays off.
    ///
    /// [`MaterialLook::of`]: pleochroma::optics::materials::MaterialLook::of
    #[must_use]
    pub fn with_material_look(&self, material: &str) -> Option<Self> {
        let look = pleochroma::optics::materials::MaterialLook::of(material);
        let mut next = *self;
        if next.structure.is_none() {
            next.structure = look.structure.as_ref().map(StructureEffects::from_spec);
        }
        if next.inclusions.is_none() {
            next.inclusions = look.inclusion_preset.and_then(InclusionEffects::of_preset);
        }
        if next.inclusion_sigma_s == 0.0
            && let Some(sigma_s) = look.haze_sigma_s
        {
            next.inclusion_sigma_s = f64::from(sigma_s);
        }
        (next != *self).then_some(next)
    }

    /// These effects without the look of the material called `material`: each part
    /// [`Self::with_material_look`] switches on for it is switched off again, as long as it still
    /// has the catalogue default. A part that was changed since is the cutter's own and stays.
    ///
    /// Called when the stone leaves that material, so that the schiller of a labradorite or the
    /// milky body of a white opal does not stay on the sapphire picked next.
    #[must_use]
    pub fn without_material_look(&self, material: &str) -> Self {
        let look = pleochroma::optics::materials::MaterialLook::of(material);
        let mut next = *self;
        if next.structure.is_some()
            && next.structure == look.structure.as_ref().map(StructureEffects::from_spec)
        {
            next.structure = None;
        }
        if next.inclusions.is_some()
            && next.inclusions == look.inclusion_preset.and_then(InclusionEffects::of_preset)
        {
            next.inclusions = None;
        }
        // The haze is the catalogue value as `with_material_look` sets it, or, once it has
        // passed through `from_render_values`, which rounds to six decimals, that value rounded.
        if let Some(sigma_s) = look.haze_sigma_s
            && ((next.inclusion_sigma_s - f64::from(sigma_s)).abs() < 1e-9
                || (next.inclusion_sigma_s - round6(sigma_s)).abs() < 1e-9)
        {
            next.inclusion_sigma_s = 0.0;
        }
        next
    }

    /// Whether this is exactly the default (nothing to write to a file).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// These effects with every value inside its legal range; anything not a number
    /// becomes the default for that field.
    ///
    /// A tilt outside `0..=90` is folded onto the same axis line, as
    /// [`crate::crystal_axis::CrystalAxis::from_angles`] folds it (a tilt of 135 degrees
    /// is a tilt of 45 degrees with the azimuth turned half a revolution), not clamped to 90.
    /// The azimuth is wrapped onto `0..=360` the same way (a full turn is the same direction).
    /// The second azimuth is clamped to `0..=180`, not wrapped: that range is one half turn of
    /// the Second Axis, and a turn past it is a different direction for a tilted family, so
    /// no wrap names the same one.
    #[must_use]
    pub fn sanitised(self) -> Self {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (tilt, azimuth_turn) = fold_tilt(finite(self.c_axis_tilt_deg));
        let azimuth = finite(self.c_axis_azimuth_deg);
        Self {
            inclusion_sigma_s: finite(self.inclusion_sigma_s).clamp(0.0, MAX_INCLUSION_SIGMA_S),
            c_axis_override_enabled: self.c_axis_override_enabled,
            c_axis_tilt_deg: tilt,
            c_axis_azimuth_deg: if azimuth_turn == 0.0 {
                // A full turn names the same direction, so an azimuth outside `0..=360` is
                // wrapped onto it; one inside is kept as it is (`360.0` stays `360.0`).
                if (0.0..=360.0).contains(&azimuth) {
                    azimuth
                } else {
                    azimuth.rem_euclid(360.0)
                }
            } else {
                (azimuth + azimuth_turn).rem_euclid(360.0)
            },
            c_axis_second_azimuth_deg: self
                .c_axis_second_azimuth_deg
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.0, 180.0)),
            girdle_frosted: self.girdle_frosted,
            edge_rounding_radius: finite(self.edge_rounding_radius)
                .clamp(0.0, MAX_EDGE_ROUNDING_RADIUS),
            inclusions: self.inclusions.map(InclusionEffects::sanitised),
            structure: self.structure.map(StructureEffects::sanitised),
            edge_abrasion: self.edge_abrasion.sanitised(),
        }
    }

    /// Builds effects from the `f32` values the render context holds, rounded to six
    /// decimals so a value read back from a TOML file compares equal to the one written.
    ///
    /// The result carries none of the render-physics parts (inclusions, play-of-color,
    /// abraded edges); [`Self::with_physics_of`] adds them from the effects being replaced.
    #[must_use]
    pub fn from_render_values(values: RenderValues) -> Self {
        Self {
            inclusion_sigma_s: round6(values.inclusion_sigma_s),
            c_axis_override_enabled: values.c_axis_override_enabled,
            c_axis_tilt_deg: round6(values.c_axis_tilt_deg),
            c_axis_azimuth_deg: round6(values.c_axis_azimuth_deg),
            c_axis_second_azimuth_deg: values.c_axis_second_azimuth_deg.map(round6),
            girdle_frosted: values.girdle_frosted,
            edge_rounding_radius: round6(values.edge_rounding_radius),
            ..Self::default()
        }
        .sanitised()
    }
}

/// The app-level stone values as the render context holds them, in `f32`: the input of
/// [`StoneRenderEffects::from_render_values`]. The field names are those of
/// [`StoneRenderEffects`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderValues {
    /// Inclusion `sigma_s` per model unit; `0.0` is off.
    pub inclusion_sigma_s: f32,
    /// Whether the crystal-axis orientation override is on.
    pub c_axis_override_enabled: bool,
    /// Tilt of the override axis from the table normal, degrees.
    pub c_axis_tilt_deg: f32,
    /// Azimuth of the override axis around the table normal, degrees.
    pub c_axis_azimuth_deg: f32,
    /// Turn of the Second Axis about the Crystal Axis, degrees; `None` is "not set".
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// Whether the girdle is frosted.
    pub girdle_frosted: bool,
    /// Facet-edge rounding radius in model units; `0.0` is off.
    pub edge_rounding_radius: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_all_off_and_sanitising_limits_ranges() {
        assert!(StoneRenderEffects::default().is_default());
        let wild = StoneRenderEffects {
            inclusion_sigma_s: 99.0,
            c_axis_tilt_deg: f64::NAN,
            c_axis_azimuth_deg: 720.0,
            edge_rounding_radius: -1.0,
            ..StoneRenderEffects::default()
        }
        .sanitised();
        assert_eq!(wild.inclusion_sigma_s.to_bits(), 3.0f64.to_bits());
        assert_eq!(wild.c_axis_tilt_deg.to_bits(), 0.0f64.to_bits());
        // 720 degrees is two full turns: the same direction as 0.
        assert_eq!(wild.c_axis_azimuth_deg.to_bits(), 0.0f64.to_bits());
        assert_eq!(wild.edge_rounding_radius.to_bits(), 0.0f64.to_bits());
    }

    /// The c-axis azimuth is wrapped, not clamped (-10 is 350, 400 is 40).
    #[test]
    fn an_azimuth_outside_a_full_turn_is_wrapped_and_one_inside_is_kept() {
        let azimuth_of = |azimuth: f64| {
            StoneRenderEffects {
                c_axis_azimuth_deg: azimuth,
                ..StoneRenderEffects::default()
            }
            .sanitised()
            .c_axis_azimuth_deg
        };
        assert_eq!(azimuth_of(-10.0).to_bits(), 350.0f64.to_bits());
        assert_eq!(azimuth_of(400.0).to_bits(), 40.0f64.to_bits());
        assert_eq!(azimuth_of(360.0).to_bits(), 360.0f64.to_bits());
        assert_eq!(azimuth_of(0.0).to_bits(), 0.0f64.to_bits());
        assert_eq!(azimuth_of(123.5).to_bits(), 123.5f64.to_bits());
    }

    /// A tilt past a quarter turn is the same axis line, not a clamp to 90 degrees.
    #[test]
    fn a_tilt_past_a_quarter_turn_is_folded_onto_the_same_axis_line_not_clamped() {
        let with = |tilt: f64, azimuth: f64| {
            StoneRenderEffects {
                c_axis_tilt_deg: tilt,
                c_axis_azimuth_deg: azimuth,
                ..StoneRenderEffects::default()
            }
            .sanitised()
        };
        for (tilt, azimuth) in [
            (135.0, 30.0),
            (135.0, 270.0),
            (-30.0, 10.0),
            (200.0, 45.0),
            (300.0, 100.0),
            (45.0, 80.0),
            (90.0, 0.0),
        ] {
            let kept = with(tilt, azimuth);
            let line = crate::crystal_axis::CrystalAxis::from_angles(tilt, azimuth);
            assert!(
                (kept.c_axis_tilt_deg - line.tilt_deg()).abs() < 1e-12,
                "tilt {tilt}: {} vs {}",
                kept.c_axis_tilt_deg,
                line.tilt_deg()
            );
            assert!(
                (0.0..=90.0).contains(&kept.c_axis_tilt_deg),
                "tilt {tilt} is out of range"
            );
            // The same direction on the sphere (the line's azimuth is `0` at a zero tilt).
            let direction = |tilt: f64, azimuth: f64| {
                let (t, a) = (tilt.to_radians(), azimuth.to_radians());
                [t.sin() * a.cos(), t.cos(), t.sin() * a.sin()]
            };
            let (want, got) = (
                direction(line.tilt_deg(), line.azimuth_deg()),
                direction(kept.c_axis_tilt_deg, kept.c_axis_azimuth_deg),
            );
            for (w, g) in want.into_iter().zip(got) {
                assert!((w - g).abs() < 1e-9, "tilt {tilt} azimuth {azimuth}");
            }
        }
        let folded = with(135.0, 30.0);
        assert!((folded.c_axis_tilt_deg - 45.0).abs() < 1e-12);
        assert!((folded.c_axis_azimuth_deg - 210.0).abs() < 1e-12);
    }

    /// The second azimuth stays clamped (a half turn is no period of a tilted direction).
    #[test]
    fn the_second_azimuth_is_clamped_to_a_half_turn_and_dropped_when_not_a_number() {
        let with = |v: Option<f64>| {
            StoneRenderEffects {
                c_axis_second_azimuth_deg: v,
                ..StoneRenderEffects::default()
            }
            .sanitised()
            .c_axis_second_azimuth_deg
        };
        assert_eq!(with(None), None);
        assert_eq!(with(Some(f64::NAN)), None);
        assert_eq!(with(Some(f64::INFINITY)), None);
        assert_eq!(with(Some(-5.0)), Some(0.0));
        assert_eq!(with(Some(200.0)), Some(180.0));
        assert_eq!(with(Some(42.5)), Some(42.5));
        assert!(
            !StoneRenderEffects {
                c_axis_second_azimuth_deg: Some(0.0),
                ..StoneRenderEffects::default()
            }
            .is_default(),
            "a set second azimuth is not the default, even at zero"
        );
    }

    /// Choosing precious opal, labradorite or moonstone switches its look on, white opal also its
    /// milky body; an effect already chosen stays, and a material without a look changes nothing.
    #[test]
    fn a_material_whose_look_is_an_effect_switches_it_on_once() {
        let plain = StoneRenderEffects::default();
        let opal = plain
            .with_material_look("Precious Opal (White)")
            .expect("white opal switches its look on");
        assert!(opal.structure.is_some(), "play-of-color on");
        assert!(opal.inclusion_sigma_s > 0.0, "milky body");
        assert!(opal.inclusions.is_none());
        assert_eq!(
            opal.with_material_look("Precious Opal (White)"),
            None,
            "a second pick of the same look changes nothing"
        );

        let black = plain
            .with_material_look("Precious Opal (Black)")
            .expect("black opal switches its structure on");
        assert!(black.structure.is_some());
        assert_eq!(black.inclusion_sigma_s.to_bits(), 0.0f64.to_bits());
        assert!(
            plain
                .with_material_look("Labradorite")
                .is_some_and(|e| e.structure.is_some())
        );
        let moonstone = plain
            .with_material_look("Moonstone")
            .expect("moonstone switches its adularescence on");
        assert_eq!(
            moonstone.inclusions.map(|i| i.preset),
            Some(pleochroma::optics::materials::MOONSTONE_PRESET)
        );

        // A haze the stone already has stays.
        let hazy = StoneRenderEffects {
            inclusion_sigma_s: 0.5,
            ..plain
        };
        let hazy_opal = hazy
            .with_material_look("Precious Opal (White)")
            .expect("the structure still switches on");
        assert_eq!(hazy_opal.inclusion_sigma_s.to_bits(), 0.5f64.to_bits());

        for name in ["Sapphire", "Opal", "Diamond"] {
            assert_eq!(plain.with_material_look(name), None, "{name}");
        }
    }

    /// Leaving a material takes the look it switched on away again, as long as the look still has
    /// its catalogue values; a part the cutter changed stays, and so does another material's look.
    #[test]
    fn leaving_a_material_takes_its_untouched_look_away() {
        let plain = StoneRenderEffects::default();
        for name in [
            "Precious Opal (White)",
            "Precious Opal (Black)",
            "Labradorite",
            "Moonstone",
        ] {
            let with_look = plain
                .with_material_look(name)
                .expect("the material switches a look on");
            assert_eq!(with_look.without_material_look(name), plain, "{name}");
        }
        for name in ["Sapphire", "Opal", "Diamond"] {
            assert_eq!(plain.without_material_look(name), plain, "{name}");
        }

        // A haze the cutter set, and a look that came from another material, stay.
        let opal = plain
            .with_material_look("Precious Opal (White)")
            .expect("white opal switches its look on");
        let thicker = StoneRenderEffects {
            inclusion_sigma_s: opal.inclusion_sigma_s + 0.25,
            ..opal
        };
        let left = thicker.without_material_look("Precious Opal (White)");
        assert_eq!(
            left.inclusion_sigma_s.to_bits(),
            thicker.inclusion_sigma_s.to_bits()
        );
        assert!(left.structure.is_none(), "the untouched play-of-color goes");
        assert_eq!(opal.without_material_look("Sapphire"), opal);
    }

    /// The app rebuilds the effects from its `f32` controls after any Stone-tab commit; the
    /// haze that came from the material is still recognised afterwards. The haze `f32`
    /// is the catalogue's own, so its widened `f64` differs from the six-decimal rounding.
    #[test]
    fn leaving_a_material_after_a_stone_tab_commit_takes_its_haze_away() {
        let opal = StoneRenderEffects::default()
            .with_material_look("Precious Opal (White)")
            .expect("white opal switches its look on");
        let sigma_s = pleochroma::optics::materials::MaterialLook::of("Precious Opal (White)")
            .haze_sigma_s
            .expect("white opal has a haze");
        assert!(
            (opal.inclusion_sigma_s - round6(sigma_s)).abs() > 1e-9,
            "the fixture must not be exact in six decimals, or the test reaches nothing"
        );
        let rebuilt = StoneRenderEffects::from_render_values(RenderValues {
            inclusion_sigma_s: sigma_s,
            c_axis_override_enabled: opal.c_axis_override_enabled,
            c_axis_tilt_deg: 0.0,
            c_axis_azimuth_deg: 0.0,
            c_axis_second_azimuth_deg: None,
            girdle_frosted: opal.girdle_frosted,
            edge_rounding_radius: 0.0,
        })
        .with_physics_of(&opal);
        let left = rebuilt.without_material_look("Precious Opal (White)");
        assert_eq!(left.inclusion_sigma_s.to_bits(), 0.0f64.to_bits());
        assert!(left.structure.is_none());
    }

    /// `from_render_values` takes a named struct and carries no physics parts;
    /// `with_physics_of` adds them back from the effects being replaced.
    #[test]
    fn render_values_carry_no_physics_parts_until_with_physics_of_adds_them() {
        let opal = StoneRenderEffects::default()
            .with_material_look("Precious Opal (White)")
            .expect("white opal switches its look on");
        assert!(opal.structure.is_some() || opal.inclusions.is_some());
        let values = RenderValues {
            inclusion_sigma_s: 0.0,
            c_axis_override_enabled: false,
            c_axis_tilt_deg: 0.0,
            c_axis_azimuth_deg: 0.0,
            c_axis_second_azimuth_deg: None,
            girdle_frosted: false,
            edge_rounding_radius: 0.0,
        };
        let bare = StoneRenderEffects::from_render_values(values);
        assert!(bare.structure.is_none() && bare.inclusions.is_none());
        let kept = bare.with_physics_of(&opal);
        assert_eq!(kept.structure, opal.structure);
        assert_eq!(kept.inclusions, opal.inclusions);
    }
}
