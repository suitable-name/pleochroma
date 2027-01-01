//! What the Simple interface can make of a layer's shape, and whether a layer holds more.
//!
//! Simple has no control for the inner radius, the number of sides and the rotation of a shape.
//! A value that one of the shapes of the Add menu or one of the gallery's own tiles brings is
//! no hidden setting; any other one is.

use super::{
    gallery::Gallery,
    model::default_shape,
    zone_rows::ShapeKind,
};
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::material::pattern::{ColorPattern, PatternAxis, TemplateId, template};

/// How far apart two shares of the width or two rotations are before they differ.
const TOLERANCE: f64 = 1e-4;

/// What a layer's shape holds that the Simple interface has no control for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HiddenShape {
    /// The number of sides of a rod.
    pub sides: u32,
    /// The inner radius, as a share of the stone width.
    pub inner: f64,
    /// The rotation of a prism about its axis, radians.
    pub turn_rad: f64,
}

impl HiddenShape {
    /// What a shape without one of the three values has there.
    pub const DEFAULT: Self = Self {
        sides: 3,
        inner: 0.0,
        turn_rad: 0.0,
    };

    /// The values of `shape`. `inner` is a share of the stone width, whatever the pattern's
    /// size rule is: a length of a pattern that is not `relative` is divided by `width_mm`.
    #[must_use]
    pub fn of(shape: &ZoneShape, relative: bool, width_mm: f64) -> Self {
        let of_width = |length: f64| {
            if relative {
                length
            } else {
                length / width_mm.max(f64::EPSILON)
            }
        };
        match shape {
            ZoneShape::CoaxialCylinder { r_in, .. } => Self {
                inner: of_width(*r_in),
                ..Self::DEFAULT
            },
            ZoneShape::CoaxialPrism {
                n_sides,
                r_in,
                phase,
                ..
            } => Self {
                sides: *n_sides,
                inner: of_width(*r_in),
                turn_rad: *phase,
            },
            ZoneShape::HalfSpace { .. }
            | ZoneShape::Slab { .. }
            | ZoneShape::Sector { .. }
            | ZoneShape::MeshShell { .. } => Self::DEFAULT,
        }
    }

    /// Whether one of the values is none that Simple can make (`offered`). The three values are
    /// looked at one by one.
    #[must_use]
    pub fn in_use(&self, offered: &[Self]) -> bool {
        let sides = self.sides != Self::DEFAULT.sides
            && offered.iter().all(|other| other.sides != self.sides);
        let differs = |value: f64, of: fn(&Self) -> f64| {
            (value - of(&Self::DEFAULT)).abs() > TOLERANCE
                && offered
                    .iter()
                    .all(|other| (value - of(other)).abs() > TOLERANCE)
        };
        sides || differs(self.inner, |s| s.inner) || differs(self.turn_rad, |s| s.turn_rad)
    }
}

/// The values Simple can make: every shape of the Add menu and every layer of the gallery's own
/// tiles.
///
/// The six-sided rings of "Hexagonal Banding" count for every stone: they are the typical zoning
/// of several species, and a pattern made on one of them is used on others. The saved presets
/// do not count, since they may come from the Advanced interface.
#[must_use]
pub fn offered_shapes(gallery: &Gallery, width_mm: f64) -> Vec<HiddenShape> {
    let banding = template(TemplateId::HexagonalBanding, PatternAxis::TABLE_NORMAL);
    let layers = |pattern: &ColorPattern| -> Vec<HiddenShape> {
        pattern
            .zones
            .iter()
            .map(|zone| HiddenShape::of(&zone.shape, pattern.relative_to_stone, width_mm))
            .collect()
    };
    ShapeKind::ALL
        .into_iter()
        .map(|kind| HiddenShape::of(&default_shape(kind), true, width_mm))
        .chain(
            gallery
                .typical
                .iter()
                .chain(&gallery.templates)
                .map(|tile| &tile.pattern)
                .chain(std::iter::once(&banding))
                .flat_map(layers),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color_pattern::{
        edit,
        gallery::{GallerySource, gallery},
        model::set_param,
    };
    use pleochroma::optics::materials::variants::TensorRank;
    use pleochroma_cut_core::{
        material::pattern::OwnColor, rough_plan::colour_fit::zones::ZoneParameter,
    };

    fn offered(material: &str) -> (Vec<HiddenShape>, Gallery) {
        let current = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
        let own = OwnColor::single([40.0, 45.0, 265.0]);
        let listed = gallery(&GallerySource {
            current: &current,
            material_name: material,
            stone_width_mm: 7.0,
            rank: TensorRank::Uniaxial,
            own: &own,
            variants: &[],
            saved_presets: &[],
            unreadable_presets: &[],
        });
        (offered_shapes(&listed, 7.0), listed)
    }

    /// Whether the shape of `kind` with `parameter` set to `value` holds a hidden setting.
    fn hidden(offered: &[HiddenShape], kind: ShapeKind, parameter: ZoneParameter, value: f64) -> bool {
        let mut shape = default_shape(kind);
        assert!(set_param(&mut shape, parameter, value), "{kind:?} {parameter:?}");
        HiddenShape::of(&shape, true, 7.0).in_use(offered)
    }

    #[test]
    fn only_values_simple_cannot_make_are_hidden_settings() {
        for kind in ShapeKind::ALL {
            assert_eq!(
                HiddenShape::of(&default_shape(kind), true, 7.0),
                HiddenShape::DEFAULT,
                "{kind:?}"
            );
        }

        for material in ["Sapphire", "Tourmaline", "Diamond"] {
            let (offered, listed) = offered(material);
            for tile in listed.typical.iter().chain(&listed.templates) {
                for index in 1..=tile.pattern.zones.len() {
                    let pattern = &tile.pattern;
                    let resized = edit::with_zone_size(pattern, index, 40.0)
                        .unwrap_or_else(|| pattern.clone());
                    let fixed = edit::with_scale_mode(pattern, false, 7.0)
                        .unwrap_or_else(|| pattern.clone());
                    for changed in [pattern, &resized, &fixed] {
                        let zone = changed.zone(index).expect("a layer");
                        let held =
                            HiddenShape::of(&zone.shape, changed.relative_to_stone, 7.0);
                        assert!(!held.in_use(&offered), "{material} {} {index}", tile.label);
                    }
                }
            }
        }

        let (diamond, _) = offered("Diamond");
        let (sapphire, _) = offered("Sapphire");
        let turn = 15.0_f64.to_radians();
        assert!(hidden(&diamond, ShapeKind::Cylinder, ZoneParameter::RIn, 0.1));
        assert!(hidden(&diamond, ShapeKind::Prism, ZoneParameter::Phase, turn));
        assert!(hidden(&diamond, ShapeKind::Prism, ZoneParameter::NSides, 7.0));
        assert!(hidden(&diamond, ShapeKind::Prism, ZoneParameter::NSides, 5.0));
        for offered in [&diamond, &sapphire] {
            assert!(!hidden(offered, ShapeKind::Prism, ZoneParameter::NSides, 6.0));
        }
        assert!(!hidden(&diamond, ShapeKind::Cylinder, ZoneParameter::RIn, 0.22));
        assert!(!hidden(&diamond, ShapeKind::Cylinder, ZoneParameter::RIn, 0.000_05));
        assert!(hidden(&diamond, ShapeKind::Cylinder, ZoneParameter::RIn, 0.0002));
    }

    #[test]
    fn the_inner_radius_is_a_share_of_the_stone_in_both_size_rules() {
        let cylinder = |r_in: f64, r_out: f64| {
            let mut shape = default_shape(ShapeKind::Cylinder);
            assert!(set_param(&mut shape, ZoneParameter::RIn, r_in));
            assert!(set_param(&mut shape, ZoneParameter::ROut, r_out));
            shape
        };
        let fixed = HiddenShape::of(&cylinder(0.7, 1.4), false, 7.0);
        let relative = HiddenShape::of(&cylinder(0.1, 0.2), true, 7.0);
        assert!((fixed.inner - 0.1).abs() < 1e-12, "{fixed:?}");
        assert!((relative.inner - 0.1).abs() < 1e-12, "{relative:?}");

        let others = [
            default_shape(ShapeKind::Slab),
            default_shape(ShapeKind::Sector),
            default_shape(ShapeKind::HalfSpace),
            ZoneShape::MeshShell {
                vertices: Vec::new(),
                triangles: Vec::new(),
            },
        ];
        for shape in &others {
            assert_eq!(
                HiddenShape::of(shape, true, 7.0),
                HiddenShape::DEFAULT,
                "{shape:?}"
            );
        }
    }
}
