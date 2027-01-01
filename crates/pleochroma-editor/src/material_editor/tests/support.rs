//! Shared fixtures for the material editor tests.

use pleochroma::optics::{
    dispersion::DispersionModel,
    inclusions::{
        CrystalDir, Family, FamilyKind,
        bragg::{StructureKind, StructurePattern, StructureSpec},
    },
};
use pleochroma_cut_core::material::{
    CustomStructure, PerAxisDispersion, custom_structure_to_json, inclusion_families_to_json,
    per_axis_dispersion_to_json,
};

use super::super::{LibraryMaterialRecord, absorption_rgb_for_color_index};

/// One row of the expected template table, copied from the desktop dialog's template values.
pub(super) struct ExpectedTemplate {
    pub(super) label: &'static str,
    pub(super) name: &'static str,
    pub(super) refractive_index: f32,
    pub(super) dispersion: f32,
    pub(super) birefringence: f32,
    pub(super) color_index: i32,
    pub(super) crystal_system_index: i32,
    pub(super) optical_character_index: i32,
    pub(super) biaxial_delta: Option<f32>,
}

pub(super) const EXPECTED_TEMPLATES: [ExpectedTemplate; 12] = [
    ExpectedTemplate {
        label: "Custom",
        name: "Custom Diamond",
        refractive_index: 2.417,
        dispersion: 0.0256,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: 7,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Cubic Zirconia",
        name: "Custom CZ",
        refractive_index: 2.160,
        dispersion: 0.0346,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Diamond",
        name: "Custom Diamond",
        refractive_index: 2.417,
        dispersion: 0.0256,
        birefringence: 0.0,
        color_index: 0,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Emerald",
        name: "Custom Emerald",
        refractive_index: 1.577,
        dispersion: 0.0082,
        birefringence: -0.006,
        color_index: 3,
        crystal_system_index: 2,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Quartz",
        name: "Custom Quartz",
        refractive_index: 1.544,
        dispersion: 0.0078,
        birefringence: 0.009,
        color_index: 0,
        crystal_system_index: 3,
        optical_character_index: 1,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Ruby",
        name: "Custom Ruby",
        refractive_index: 1.768,
        dispersion: 0.0106,
        birefringence: -0.008,
        color_index: 2,
        crystal_system_index: 3,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Sapphire",
        name: "Custom Sapphire",
        refractive_index: 1.768,
        dispersion: 0.0106,
        birefringence: -0.008,
        color_index: 1,
        crystal_system_index: 3,
        optical_character_index: 2,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Spinel",
        name: "Custom Spinel",
        refractive_index: 1.718,
        dispersion: 0.0118,
        birefringence: 0.0,
        color_index: 6,
        crystal_system_index: 0,
        optical_character_index: 0,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Synthetic Moissanite",
        name: "Custom Moissanite",
        refractive_index: 2.650,
        dispersion: 0.0635,
        birefringence: 0.043,
        color_index: 0,
        crystal_system_index: 2,
        optical_character_index: 1,
        biaxial_delta: None,
    },
    ExpectedTemplate {
        label: "Tanzanite",
        name: "Custom Tanzanite",
        refractive_index: 1.691,
        dispersion: 0.0174,
        birefringence: 0.013,
        color_index: 4,
        crystal_system_index: 4,
        optical_character_index: 3,
        biaxial_delta: Some(0.0070),
    },
    ExpectedTemplate {
        label: "Topaz",
        name: "Custom Topaz",
        refractive_index: 1.620,
        dispersion: 0.0082,
        birefringence: 0.008,
        color_index: 8,
        crystal_system_index: 4,
        optical_character_index: 3,
        biaxial_delta: Some(0.0024),
    },
    ExpectedTemplate {
        label: "Zircon",
        name: "Custom Zircon",
        refractive_index: 1.950,
        dispersion: 0.0226,
        birefringence: 0.059,
        color_index: 7,
        crystal_system_index: 1,
        optical_character_index: 1,
        biaxial_delta: None,
    },
];

fn family() -> Family {
    Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 0,
        lobe: 0.1,
        rho: 0.3,
    }
}

fn structure() -> CustomStructure {
    CustomStructure {
        kind: Some(StructureKind::Opal),
        spec: StructureSpec {
            pattern: StructurePattern::Harlequin,
            seed: 12345,
            size: None,
            color_low_nm: 440.0,
            color_high_nm: 680.0,
            purity: 0.05,
            coverage: 0.8,
        },
    }
}

/// A stored biaxial record with every section a dialog may not draw set.
pub(super) fn stored_record() -> LibraryMaterialRecord {
    let alpha = DispersionModel::Cauchy {
        a: 1.689,
        b: 0.007,
        c: 0.0,
    };
    let gamma = DispersionModel::Cauchy {
        a: 1.703,
        b: 0.008,
        c: 0.0,
    };
    LibraryMaterialRecord {
        name: "Custom Tanzanite".to_string(),
        refractive_index: 1.691,
        dispersion: 0.0174,
        birefringence: 0.013,
        absorption_rgb: absorption_rgb_for_color_index(4),
        crystal_system: Some("Orthorhombic".to_string()),
        optical_character: Some("BiaxialPositive".to_string()),
        biaxial_delta_beta_alpha: Some(0.0070),
        per_axis_dispersion_json: per_axis_dispersion_to_json(&PerAxisDispersion::Biaxial([
            alpha, gamma,
        ])),
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.5),
        c_axis_second_azimuth_deg: Some(10.0),
        inclusion_families_json: inclusion_families_to_json(&[family()]),
        structure_json: custom_structure_to_json(&structure()),
        gem_data_json: Some(r#"{"mohs":[7.0,7.5]}"#.to_string()),
    }
}
