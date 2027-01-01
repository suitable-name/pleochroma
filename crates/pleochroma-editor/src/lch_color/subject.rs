//! The stone a set of color rows was solved for, and why it can no longer take them.

use pleochroma::optics::materials::{AbsorptionUnit, GemMaterial};

use super::stone_width_mm;

/// The sentence for rows solved for another design.
pub const OTHER_DESIGN: &str = "A different design is open now. Open the color editor again.";

/// The sentence for rows solved for another material than the one in use now.
pub const MATERIAL_CHANGED: &str =
    "The material changed since this color was matched. Open the color editor again.";

/// The sentence for rows solved for another girdle width.
pub const WIDTH_CHANGED: &str =
    "The girdle width changed since this color was matched. Open the color editor again.";

/// The sentence for rows solved for another unit of the host's absorption.
pub const UNITS_CHANGED: &str =
    "The material's color units changed since this color was matched. Open the color editor again.";

/// The stone a set of color rows was solved for: the open document, its material, its width and
/// the absorption unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSubject {
    /// The design's epoch: which document is open.
    epoch: u64,
    /// The material's name; `None` for a design that names none.
    material: Option<String>,
    /// The stone width the colors are solved for, as bits (a width is compared exactly).
    width_bits: u64,
    /// The unit of the host's absorption; `None` while the material cannot be resolved.
    unit: Option<AbsorptionUnit>,
}

impl ColorSubject {
    /// The subject of a stone given by its parts.
    #[must_use]
    pub fn new(
        epoch: u64,
        material: Option<&str>,
        girdle_diameter_mm: Option<f64>,
        host: Option<&GemMaterial>,
    ) -> Self {
        Self {
            epoch,
            material: material.map(str::to_owned),
            width_bits: stone_width_mm(girdle_diameter_mm).to_bits(),
            unit: host.map(|host| host.absorption_unit),
        }
    }

    /// Why rows solved for `self` cannot be stored on the stone `now`; `None` when it is the
    /// same stone.
    #[must_use]
    pub fn refusal(&self, now: &Self) -> Option<&'static str> {
        if self.epoch != now.epoch {
            Some(OTHER_DESIGN)
        } else if self.material != now.material {
            Some(MATERIAL_CHANGED)
        } else if self.width_bits != now.width_bits {
            Some(WIDTH_CHANGED)
        } else if self.unit != now.unit {
            Some(UNITS_CHANGED)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests;
