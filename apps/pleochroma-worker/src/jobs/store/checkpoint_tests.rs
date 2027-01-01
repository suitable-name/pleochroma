//! The checkpoint file: what it keeps, which files it refuses, and what a saved sum belongs to.

use super::{
    checkpoint::{
        Checkpoint, Found, RENDER_RECIPE_VERSION, RenderIdentity, Resume, inspect, load, read, save,
    },
    job_file::job_file,
};
use crate::test_support::{TempDir, scene};
use glam::Vec3;
use pleochroma::{
    optics::{
        materials::GemMaterial,
        raytracer::{Estimator, LightingPreset},
    },
    renderer::engine::RenderEngine,
};
use pleochroma_net::{
    SceneState,
    messages::{JobSubmit, WireColorSpace},
    scene::{HdrEnvironment, SceneEnvironment},
};
use pleochroma_render_jobs::{JobColorSpace, JobKind, RenderJobFile};
use std::{
    io::{self, Read},
    path::Path,
};

/// The length of the header: magic, four numbers and the 32-byte identity.
const HEADER: usize = 52;
/// The length of a 16 x 16 checkpoint: the header and 256 pixels of 12 bytes.
const LENGTH_16: usize = HEADER + 3072;

fn sum(pixels: u16) -> Vec<Vec3> {
    (0..pixels)
        .map(|i| Vec3::new(f32::from(i), 0.5 * f32::from(i), -1.25))
        .collect()
}

/// The job file of a submission of the 16 x 16 test scene.
fn job() -> RenderJobFile {
    let request = JobSubmit {
        client_token: [3; 16],
        label: "Identified".to_owned(),
        scene: scene(16, 16),
        samples: 8,
        color_space: WireColorSpace::Srgb,
    };
    job_file(&[3; 16], &request, 0).unwrap()
}

fn identity(job: &RenderJobFile) -> RenderIdentity {
    RenderIdentity::of(job).unwrap()
}

/// What a `size` picture of the test job must be to be gone on from.
fn wanted(size: (u32, u32), samples_total: u32) -> Resume {
    Resume {
        inputs: identity(&job()),
        size,
        samples_total,
    }
}

fn keep(path: &Path, size: (u32, u32), done: u32, pixels: &[Vec3]) {
    save(path, &identity(&job()), size, done, pixels).unwrap();
}

/// Both readers refuse the file: recovery's and the render's.
fn assert_invalid(path: &Path, wanted: &Resume) {
    let inspected = inspect(path, wanted).unwrap();
    assert!(matches!(inspected, Found::Invalid(_)), "{inspected:?}");
    let loaded = load(path, wanted).unwrap();
    assert!(matches!(loaded, Found::Invalid(_)), "{loaded:?}");
}

#[test]
fn a_saved_checkpoint_reads_back_to_the_same_sum() {
    let dir = TempDir::new("checkpoint-roundtrip");
    let path = dir.join("job.acc");
    keep(&path, (4, 3), 7, &sum(12));
    assert_eq!(
        inspect(&path, &wanted((4, 3), 20)).unwrap(),
        Found::Valid(7)
    );
    assert_eq!(
        load(&path, &wanted((4, 3), 20)).unwrap(),
        Found::Valid(Checkpoint {
            done: 7,
            sum: sum(12),
            lost: std::collections::BTreeSet::new(),
        })
    );
}

#[test]
fn a_checkpoint_of_another_picture_is_not_used() {
    let dir = TempDir::new("checkpoint-mismatch");
    let path = dir.join("job.acc");
    keep(&path, (4, 3), 7, &sum(12));
    // Another size, a job that wants fewer samples than were done, a zero count.
    assert_invalid(&path, &wanted((3, 4), 20));
    assert_invalid(&path, &wanted((4, 3), 6));
    keep(&path, (4, 3), 0, &sum(12));
    assert_invalid(&path, &wanted((4, 3), 20));
}

/// A layout that does not say what was rendered is refused however good its numbers are.
/// Fails if a `PCK1` sum is gone on from.
#[test]
fn a_foreign_or_missing_checkpoint_is_not_used() {
    let dir = TempDir::new("checkpoint-foreign");
    let path = dir.join("job.acc");
    for bytes in [
        &b"not a checkpoint at all, but long enough"[..],
        b"PCK1",
        b"PCK",
        b"PCK2 and then nothing that a header needs",
        b"PCKA with a letter where a layout has a digit",
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_invalid(&path, &wanted((4, 3), 20));
    }
    // A whole PCK1 file of the right size and count.
    let mut old = b"PCK1".to_vec();
    for number in [4_u32, 3, 7] {
        old.extend(number.to_le_bytes());
    }
    for pixel in sum(12) {
        old.extend(pixel.to_array().into_iter().flat_map(f32::to_le_bytes));
    }
    std::fs::write(&path, &old).unwrap();
    assert_eq!(
        inspect(&path, &wanted((4, 3), 20)).unwrap(),
        Found::Invalid("it does not say what was rendered")
    );
    let missing = dir.join("missing.acc");
    assert_eq!(
        inspect(&missing, &wanted((4, 3), 20)).unwrap(),
        Found::Absent
    );
    assert_eq!(load(&missing, &wanted((4, 3), 20)).unwrap(), Found::Absent);
}

/// A file of a later layout is neither used nor called damaged, whatever follows its
/// magic. Fails if it is reported as invalid (and so removed) or read as this layout.
#[test]
fn a_later_layout_is_told_apart_from_a_damaged_file() {
    let dir = TempDir::new("checkpoint-later");
    let path = dir.join("job.acc");
    for bytes in [&b"PCK3"[..], b"PCK9 anything at all"] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            inspect(&path, &wanted((4, 3), 20)).unwrap(),
            Found::LaterFormat
        );
        assert_eq!(
            load(&path, &wanted((4, 3), 20)).unwrap(),
            Found::LaterFormat
        );
    }
}

/// The recipe alone decides. Fails if the reader ignores the recipe number.
#[test]
fn a_checkpoint_of_another_recipe_is_not_used() {
    let dir = TempDir::new("checkpoint-recipe");
    let path = dir.join("job.acc");
    keep(&path, (16, 16), 3, &sum(256));
    let mut bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes[16..20], RENDER_RECIPE_VERSION.to_le_bytes());
    assert_eq!(
        inspect(&path, &wanted((16, 16), 8)).unwrap(),
        Found::Valid(3)
    );
    bytes[16..20].copy_from_slice(&(RENDER_RECIPE_VERSION + 1).to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(
        inspect(&path, &wanted((16, 16), 8)).unwrap(),
        Found::Invalid("it was rendered by another recipe")
    );
}

/// One change of one input of the scene, by name.
type Change = (&'static str, fn(&mut SceneState));

const CHANGES: [Change; 20] = [
    ("yaw", |s| s.yaw += 0.01),
    ("pitch", |s| s.pitch += 0.01),
    ("distance", |s| s.distance += 0.01),
    ("roll", |s| s.camera_roll = 0.1),
    ("pan", |s| s.camera_pan = [0.1, 0.0]),
    ("lighting preset", |s| {
        s.lighting_preset = LightingPreset::IsoHemisphere;
    }),
    ("light yaw", |s| s.light_yaw += 0.01),
    ("light pitch", |s| s.light_pitch += 0.01),
    ("exposure", |s| s.exposure = 1.5),
    ("backdrop", |s| s.backdrop = 0.5),
    ("material", |s| {
        s.material = GemMaterial::by_name("Zircon").expect("built-in material");
    }),
    ("planes", |s| {
        s.planes.pop();
    }),
    ("bounces", |s| s.max_bounces += 1),
    ("estimator", |s| s.estimator = Estimator::ExitCollection),
    ("engine", |s| s.engine.engine = RenderEngine::RayTraced),
    ("stone pose", |s| s.stone_pose = [5.0, 0.0, 0.0]),
    ("HDR map", |s| {
        s.environment = SceneEnvironment::Hdr(HdrEnvironment {
            content_hash: [9; 32],
            width: 8,
            height: 4,
        });
    }),
    ("stone shadow", |s| s.stone_shadow = true),
    ("tray reflection", |s| s.tray_reflection = 0.5),
    ("head shadow", |s| s.head_shadow_deg = 0.0),
];

/// Every input of the scene on its own makes another identity, and a sum saved under the
/// first is refused under the second at the same size and count. Fails if the identity leaves an
/// input out.
#[test]
fn a_checkpoint_is_refused_after_any_one_input_changed() {
    let dir = TempDir::new("checkpoint-inputs");
    let path = dir.join("job.acc");
    keep(&path, (16, 16), 3, &sum(256));
    for (name, change) in CHANGES {
        let mut changed = job();
        change(&mut changed.scene);
        let other = Resume {
            inputs: identity(&changed),
            ..wanted((16, 16), 8)
        };
        assert_ne!(other.inputs, identity(&job()), "{name}");
        assert_eq!(
            inspect(&path, &other).unwrap(),
            Found::Invalid("it was rendered from other inputs"),
            "{name}"
        );
    }
    assert_eq!(
        inspect(&path, &wanted((16, 16), 8)).unwrap(),
        Found::Valid(3)
    );
}

/// What does not decide a sample is not part of the identity: the label, the color space
/// of the finished picture and the sample count. Fails if a job renders again for one of them.
#[test]
fn what_does_not_decide_a_sample_keeps_the_identity() {
    let mut other = job();
    other.label = "Renamed".to_owned();
    other.design.title = "Renamed".to_owned();
    let JobKind::Still(still) = &mut other.kind else {
        panic!("a still job");
    };
    still.color_space = JobColorSpace::Rec2020;
    still.samples_per_pixel = 64;
    assert_eq!(identity(&other), identity(&job()));
}

/// Distinct signed or pole poses never share resume data: table up and table down, the
/// two sides of a tilt and the yaw at a pole (which turns the picture) each have their own
/// identity, so a sum saved for one is refused for every other.
#[test]
fn signed_and_pole_poses_have_their_own_checkpoints() {
    use std::f32::consts::FRAC_PI_2;
    let poses = [
        (0.4, 1.48),
        (0.4, -1.48),
        (0.4, FRAC_PI_2),
        (0.4, -FRAC_PI_2),
        (-0.4, 1.48),
        (-0.4, FRAC_PI_2),
    ];
    let jobs = poses.map(|(yaw, pitch)| {
        let mut turned = job();
        (turned.scene.yaw, turned.scene.pitch) = (yaw, pitch);
        identity(&turned)
    });
    let dir = TempDir::new("checkpoint-poles");
    let path = dir.join("job.acc");
    for (own, saved) in jobs.iter().enumerate() {
        save(&path, saved, (16, 16), 3, &sum(256)).unwrap();
        for (other, inputs) in jobs.iter().enumerate() {
            let asked = Resume {
                inputs: *inputs,
                ..wanted((16, 16), 8)
            };
            let found = inspect(&path, &asked).unwrap();
            assert_eq!(
                found == Found::Valid(3),
                own == other,
                "{:?} saved, {:?} asked: {found:?}",
                poses[own],
                poses[other]
            );
        }
    }
}

/// A matching header is not enough. A payload one pixel short, one byte long
/// or with a NaN in its last pixel is refused by recovery's reader and the render's alike.
/// Fails when either trusts the header, checks only the length or takes a number that is not
/// finite.
#[test]
fn a_damaged_payload_behind_a_matching_header_is_refused_by_both_readers() {
    let dir = TempDir::new("checkpoint-payload");
    let path = dir.join("job.acc");
    keep(&path, (16, 16), 3, &sum(256));
    let good = std::fs::read(&path).unwrap();
    assert_eq!(good.len(), LENGTH_16);
    assert_eq!(
        inspect(&path, &wanted((16, 16), 8)).unwrap(),
        Found::Valid(3)
    );

    let mut long = good.clone();
    long.push(0);
    let mut not_finite = good.clone();
    not_finite[LENGTH_16 - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
    for damaged in [
        &good[..LENGTH_16 - 12],
        &good[..HEADER - 1],
        &long,
        &not_finite,
    ] {
        std::fs::write(&path, damaged).unwrap();
        assert_invalid(&path, &wanted((16, 16), 8));
    }
}

/// A save puts a new file in place of the old one and never writes into it,
/// so a second name of the old file keeps the old bytes. Fails when the checkpoint is written
/// in place, where a crash leaves half a file.
#[test]
fn a_save_replaces_the_file_and_never_writes_into_it() {
    let dir = TempDir::new("checkpoint-replaced");
    let path = dir.join("job.acc");
    keep(&path, (4, 3), 7, &sum(12));
    let good = std::fs::read(&path).unwrap();
    let kept = dir.join("old");
    std::fs::hard_link(&path, &kept).unwrap();
    keep(&path, (4, 3), 9, &sum(12));
    assert_eq!(std::fs::read(&kept).unwrap(), good);
    assert_eq!(
        inspect(&path, &wanted((4, 3), 20)).unwrap(),
        Found::Valid(9)
    );
}

/// Hands out `bytes`, then fails as a bad disk would.
struct FailsAfter<'a>(&'a [u8]);

impl Read for FailsAfter<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.0.is_empty() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "bad disk"));
        }
        self.0.read(out)
    }
}

/// A read that fails is an error, not a damaged file. Fails when the reader
/// turns it into a mismatch, after which recovery would remove a good checkpoint.
#[test]
fn a_read_error_is_not_taken_for_a_damaged_checkpoint() {
    let dir = TempDir::new("checkpoint-read-error");
    let path = dir.join("job.acc");
    keep(&path, (16, 16), 3, &sum(256));
    let bytes = std::fs::read(&path).unwrap();
    // In the magic, in the header, in the pixels and at the end-of-file probe.
    for readable in [2, 7, 1000, LENGTH_16] {
        let mut source = FailsAfter(&bytes[..readable]);
        let error = read(&mut source, &wanted((16, 16), 8), |_| {}).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{readable}");
    }
    let folder = dir.create_dir("folder.acc");
    assert!(inspect(&folder, &wanted((16, 16), 8)).is_err());
    assert!(load(&folder, &wanted((16, 16), 8)).is_err());
}

/// A sum the reader would refuse is not reported as saved, and the good
/// checkpoint stays. Fails when the writer accepts a NaN or a sum of the wrong length.
#[test]
fn a_sum_the_reader_would_refuse_is_not_written_over_a_good_checkpoint() {
    let dir = TempDir::new("checkpoint-refused-sum");
    let path = dir.join("job.acc");
    keep(&path, (4, 3), 7, &sum(12));
    let good = std::fs::read(&path).unwrap();
    let mut broken = sum(12);
    broken[5].y = f32::NAN;
    for refused in [broken, sum(11)] {
        let error = save(&path, &identity(&job()), (4, 3), 9, &refused).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(std::fs::read(&path).unwrap(), good);
    }
}
