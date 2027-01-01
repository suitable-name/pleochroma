//! The in-plane handles over the Cross-Section: what a handle edits and where it sits, what a
//! drag of it sets, and the words the window shows beside it.

use super::{PICK_RADIUS_PX, View, WEDGE_HANDLE_RADIUS};
use crate::color_pattern::model::{f32_of, to_display};
use glam::DVec3;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::{
    material::pattern::PatternZone,
    rough_plan::colour_fit::zones::{ZoneParameter, parameter_value},
};
use std::f64::consts::{PI, TAU};

/// One handle over the Cross-Section: what it edits and where it sits (millimeters, `x` and
/// `z` of the cutting plane).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    /// The zone it edits (1 and up).
    pub zone: usize,
    /// The parameter of that zone's shape it sets.
    pub parameter: ZoneParameter,
    /// Position `x`, millimeters.
    pub x_mm: f64,
    /// Position `z`, millimeters.
    pub z_mm: f64,
    /// 0 move, 1 size, 2 rotate: tells the window which shape to draw.
    pub kind: i32,
}

/// A direction that lies in the cutting plane (its `y` is zero).
fn in_plane(direction: DVec3) -> bool {
    direction.y.abs() < 1e-3
}

/// An axis that points along (or against) the pattern axis, so the shape shows as a round or
/// wedge-shaped cut. Returns `+1` or `-1`.
fn along_axis(direction: DVec3) -> Option<f64> {
    (direction.y.abs() > 0.999).then(|| direction.y.signum())
}

/// The in-plane direction at angle `theta` from the reference direction of an axis along `ay` (the
/// sign of its `y`), as `(x, z)`.
fn direction_at(theta: f64, ay: f64) -> (f64, f64) {
    (theta.cos(), -ay * theta.sin())
}

/// The handles of zone `index` in the cutting plane: millimeters in a stone `width_mm` wide.
#[must_use]
pub fn handles_for(index: usize, zone: &PatternZone, relative: bool, width_mm: f64) -> Vec<Handle> {
    let scale = if relative { width_mm } else { 1.0 };
    let handle = |parameter, x: f64, z: f64, kind| Handle {
        zone: index,
        parameter,
        x_mm: x * scale,
        z_mm: z * scale,
        kind,
    };
    match &zone.shape {
        ZoneShape::HalfSpace { normal, offset } if in_plane(*normal) => {
            vec![handle(
                ZoneParameter::Offset,
                normal.x * offset,
                normal.z * offset,
                0,
            )]
        }
        ZoneShape::Slab {
            normal,
            offset_min,
            offset_max,
        } if in_plane(*normal) => vec![
            handle(
                ZoneParameter::OffsetMin,
                normal.x * offset_min,
                normal.z * offset_min,
                0,
            ),
            handle(
                ZoneParameter::OffsetMax,
                normal.x * offset_max,
                normal.z * offset_max,
                0,
            ),
        ],
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_out,
            ..
        } => along_axis(*axis_dir).map_or_else(Vec::new, |ay| {
            let (dx, dz) = direction_at(0.0, ay);
            vec![handle(
                ZoneParameter::ROut,
                r_out.mul_add(dx, axis_point.x),
                r_out.mul_add(dz, axis_point.z),
                1,
            )]
        }),
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            r_out,
            phase,
            ..
        } => along_axis(*axis_dir).map_or_else(Vec::new, |ay| {
            let (dx, dz) = direction_at(*phase, ay);
            vec![handle(
                ZoneParameter::ROut,
                r_out.mul_add(dx, axis_point.x),
                r_out.mul_add(dz, axis_point.z),
                1,
            )]
        }),
        ZoneShape::Sector {
            axis_point,
            axis_dir,
            angle_from,
            angle_to,
        } => along_axis(*axis_dir).map_or_else(Vec::new, |ay| {
            [
                (ZoneParameter::AngleFrom, *angle_from),
                (ZoneParameter::AngleTo, *angle_to),
            ]
            .into_iter()
            .map(|(parameter, angle)| {
                let (dx, dz) = direction_at(angle, ay);
                handle(
                    parameter,
                    WEDGE_HANDLE_RADIUS.mul_add(dx, axis_point.x),
                    WEDGE_HANDLE_RADIUS.mul_add(dz, axis_point.z),
                    2,
                )
            })
            .collect()
        }),
        _ => Vec::new(),
    }
}

/// The value to store for `handle` when the pointer is at `(x_mm, z_mm)` in the cutting plane;
/// `None` when the zone's shape has no such handle.
#[must_use]
pub fn dragged_value(
    handle: &Handle,
    zone: &PatternZone,
    x_mm: f64,
    z_mm: f64,
    relative: bool,
    width_mm: f64,
) -> Option<f64> {
    let scale = if relative { width_mm } else { 1.0 };
    let (x, z) = (x_mm / scale, z_mm / scale);
    match (&zone.shape, handle.parameter) {
        (ZoneShape::HalfSpace { normal, .. }, ZoneParameter::Offset)
        | (ZoneShape::Slab { normal, .. }, ZoneParameter::OffsetMin | ZoneParameter::OffsetMax) => {
            Some(normal.x.mul_add(x, normal.z * z))
        }
        (
            ZoneShape::CoaxialCylinder {
                axis_point,
                axis_dir,
                ..
            },
            ZoneParameter::ROut,
        ) => {
            let ay = along_axis(*axis_dir)?;
            let (dx, dz) = direction_at(0.0, ay);
            Some((x - axis_point.x).mul_add(dx, (z - axis_point.z) * dz))
        }
        (
            ZoneShape::CoaxialPrism {
                axis_point,
                axis_dir,
                phase,
                ..
            },
            ZoneParameter::ROut,
        ) => {
            let ay = along_axis(*axis_dir)?;
            let (dx, dz) = direction_at(*phase, ay);
            Some((x - axis_point.x).mul_add(dx, (z - axis_point.z) * dz))
        }
        (
            ZoneShape::Sector {
                axis_point,
                axis_dir,
                angle_from,
                angle_to,
            },
            ZoneParameter::AngleFrom | ZoneParameter::AngleTo,
        ) => {
            let ay = along_axis(*axis_dir)?;
            let current = if handle.parameter == ZoneParameter::AngleFrom {
                *angle_from
            } else {
                *angle_to
            };
            let angle = (-ay * (z - axis_point.z)).atan2(x - axis_point.x);
            // The representative of `angle` nearest `current`.
            let turn = (angle - current + PI).rem_euclid(TAU) - PI;
            Some(current + turn)
        }
        _ => None,
    }
}

/// The words the window shows beside `handle` of `zone` while it is hovered or dragged.
///
/// They name what the handle sets and its value now, as the slider of the Simple interface and
/// the parameter rows show it ("Radius 22 %", "Offset X 3 %", "Start Angle 15°"). Empty when
/// the zone's shape no longer has that parameter.
///
/// Both kinds of length are already stored in the units shown, so `_width_mm` (the stone width)
/// is not needed to read them.
#[must_use]
pub fn handle_label(handle: &Handle, zone: &PatternZone, relative: bool, _width_mm: f64) -> String {
    let Some(stored) = parameter_value(&zone.shape, handle.parameter) else {
        return String::new();
    };
    let shown = to_display(handle.parameter, stored, relative);
    let length = |name: &str| {
        if relative {
            format!("{name} {shown:.0} %")
        } else {
            format!("{name} {shown:.1} mm")
        }
    };
    let plane_axis = match &zone.shape {
        ZoneShape::HalfSpace { normal, .. } | ZoneShape::Slab { normal, .. }
            if normal.z.abs() > normal.x.abs() =>
        {
            "Z"
        }
        _ => "X",
    };
    match handle.parameter {
        ZoneParameter::ROut => length("Radius"),
        ZoneParameter::Offset => length(&format!("Offset {plane_axis}")),
        ZoneParameter::OffsetMin => length(&format!("Lower Edge {plane_axis}")),
        ZoneParameter::OffsetMax => length(&format!("Upper Edge {plane_axis}")),
        ZoneParameter::Phase => format!("Rotation {shown:.0}\u{b0}"),
        ZoneParameter::AngleFrom => format!("Start Angle {shown:.0}\u{b0}"),
        ZoneParameter::AngleTo => format!("End Angle {shown:.0}\u{b0}"),
        _ => String::new(),
    }
}

/// The index of the handle nearest to the picture fractions `(fx, fy)` within [`PICK_RADIUS_PX`],
/// if any.
#[must_use]
pub fn pick_handle(handles: &[Handle], view: View, fx: f64, fy: f64) -> Option<usize> {
    let (w, h) = view.size();
    handles
        .iter()
        .enumerate()
        .filter_map(|(i, handle)| {
            let (hx, hy) = view.to_fraction(handle.x_mm, handle.z_mm);
            let distance = ((hx - fx) * w).hypot((hy - fy) * h);
            (distance <= PICK_RADIUS_PX).then_some((i, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// A handle's picture position as the `f32` fractions the window takes.
#[must_use]
pub fn handle_fractions(handle: &Handle, view: View) -> (f32, f32) {
    let (fx, fy) = view.to_fraction(handle.x_mm, handle.z_mm);
    (f32_of(fx), f32_of(fy))
}
