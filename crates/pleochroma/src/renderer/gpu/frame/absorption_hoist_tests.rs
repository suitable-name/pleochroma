//! Compares identical transport with shared or deliberately reevaluated geometry.

pub fn scalar_source(source: &str) -> String {
    replace_once(
        source,
        "return false; // ABSORPTION_RECOMPUTE_GEOMETRY",
        "return true; // ABSORPTION_RECOMPUTE_GEOMETRY",
    )
}

fn replace_once(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    source.replacen(anchor, replacement, 1)
}

#[cfg(not(target_arch = "wasm32"))]
mod depth;
#[cfg(not(target_arch = "wasm32"))]
mod render;

#[cfg(not(target_arch = "wasm32"))]
fn material(zones: u8, dispersive: bool) -> crate::optics::GemMaterial {
    use crate::optics::{
        GemMaterial,
        absorption::{AbsorptionBand, AbsorptionTensor},
        dispersion::DispersionModel,
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
    };

    let mut host = GemMaterial::by_name("Tanzanite").expect("existing biaxial material");
    host.c_axis = glam::Vec3::Y;
    host.alpha_axis = Some(glam::Vec3::X);
    host.dispersion = DispersionModel::Cauchy {
        a: 1.65,
        b: if dispersive { 0.02 } else { 0.0 },
        c: 0.0,
    };
    host.biaxial_principal_dispersion = None;
    host.biaxial_delta_beta_alpha = Some(0.06);
    host.birefringence_delta = 0.18;
    let tensor = |zone: u8| {
        let i = f32::from(zone);
        let ordinary = vec![AbsorptionBand::new(525.0, 170.0, i.mul_add(0.14, 0.24))];
        let extraordinary = vec![AbsorptionBand::new(580.0, 160.0, i.mul_add(-0.09, 0.77))];
        if zone.is_multiple_of(2) {
            AbsorptionTensor::biaxial(
                ordinary,
                vec![AbsorptionBand::new(450.0, 220.0, i.mul_add(0.09, 0.52))],
                extraordinary,
            )
        } else {
            AbsorptionTensor::uniaxial(ordinary, extraordinary)
        }
    };
    host.absorption = tensor(0);
    if zones == 0 {
        return host;
    }
    host.with_zoning(ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base: ZoneAbsorption::per_mm(tensor(0)),
        zones: (1..=zones)
            .map(|zone| Zone {
                shape: ZoneShape::HalfSpace {
                    normal: glam::DVec3::X,
                    offset: f64::from(zone) / 8.0,
                },
                absorption: ZoneAbsorption::per_mm(tensor(zone)),
            })
            .collect(),
        boundary_softness_mm: 0.0,
        follows_axis: false,
    })
    .with_absorption_path_scale(1.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn oriented(material: crate::optics::GemMaterial) -> crate::optics::GemMaterial {
    use crate::optics::inclusions::{FamilyKind, InclusionSet, ResolvedFamily};

    material.with_inclusions(InclusionSet::new(&[ResolvedFamily {
        kind: FamilyKind::Needle,
        dir: glam::Vec3::Z,
        sigma: 1.25,
        p: 2,
        lobe: 0.2,
        rho: 0.1,
    }]))
}

#[cfg(not(target_arch = "wasm32"))]
fn assert_close(actual: f32, expected: f32, absolute: f32, relative: f32) {
    assert!(actual.is_finite() && expected.is_finite());
    let bound = relative.mul_add(expected.abs(), absolute);
    assert!(
        (actual - expected).abs() <= bound,
        "{actual} vs {expected}, bound {bound}"
    );
}
