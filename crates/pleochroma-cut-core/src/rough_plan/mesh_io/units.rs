//! The unit a mesh file's numbers are in, and the suggestion shown when a rough's size is
//! not believable in the unit that was chosen.

use crate::rough_plan::{RoughBase, ShapeError};

/// The range of the largest side, in mm, that a typical rough has; a suggestion tries it first.
const TYPICAL_MM: (f64, f64) = (3.0, 200.0);

/// The range of the largest side, in mm, that the planner accepts at all.
const BELIEVABLE_MM: (f64, f64) = (1.0, 2000.0);

/// A length unit a mesh file may use. The planner works in millimetres, so the points are
/// scaled by [`MeshUnit::factor_to_mm`] between parsing and import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum MeshUnit {
    /// Millimetres (the default; no scaling).
    #[default]
    Millimetre,
    /// Centimetres.
    Centimetre,
    /// Metres.
    Metre,
    /// Inches.
    Inch,
    /// Micrometres.
    Micrometre,
}

impl MeshUnit {
    /// Every unit, in the order of the File units box (index 0 is the default).
    pub const ALL: [Self; 5] = [
        Self::Millimetre,
        Self::Centimetre,
        Self::Metre,
        Self::Inch,
        Self::Micrometre,
    ];

    /// The unit at position `index` of the File units box; anything out of range is
    /// millimetres.
    #[must_use]
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }

    /// How many millimetres one of this unit is.
    #[must_use]
    pub const fn factor_to_mm(self) -> f64 {
        match self {
            Self::Millimetre => 1.0,
            Self::Centimetre => 10.0,
            Self::Metre => 1000.0,
            Self::Inch => 25.4,
            Self::Micrometre => 0.001,
        }
    }

    /// The short label the File units box shows.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Millimetre => "mm",
            Self::Centimetre => "cm",
            Self::Metre => "m",
            Self::Inch => "inch",
            Self::Micrometre => "\u{b5}m",
        }
    }

    /// The unit written out, in the plural ("meters").
    #[must_use]
    pub const fn plural(self) -> &'static str {
        match self {
            Self::Millimetre => "millimeters",
            Self::Centimetre => "centimeters",
            Self::Metre => "meters",
            Self::Inch => "inches",
            Self::Micrometre => "micrometers",
        }
    }

    /// The unit, other than `current`, that would bring a file whose largest side is
    /// `raw_largest` (in the file's own numbers) to a believable size: first one that gives
    /// 3 to 200 mm, else one that gives 1 to 2000 mm. The units are tried in the order of
    /// [`MeshUnit::ALL`], so the answer never depends on anything else. `None` when no
    /// unit fits or the size is not a positive number.
    #[must_use]
    pub fn suggest(raw_largest: f64, current: Self) -> Option<Self> {
        if !(raw_largest.is_finite() && raw_largest > 0.0) {
            return None;
        }
        [TYPICAL_MM, BELIEVABLE_MM]
            .into_iter()
            .find_map(|(lo, hi)| {
                Self::ALL.into_iter().find(|&unit| {
                    unit != current && (lo..=hi).contains(&(raw_largest * unit.factor_to_mm()))
                })
            })
    }
}

/// The smallest the largest side of an imported rough may be, in mm.
///
/// Below this the file is almost certainly in metres, centimetres or inches: no stone is cut
/// from a rough under a millimetre across (the planner's default minimum stone width is 1 mm
/// itself).
pub const MIN_ROUGH_MM: f64 = 1.0;

/// `value` with at most `decimals` decimals and no trailing zeros ("3.5", "12").
fn fmt_num(value: f64, decimals: usize) -> String {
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

/// What to tell the user about the unit when a rough's size is not believable in `unit`.
///
/// `largest_mm` is the rough's largest side read as `unit`; the text names the unit that would
/// fix it, when one does, and how to choose it. Never applied automatically.
#[must_use]
pub fn units_hint(largest_mm: f64, unit: MeshUnit) -> String {
    let raw = largest_mm / unit.factor_to_mm();
    let Some(suggested) = MeshUnit::suggest(raw, unit) else {
        return format!(
            "The planner read the numbers in the file as {}. If the file uses another unit \
             (mm, cm, m, inch or \u{b5}m), choose it in File units on the scan card, or scale \
             the file to millimeters in a mesh tool and read it again.",
            unit.plural()
        );
    };
    format!(
        "The file's largest side is {} units; read as {} that is {} mm. Choose {} in File \
         units on the scan card, and the file is read again.",
        fmt_num(raw, 3),
        suggested.plural(),
        fmt_num(raw * suggested.factor_to_mm(), 1),
        suggested.label()
    )
}

/// Why a rough with the base `base` (the file read in `unit`) cannot be the rough the file
/// was meant to be, with a suggested unit.
///
/// `None` when its size is believable (at least [`MIN_ROUGH_MM`] across at its widest, and a
/// size the planner takes), else the refusal text with a units hint.
#[must_use]
pub fn size_refusal(base: &RoughBase, unit: MeshUnit) -> Option<String> {
    let largest = base
        .bounding_box_extents()
        .into_iter()
        .fold(0.0_f64, f64::max);
    match base.validate() {
        Err(error @ (ShapeError::TooLarge | ShapeError::NonPositiveSize)) => Some(format!(
            "{error} The mesh is {} mm across at its widest. {}",
            fmt_num(largest, 1),
            units_hint(largest, unit)
        )),
        _ if largest < MIN_ROUGH_MM => Some(format!(
            "The mesh is only {} mm across at its widest, too small to cut stones from. {}",
            fmt_num(largest, 3),
            units_hint(largest, unit)
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_hint_names_the_control() {
        assert_eq!(
            units_hint(0.034, MeshUnit::Millimetre),
            "The file's largest side is 0.034 units; read as meters that is 34 mm. Choose m in \
             File units on the scan card, and the file is read again."
        );
        assert_eq!(
            units_hint(1e9, MeshUnit::Millimetre),
            "The planner read the numbers in the file as millimeters. If the file uses another \
             unit (mm, cm, m, inch or \u{b5}m), choose it in File units on the scan card, or \
             scale the file to millimeters in a mesh tool and read it again."
        );
    }
}
