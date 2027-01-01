//! Test fixtures for the remote guard.

use glam::Vec3;
use pleochroma::optics::{
    inclusions::{
        CrystalDir, CrystalFrame, Family, FamilyKind,
        bragg::{BraggParams, BraggStructure},
    },
    materials::GemMaterial,
};

/// A custom material with silk and a play-of-color structure whose lattice normal is half a unit
/// long. The wire record holds a normal that is zero or a unit vector only
/// (`MaterialInclusions::validate`, the rule the worker's decoder applies), so
/// `MaterialInclusions::of_material` gives `None` for it: the stone scatters locally, and no
/// remote may trace it.
#[must_use]
pub fn material_with_unwireable_inclusions() -> GemMaterial {
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    let structure = BraggStructure {
        normal: Vec3::new(0.0, 0.5, 0.0),
        ..BraggStructure::new(BraggParams {
            seed: 1,
            cell_size: 0.2,
            lambda_range_nm: (450.0, 650.0),
            purity: 0.05,
            coverage: 0.8,
            peak_reflectance: 0.5,
            mosaic: 0.05,
            normal: Vec3::Y,
        })
    };
    let set = CrystalFrame::new(Vec3::Y, Some(Vec3::X))
        .resolve(&families)
        .with_structure(structure);
    GemMaterial::new_custom("Unwireable", 1.56, 0.012, 0.008, [0.0; 3]).with_inclusions(set)
}
