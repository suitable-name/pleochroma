use super::GpuBackend;

#[test]
fn the_stand_in_and_a_disabled_backend_have_no_renderer() {
    const { assert!(!GpuBackend::BUILT_IN) };
    for backend in [GpuBackend::disabled(), GpuBackend::acquire()] {
        assert_eq!(backend.has_renderer(), GpuBackend::BUILT_IN);
    }
}

#[test]
fn the_stand_in_counts_no_renderer_and_owes_no_recovery() {
    let backend = GpuBackend::acquire();
    assert_eq!(backend.renderer_epoch(), 0);
    assert!(!backend.recovery_due());
}

#[test]
fn every_scene_has_one_key_without_kernels() {
    use super::GpuSceneRef;
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{
            materials::GemMaterial,
            raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset},
        },
    };

    let camera = Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG).expect("a valid pose");
    let diamond = GemMaterial::diamond();
    let zircon = GemMaterial::by_name("Zircon").expect("a built-in material");
    let brilliant = StandardGemCuts::standard_round_brilliant();
    let emerald = StandardGemCuts::emerald_cut();
    let key = |material, planes, width, max_bounces| {
        GpuBackend::preparation_key(&GpuSceneRef {
            camera: &camera,
            width,
            height: 8,
            planes,
            facet_finishes: &[],
            material,
            max_bounces,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            estimator: None,
            interior_extent: None,
        })
    };
    let base = key(&diamond, &brilliant, 8, 12);
    assert_eq!(key(&zircon, &brilliant, 8, 12), base);
    assert_eq!(key(&diamond, &emerald, 16, 2), base);
}

#[test]
fn the_unavailable_backend_keeps_recovery_neutral() {
    for backend in [GpuBackend::disabled(), GpuBackend::acquire()] {
        assert_eq!(backend.adapter_label(), None);
        assert!(!backend.is_lost());
        assert_eq!(backend.last_lost_reason(), None);
        assert!(backend.try_recover());
        assert_eq!(backend.adapter_label(), None);
        assert!(!backend.is_lost());
        assert_eq!(backend.last_lost_reason(), None);
    }
}
