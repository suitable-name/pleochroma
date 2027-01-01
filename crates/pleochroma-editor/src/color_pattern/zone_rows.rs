//! The zone shapes a Color Pattern zone can be: the primitive kinds and their names, the default
//! shapes a new zone starts with and the scalar parameters of a shape in display order.
//!
//! A placeholder zone carries a clear absorption for the fit. No Slint here, so the rules are
//! unit-testable without a window; the edits themselves are
//! `colour_fit::zones::apply_with_locks`.

use glam::DVec3;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    zoning::{Zone, ZoneAbsorption, ZoneShape},
};
use pleochroma_cut_core::rough_plan::colour_fit::zones::ZoneParameter;

/// The primitives a zone list can add.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    /// One side of a plane.
    HalfSpace,
    /// Between two parallel planes.
    Slab,
    /// A cylinder about an axis.
    Cylinder,
    /// A prism about an axis.
    Prism,
    /// A wedge about an axis.
    Sector,
}

impl ShapeKind {
    /// All kinds, in the order of the panel's pills.
    pub const ALL: [Self; 5] = [
        Self::HalfSpace,
        Self::Slab,
        Self::Cylinder,
        Self::Prism,
        Self::Sector,
    ];

    /// The name on the pill.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::HalfSpace => "Half Space",
            Self::Slab => "Slab",
            Self::Cylinder => "Cylinder",
            Self::Prism => "Prism",
            Self::Sector => "Sector",
        }
    }

    /// The kind at a list index.
    #[must_use]
    pub fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }
}

/// A starting shape for a rough centred at `centre` with `extent_mm` across.
///
/// A plane through the centre, a slab a quarter of the extent thick, a cylinder or prism of a
/// quarter of the extent radius along the vertical axis, a quarter-turn sector. A non-finite or
/// non-positive extent falls back to 10 mm.
#[must_use]
pub fn default_shape(kind: ShapeKind, centre: DVec3, extent_mm: f64) -> ZoneShape {
    let extent = if extent_mm.is_finite() && extent_mm > 0.0 {
        extent_mm
    } else {
        10.0
    };
    match kind {
        ShapeKind::HalfSpace => ZoneShape::HalfSpace {
            normal: DVec3::X,
            offset: centre.x,
        },
        ShapeKind::Slab => ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: extent.mul_add(-0.125, centre.x),
            offset_max: extent.mul_add(0.125, centre.x),
        },
        ShapeKind::Cylinder => ZoneShape::CoaxialCylinder {
            axis_point: centre,
            axis_dir: DVec3::Z,
            r_in: 0.0,
            r_out: extent * 0.25,
        },
        ShapeKind::Prism => ZoneShape::CoaxialPrism {
            axis_point: centre,
            axis_dir: DVec3::Z,
            n_sides: 3,
            r_in: 0.0,
            r_out: extent * 0.25,
            phase: 0.0,
        },
        ShapeKind::Sector => ZoneShape::Sector {
            axis_point: centre,
            axis_dir: DVec3::Z,
            angle_from: 0.0,
            angle_to: std::f64::consts::FRAC_PI_2,
        },
    }
}

/// A zone with a clear placeholder absorption: the fit replaces it with the fitted one, the
/// geometry is what the user edits.
#[must_use]
pub fn placeholder_zone(shape: ZoneShape) -> Zone {
    Zone {
        shape,
        absorption: ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new())),
    }
}

/// The kind name of a shape.
#[must_use]
pub const fn shape_name(shape: &ZoneShape) -> &'static str {
    match shape {
        ZoneShape::HalfSpace { .. } => "Half Space",
        ZoneShape::Slab { .. } => "Slab",
        ZoneShape::CoaxialCylinder { .. } => "Cylinder",
        ZoneShape::CoaxialPrism { .. } => "Prism",
        ZoneShape::Sector { .. } => "Sector",
        ZoneShape::MeshShell { .. } => "Mesh Shell",
    }
}

/// The editable scalar parameters of a shape, in display order.
#[must_use]
pub fn scalar_parameters(shape: &ZoneShape) -> Vec<ZoneParameter> {
    match shape {
        ZoneShape::HalfSpace { .. } => vec![ZoneParameter::Offset],
        ZoneShape::Slab { .. } => vec![ZoneParameter::OffsetMin, ZoneParameter::OffsetMax],
        ZoneShape::CoaxialCylinder { .. } => vec![ZoneParameter::RIn, ZoneParameter::ROut],
        ZoneShape::CoaxialPrism { .. } => vec![
            ZoneParameter::NSides,
            ZoneParameter::RIn,
            ZoneParameter::ROut,
            ZoneParameter::Phase,
        ],
        ZoneShape::Sector { .. } => vec![ZoneParameter::AngleFrom, ZoneParameter::AngleTo],
        ZoneShape::MeshShell { .. } => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::zoning::ZonedAbsorption;
    use pleochroma_cut_core::rough_plan::colour_fit::zones::{ZoneEdit, apply};

    fn with_zone(kind: ShapeKind) -> ZonedAbsorption {
        let base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
        let zoned = ZonedAbsorption::new(base);
        apply(
            &zoned,
            &ZoneEdit::Add {
                zone: placeholder_zone(default_shape(kind, DVec3::new(1.0, 2.0, 3.0), 12.0)),
                position: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn every_default_shape_is_a_valid_zone() {
        for kind in ShapeKind::ALL {
            let zoned = with_zone(kind);
            assert_eq!(zoned.zones.len(), 1, "{kind:?}");
            assert!(zoned.validate().is_ok(), "{kind:?}");
            assert_eq!(shape_name(&zoned.zones[0].shape), kind.name());
        }
        // A broken extent falls back.
        let shape = default_shape(ShapeKind::Cylinder, DVec3::ZERO, f64::NAN);
        assert!(matches!(shape, ZoneShape::CoaxialCylinder { r_out, .. } if r_out > 0.0));
    }

    #[test]
    fn the_shape_kinds_are_listed_and_indexed_in_panel_order() {
        let names: Vec<&str> = ShapeKind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(names, ["Half Space", "Slab", "Cylinder", "Prism", "Sector"]);
        for (index, kind) in ShapeKind::ALL.into_iter().enumerate() {
            assert_eq!(
                ShapeKind::from_index(i32::try_from(index).expect("a small index")),
                Some(kind)
            );
        }
        assert_eq!(ShapeKind::from_index(-1), None);
        assert_eq!(ShapeKind::from_index(5), None);
        assert_eq!(
            shape_name(&ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: 0.0,
            }),
            "Half Space"
        );
        assert_eq!(
            scalar_parameters(&ZoneShape::MeshShell {
                vertices: Vec::new(),
                triangles: Vec::new(),
            }),
            [] as [ZoneParameter; 0]
        );
    }

    #[test]
    fn the_scalar_parameters_follow_the_shape() {
        let centre = DVec3::ZERO;
        assert_eq!(
            scalar_parameters(&default_shape(ShapeKind::HalfSpace, centre, 10.0)),
            [ZoneParameter::Offset]
        );
        assert_eq!(
            scalar_parameters(&default_shape(ShapeKind::Slab, centre, 10.0)),
            [ZoneParameter::OffsetMin, ZoneParameter::OffsetMax]
        );
        assert_eq!(
            scalar_parameters(&default_shape(ShapeKind::Cylinder, centre, 10.0)),
            [ZoneParameter::RIn, ZoneParameter::ROut]
        );
        assert_eq!(
            scalar_parameters(&default_shape(ShapeKind::Prism, centre, 10.0)),
            [
                ZoneParameter::NSides,
                ZoneParameter::RIn,
                ZoneParameter::ROut,
                ZoneParameter::Phase,
            ]
        );
        assert_eq!(
            scalar_parameters(&default_shape(ShapeKind::Sector, centre, 10.0)),
            [ZoneParameter::AngleFrom, ZoneParameter::AngleTo]
        );
    }
}
