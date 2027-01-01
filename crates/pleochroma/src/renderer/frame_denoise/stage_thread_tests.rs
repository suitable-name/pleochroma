//! Worker counts of the guide, copy, filter and tone-map stages, from the calling thread and
//! from a freshly spawned one.

use super::*;
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::raytracer::Camera,
    renderer::{
        guide_pass::{GuideBuffers, GuideRun, generate_guide_buffers_into_geom_threads},
        thread_audit::{Stage, WorkAudit},
    },
};
use std::{num::NonZero, thread};

/// The bytes of one run: the guide channels and the denoised frame.
#[derive(Debug, PartialEq)]
struct Picture {
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet_id: Vec<i32>,
    path_sig: Vec<u32>,
    rgba: Vec<u8>,
}

/// The fixed scene of one frame size.
struct Scene {
    width: u32,
    height: u32,
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    accum: Vec<Vec3>,
}

impl Scene {
    fn new(width: u32, height: u32) -> Self {
        let pixels = (width * height) as usize;
        Self {
            width,
            height,
            camera: Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera"),
            planes: StandardGemCuts::standard_round_brilliant(),
            accum: (0..pixels)
                .map(|i| Vec3::new((i % 31) as f32, (i % 19) as f32, (i % 13) as f32) * 0.03)
                .collect(),
        }
    }

    const fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    fn guides(&self, threads: usize) -> GuideBuffers {
        let mut out = GuideBuffers::miss(self.width, self.height);
        assert!(generate_guide_buffers_into_geom_threads(
            self.width,
            self.height,
            &self.camera,
            StoneGeometry::planes_only(&self.planes),
            GuideRun {
                n_d: 2.417,
                threads,
                cancel: &AtomicBool::new(false),
            },
            &mut out,
        ));
        out
    }

    fn frame(&self, guides: &GuideBuffers, threads: usize) -> Vec<u8> {
        let mut rgba = vec![0u8; self.pixels() * 4];
        assert!(
            denoise_and_tonemap_frame_with_params_threads_into_cancellable(
                FirstHitSnapshot {
                    width: self.width,
                    height: self.height,
                    current_sample_count: 3,
                    accum_buffer: &self.accum,
                    first_hit_depth: &guides.depth,
                    first_hit_normal: &guides.normal,
                    first_hit_facet_id: &guides.facet_id,
                    first_hit_path_sig: &guides.path_sig,
                },
                &mut DenoiseScratch {
                    denoiser: &mut AtrousDenoiser::new(),
                    avg_color_buf: &mut Vec::new(),
                    filtered_buf: &mut Vec::new(),
                },
                &AtrousParams {
                    num_passes: 2,
                    ..AtrousParams::default()
                },
                threads,
                &mut rgba,
                &AtomicBool::new(false),
            )
        );
        rgba
    }
}

/// The workers each stage may use for `threads` threads on a `height`-row, `pixels`-pixel
/// frame, and the bands the filter splits it into: guide and tone-map chunks are at least 4096
/// pixels, the input copy gives a thread at least 65536 texels, the filter has four bands per
/// thread.
fn caps(threads: usize, height: usize, pixels: usize) -> ([(Stage, usize); 4], usize) {
    let bands = if threads <= 1 {
        1
    } else {
        height.div_ceil(height.div_ceil((threads * 4).min(height)))
    };
    let guide = threads.min(height).min((pixels / 4096).max(1));
    let copy = threads.min((pixels / 65_536).max(1));
    let tonemap = pixels.div_ceil(pixels.div_ceil(threads).max(4096));
    (
        [
            (Stage::Guide, guide),
            (Stage::DenoiseCopy, copy),
            (Stage::DenoiseFilter, threads.min(bands)),
            (Stage::Tonemap, tonemap),
        ],
        bands,
    )
}

/// Runs every stage under an audit on the current thread and checks its workers and ranges.
fn audited(scene: &Scene, requested: usize, threads: usize) -> Picture {
    let height = scene.height as usize;
    let pixels = scene.pixels();
    let (stages, bands) = caps(threads, height, pixels);
    let guides = scene.guides(1);
    let expected_rgba = scene.frame(&guides, 1);
    let mut made_guides = None;
    let mut made_rgba = None;
    for (stage, workers) in stages {
        let audit = if stage == Stage::Guide {
            let (out, audit) = WorkAudit::capture(stage, workers, None, || scene.guides(requested));
            made_guides = Some(out);
            audit
        } else {
            let (rgba, audit) =
                WorkAudit::capture(stage, workers, None, || scene.frame(&guides, requested));
            assert_eq!(rgba, expected_rgba, "{requested} threads");
            made_rgba = Some(rgba);
            audit
        };
        let (extent, phases) = match stage {
            Stage::Guide => (height, 1),
            Stage::DenoiseCopy | Stage::Tonemap => (pixels, 1),
            Stage::DenoiseFilter => (height, 2),
        };
        // Nonempty workers equal the cap, and their ranges are disjoint and complete.
        audit.assert_exact_partitions(extent, phases);
        if stage == Stage::Guide {
            // The calling thread is one of the workers.
            let spawned = workers - 1;
            assert_eq!(audit.installed_workers(), spawned, "guide helpers started");
        }
        if stage == Stage::DenoiseFilter {
            for phase in 0..phases {
                assert_eq!(audit.partitions_in_phase(phase), bands, "filter bands");
            }
        }
    }
    let out = made_guides.expect("the guide stage ran");
    Picture {
        depth: out.depth,
        normal: out.normal,
        facet_id: out.facet_id,
        path_sig: out.path_sig,
        rgba: made_rgba.expect("the frame stages ran"),
    }
}

#[test]
fn a_refused_helper_changes_no_result() {
    let scene = Scene::new(512, 385);
    let run = || {
        let guides = scene.guides(3);
        let bits = |values: &[Vec3]| {
            values
                .iter()
                .map(|v| v.to_array().map(f32::to_bits))
                .collect::<Vec<_>>()
        };
        (
            guides.depth.iter().map(|d| d.to_bits()).collect::<Vec<_>>(),
            bits(&guides.normal),
            guides.facet_id,
            guides.path_sig,
        )
    };
    let expected = run();
    let refused = crate::share_out::refuse_helpers(0);
    assert_eq!(run(), expected);
    assert_eq!(refused.refused(), 1);
}

/// The thread count is the argument on a freshly spawned caller
/// as on the initiating thread. Fails when a stage drops the argument on either caller (more
/// or fewer workers or bands than the request allows), although the bytes stay equal.
#[test]
fn a_fresh_caller_gets_the_same_stage_worker_counts_as_the_initiating_thread() {
    let machine = thread::available_parallelism().map_or(8, NonZero::get);
    // Large enough for three workers in every stage; the small frame stays inline except for
    // the filter, which has no pixel floor.
    for scene in [Scene::new(512, 385), Scene::new(63, 65)] {
        let mut reference: Option<Picture> = None;
        for requested in [1, 3, 0] {
            let threads = if requested == 0 { machine } else { requested };
            let here = audited(&scene, requested, threads);
            let spawned = thread::scope(|scope| {
                scope
                    .spawn(|| audited(&scene, requested, threads))
                    .join()
                    .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
            });
            assert_eq!(here, spawned, "{requested} threads");
            let first = reference.get_or_insert(spawned);
            assert_eq!(&here, first, "{requested} threads");
        }
    }
    let (large, _) = caps(3, 385, 512 * 385);
    assert!(large.iter().all(|&(_, workers)| workers == 3));
}
