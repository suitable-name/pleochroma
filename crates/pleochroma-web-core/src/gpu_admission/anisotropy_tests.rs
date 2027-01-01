use pleochroma::optics::materials::{CrystalSystem, GemMaterial};

use super::{BIAXIAL_CLASS, ISOTROPIC_CLASS, UNIAXIAL_CLASS, is_class_admitted, material_class};

#[test]
fn weak_and_degenerate_crystals_match_the_uploaded_material_class() {
    use pleochroma::renderer::{
        buffers::GpuGemMaterial,
        gpu::frame::{classify_material, material_class as renderer_class},
    };

    let mut material = GemMaterial::new_custom("weak uniaxial", 1.6, 0.0, 5.0e-5, [0.0; 3]);
    let check = |material: &GemMaterial, expected, has_biaxial| {
        let uploaded = GpuGemMaterial::encode(material).dispersion;
        assert_eq!(uploaded.is_anisotropic != 0, expected != ISOTROPIC_CLASS);
        assert_eq!(uploaded.has_biaxial_delta != 0, has_biaxial);
        assert_eq!(
            classify_material(material) & renderer_class::KIND_MASK,
            expected
        );
        assert_eq!(material_class(material), expected);
        assert_eq!(is_class_admitted(expected), expected == ISOTROPIC_CLASS);
    };
    check(&material, UNIAXIAL_CLASS, false);

    material.birefringence_delta = 0.0;
    material.biaxial_delta_beta_alpha = Some(0.0);
    check(&material, ISOTROPIC_CLASS, false);

    material.birefringence_delta = 0.04;
    material.biaxial_delta_beta_alpha = Some(0.02);
    check(&material, BIAXIAL_CLASS, true);

    material.crystal_system = CrystalSystem::Cubic;
    check(&material, ISOTROPIC_CLASS, false);
}
