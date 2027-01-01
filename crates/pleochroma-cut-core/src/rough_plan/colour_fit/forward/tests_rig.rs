//! Tests of the forward tracer for the alpha photo features: per-view constants,
//! the disk cache and what the docs state about the records and the threads.

use std::{
    io::{self, Read, Write},
    sync::atomic::AtomicBool,
};

use glam::{DQuat, DVec2, DVec3};
use pleochroma::optics::dispersion::DispersionModel;

use super::{
    ForwardInput, ForwardOptions, ForwardRecords, StoneIndex, SurfaceMap, ViewTraceInput, cache,
    lighting::{RigLighting, ViewFrame, light_builds},
    parallel::thread_count,
    status,
    tests::cube_fixture,
    trace_rig,
};
use crate::rough_plan::{
    locate::{
        InclusionShell, Projection, RigProfile, Rigid, ViewPose, box_mesh, rig::pose_builds,
        sphere_shell,
    },
    photometry::{PixelMask, WorkingGrid, flag},
};

/// What one single-thread trace of the dispersive cube built, by the counters of the constants:
/// `(quaternions, camera bases, panel axes, camera rays)`, and the samples the records report.
fn constants_built(samples: usize) -> ((u64, u64, u64, u64), u64) {
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    fixture.index = StoneIndex::Dispersion(DispersionModel::Sellmeier1 { b1: 1.2, c1: 0.01 });
    fixture.options = ForwardOptions {
        samples,
        bins: 4,
        trace_dispersion: true,
        max_sample_factor: 1,
        threads: 1,
        ..ForwardOptions::default()
    };
    let (quats, bases) = pose_builds();
    let (axes, rays) = light_builds();
    let records = fixture.trace();
    assert_eq!(records.spectral.traced_bins, 4, "every bin is traced");
    let (quats_after, bases_after) = pose_builds();
    let (axes_after, rays_after) = light_builds();
    (
        (
            quats_after - quats,
            bases_after - bases,
            axes_after - axes,
            rays_after - rays,
        ),
        records.stats.samples,
    )
}

/// The quaternion of the alignment, the camera basis and the panel axes are built once per
/// view, not once per path: the numbers built do not grow with the samples. The camera ray of a
/// sample is built once for all wavelength bins: one ray per sample, not one per (sample, bin).
#[test]
fn the_per_view_constants_are_built_once_and_the_camera_ray_once_per_sample() {
    let (few, few_samples) = constants_built(8);
    let (many, many_samples) = constants_built(64);
    assert!(
        many_samples >= 4 * few_samples && few_samples > 0,
        "the second trace takes more samples ({few_samples} against {many_samples})"
    );
    assert_eq!(
        (few.0, few.1, few.2),
        (many.0, many.1, many.2),
        "quaternions, camera bases and panel axes grew with the number of paths"
    );
    assert_eq!(few.3, few_samples, "one camera ray per sample, not per bin");
    assert_eq!(
        many.3, many_samples,
        "one camera ray per sample, not per bin"
    );
}

/// The trace's per-view constants are the arithmetic of the locate rig, not a
/// copy of it. A `ViewFrame` gives the very bits of `ViewPose::pixel_ray` and `project` for a
/// pinhole and an orthographic view (and the `None` of a point behind a pinhole camera), and
/// the `RigidFrame` of the trace gives the bits of the quaternion formulas written out here.
#[test]
fn the_trace_frames_give_the_bits_of_the_pose_and_the_rigid() {
    let up = DVec3::Z;
    let views = vec![
        ViewPose::look_at(
            "pinhole",
            DVec3::new(-60.0, 30.0, 20.0),
            DVec3::new(1.0, 2.0, 0.5),
            up,
            Projection::Pinhole { focal_px: 2100.0 },
            [640, 480],
        ),
        ViewPose::look_at(
            "ortho",
            DVec3::new(40.0, -70.0, 15.0),
            DVec3::ZERO,
            up,
            Projection::Orthographic { px_per_mm: 12.5 },
            [640, 480],
        ),
    ];
    let rig = RigProfile::new("frames", views.clone(), 1.5);
    let lighting = RigLighting::uniform_surround();
    let bits3 = |v: DVec3| v.to_array().map(f64::to_bits);
    let bits2 = |v: DVec2| v.to_array().map(f64::to_bits);
    let points = [
        DVec3::new(0.3, -1.2, 2.2),
        DVec3::new(-7.0, 4.0, 1.0),
        DVec3::new(-200.0, 90.0, 60.0),
    ];
    for (index, pose) in views.iter().enumerate() {
        let frame = ViewFrame::new(&rig, &lighting, index).expect("the view exists");
        for pixel in [DVec2::new(320.0, 240.0), DVec2::new(13.5, 401.25)] {
            let (origin, dir) = pose.pixel_ray(pixel);
            let (frame_origin, frame_dir) = frame.pixel_ray(pixel);
            assert_eq!(bits3(origin), bits3(frame_origin), "{} origin", pose.name);
            assert_eq!(bits3(dir), bits3(frame_dir), "{} direction", pose.name);
        }
        for point in points {
            assert_eq!(
                pose.project(point).map(bits2),
                frame.project(point).map(bits2),
                "{} projects {point}",
                pose.name
            );
        }
    }
    // The last point lies behind the pinhole camera: both give `None`.
    assert!(views[0].project(points[2]).is_none());

    // The same arithmetic written out here, independent of `CameraFrame`: a reordering of an
    // operation in `rig.rs` changes the bits and fails this.
    for pose in &views {
        let forward = DVec3::from_array(pose.forward).normalize();
        let raw_up = DVec3::from_array(pose.up);
        let up = (raw_up - forward * raw_up.dot(forward)).normalize();
        let right = forward.cross(up);
        let down = forward.cross(right);
        let position = DVec3::from_array(pose.position);
        let principal = DVec2::from_array(pose.principal_point);
        for pixel in [DVec2::new(320.0, 240.0), DVec2::new(13.5, 401.25)] {
            let offset = pixel - principal;
            let lateral = right * offset.x + down * offset.y;
            let (origin, dir) = match pose.projection {
                Projection::Pinhole { focal_px } => {
                    (position, (lateral + forward * focal_px).normalize())
                }
                Projection::Orthographic { px_per_mm } => (position + lateral / px_per_mm, forward),
            };
            let (got_origin, got_dir) = pose.pixel_ray(pixel);
            assert_eq!(bits3(got_origin), bits3(origin), "{} origin", pose.name);
            assert_eq!(bits3(got_dir), bits3(dir), "{} direction", pose.name);
        }
        for point in points {
            let rel = point - position;
            let lateral = DVec2::new(rel.dot(right), rel.dot(down));
            let expected = match pose.projection {
                Projection::Pinhole { focal_px } => {
                    let depth = rel.dot(forward);
                    (depth > 1e-9).then(|| principal + lateral * (focal_px / depth))
                }
                Projection::Orthographic { px_per_mm } => Some(principal + lateral * px_per_mm),
            };
            assert_eq!(
                pose.project(point).map(bits2),
                expected.map(bits2),
                "{} projects {point}",
                pose.name
            );
        }
    }
}

/// The `RigidFrame` of the trace gives the bits of the quaternion
/// formulas written out here.
#[test]
fn the_rigid_frame_gives_the_bits_of_the_quaternion_formulas() {
    let bits3 = |v: DVec3| v.to_array().map(f64::to_bits);
    let points = [
        DVec3::new(0.3, -1.2, 2.2),
        DVec3::new(-7.0, 4.0, 1.0),
        DVec3::new(-200.0, 90.0, 60.0),
    ];
    let rigid = Rigid {
        rotation: [0.3, -0.5, 0.2],
        translation: [4.0, -3.0, 1.5],
    };
    let quat = DQuat::from_scaled_axis(DVec3::from_array(rigid.rotation));
    let translation = DVec3::from_array(rigid.translation);
    let frame = rigid.frame();
    for p in points {
        assert_eq!(bits3(frame.to_rig(p)), bits3(quat * p + translation));
        assert_eq!(bits3(frame.dir_to_rig(p)), bits3(quat * p));
        assert_eq!(
            bits3(frame.to_mesh(p)),
            bits3(quat.inverse() * (p - translation))
        );
        assert_eq!(bits3(frame.dir_to_mesh(p)), bits3(quat.inverse() * p));
        assert_eq!(bits3(rigid.to_rig(p)), bits3(frame.to_rig(p)));
        assert_eq!(bits3(rigid.to_mesh(p)), bits3(frame.to_mesh(p)));
    }
}

/// The holder's grazing tolerance is one convention. The forward model's
/// `RigLighting::blocked` and the mask's `holder_in_front` both ask `RoughMesh::blocks_ray`,
/// whose `t_min` is `RoughMesh::ray_eps` (1e-7 of the holder's diagonal): a ray that starts
/// within it of a face does not hit that face, one that starts further away does. The cases
/// are a ray standing on a face and leaving it, a ray half an eps before a face (the face is
/// skipped, the far face is the first hit), and a ray two eps before it (the near face blocks).
#[test]
fn the_holder_tolerance_is_one_convention_for_the_forward_model_and_the_mask() {
    let holder = box_mesh(DVec3::splat(1.0)).expect("a box");
    let eps = holder.ray_eps();
    assert!(
        1e-7_f64.mul_add(-(2.0 * 3.0_f64.sqrt()), eps).abs() < 1e-18,
        "{eps}"
    );
    let lighting = RigLighting::uniform_surround().with_holder(holder.clone());
    let cases = [
        // Standing on the near face, leaving it: nothing ahead.
        (DVec3::new(-1.0, 0.0, 0.0), DVec3::NEG_X, 100.0, false),
        // Half an eps before the near face: that face is skipped, the far face is at 2 + eps / 2.
        (
            DVec3::new(0.5_f64.mul_add(-eps, -1.0), 0.0, 0.0),
            DVec3::X,
            1.0,
            false,
        ),
        (
            DVec3::new(0.5_f64.mul_add(-eps, -1.0), 0.0, 0.0),
            DVec3::X,
            100.0,
            true,
        ),
        // Two eps before it: the near face is the first hit.
        (
            DVec3::new(2.0_f64.mul_add(-eps, -1.0), 0.0, 0.0),
            DVec3::X,
            1.0,
            true,
        ),
        // Past the end of the ray.
        (DVec3::new(-5.0, 0.0, 0.0), DVec3::X, 1.0, false),
    ];
    for (origin, dir, max_t, expected) in cases {
        assert_eq!(
            holder.blocks_ray(origin, dir, max_t),
            expected,
            "{origin} along {dir} up to {max_t}"
        );
        assert_eq!(
            lighting.blocked(origin, dir, max_t),
            expected,
            "the forward model: {origin} along {dir} up to {max_t}"
        );
    }
}

/// A pixel dropped for inclusions keeps the estimate of the paths that were traced, which
/// is not renormalised for the paths that were removed (the share that survived is all it
/// holds), and it has no records; only a masked pixel is zero.
#[test]
fn a_dropped_pixel_keeps_an_unrenormalised_estimate_and_a_masked_pixel_is_zero() {
    let mut fixture = cube_fixture(DVec3::new(-100.0, 0.0, 0.0), 1.5, 1.0);
    let grid = WorkingGrid::fit([90, 90, 110, 110], 20).expect("a valid region");
    let (points, triangles) = sphere_shell(DVec3::ZERO, 0.5);
    fixture.inclusions = vec![InclusionShell {
        points,
        triangles,
        margin_mm: 0.3,
    }];
    let mut mask = PixelMask::new(grid.width, grid.height).expect("a small mask");
    mask.set(2, 2, flag::USER);
    let views = [ViewTraceInput::new(0, grid).with_mask(&mask)];
    let input = ForwardInput {
        views: &views,
        ..fixture.input()
    };
    let records = trace_rig(&input, &AtomicBool::new(false), &mut |_| {}).expect("the trace runs");
    let view = &records.views[0];
    let bins = records.spectral.traced_bins;
    let width = view.grid.width;

    let masked = 2 * width + 2;
    assert_eq!(
        (view.mc_mean[masked], view.mc_mean_clear[masked]),
        (0.0, 0.0),
        "a masked pixel is zero"
    );
    let mut kept = 0;
    for p in 0..view.pixel_count() {
        if view.status[p] & status::INCLUSION == 0 {
            continue;
        }
        assert!(view.pixel_records(p, 0, bins).is_empty(), "pixel {p}");
        let survived = 1.0 - f64::from(view.loss[p].inclusion);
        let estimate = f64::from(view.mc_mean_clear[p]);
        assert!(
            estimate <= survived + 1e-3,
            "pixel {p}: the estimate {estimate} holds more than the surviving share {survived}"
        );
        if estimate > 0.0 {
            kept += 1;
        }
    }
    assert!(
        kept > 0,
        "a dropped pixel keeps what its surviving paths gave"
    );
}

/// A thread count of 0 means all cores wherever the options and plans say so, and the
/// number never exceeds the tasks.
#[test]
fn a_thread_count_of_zero_is_all_cores() {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    assert_eq!(thread_count(0, 100_000), cores.min(100_000));
    assert_eq!(thread_count(0, 1), 1);
    assert_eq!(thread_count(3, 100_000), 3);
    assert_eq!(thread_count(3, 2), 2);
}

/// The format version and the tracer revision are inputs of the key, so a file of another
/// version has another name; the key of the current versions is the key `cache_key` gives.
#[test]
fn the_key_holds_the_format_version_and_the_tracer_revision() {
    let fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    let input = fixture.input();
    let (format, tracer) = (cache::FORMAT_VERSION, cache::TRACER_REVISION);
    let key = cache::cache_key(&input);
    assert_eq!(cache::key_with_versions(&input, format, tracer), key);
    assert_ne!(cache::key_with_versions(&input, format + 1, tracer), key);
    assert_ne!(cache::key_with_versions(&input, format, tracer + 1), key);
}

/// A temporary directory that goes away when it is dropped, also when an assertion fails.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("zfwd-cl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file of another tracer revision is orphaned, not overwritten: the new trace is
/// written under its own name and the old file stays as it was (the caller sweeps by age).
#[test]
fn a_new_tracer_revision_leaves_the_old_file_in_place() {
    let guard = Dir::new("orphan");
    let fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    let records = fixture.trace();
    let input = fixture.input();
    let (format, tracer) = (cache::FORMAT_VERSION, cache::TRACER_REVISION);
    let old_key = cache::key_with_versions(&input, format, tracer);
    let new_key = cache::key_with_versions(&input, format, tracer + 1);
    assert!(cache::store(&guard.0, old_key, &records));
    let old_path = cache::cache_path(&guard.0, old_key);
    let before = std::fs::read(&old_path).expect("the old file");
    assert!(
        cache::load(&guard.0, new_key).is_none(),
        "a file of another revision is never opened"
    );
    assert!(cache::store(&guard.0, new_key, &records));
    assert_eq!(std::fs::read(&old_path).expect("the old file"), before);
    assert!(cache::cache_path(&guard.0, new_key).is_file());
    assert_ne!(old_path, cache::cache_path(&guard.0, new_key));
}

/// Two stores of one key in one process use different temporary names.
#[test]
fn the_temporary_names_of_two_stores_of_one_key_differ() {
    let path = cache::cache_path(std::path::Path::new("cache"), 7);
    let first = cache::temp_path(&path);
    let second = cache::temp_path(&path);
    assert_ne!(first, second);
    assert_eq!(first.parent(), path.parent());
    assert!(first.to_string_lossy().contains(".tmp"));
}

/// A writer that remembers its largest single write and the bytes it took.
#[derive(Default)]
struct CountingWriter {
    largest: usize,
    bytes: usize,
}

impl Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.largest = self.largest.max(buf.len());
        self.bytes += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A reader that remembers the largest buffer it was asked to fill.
struct CountingReader<'a> {
    inner: &'a [u8],
    largest: usize,
}

impl Read for CountingReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.largest = self.largest.max(buf.len());
        self.inner.read(buf)
    }
}

/// The records of a frosted cube on a grid of 60 by 60 working pixels: many times the block size
/// of the cache's streaming.
fn large_records() -> ForwardRecords {
    let mut fixture = cube_fixture(DVec3::new(-60.0, 30.0, 20.0), 1.5, 1.0);
    fixture.surfaces = SurfaceMap::frosted(0.15);
    fixture.options.samples = 16;
    fixture.views = vec![ViewTraceInput::new(
        0,
        WorkingGrid::fit([70, 70, 130, 130], 60).expect("a valid region"),
    )];
    fixture.trace()
}

/// The cache streams in both directions: the writer is handed blocks of at most 4096 bytes
/// and the reader asks for blocks of at most 4096 bytes, however large the file, and the
/// streamed file is the one `encode` gives.
#[test]
fn the_cache_writes_and_reads_in_blocks() {
    const BLOCK: usize = 4096;
    let records = large_records();
    let key = 0x00C1_0009;
    let mut writer = CountingWriter::default();
    cache::write_records(&mut writer, &records, key).expect("a counter takes the bytes");
    assert!(
        writer.bytes > 8 * BLOCK,
        "the file ({} bytes) must be much larger than a block",
        writer.bytes
    );
    assert!(
        writer.largest <= BLOCK,
        "a write of {} bytes",
        writer.largest
    );

    let bytes = cache::encode(&records, key);
    assert_eq!(bytes.len(), writer.bytes);
    let mut reader = CountingReader {
        inner: &bytes,
        largest: 0,
    };
    let length = u64::try_from(bytes.len()).expect("a length fits u64");
    let decoded = cache::decode_from(&mut reader, length, key).expect("decodes");
    assert_eq!(decoded.views, records.views);
    assert!(
        reader.largest <= BLOCK,
        "a read of {} bytes",
        reader.largest
    );
}
