//! What a preparation is remembered for: the kernels and the HDR map of one device.

use super::super::*;
use super::{Needs, Next, Prepared, next_step, remembers};
use crate::bridge::render_thread::handover::{Arrival, handover};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{BACKDROP_GREY, DEFAULT_FOV_DEG, LightingPreset},
    renderer::{env_map::EnvironmentMap, gpu_backend::GpuPreparationKey},
};
use std::sync::{Arc, atomic::Ordering, mpsc};

/// What the frames of these tests borrow: a diamond brilliant.
pub(super) struct Scene {
    planes: Vec<GpuFacetPlane>,
    material: GemMaterial,
    camera: Camera,
}

impl Scene {
    pub(super) fn new() -> Self {
        Self {
            planes: StandardGemCuts::standard_round_brilliant(),
            material: GemMaterial::diamond(),
            camera: Camera::new(0.0, 0.0, 5.0, DEFAULT_FOV_DEG)
                .expect("a fixed pose is a valid camera"),
        }
    }

    /// An 8 x 8 frame over the grey tray.
    pub(super) fn frame(&self) -> BackendFrame<'_> {
        BackendFrame {
            width: 8,
            height: 8,
            yaw: 0.0,
            pitch: 0.0,
            distance: 5.0,
            camera: &self.camera,
            planes: &self.planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &[],
            material: &self.material,
            max_bounces: 1,
            environment: LightingPreset::RingLights
                .studio(1.0, 0.85, 0.95)
                .with_backdrop(BACKDROP_GREY),
            spp: 1,
            sample_offset: 0,
            scene_generation: None,
        }
    }
}

/// A viewport prepared for `frame` whose later preparations do no work.
fn prepared_viewport(frame: &BackendFrame<'_>) -> ViewportGpu {
    let mut viewport = ViewportGpu::without_card();
    viewport.warmup.cancel.store(true, Ordering::Release);
    viewport.warmup.prepared.add(Needs::of(frame), 0);
    viewport
}

#[test]
fn only_a_new_kernel_or_map_needs_a_new_preparation() {
    let scene = Scene::new();
    let first = scene.frame();
    let mut gpu = prepared_viewport(&first);
    let emerald = StandardGemCuts::emerald_cut();
    let studio = |exposure, yaw, backdrop| {
        LightingPreset::RingLights
            .studio(exposure, yaw, 0.95)
            .with_backdrop(backdrop)
    };
    let changed = [
        BackendFrame { width: 16, ..first },
        BackendFrame {
            environment: studio(2.0, 0.85, BACKDROP_GREY),
            ..first
        },
        BackendFrame {
            environment: studio(1.0, 1.2, BACKDROP_GREY),
            ..first
        },
        BackendFrame {
            distance: 7.0,
            ..first
        },
        BackendFrame {
            environment: studio(1.0, 0.85, 0.6),
            ..first
        },
        BackendFrame {
            planes: &emerald,
            ..first
        },
        BackendFrame { spp: 8, ..first },
    ];
    for (index, frame) in changed.iter().enumerate() {
        assert!(gpu.poll_preparation(frame), "frame {index}");
        assert!(gpu.warmup.task.is_none(), "frame {index}");
    }

    let map = EnvironmentMap::uniform(2, 2, [1.0; 3]);
    let lit = BackendFrame {
        environment: EnvironmentSource::hdr(&map),
        ..first
    };
    assert!(!gpu.poll_preparation(&lit));
    assert!(gpu.warmup.task.is_some());

    #[cfg(feature = "gpu")]
    {
        use pleochroma::optics::raytracer::environment::TrayMirror;
        let zircon = GemMaterial::by_name("Zircon").expect("a built-in material");
        let mirrored = studio(1.0, 0.85, BACKDROP_GREY)
            .with_tray_mirror(TrayMirror::new(-0.3, 0.04));
        let kernels = [
            BackendFrame {
                material: &zircon,
                ..first
            },
            BackendFrame {
                environment: mirrored,
                ..first
            },
            BackendFrame {
                max_bounces: 12,
                ..first
            },
        ];
        for (index, frame) in kernels.iter().enumerate() {
            let mut gpu = prepared_viewport(&first);
            assert!(!gpu.poll_preparation(frame), "kernel {index}");
            assert!(gpu.warmup.task.is_some(), "kernel {index}");
        }
    }
}

fn needs(hdr_map: Option<usize>) -> Needs {
    Needs {
        kernels: GpuPreparationKey::default(),
        hdr_map,
    }
}

/// The needs of the brilliant in another material, whose kernel is another one.
#[cfg(feature = "gpu")]
fn zircon_needs() -> Needs {
    let scene = Scene::new();
    let zircon = GemMaterial::by_name("Zircon").expect("a built-in material");
    Needs::of(&BackendFrame {
        material: &zircon,
        ..scene.frame()
    })
}

#[test]
fn a_kernel_prepared_once_stays_prepared() {
    let mut prepared = Prepared::default();
    assert!(!prepared.covers(needs(None), 0));
    prepared.add(needs(None), 0);
    assert!(prepared.covers(needs(None), 0));
    assert!(!prepared.covers(needs(Some(1)), 0));
    prepared.add(needs(Some(1)), 0);
    assert!(prepared.covers(needs(None), 0));
    assert!(prepared.covers(needs(Some(1)), 0));
    assert!(!prepared.covers(needs(Some(2)), 0));
    prepared.add(needs(None), 0);
    assert!(prepared.covers(needs(Some(1)), 0));
    assert_eq!(prepared.kernels.len(), 1);

    #[cfg(feature = "gpu")]
    {
        prepared.add(zircon_needs(), 0);
        assert!(prepared.covers(needs(None), 0));
        assert!(prepared.covers(zircon_needs(), 0));
        assert_eq!(prepared.kernels.len(), 2);
    }
}

#[test]
fn a_preparation_in_flight_is_not_ready_whatever_the_frame() {
    let scene = Scene::new();
    let frame = scene.frame();
    let map = EnvironmentMap::uniform(2, 2, [1.0; 3]);
    let other = BackendFrame {
        environment: EnvironmentSource::hdr(&map),
        ..frame
    };
    let mut viewport = ViewportGpu::without_card();
    viewport.warmup.prepared.add(Needs::of(&frame), 0);
    let (release, wait) = mpsc::channel::<()>();
    let (sender, task) = handover(Arc::clone(viewport.wake()));
    let other_needs = Needs::of(&other);
    let helper = std::thread::spawn(move || {
        let _ = wait.recv();
        sender.send((other_needs, Arc::new(GpuBackend::disabled())));
    });
    viewport.warmup.task = Some(task);
    for _ in 0..50 {
        assert!(
            !viewport.poll_preparation(&frame),
            "the task has not finished"
        );
    }

    release.send(()).expect("the task waits for the release");
    helper.join().expect("the task ends");
    let task = viewport.warmup.task.take().expect("the task is held");
    let Arrival::Ready((landed, backend)) = task.poll() else {
        panic!("the task has sent its result");
    };
    viewport.card.preparing = true;
    viewport.land_preparation(landed, backend);
    assert!(viewport.poll_preparation(&frame));
    assert!(viewport.poll_preparation(&other));
    assert!(!viewport.card.preparing);
    assert_eq!(viewport.status_message(), None);
}

#[test]
fn a_new_device_is_prepared_again_and_a_lost_one_beside_the_picture() {
    for covered in [false, true] {
        assert_eq!(next_step(true, true, covered), Next::Prepare);
        assert_eq!(next_step(true, false, covered), Next::Ready);
    }
    for due in [false, true] {
        assert_eq!(next_step(false, due, true), Next::Ready);
        assert_eq!(next_step(false, due, false), Next::Prepare);
    }

    #[cfg(feature = "gpu")]
    {
        let (a, b) = (needs(None), zircon_needs());
        let mut prepared = Prepared::default();
        prepared.add(a, 0);
        prepared.add(b, 0);
        assert!(prepared.covers(a, 0));
        assert!(!prepared.covers(a, 1));
        prepared.add(b, 1);
        assert!(!prepared.covers(a, 1));
        assert!(prepared.covers(b, 1));
        assert_eq!(prepared.kernels.len(), 1);
    }

    for (lost, cancelled) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(remembers(lost, cancelled), !lost && !cancelled);
    }
    for (explicit, lost) in [(false, false), (false, true), (true, false), (true, true)] {
        assert_eq!(waits_for_card(explicit, lost), explicit && !lost);
    }
}
