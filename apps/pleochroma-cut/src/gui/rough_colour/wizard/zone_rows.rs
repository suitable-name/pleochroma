//! The zones panel of the Fit step as data: the rows of the zone list, the parameter rows of the
//! selected zone, default shapes for "Add", and the refinement settings.
//!
//! The edits themselves are
//! `colour_fit::zones::apply_with_locks`; this module only words and parses.

use glam::DVec3;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::colour_fit::zones::{
    MAX_REFINE_ITERATIONS, RefineOptions, ZoneEdit, ZoneLocks, ZoneParameter, parameter_value,
};

/// The primitives the panel can add.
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

/// A row of the zone list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoneRow {
    /// `"Base Zone"` or `"Zone 2: Cylinder"`.
    pub title: String,
    /// The key numbers.
    pub summary: String,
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

/// The name of a parameter row, with its unit, and the sentence of its tooltip.
const fn wording(parameter: ZoneParameter) -> (&'static str, &'static str) {
    match parameter {
        ZoneParameter::Offset => ("Offset (mm)", "Where the plane lies along its normal."),
        ZoneParameter::OffsetMin => (
            "Lower Offset (mm)",
            "Where the first plane of the slab lies along its normal.",
        ),
        ZoneParameter::OffsetMax => (
            "Upper Offset (mm)",
            "Where the second plane of the slab lies along its normal.",
        ),
        ZoneParameter::RIn => (
            "Inner Radius (mm)",
            "From the axis to the inside of the zone. 0 fills the core.",
        ),
        ZoneParameter::ROut => (
            "Outer Radius (mm)",
            "From the axis to the outside of the zone; on a prism, to the middle of a side.",
        ),
        ZoneParameter::Phase => ("Phase (deg)", "How far the prism is turned about its axis."),
        ZoneParameter::NSides => ("Sides", "How many sides the prism has."),
        ZoneParameter::AngleFrom => ("Start Angle (deg)", "Where the wedge begins."),
        ZoneParameter::AngleTo => ("End Angle (deg)", "Where the wedge ends."),
        ZoneParameter::Direction => (
            "Direction",
            "The direction of the plane's normal or of the axis.",
        ),
        ZoneParameter::AxisPoint => ("Axis Point (mm)", "A point the axis goes through."),
    }
}

/// Whether the parameter is an angle: shown and typed in degrees, kept in the geometry's unit.
const fn is_angle(parameter: ZoneParameter) -> bool {
    matches!(
        parameter,
        ZoneParameter::Phase | ZoneParameter::AngleFrom | ZoneParameter::AngleTo
    )
}

/// The unit behind a number of the zone list.
const fn unit(parameter: ZoneParameter) -> &'static str {
    if is_angle(parameter) {
        "\u{b0}"
    } else if matches!(parameter, ZoneParameter::NSides) {
        ""
    } else {
        " mm"
    }
}

/// The text of a parameter's value as the user reads it.
fn shown(parameter: ZoneParameter, value: f64) -> String {
    number(if is_angle(parameter) {
        value.to_degrees()
    } else {
        value
    })
}

fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The rows of the zone list: the base zone and every zone, with its numbers.
#[must_use]
pub fn zone_rows(zoned: &ZonedAbsorption) -> Vec<ZoneRow> {
    let mut rows = vec![ZoneRow {
        title: "Base Zone".to_owned(),
        summary: "Everywhere no zone covers".to_owned(),
    }];
    for (i, zone) in zoned.zones.iter().enumerate() {
        let parts: Vec<String> = scalar_parameters(&zone.shape)
            .into_iter()
            .filter_map(|p| {
                parameter_value(&zone.shape, p)
                    .map(|v| format!("{} {}{}", p.name(), shown(p, v), unit(p)))
            })
            .collect();
        rows.push(ZoneRow {
            title: format!("Zone {}: {}", i + 1, shape_name(&zone.shape)),
            summary: parts.join(", "),
        });
    }
    rows
}

/// A parameter row of the selected zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamRow {
    /// The name, with its unit.
    pub name: String,
    /// What the number means, for the tooltip.
    pub hint: String,
    /// The value as text.
    pub value: String,
    /// Whether the refinement keeps it fixed.
    pub locked: bool,
}

/// The parameter rows of zone `zone` (1-based length-array index; 0 is the base zone, which has
/// no geometry).
#[must_use]
pub fn param_rows(zoned: &ZonedAbsorption, locks: &ZoneLocks, zone: usize) -> Vec<ParamRow> {
    let Some(entry) = zone.checked_sub(1).and_then(|i| zoned.zones.get(i)) else {
        return Vec::new();
    };
    scalar_parameters(&entry.shape)
        .into_iter()
        .filter_map(|p| {
            parameter_value(&entry.shape, p).map(|v| {
                let (name, hint) = wording(p);
                ParamRow {
                    name: name.to_owned(),
                    hint: hint.to_owned(),
                    value: shown(p, v),
                    locked: locks.is_locked(zone, p),
                }
            })
        })
        .collect()
}

/// The edit that sets parameter number `row` of zone `zone` to the typed text.
///
/// # Errors
///
/// A sentence when the zone or row does not exist, the text is not a number or a side count has
/// a fraction.
pub fn edit_from_text(
    zoned: &ZonedAbsorption,
    zone: usize,
    row: usize,
    text: &str,
) -> Result<ZoneEdit, String> {
    let entry = zone
        .checked_sub(1)
        .and_then(|i| zoned.zones.get(i))
        .ok_or_else(|| "Pick a zone first.".to_owned())?;
    let parameter = *scalar_parameters(&entry.shape)
        .get(row)
        .ok_or_else(|| "That parameter does not exist.".to_owned())?;
    let value: f64 = text
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| format!("\"{}\" is not a number.", text.trim()))?;
    if !value.is_finite() {
        return Err("The value must be a finite number.".to_owned());
    }
    if parameter == ZoneParameter::NSides && value.fract() != 0.0 {
        return Err("The value must be a whole number.".to_owned());
    }
    let value = if is_angle(parameter) {
        value.to_radians()
    } else {
        value
    };
    Ok(ZoneEdit::SetParameter {
        zone,
        parameter,
        value,
    })
}

/// The parameter of row `row` of zone `zone`, for a lock toggle.
#[must_use]
pub fn parameter_of_row(zoned: &ZonedAbsorption, zone: usize, row: usize) -> Option<ZoneParameter> {
    let entry = zone.checked_sub(1).and_then(|i| zoned.zones.get(i))?;
    scalar_parameters(&entry.shape).get(row).copied()
}

/// The refinement settings for `iterations` rounds.
#[must_use]
pub fn refine_options(iterations: usize) -> RefineOptions {
    RefineOptions {
        max_iterations: iterations.clamp(1, MAX_REFINE_ITERATIONS),
        ..RefineOptions::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::colour_fit::zones::apply;
    use pleochroma_cut_test_support::{app_source::source, markdown::Page};
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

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
    fn the_list_names_the_zones_and_their_numbers() {
        let rows = zone_rows(&with_zone(ShapeKind::Slab));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Base Zone");
        assert_eq!(rows[1].title, "Zone 1: Slab");
        for (kind, summary) in [
            (
                ShapeKind::Slab,
                "lower offset -0.5 mm, upper offset 2.5 mm",
            ),
            (ShapeKind::Sector, "start angle 0\u{b0}, end angle 90\u{b0}"),
            (
                ShapeKind::Prism,
                "side count 3, inner radius 0 mm, outer radius 3 mm, phase 0\u{b0}",
            ),
            (ShapeKind::Cylinder, "inner radius 0 mm, outer radius 3 mm"),
            (ShapeKind::HalfSpace, "offset 1 mm"),
        ] {
            assert_eq!(zone_rows(&with_zone(kind))[1].summary, summary, "{kind:?}");
        }
    }

    /// The value a typed text gives row `row` of the zone.
    fn typed_value(zoned: &ZonedAbsorption, row: usize, text: &str) -> Result<f64, String> {
        match edit_from_text(zoned, 1, row, text)? {
            ZoneEdit::SetParameter { value, .. } => Ok(value),
            other => panic!("a parameter edit, not {other:?}"),
        }
    }

    #[test]
    fn angles_are_shown_and_typed_in_degrees() {
        let sector = with_zone(ShapeKind::Sector);
        let rows = param_rows(&sector, &ZoneLocks::new(), 1);
        let shown: Vec<_> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.value.as_str()))
            .collect();
        assert_eq!(
            shown,
            [("Start Angle (deg)", "0"), ("End Angle (deg)", "90")]
        );
        let from = typed_value(&sector, 0, "45").expect("an angle");
        let to = typed_value(&sector, 1, "90").expect("an angle");
        assert!((from - FRAC_PI_4).abs() < 1e-12);
        assert!((to - FRAC_PI_2).abs() < 1e-12);

        let prism = with_zone(ShapeKind::Prism);
        for (row, text, value) in [
            (0, "6", 6.0),
            (0, "3.0", 3.0),
            (1, "2", 2.0),
            (3, "30", 30f64.to_radians()),
        ] {
            let typed = typed_value(&prism, row, text).expect("a number");
            assert!((typed - value).abs() < 1e-12, "row {row}: {text}");
        }
        assert_eq!(
            typed_value(&prism, 0, "3.5"),
            Err("The value must be a whole number.".to_owned())
        );
    }

    #[test]
    fn every_parameter_has_its_name_and_its_sentence() {
        use ZoneParameter as P;
        let table = [
            (P::Offset, "Offset (mm)", "Where the plane lies along its normal."),
            (
                P::OffsetMin,
                "Lower Offset (mm)",
                "Where the first plane of the slab lies along its normal.",
            ),
            (
                P::OffsetMax,
                "Upper Offset (mm)",
                "Where the second plane of the slab lies along its normal.",
            ),
            (
                P::RIn,
                "Inner Radius (mm)",
                "From the axis to the inside of the zone. 0 fills the core.",
            ),
            (
                P::ROut,
                "Outer Radius (mm)",
                "From the axis to the outside of the zone; on a prism, to the middle of a side.",
            ),
            (P::Phase, "Phase (deg)", "How far the prism is turned about its axis."),
            (P::NSides, "Sides", "How many sides the prism has."),
            (P::AngleFrom, "Start Angle (deg)", "Where the wedge begins."),
            (P::AngleTo, "End Angle (deg)", "Where the wedge ends."),
            (
                P::Direction,
                "Direction",
                "The direction of the plane's normal or of the axis.",
            ),
            (P::AxisPoint, "Axis Point (mm)", "A point the axis goes through."),
        ];
        for (parameter, name, hint) in table {
            assert_eq!(wording(parameter), (name, hint));
            let angle = matches!(parameter, P::Phase | P::AngleFrom | P::AngleTo);
            assert_eq!(is_angle(parameter), angle, "{name}");
            assert_eq!(name.contains("(deg)"), angle, "{name}");
        }
        let rows = param_rows(&with_zone(ShapeKind::Prism), &ZoneLocks::new(), 1);
        let order = [P::NSides, P::RIn, P::ROut, P::Phase];
        assert_eq!(rows.len(), order.len());
        for (row, parameter) in rows.iter().zip(order) {
            assert_eq!((row.name.as_str(), row.hint.as_str()), wording(parameter));
        }
    }

    #[test]
    fn the_rough_color_document_lists_the_zone_numbers_by_name() {
        let page = Page::open("docs/alpha/rough-color-from-photos.md");
        let table = page.table("Zones");
        for kind in ShapeKind::ALL {
            let row = table
                .iter()
                .find(|row| row[0] == kind.name())
                .expect("a row for every shape");
            for parameter in scalar_parameters(&default_shape(kind, DVec3::ZERO, 12.0)) {
                let (name, _) = wording(parameter);
                assert!(row[2].contains(name), "{}: {name}", kind.name());
            }
        }
        assert!(page.section("Zones").contains("or leave the field"));

        let unit_word = concat!("rad", "ian");
        assert!(!page.flat().contains(unit_word));
        for path in [
            concat!("src/gui/rough_", "col", "our", "/wizard/zone_rows.rs"),
            concat!("src/gui/rough_", "col", "our", "/wizard/report.rs"),
            concat!("ui/components/rough_", "col", "our", "/zone_editor.slint"),
        ] {
            for literal in source(path).literals() {
                assert!(!literal.text.contains(unit_word), "{path}:{}", literal.line);
            }
        }
    }

    #[test]
    fn parameter_rows_follow_the_shape_and_the_locks() {
        let zoned = with_zone(ShapeKind::Prism);
        let mut locks = ZoneLocks::new();
        let rows = param_rows(&zoned, &locks, 1);
        let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Sides",
                "Inner Radius (mm)",
                "Outer Radius (mm)",
                "Phase (deg)"
            ]
        );
        assert!(rows.iter().all(|r| !r.locked));
        let (_, with_lock) = pleochroma_cut_core::rough_plan::colour_fit::zones::apply_with_locks(
            &zoned,
            &locks,
            &ZoneEdit::Lock {
                zone: 1,
                parameter: ZoneParameter::ROut,
            },
        )
        .unwrap();
        locks = with_lock;
        assert!(param_rows(&zoned, &locks, 1)[2].locked);
        assert_eq!(param_rows(&zoned, &locks, 0), [] as [ParamRow; 0]);
        assert_eq!(param_rows(&zoned, &locks, 5), [] as [ParamRow; 0]);
        assert_eq!(parameter_of_row(&zoned, 1, 2), Some(ZoneParameter::ROut));
        assert_eq!(parameter_of_row(&zoned, 1, 9), None);
    }

    #[test]
    fn typed_values_become_edits() {
        let zoned = with_zone(ShapeKind::HalfSpace);
        let edit = edit_from_text(&zoned, 1, 0, " 2,5 ").unwrap();
        assert_eq!(
            edit,
            ZoneEdit::SetParameter {
                zone: 1,
                parameter: ZoneParameter::Offset,
                value: 2.5
            }
        );
        let moved = apply(&zoned, &edit).unwrap();
        assert_eq!(zone_rows(&moved)[1].summary, "offset 2.5 mm");
        assert!(
            edit_from_text(&zoned, 1, 0, "abc")
                .unwrap_err()
                .contains("not a number")
        );
        assert!(edit_from_text(&zoned, 1, 3, "1").is_err());
        assert!(edit_from_text(&zoned, 0, 0, "1").is_err());
        assert!(edit_from_text(&zoned, 1, 0, "inf").is_err());
    }

    #[test]
    fn the_rounds_of_a_refinement_stay_in_their_limits() {
        for (asked, rounds) in [(1, 1), (9, 9), (25, 25), (0, 1), (26, 25), (99, 25)] {
            assert_eq!(refine_options(asked).max_iterations, rounds, "{asked}");
        }
        assert_eq!(MAX_REFINE_ITERATIONS, 25);
    }

    #[test]
    fn numbers_print_without_trailing_zeros() {
        assert_eq!(number(1.0), "1");
        assert_eq!(number(0.25), "0.25");
        assert_eq!(number(-0.0001), "0");
        assert_eq!(number(-2.5), "-2.5");
    }
}
