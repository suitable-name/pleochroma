//! Kept frames come back bit for bit, and an incomplete acquisition is refused. No GPU.

use std::path::{Path, PathBuf};

use glam::DVec3;
use pleochroma::optics::raytracer::Estimator;

use super::{Capture, Frames, PROBES, Sample, evaluate, folder_of};
use crate::exit_collection_checks::gates::{self, BATCHES, PIXELS, SIZE, Verdict};

/// A folder of its own under the system's temporary one, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let name = format!("pleochroma-exit-samples-{}-{tag}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // A folder left by an earlier process with this id is stale.
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn capture(dir: Option<&Path>) -> Capture {
    Capture {
        dir: dir.map(Path::to_path_buf),
        adapter: "adapter".to_owned(),
        driver: "driver".to_owned(),
        driver_info: "info".to_owned(),
    }
}

struct Measured {
    gpu_mean: Vec<DVec3>,
    gpu_paired: Vec<DVec3>,
    cpu_paired: Vec<DVec3>,
    reference: Vec<Vec<DVec3>>,
    stone: Vec<bool>,
}

impl Measured {
    /// A bright stone with one pixel over budget, and values whose bits a text round trip
    /// would lose off the stone.
    fn new() -> Self {
        let stone: Vec<bool> = (0..PIXELS)
            .map(|p| (8..24).contains(&(p % SIZE)) && (8..24).contains(&(p / SIZE)))
            .collect();
        let mut base: Vec<DVec3> = stone
            .iter()
            .map(|&on| {
                if on {
                    DVec3::new(0.7, 1.0, 0.4)
                } else {
                    DVec3::ZERO
                }
            })
            .collect();
        base[0] = DVec3::new(-0.0, f64::MIN_POSITIVE / 2.0, 0.1 + 0.2);
        let reference = (0..BATCHES)
            .map(|batch| {
                let mut frame = base.clone();
                frame[1].x = f64::from(u32::try_from(batch).expect("a small batch")) / 3.0;
                frame
            })
            .collect();
        let mut gpu_mean = base.clone();
        gpu_mean[16 * SIZE + 16].x = 1.4;
        Self {
            gpu_mean,
            gpu_paired: base.iter().map(|&xyz| xyz * 1.5).collect(),
            cpu_paired: base.iter().map(|&xyz| xyz * 0.5).collect(),
            reference,
            stone,
        }
    }

    fn write(&self, capture: &Capture, stone: &str, estimator: Estimator) -> Result<(), String> {
        capture.write(
            stone,
            estimator,
            0x6C38_85A7,
            &Frames {
                gpu_mean: &self.gpu_mean,
                gpu_paired: &self.gpu_paired,
                cpu_paired: &self.cpu_paired,
                reference: &self.reference,
                stone: &self.stone,
            },
        )
    }
}

fn bits(frame: &[DVec3]) -> Vec<[u64; 3]> {
    frame
        .iter()
        .map(|xyz| xyz.to_array().map(f64::to_bits))
        .collect()
}

/// Fails when a frame loses a bit, two files are swapped, the header loses the run's identity or
/// the reader's verdicts are not those of the gates on the frames in memory.
#[test]
fn kept_frames_return_bit_for_bit_with_the_same_verdicts() {
    let scratch = Scratch::new("round-trip");
    let measured = Measured::new();
    assert_eq!(
        measured.write(&capture(None), "Diamond", Estimator::Branching),
        Ok(())
    );
    assert!(!scratch.0.exists());
    measured
        .write(&capture(Some(&scratch.0)), "Diamond", Estimator::Branching)
        .expect("written");
    let sample = Sample::read(&folder_of(&scratch.0, "Diamond", Estimator::Branching))
        .expect("a complete acquisition");
    for (read, written) in [
        (&sample.gpu_mean, &measured.gpu_mean),
        (&sample.gpu_paired, &measured.gpu_paired),
        (&sample.cpu_paired, &measured.cpu_paired),
    ]
    .into_iter()
    .chain(sample.reference.iter().zip(&measured.reference))
    {
        assert_eq!(bits(read), bits(written));
    }
    assert_eq!(sample.reference.len(), BATCHES);
    assert_eq!(sample.stone, measured.stone);
    assert_eq!(sample.header.cpu_root, 0x6C38_85A7);
    assert_eq!(sample.header.build_id, pleochroma::BUILD_ID);
    assert_eq!(
        [
            &sample.header.adapter,
            &sample.header.driver,
            &sample.header.driver_info
        ],
        ["adapter", "driver", "info"]
    );
    let direct = gates::accuracy(&measured.gpu_mean, &measured.reference, &measured.stone)
        .expect("complete frames");
    let read = gates::accuracy(&sample.gpu_mean, &sample.reference, &sample.stone)
        .expect("complete frames");
    assert_eq!(direct[3].verdict, Verdict::Fail);
    assert_eq!(format!("{read:?}"), format!("{direct:?}"));
}

#[test]
fn live_legacy_capture_refuses_an_occupied_root_and_preserves_every_written_byte() {
    let scratch = Scratch::new("live-format");
    super::empty_capture_root(&scratch.0).expect("an empty destination");
    let captured = capture(Some(&scratch.0));
    let measured = Measured::new();
    let frames = Frames {
        gpu_mean: &measured.gpu_mean,
        gpu_paired: &measured.gpu_paired,
        cpu_paired: &measured.cpu_paired,
        reference: &measured.reference,
        stone: &measured.stone,
    };
    captured.write_immutable("Diamond", Estimator::Branching, 0x6C38_85A7, &frames)
        .expect("write the original sample format");
    let folder = folder_of(&scratch.0, "Diamond", Estimator::Branching);
    let sample = Sample::read(&folder).expect("the historical reader still admits the data");
    assert_eq!(bits(&sample.gpu_mean), bits(&measured.gpu_mean));
    assert_eq!(bits(&sample.cpu_paired), bits(&measured.cpu_paired));
    assert_eq!(sample.header.cpu_root, 0x6C38_85A7);

    let header = folder.join("header.json");
    let original = std::fs::read(&header).expect("the committed header");
    assert!(super::empty_capture_root(&scratch.0).is_err());
    assert!(captured.write_immutable("Diamond", Estimator::Branching, 0, &frames).is_err());
    assert!(super::store(&header, b"late collision", true).is_err());
    assert_eq!(std::fs::read(&header).expect("preserved header"), original);
    assert_eq!(
        bits(&Sample::read(&folder).expect("preserved frames").gpu_mean),
        bits(&measured.gpu_mean),
    );
}

/// A file of a kept acquisition and what is done to it.
type Damage = (&'static str, fn(&Path));

/// Fails when a missing, shortened or altered file is read as evidence.
#[test]
fn an_incomplete_or_altered_acquisition_is_refused_by_file() {
    let scratch = Scratch::new("refused");
    let measured = Measured::new();
    let folder = folder_of(&scratch.0, "Diamond", Estimator::Branching);
    let damages: [Damage; 5] = [
        ("reference_31.bin", |path| {
            std::fs::remove_file(path).expect("removed");
        }),
        ("header.json", |path| {
            std::fs::remove_file(path).expect("removed");
        }),
        ("reference_07.bin", |path| {
            let mut bytes = std::fs::read(path).expect("read");
            bytes.pop();
            std::fs::write(path, bytes).expect("shortened");
        }),
        ("gpu_mean.bin", |path| {
            let mut bytes = std::fs::read(path).expect("read");
            bytes[0] ^= 1;
            std::fs::write(path, bytes).expect("altered");
        }),
        ("stone.bin", |path| {
            std::fs::write(path, []).expect("emptied");
        }),
    ];
    for (name, damage) in damages {
        measured
            .write(&capture(Some(&scratch.0)), "Diamond", Estimator::Branching)
            .expect("written");
        damage(&folder.join(name));
        let message = Sample::read(&folder).map(|_| ()).expect_err("refused");
        assert!(message.contains(name), "{name}: {message}");
    }
}

/// Fails when a stone or estimator is left out of the evaluation or taken for another.
#[test]
fn every_stone_and_estimator_is_evaluated_or_named_as_missing() {
    let scratch = Scratch::new("evaluated");
    let measured = Measured::new();
    for (stone, estimator) in PROBES {
        measured
            .write(&capture(Some(&scratch.0)), stone, estimator)
            .expect("written");
    }
    let evaluated = evaluate(&scratch.0).expect("four complete acquisitions");
    let order: Vec<_> = evaluated
        .iter()
        .map(|sample| (sample.stone, sample.estimator))
        .collect();
    assert_eq!(order, PROBES);
    assert!(
        evaluated
            .iter()
            .all(|sample| sample.gates[3].verdict == Verdict::Fail)
    );

    let last = folder_of(&scratch.0, "Zircon", Estimator::ExitCollection);
    let other = folder_of(&scratch.0, "Zircon", Estimator::Branching);
    for entry in std::fs::read_dir(&other).expect("a folder") {
        let entry = entry.expect("an entry");
        std::fs::copy(entry.path(), last.join(entry.file_name())).expect("copied");
    }
    let message = evaluate(&scratch.0).map(|_| ()).expect_err("mislabelled");
    assert!(message.contains("holds Zircon.Branching"), "{message}");

    std::fs::remove_dir_all(&last).expect("removed");
    let message = evaluate(&scratch.0).map(|_| ()).expect_err("missing");
    assert!(message.contains("Zircon.ExitCollection"), "{message}");
}
