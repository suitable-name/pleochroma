//! The raw frames of an estimator acquisition: kept on request, read back through the gates.
//!
//! With [`VARIABLE`] set to a folder, every stone and estimator writes its frames into its own
//! sub-folder. Each frame is three little-endian `f64` per pixel, the stone mask one byte per
//! pixel, and `header.json` names the plan, the device and the SHA-256 of every file. The header
//! is written last, so an interrupted write is refused.

use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
};

use glam::DVec3;
use pleochroma::optics::raytracer::Estimator;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

#[cfg(test)]
use super::gates::{self, Gate, PIXELS};
use super::gates::{BATCHES, SIZE_U32, SPP_PER_BATCH};

/// The environment variable that names the folder the frames are kept in.
pub const VARIABLE: &str = "PLEOCHROMA_EXIT_SAMPLES";
const HEADER: &str = "header.json";
const FORMAT: u32 = 1;
const GPU_MEAN: &str = "gpu_mean.bin";
const GPU_PAIRED: &str = "gpu_paired.bin";
const CPU_PAIRED: &str = "cpu_paired.bin";
const STONE: &str = "stone.bin";

/// Where the raw frames of a run go, and which device measured them.
pub struct Capture {
    /// The folder the frames are kept in; `None` keeps nothing.
    pub dir: Option<PathBuf>,
    /// The adapter's name and backend.
    pub adapter: String,
    /// The adapter's driver name.
    pub driver: String,
    /// The adapter's driver info text.
    pub driver_info: String,
}

/// What one stone and estimator measured, at the same pixel and sample indices.
pub struct Frames<'a> {
    /// The GPU mean over all batches.
    pub gpu_mean: &'a [DVec3],
    /// The GPU frame of the first batch.
    pub gpu_paired: &'a [DVec3],
    /// The CPU frame of the same draws as `gpu_paired`.
    pub cpu_paired: &'a [DVec3],
    /// The randomized CPU reference batches.
    pub reference: &'a [Vec<DVec3>],
    /// The pixels the stone covers.
    pub stone: &'a [bool],
}

/// The plan, device and file digests of one kept acquisition.
#[derive(Serialize, Deserialize)]
pub struct Header {
    format: u32,
    /// The stone's material name.
    pub stone: String,
    /// The estimator's name.
    pub estimator: String,
    /// The root of the CPU reference seeds.
    pub cpu_root: u32,
    size: u32,
    batches: usize,
    spp_per_batch: u32,
    /// `pleochroma::BUILD_ID` of the binary that measured.
    pub build_id: String,
    /// The adapter's name and backend.
    pub adapter: String,
    /// The adapter's driver name.
    pub driver: String,
    /// The adapter's driver info text.
    pub driver_info: String,
    /// The SHA-256 of every frame file, by file name.
    files: BTreeMap<String, Vec<u8>>,
}

/// The sub-folder of one stone and estimator.
pub fn folder_of(dir: &Path, stone: &str, estimator: Estimator) -> PathBuf {
    dir.join(format!("{stone}.{estimator:?}"))
}

fn reference_name(batch: usize) -> String {
    format!("reference_{batch:02}.bin")
}

fn encode(frame: &[DVec3]) -> Vec<u8> {
    frame
        .iter()
        .flat_map(DVec3::to_array)
        .flat_map(f64::to_le_bytes)
        .collect()
}

fn store(path: &Path, bytes: &[u8], immutable: bool) -> Result<(), String> {
    let result = if immutable {
        std::fs::File::create_new(path).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
    } else {
        std::fs::write(path, bytes)
    };
    result.map_err(|error| format!("{}: {error}", path.display()))
}

fn empty_capture_root(dir: &Path) -> Result<(), String> {
    let shown = dir.display();
    std::fs::create_dir_all(dir).map_err(|error| format!("{shown}: {error}"))?;
    let metadata = std::fs::symlink_metadata(dir).map_err(|error| format!("{shown}: {error}"))?;
    if !metadata.is_dir() {
        return Err(format!("{shown}: use a real capture directory"));
    }
    let mut entries = std::fs::read_dir(dir).map_err(|error| format!("{shown}: {error}"))?;
    if entries.next().transpose().map_err(|error| format!("{shown}: {error}"))?.is_some() {
        return Err(format!("{shown}: use an empty capture directory"));
    }
    Ok(())
}

impl Capture {
    /// Keeps frames in the folder named by [`VARIABLE`], if any.
    pub fn from_env(info: &wgpu::AdapterInfo) -> Self {
        Self {
            dir: std::env::var_os(VARIABLE)
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
            adapter: format!("{} ({:?})", info.name, info.backend),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
        }
    }

    /// A legacy-format capture for the live CLI, confined to an empty destination.
    pub fn live(info: &wgpu::AdapterInfo) -> Result<Option<Self>, String> {
        let capture = Self::from_env(info);
        let Some(dir) = &capture.dir else {
            return Ok(None);
        };
        empty_capture_root(dir)?;
        Ok(Some(capture))
    }

    /// Writes one stone and estimator into its own folder; nothing without a folder.
    ///
    /// # Errors
    ///
    /// The path and cause of a file that could not be written.
    #[cfg(test)]
    pub fn write(
        &self,
        stone: &str,
        estimator: Estimator,
        cpu_root: u32,
        frames: &Frames<'_>,
    ) -> Result<(), String> {
        self.write_capture(stone, estimator, cpu_root, frames, false)
    }

    pub fn write_immutable(
        &self,
        stone: &str,
        estimator: Estimator,
        cpu_root: u32,
        frames: &Frames<'_>,
    ) -> Result<(), String> {
        self.write_capture(stone, estimator, cpu_root, frames, true)
    }

    fn write_capture(
        &self,
        stone: &str,
        estimator: Estimator,
        cpu_root: u32,
        frames: &Frames<'_>,
        immutable: bool,
    ) -> Result<(), String> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let folder = folder_of(dir, stone, estimator);
        let created = if immutable { std::fs::create_dir(&folder) } else { std::fs::create_dir_all(&folder) };
        created.map_err(|error| format!("{}: {error}", folder.display()))?;
        let single = [
            (GPU_MEAN, encode(frames.gpu_mean)),
            (GPU_PAIRED, encode(frames.gpu_paired)),
            (CPU_PAIRED, encode(frames.cpu_paired)),
            (STONE, frames.stone.iter().map(|&on| u8::from(on)).collect()),
        ]
        .map(|(name, bytes)| (name.to_owned(), bytes));
        let batches = frames
            .reference
            .iter()
            .enumerate()
            .map(|(batch, frame)| (reference_name(batch), encode(frame)));
        let mut files = BTreeMap::new();
        for (name, bytes) in single.into_iter().chain(batches) {
            store(&folder.join(&name), &bytes, immutable)?;
            files.insert(name, Sha256::digest(&bytes).to_vec());
        }
        let header = Header {
            format: FORMAT,
            stone: stone.to_owned(),
            estimator: format!("{estimator:?}"),
            cpu_root,
            size: SIZE_U32,
            batches: BATCHES,
            spp_per_batch: SPP_PER_BATCH,
            build_id: pleochroma::BUILD_ID.to_owned(),
            adapter: self.adapter.clone(),
            driver: self.driver.clone(),
            driver_info: self.driver_info.clone(),
            files,
        };
        let json = serde_json::to_vec_pretty(&header).map_err(|error| error.to_string())?;
        store(&folder.join(HEADER), &json, immutable)
    }
}

/// One kept acquisition, read back.
#[cfg(test)]
pub struct Sample {
    pub header: Header,
    pub gpu_mean: Vec<DVec3>,
    pub gpu_paired: Vec<DVec3>,
    pub cpu_paired: Vec<DVec3>,
    pub reference: Vec<Vec<DVec3>>,
    pub stone: Vec<bool>,
}

/// The bytes of one listed file, refused unless its length and digest are the recorded ones.
#[cfg(test)]
fn load(folder: &Path, header: &Header, name: &str, length: usize) -> Result<Vec<u8>, String> {
    let path = folder.join(name);
    let shown = path.display();
    let bytes = std::fs::read(&path).map_err(|error| format!("{shown}: {error}"))?;
    if bytes.len() != length {
        return Err(format!("{shown}: {} bytes, expected {length}", bytes.len()));
    }
    if header.files.get(name) != Some(&Sha256::digest(&bytes).to_vec()) {
        return Err(format!("{shown}: not the bytes {HEADER} lists"));
    }
    Ok(bytes)
}

#[cfg(test)]
fn load_frame(folder: &Path, header: &Header, name: &str) -> Result<Vec<DVec3>, String> {
    let bytes = load(folder, header, name, PIXELS * 24)?;
    let (values, _) = bytes.as_chunks::<8>();
    let numbers: Vec<f64> = values.iter().map(|&value| f64::from_le_bytes(value)).collect();
    let (pixels, _) = numbers.as_chunks::<3>();
    Ok(pixels.iter().map(|&xyz| DVec3::from_array(xyz)).collect())
}

#[cfg(test)]
impl Sample {
    /// Reads the folder of one stone and estimator.
    ///
    /// # Errors
    ///
    /// A missing, short or altered file, or a header of another plan.
    pub fn read(folder: &Path) -> Result<Self, String> {
        let path = folder.join(HEADER);
        let shown = path.display();
        let json = std::fs::read(&path).map_err(|error| format!("{shown}: {error}"))?;
        let header: Header =
            serde_json::from_slice(&json).map_err(|error| format!("{shown}: {error}"))?;
        let plan = (
            header.format,
            header.size,
            header.batches,
            header.spp_per_batch,
        );
        if plan != (FORMAT, SIZE_U32, BATCHES, SPP_PER_BATCH) {
            return Err(format!("{shown}: another format or sampling plan {plan:?}"));
        }
        let stone = load(folder, &header, STONE, PIXELS)?
            .into_iter()
            .map(|byte| byte == 1)
            .collect();
        Ok(Self {
            gpu_mean: load_frame(folder, &header, GPU_MEAN)?,
            gpu_paired: load_frame(folder, &header, GPU_PAIRED)?,
            cpu_paired: load_frame(folder, &header, CPU_PAIRED)?,
            reference: (0..BATCHES)
                .map(|batch| load_frame(folder, &header, &reference_name(batch)))
                .collect::<Result<_, _>>()?,
            stone,
            header,
        })
    }
}

/// The stones and estimators of the plan, in the order they are measured.
pub const PROBES: [(&str, Estimator); 4] = [
    ("Diamond", Estimator::Branching),
    ("Diamond", Estimator::ExitCollection),
    ("Zircon", Estimator::Branching),
    ("Zircon", Estimator::ExitCollection),
];

/// The gates of one kept stone and estimator, as the production evaluator returns them.
#[cfg(test)]
pub struct Evaluated {
    pub stone: &'static str,
    pub estimator: Estimator,
    pub header: Header,
    pub gates: [Gate; 4],
}

/// Feeds every kept acquisition under `dir` to [`gates::accuracy`].
///
/// # Errors
///
/// The first incomplete or mislabelled acquisition, or one the gates refuse.
#[cfg(test)]
pub fn evaluate(dir: &Path) -> Result<Vec<Evaluated>, String> {
    PROBES
        .into_iter()
        .map(|(stone, estimator)| {
            let folder = folder_of(dir, stone, estimator);
            let sample = Sample::read(&folder)?;
            if sample.header.stone != stone || sample.header.estimator != format!("{estimator:?}") {
                return Err(format!(
                    "{}: holds {}.{}",
                    folder.display(),
                    sample.header.stone,
                    sample.header.estimator
                ));
            }
            let gates = gates::accuracy(&sample.gpu_mean, &sample.reference, &sample.stone)?;
            Ok(Evaluated {
                stone,
                estimator,
                header: sample.header,
                gates,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
