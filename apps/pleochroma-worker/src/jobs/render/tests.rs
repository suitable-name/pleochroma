//! The slice loop and the picture of one job: slices add up to the one-shot trace, a stop
//! leaves a checkpoint the next run goes on from, the checkpoint is saved on schedule, and the
//! old behavior of the render (one-shot equality, cancel, a missing map) still holds.

use super::*;
use crate::test_support::scene;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_net::scene::SceneEnvironment;
use pleochroma_render_jobs::{ComputeChoice, StillJob, TransferChoice};
use std::{
    cell::{Cell, RefCell},
    io,
};

fn job(samples: u32, space: JobColorSpace) -> RenderJobFile {
    RenderJobFile {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        format: 1,
        token: "00".repeat(16),
        label: "test".to_owned(),
        created_at: 0,
        design: pleochroma_render_jobs::job::DesignInfo::default(),
        scene: scene(16, 16),
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr: None,
        compute: pleochroma_render_jobs::job::JobCompute {
            target: ComputeChoice::Local,
            transfer: TransferChoice::FinalPicture,
            contribute_local: false,
        },
        output: "x.png".to_owned(),
        kind: JobKind::Still(StillJob {
            samples_per_pixel: samples,
            color_space: space,
            preset_label: String::new(),
            accel: pleochroma::renderer::accel::RenderAccel::default(),
        }),
        optical_diagnostics: None,
        zoning: None,
    }
}

fn lane() -> RenderLane {
    RenderLane {
        prefer_gpu: false,
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 2,
    }
}

/// No checkpoints: nothing to resume from, nothing kept.
struct NoCheckpoints;

impl Checkpoints for NoCheckpoints {
    fn load(&self, _size: (u32, u32), _samples_total: u32) -> io::Result<Option<Checkpoint>> {
        Ok(None)
    }

    fn save(
        &self,
        _size: (u32, u32),
        _done: u32,
        _sum: &[Vec3],
        _lost: &BTreeSet<u32>,
    ) -> io::Result<()> {
        Ok(())
    }
}

/// One checkpoint kept in memory, and how often it was written.
#[derive(Default)]
struct Memory {
    held: RefCell<Option<Checkpoint>>,
    saves: Cell<u32>,
}

impl Checkpoints for Memory {
    fn load(&self, size: (u32, u32), samples_total: u32) -> io::Result<Option<Checkpoint>> {
        Ok(self.held.borrow().clone().filter(|kept| {
            kept.sum.len() == size.0 as usize * size.1 as usize && kept.done <= samples_total
        }))
    }

    fn save(
        &self,
        _size: (u32, u32),
        done: u32,
        sum: &[Vec3],
        lost: &BTreeSet<u32>,
    ) -> io::Result<()> {
        *self.held.borrow_mut() = Some(Checkpoint {
            done,
            sum: sum.to_vec(),
            lost: lost.clone(),
        });
        self.saves.set(self.saves.get() + 1);
        Ok(())
    }
}

fn hooks<'a>(
    cancel: &'a AtomicBool,
    stop: &'a AtomicBool,
    progress: &'a dyn Fn(u32),
    checkpoints: &'a dyn Checkpoints,
    save_every: u32,
) -> Hooks<'a> {
    Hooks {
        cancel,
        stop,
        progress,
        checkpoints,
        save_every,
    }
}

fn assert_same_sums(slices: &[Vec3], one_shot: &[Vec3]) {
    assert_eq!(slices.len(), one_shot.len());
    for (slice, whole) in slices.iter().zip(one_shot) {
        let tolerance = 1e-3 * (1.0 + whole.abs().max_element());
        assert!(
            (*slice - *whole).abs().max_element() <= tolerance,
            "{slice} against {whole}"
        );
    }
}

fn tray_of(scene: &SceneState) -> assets::Tray {
    assets::resolve_tray(scene, None, &AtomicBool::new(false)).unwrap()
}

#[test]
fn a_job_renders_the_same_png_as_a_one_shot_trace() {
    let job = job(5, JobColorSpace::Srgb);
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let steps = std::sync::Mutex::new(Vec::new());
    let progress = |done| steps.lock().unwrap().push(done);
    let Outcome::Done(png, note) = render_job(
        &job,
        &lane(),
        None,
        &hooks(&cancel, &stop, &progress, &NoCheckpoints, SAVE_EVERY_SLICES),
    ) else {
        panic!("the job renders");
    };
    assert_eq!(note, "", "a Path-Traced picture leaves nothing out");
    // 16 x 16 pixels: one slice covers every sample.
    assert_eq!(steps.into_inner().unwrap(), vec![5]);
    // The PNG is the tone-mapped one-shot trace of the same range.
    let sums = render_core::trace_samples_with_gpu(&GpuBackend::disabled(), &job.scene, 0, 5, 2);
    let rgba = tonemap_accumulation(16, 16, 5, &sums, ColorSpace::Srgb);
    assert_eq!(
        png,
        encode_png_with_icc(&rgba, 16, 16, ColorSpace::Srgb).unwrap()
    );
    let decoded = image::load_from_memory(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (16, 16));
}

#[test]
fn a_ray_job_renders_with_the_engine_its_file_names() {
    let mut job = job(4, JobColorSpace::Srgb);
    job.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    job.engine.ray.aa_taps = 4;
    job.format = 2;
    // The job's engine and its scene's engine are one (`RenderJobFile::validate` refuses a
    // file whose two differ), so the render reads the scene's.
    job.scene.engine = job.engine;
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let Outcome::Done(png, _note) = render_job(
        &job,
        &lane(),
        None,
        &hooks(&cancel, &stop, &|_| {}, &NoCheckpoints, SAVE_EVERY_SLICES),
    ) else {
        panic!("the Ray-Traced job renders");
    };
    let scene = job.scene;
    let sums = render_core::trace_samples(&scene, 0, 4, 1);
    let rgba = tonemap_accumulation(16, 16, 4, &sums, ColorSpace::Srgb);
    assert_eq!(
        png,
        encode_png_with_icc(&rgba, 16, 16, ColorSpace::Srgb).unwrap()
    );
}

/// The Ray-Traced notice reaches this front end.
#[test]
fn every_front_end_reports_what_ray_traced_leaves_out() {
    use pleochroma::{
        optics::{
            inclusions::spec::InclusionSpec, materials::GemMaterial,
            raytracer::surface::SurfaceScene,
        },
        renderer::engine::RenderEngine,
    };
    // Stone A: a silky sapphire, the smallest picture, one tap.
    let mut job = job(1, JobColorSpace::Srgb);
    job.scene.material = GemMaterial::sapphire();
    job.scene.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    let expected = approximation_notice(&approximations(
        &job.scene.traced_material(),
        &SurfaceScene::IDEAL,
    ))
    .expect("a silky sapphire loses features");
    assert!(expected.starts_with("Ray-Traced leaves out"), "{expected}");
    assert!(expected.contains("inclusions"), "{expected}");
    assert!(expected.contains("double refraction"), "{expected}");
    job.format = 2;
    job.engine.engine = RenderEngine::RayTraced;
    job.engine.ray.aa_taps = 1;
    job.scene.engine = job.engine;
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let run = |job: &RenderJobFile| {
        let Outcome::Done(_png, note) = render_job(
            job,
            &lane(),
            None,
            &hooks(&cancel, &stop, &|_| {}, &NoCheckpoints, SAVE_EVERY_SLICES),
        ) else {
            panic!("the job renders");
        };
        note
    };
    assert_eq!(run(&job), expected);
    // Path-Traced shows everything.
    job.engine.engine = RenderEngine::PathTraced;
    job.scene.engine = job.engine;
    assert_eq!(run(&job), "");
}

#[test]
fn a_cancelled_job_stops_before_tracing() {
    let (cancel, stop) = (AtomicBool::new(true), AtomicBool::new(false));
    assert_eq!(
        render_job(
            &job(4, JobColorSpace::Srgb),
            &lane(),
            None,
            &hooks(&cancel, &stop, &|_| {}, &NoCheckpoints, SAVE_EVERY_SLICES)
        ),
        Outcome::Cancelled
    );
}

#[test]
fn a_job_whose_map_left_the_cache_fails_with_a_sentence_never_a_studio_picture() {
    let mut job = job(2, JobColorSpace::Srgb);
    job.scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [0xCC; 32],
        width: 8,
        height: 4,
    });
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let Outcome::Failed(note) = render_job(
        &job,
        &lane(),
        None,
        &hooks(&cancel, &stop, &|_| {}, &NoCheckpoints, SAVE_EVERY_SLICES),
    ) else {
        panic!("a missing map fails the job");
    };
    assert!(note.contains("no longer on the server"), "{note}");
}

#[test]
fn slices_cover_small_pictures_in_one_step_and_large_ones_in_single_samples() {
    assert_eq!(slice_samples(16, 16), 64);
    assert_eq!(slice_samples(2000, 2000), 1);
    assert_eq!(slice_samples(1000, 1000), 4);
    assert_eq!(slice_samples(4096, 4096), 1);
}

/// Slices at an offset add up to the one-shot trace; a buffer reused from
/// one slice to the next that is not cleared would make the sums too large.
#[test]
fn slices_at_their_offsets_add_up_to_the_one_shot_trace() {
    let scene = scene(16, 16);
    // 70 samples at 16 x 16: a slice of 64 and one of 6.
    assert_eq!(slice_samples(16, 16), 64);
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let seen = RefCell::new(Vec::new());
    let progress = |done| seen.borrow_mut().push(done);
    let sum = accumulate(
        &scene,
        &tray_of(&scene),
        &lane(),
        70,
        (
            &hooks(&cancel, &stop, &progress, &NoCheckpoints, 100),
            &mut BTreeSet::new(),
        ),
    )
    .unwrap();
    assert_eq!(seen.into_inner(), vec![64, 70]);
    let one_shot = render_core::trace_samples_with_gpu(&GpuBackend::disabled(), &scene, 0, 70, 2);
    assert_same_sums(&sum, &one_shot);
}

/// One buffer serves every slice. The tracer double marks the buffer it is given; a
/// later slice that finds the mark still there was handed the same buffer, a fresh
/// `vec![ZERO; pixels]` per slice would arrive without it. Fails if `accumulate_with` allocates
/// a buffer per slice.
#[test]
fn one_buffer_serves_every_slice_of_a_render() {
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let mark = Vec3::new(1.0, 2.0, 3.0);
    let slices = RefCell::new(Vec::new());
    let mut tracer = |range: (u32, u32), part: &mut [Vec3], _: &mut BTreeSet<u32>| {
        slices
            .borrow_mut()
            .push((range, part.len(), part[0] == mark));
        part[0] = mark;
        TraceOutcome::Done
    };
    // 3 slices of 64 samples at 16 x 16.
    let sum = accumulate_with(
        (16, 16),
        192,
        (
            &hooks(&cancel, &stop, &|_| {}, &NoCheckpoints, 100),
            &mut BTreeSet::new(),
        ),
        &mut tracer,
    )
    .unwrap();
    assert_eq!(
        slices.into_inner(),
        vec![
            ((0, 64), 256, false),
            ((64, 64), 256, true),
            ((128, 64), 256, true)
        ],
        "slice ranges, the buffer's length, and whether the slice found the earlier mark"
    );
    assert_eq!(sum[0], mark * 3.0, "each slice's part is added to the sum");
}

/// A stop ends the loop at the next slice with the sum saved; the next run goes on
/// from the checkpoint, traces only what is left and reaches the same sum.
#[test]
fn a_stopped_render_saves_its_sum_and_the_next_run_goes_on_from_it() {
    let scene = scene(16, 16);
    let tray = tray_of(&scene);
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let memory = Memory::default();
    let seen = RefCell::new(Vec::new());
    // The first slice raises the stop, as a shutdown arriving while it traced would.
    let progress = |done| {
        seen.borrow_mut().push(done);
        stop.store(true, Ordering::Release);
    };
    let first = accumulate(
        &scene,
        &tray,
        &lane(),
        70,
        (
            &hooks(&cancel, &stop, &progress, &memory, 100),
            &mut BTreeSet::new(),
        ),
    );
    assert_eq!(
        first,
        Err(Outcome::Interrupted(Interruption::Saved { saved: 64 }))
    );
    assert_eq!(memory.saves.get(), 1);
    assert_eq!(
        memory.held.borrow().as_ref().map(|kept| kept.done),
        Some(64)
    );

    stop.store(false, Ordering::Release);
    seen.borrow_mut().clear();
    let progress = |done| seen.borrow_mut().push(done);
    let sum = accumulate(
        &scene,
        &tray,
        &lane(),
        70,
        (
            &hooks(&cancel, &stop, &progress, &memory, 100),
            &mut BTreeSet::new(),
        ),
    )
    .unwrap();
    // Only the last 6 samples were traced the second time.
    assert_eq!(seen.into_inner(), vec![70]);
    let one_shot = render_core::trace_samples_with_gpu(&GpuBackend::disabled(), &scene, 0, 70, 2);
    assert_same_sums(&sum, &one_shot);
}

/// Fails if a job picture that lost light gets no note, or a clean one gets
/// one.
#[test]
fn a_job_that_lost_light_says_so_in_its_note() {
    let mut lost = BTreeSet::new();
    assert_eq!(solve_note(&lost), None);
    lost.extend([5, 9]);
    assert_eq!(
        solve_note(&lost).as_deref(),
        Some("2 pixel(s) are missing light because a crystal boundary solve failed.")
    );
}

/// A stop before any slice was traced has nothing to save.
#[test]
fn a_stop_before_the_first_slice_saves_nothing_and_reports_no_samples() {
    let scene = scene(16, 16);
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(true));
    let memory = Memory::default();
    let result = accumulate(
        &scene,
        &tray_of(&scene),
        &lane(),
        70,
        (
            &hooks(&cancel, &stop, &|_| {}, &memory, 100),
            &mut BTreeSet::new(),
        ),
    );
    assert_eq!(
        result,
        Err(Outcome::Interrupted(Interruption::Saved { saved: 0 }))
    );
    assert_eq!(memory.saves.get(), 0);
}

/// A checkpoint whose write is overtaken by a cancel.
struct CancelsWhileSaving<'a>(&'a AtomicBool);

impl Checkpoints for CancelsWhileSaving<'_> {
    fn load(&self, _size: (u32, u32), _samples_total: u32) -> io::Result<Option<Checkpoint>> {
        Ok(None)
    }

    fn save(
        &self,
        _size: (u32, u32),
        _done: u32,
        _sum: &[Vec3],
        _lost: &BTreeSet<u32>,
    ) -> io::Result<()> {
        self.0.store(true, Ordering::Release);
        Err(io::Error::other("the disk is full"))
    }
}

/// A cancel that arrives while the stop save runs wins over the
/// interruption. Fails when the stop path does not look at the cancel flag again.
#[test]
fn a_cancel_during_the_stop_save_cancels_the_job() {
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let progress = |_| stop.store(true, Ordering::Release);
    let checkpoints = CancelsWhileSaving(&cancel);
    let result = accumulate_with(
        (16, 16),
        128,
        (
            &hooks(&cancel, &stop, &progress, &checkpoints, 100),
            &mut BTreeSet::new(),
        ),
        &mut |_, _, _| TraceOutcome::Done,
    );
    assert_eq!(result, Err(Outcome::Cancelled));
}

/// The sum is saved every few slices while the render runs, not at the end and not
/// only at a stop.
#[test]
fn the_sum_is_saved_every_few_slices_while_the_render_runs() {
    let scene = scene(16, 16);
    let (cancel, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let memory = Memory::default();
    // 200 samples: slices of 64, 64, 64 and 8; a save after every second slice.
    accumulate(
        &scene,
        &tray_of(&scene),
        &lane(),
        200,
        (
            &hooks(&cancel, &stop, &|_| {}, &memory, 2),
            &mut BTreeSet::new(),
        ),
    )
    .unwrap();
    assert_eq!(memory.saves.get(), 1);
    assert_eq!(
        memory.held.borrow().as_ref().map(|kept| kept.done),
        Some(128)
    );
}

/// A zoned scene is refused as a server job and nothing is stored. The same
/// scene without zones is accepted. Fails when the shape check lets zones through.
#[test]
fn a_zoned_submission_is_refused_as_a_server_job_and_stores_nothing() {
    use crate::jobs::tests::{respond, service, submit};
    use pleochroma_net::messages::{JobRequest, JobResponse, error_codes};

    let (service, _dir) = service("zoned-refused");
    let mut zoned = submit(1, SceneEnvironment::Studio);
    if let JobRequest::Submit(request) = &mut zoned {
        request.scene.material.zoning = Some(ZonedAbsorption::new(ZoneAbsorption::per_mm(
            AbsorptionTensor::isotropic(vec![]),
        )));
    }
    let answer = respond(&service, "alice", zoned);
    assert!(
        matches!(&answer, JobResponse::Error(error) if error.code == error_codes::VALIDATION_FAILED),
        "{answer:?}"
    );
    assert_eq!(service.store().list("alice"), []);
    let plain = respond(&service, "alice", submit(2, SceneEnvironment::Studio));
    assert!(matches!(plain, JobResponse::Accepted(_)), "{plain:?}");
}

/// The zones a job file carries beside its scene are not merged into the scene (a
/// submission with zones is refused, so a stored job has none).
#[test]
fn the_zoning_beside_a_jobs_scene_is_not_merged_into_it() {
    let mut job = job(2, JobColorSpace::Srgb);
    job.zoning = Some(ZonedAbsorption::new(ZoneAbsorption::per_mm(
        AbsorptionTensor::isotropic(vec![]),
    )));
    assert!(scene_of(&job).material.zoning.is_none());
}
