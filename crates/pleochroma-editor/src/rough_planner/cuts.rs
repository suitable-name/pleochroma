//! The cut list as plain rows: one row per cut, the reverse mapping of an edited field
//! back onto a cut, and the cut and base edit rules.

#[cfg(test)]
mod tests;

use super::cut_faces::{
    CORNERS, DEFAULT_CORNER, DEFAULT_EDGE, EDGES, angles_from_normal, clamp_corner_setbacks,
    clamp_edge_setbacks, corner_index, default_corner, default_edge, default_face, edge_index,
    faces_label, is_vertical, normal_from_angles,
};
use pleochroma_cut_core::rough_plan::{RoughBase, RoughCut, RoughModel};
use std::collections::BTreeMap;

/// Shown when an edge or corner cut is asked for on a base that is not a block.
pub const BLOCK_ONLY: &str = "Edge and corner cuts are only supported on block rough.";

/// Shown when a cut is asked for before the rough has a size.
pub const NEEDS_SIZE: &str = "Enter the rough size before adding cuts.";

/// The hint a face row shows while its direction is vertical, where the azimuth does
/// not matter.
pub const POLE_HINT: &str = "azimuth has no effect at elevation \u{b1}90";

/// The azimuth range a face row accepts, in degrees.
const AZIMUTH_LIMIT_DEG: f64 = 180.0;

/// The elevation range a face row accepts, in degrees.
const ELEVATION_LIMIT_DEG: f64 = 90.0;

/// One cut row as plain values: the fields of the window's cut row, without a toolkit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CutRowText {
    /// 0 edge, 1 corner, 2 face.
    pub kind: i32,
    /// "Edge Top-Front".
    pub title: String,
    /// Muted line under the title ("azimuth has no effect at elevation ±90" for a vertical
    /// face), "" for none.
    pub hint: String,
    /// The first setback text.
    pub a: String,
    /// The second setback text.
    pub b: String,
    /// The third setback text (corners).
    pub c: String,
    /// The face direction's azimuth in degrees.
    pub azimuth: String,
    /// The face direction's elevation in degrees.
    pub elevation: String,
    /// The face depth in mm.
    pub depth: String,
    /// "removes 84 mm³ (1.11 ct)" or "".
    pub removed_text: String,
    /// "" when valid.
    pub error: String,
    /// Edge: index into the edge list; corner: index into the corner list; face: -1.
    pub face_index: i32,
}

/// `value` with at most `decimals` decimals and no trailing zeros ("3.5", "12").
#[must_use]
pub fn fmt_num(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let trimmed = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    };
    if trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed
    }
}

/// Converts a non-negative face index to the row's number, `-1` when absent.
fn index_number(index: Option<usize>) -> i32 {
    index.map_or(-1, |index| i32::try_from(index).unwrap_or(i32::MAX))
}

/// The row of one cut, without any status text.
///
/// `typed_azimuth` is the azimuth the user typed for a face cut: it is shown while the
/// face is vertical, where the normal itself cannot tell the azimuth (and the row's hint
/// says it has no effect).
#[must_use]
pub fn cut_row(cut: &RoughCut, typed_azimuth: Option<f64>) -> CutRowText {
    let mut row = CutRowText::default();
    match cut {
        RoughCut::Edge { faces, setbacks_mm } => {
            row.kind = 0;
            row.title = format!("Edge {}", faces_label(faces));
            row.a = fmt_num(setbacks_mm[0], 2);
            row.b = fmt_num(setbacks_mm[1], 2);
            row.face_index = index_number(edge_index(*faces));
        }
        RoughCut::Corner { faces, setbacks_mm } => {
            row.kind = 1;
            row.title = format!("Corner {}", faces_label(faces));
            row.a = fmt_num(setbacks_mm[0], 2);
            row.b = fmt_num(setbacks_mm[1], 2);
            row.c = fmt_num(setbacks_mm[2], 2);
            row.face_index = index_number(corner_index(*faces));
        }
        RoughCut::Face { normal, depth_mm } => {
            let (derived, elevation) = angles_from_normal(*normal);
            let vertical = is_vertical(*normal);
            let azimuth = if vertical {
                typed_azimuth.unwrap_or(derived)
            } else {
                derived
            };
            row.kind = 2;
            row.title = "Face".to_string();
            if vertical {
                row.hint = POLE_HINT.to_string();
            }
            row.azimuth = fmt_num(azimuth, 1);
            row.elevation = fmt_num(elevation, 1);
            row.depth = fmt_num(*depth_mm, 2);
            row.face_index = -1;
        }
    }
    row
}

/// The rows of the whole cut list. `typed_azimuths` holds the azimuth typed for a face row,
/// by cut index.
#[must_use]
pub fn cut_rows(model: &RoughModel, typed_azimuths: &BTreeMap<usize, f64>) -> Vec<CutRowText> {
    model
        .cuts
        .iter()
        .enumerate()
        .map(|(index, cut)| cut_row(cut, typed_azimuths.get(&index).copied()))
        .collect()
}

/// Which value of a cut row was edited (the field numbers of the window callback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutField {
    /// The first setback.
    A,
    /// The second setback.
    B,
    /// The third setback (corners).
    C,
    /// The face direction's azimuth in degrees.
    Azimuth,
    /// The face direction's elevation in degrees.
    Elevation,
    /// The face depth in mm.
    Depth,
}

/// The first cut row that holds a text that is no valid value, except the row `leaving`, which
/// is being deleted. `bad` supplies (row, field number) pairs in row order.
#[must_use]
pub fn bad_cut_row<'a>(
    bad: impl IntoIterator<Item = &'a (usize, i32)>,
    leaving: Option<usize>,
) -> Option<usize> {
    bad.into_iter()
        .map(|&(row, _)| row)
        .find(|&row| Some(row) != leaving)
}

/// The sentence for cut row `row`: "Cut 2: Setback A must be a number in mm.".
#[must_use]
pub fn cut_refusal(row: usize, error: &str) -> String {
    format!("Cut {}: {error}", row + 1)
}

impl CutField {
    /// The field for the window's number (0 a, 1 b, 2 c, 3 azimuth, 4 elevation, 5 depth).
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::A),
            1 => Some(Self::B),
            2 => Some(Self::C),
            3 => Some(Self::Azimuth),
            4 => Some(Self::Elevation),
            5 => Some(Self::Depth),
            _ => None,
        }
    }

    /// The window's number for the field (the inverse of [`CutField::from_index`]).
    #[must_use]
    pub const fn number(self) -> i32 {
        match self {
            Self::A => 0,
            Self::B => 1,
            Self::C => 2,
            Self::Azimuth => 3,
            Self::Elevation => 4,
            Self::Depth => 5,
        }
    }

    /// The name used in "X must be a number" messages.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::A => "Setback A",
            Self::B => "Setback B",
            Self::C => "Setback C",
            Self::Azimuth => "Azimuth",
            Self::Elevation => "Elevation",
            Self::Depth => "Depth",
        }
    }

    /// The unit the field is measured in, as the "must be a number in ..." message names
    /// it: degrees for the face direction's angles, millimetres for every length.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Azimuth | Self::Elevation => "degrees",
            Self::A | Self::B | Self::C | Self::Depth => "mm",
        }
    }
}

/// The message for a field the cut's kind does not have.
fn no_such_field(field: CutField) -> String {
    format!("This cut has no {} field.", field.label())
}

/// Writes an azimuth or elevation of `value` degrees into the face cut `cut` and returns
/// the azimuth the face is now defined by.
///
/// A vertical face cannot tell its azimuth, so `typed_azimuth` (what the user typed
/// earlier) stands in for it: editing the elevation of a vertical face keeps that
/// azimuth instead of falling back to 0, and editing the azimuth of a vertical face
/// leaves the normal as it is while the returned azimuth is remembered by the caller.
fn apply_angle(
    cut: &mut RoughCut,
    field: CutField,
    value: f64,
    typed_azimuth: Option<f64>,
) -> Result<f64, String> {
    let RoughCut::Face { normal, .. } = cut else {
        return Err(no_such_field(field));
    };
    let limit = if field == CutField::Azimuth {
        AZIMUTH_LIMIT_DEG
    } else {
        ELEVATION_LIMIT_DEG
    };
    if !(-limit..=limit).contains(&value) {
        return Err(format!(
            "{} must be between -{limit} and {limit} degrees.",
            field.label()
        ));
    }
    let (derived, current_elevation) = angles_from_normal(*normal);
    let current_azimuth = if is_vertical(*normal) {
        typed_azimuth.unwrap_or(derived)
    } else {
        derived
    };
    let (azimuth, elevation) = if field == CutField::Azimuth {
        (value, current_elevation)
    } else {
        (current_azimuth, value)
    };
    *normal = normal_from_angles(azimuth, elevation);
    Ok(azimuth)
}

/// Writes `value` into `field` of `cut`. For an azimuth or elevation the answer is the
/// azimuth the face is defined by now (see [`apply_angle`]); for any other field `None`.
///
/// # Errors
///
/// Returns a message when `cut` is of a kind that does not have `field`, or when an
/// angle is outside -180..=180 (azimuth) or -90..=90 (elevation) degrees; the cut is
/// left as it was.
pub fn apply_field(
    cut: &mut RoughCut,
    field: CutField,
    value: f64,
    typed_azimuth: Option<f64>,
) -> Result<Option<f64>, String> {
    match field {
        CutField::A | CutField::B | CutField::C => {
            let slot = match field {
                CutField::A => 0,
                CutField::B => 1,
                _ => 2,
            };
            let setback = setbacks_mut(cut)
                .and_then(|setbacks| setbacks.get_mut(slot))
                .ok_or_else(|| no_such_field(field))?;
            *setback = value;
            Ok(None)
        }
        CutField::Azimuth | CutField::Elevation => {
            apply_angle(cut, field, value, typed_azimuth).map(Some)
        }
        CutField::Depth => {
            if let RoughCut::Face { depth_mm, .. } = cut {
                *depth_mm = value;
                Ok(None)
            } else {
                Err(no_such_field(field))
            }
        }
    }
}

/// The text `row` shows for `field`.
#[must_use]
pub fn field_text(row: &CutRowText, field: CutField) -> String {
    match field {
        CutField::A => row.a.clone(),
        CutField::B => row.b.clone(),
        CutField::C => row.c.clone(),
        CutField::Azimuth => row.azimuth.clone(),
        CutField::Elevation => row.elevation.clone(),
        CutField::Depth => row.depth.clone(),
    }
}

/// Puts `text` into the `field` of `row`.
pub fn set_field_text(row: &mut CutRowText, field: CutField, text: &str) {
    let slot = match field {
        CutField::A => &mut row.a,
        CutField::B => &mut row.b,
        CutField::C => &mut row.c,
        CutField::Azimuth => &mut row.azimuth,
        CutField::Elevation => &mut row.elevation,
        CutField::Depth => &mut row.depth,
    };
    *slot = text.to_string();
}

/// The setbacks of an edge or corner cut.
const fn setbacks_mut(cut: &mut RoughCut) -> Option<&mut [f64]> {
    match cut {
        RoughCut::Edge { setbacks_mm, .. } => Some(setbacks_mm.as_mut_slice()),
        RoughCut::Corner { setbacks_mm, .. } => Some(setbacks_mm),
        RoughCut::Face { .. } => None,
    }
}

/// A new cut of window kind `kind` (0 edge, 1 corner, 2 face) with default values for
/// `base`.
///
/// # Errors
///
/// Returns why the cut cannot be added.
pub fn new_cut(base: &RoughBase, kind: i32) -> Result<RoughCut, String> {
    let extents = base.bounding_box_extents();
    let is_block = matches!(base, RoughBase::Block { .. });
    match kind {
        0 | 1 if !is_block => Err(BLOCK_ONLY.to_string()),
        0 => Ok(default_edge(EDGES[DEFAULT_EDGE], extents)),
        1 => Ok(default_corner(CORNERS[DEFAULT_CORNER], extents)),
        _ => Ok(default_face(base, [0.0, 1.0, 0.0])),
    }
}

/// Where the selection goes when row `removed` is deleted.
#[must_use]
pub const fn selection_after_removal(selected: i32, removed: i32) -> i32 {
    if selected == removed {
        -1
    } else if selected > removed {
        selected - 1
    } else {
        selected
    }
}

/// Puts `cut` on the faces of drop-down entry `index`, keeping its setbacks clamped to
/// the new faces' extents. Returns whether the cut changed.
pub fn change_faces(cut: &mut RoughCut, index: usize, extents: [f64; 3]) -> bool {
    let before = cut.clone();
    match cut {
        RoughCut::Edge { faces, setbacks_mm } => {
            if let Some(&new_faces) = EDGES.get(index) {
                *faces = new_faces;
                *setbacks_mm = clamp_edge_setbacks(new_faces, *setbacks_mm, extents);
            }
        }
        RoughCut::Corner { faces, setbacks_mm } => {
            if let Some(&new_faces) = CORNERS.get(index) {
                *faces = new_faces;
                *setbacks_mm = clamp_corner_setbacks(new_faces, *setbacks_mm, extents);
            }
        }
        RoughCut::Face { .. } => {}
    }
    *cut != before
}

/// The model after `base` replaces the previous rough's base.
///
/// A fresh model with no cuts, no inclusions and no crystal orientation when the base
/// geometry differs, because all three were placed against the geometry that is gone
/// (cut depths and setbacks in millimetres from its surface, inclusions at positions in
/// its frame, the crystal axis a direction of its axes). A base equal to the previous one
/// (the same file read again in the same unit, or the same base kind chosen again) keeps
/// the model as it is.
#[must_use]
pub fn replaced_scan_model(previous: &RoughModel, base: RoughBase) -> RoughModel {
    if previous.base == base {
        previous.clone()
    } else {
        RoughModel::new(base, Vec::new())
    }
}
