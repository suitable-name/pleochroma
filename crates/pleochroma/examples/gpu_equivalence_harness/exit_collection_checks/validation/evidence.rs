//! Immutable raw frames and dispatch provenance for each estimator probe.

use std::{collections::BTreeMap, fmt::Write as _, fs, io::Write as _, path::{Path, PathBuf}};

use glam::DVec3;
#[cfg(test)]
use pleochroma::optics::raytracer::Estimator;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

#[cfg(test)]
use super::super::{gates::{BATCHES, BATCHES_U32, PIXELS, SIZE_U32, SPP_PER_BATCH}, samples};

pub(super) mod replicates;

const OUTPUT: &str = "PLEOCHROMA_EXIT_COMPARISON_EVIDENCE";

pub(super) struct Capture {
    directory: PathBuf,
    adapter: Value,
}

#[cfg(test)]
pub(super) struct Probe<'a> {
    pub(super) stone: &'a str,
    pub(super) estimator: Estimator,
    pub(super) fixed_gpu: &'a [DVec3],
    pub(super) fixed_cpu: &'a [DVec3],
    pub(super) paired_gpu: &'a [DVec3],
    pub(super) paired_cpu: &'a [DVec3],
    pub(super) independent_gpu: &'a [Vec<DVec3>],
    pub(super) independent_cpu: &'a [Vec<DVec3>],
    pub(super) gpu_starts: &'a [u32],
    pub(super) cpu_salts: &'a [u32],
    pub(super) mask: &'a [bool],
    pub(super) details: Value,
}

impl Capture {
    pub(super) fn from_env(info: &wgpu::AdapterInfo) -> Result<Self, String> {
        let directory = std::env::var_os(OUTPUT)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| format!("{OUTPUT} must name the new raw evidence directory"))?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .ok_or_else(|| "the workspace root is missing".to_owned())?
            .canonicalize()
            .map_err(|why| why.to_string())?;
        let resolved = directory.canonicalize().map_err(|why| {
            format!("cannot resolve the raw evidence directory {}: {why}", directory.display())
        })?;
        let meta = fs::symlink_metadata(&directory).map_err(|why| why.to_string())?;
        if !meta.is_dir() || !resolved.starts_with(root.join("work").join("coverage")) {
            return Err("the raw evidence directory must be a real directory under work/coverage".to_owned());
        }
        let adapter = json!({
            "name": info.name, "backend": format!("{:?}", info.backend),
            "vendor": info.vendor, "device": info.device,
            "device_type": format!("{:?}", info.device_type),
            "driver": info.driver, "driver_info": info.driver_info,
        });
        Ok(Self { directory: resolved, adapter })
    }

    #[cfg(test)]
    pub(super) fn write(&self, probe: &Probe<'_>) -> Result<(), String> {
        probe.validate()?;
        let directory = samples::folder_of(&self.directory, probe.stone, probe.estimator);
        fs::create_dir(&directory).map_err(|why| format!("{}: {why}", directory.display()))?;
        let mut files = BTreeMap::new();
        for (name, frame) in probe.fixed_frames() {
            store(&directory, name, &encode(frame), &mut files)?;
        }
        let mask: Vec<_> = probe.mask.iter().copied().map(u8::from).collect();
        store(&directory, "stone.bin", &mask, &mut files)?;
        for (prefix, frames) in [
            ("independent_gpu", probe.independent_gpu),
            ("independent_cpu", probe.independent_cpu),
        ] {
            for (index, frame) in frames.iter().enumerate() {
                let name = format!("{prefix}_{index:02}.bin");
                store(&directory, &name, &encode(frame), &mut files)?;
            }
        }
        let manifest = json!({
            "schema": 1, "build_id": pleochroma::BUILD_ID, "adapter": &self.adapter,
            "stone": probe.stone, "estimator": format!("{:?}", probe.estimator),
            "frame_size": [SIZE_U32, SIZE_U32],
            "pixel_order": "row-major",
            "frame_encoding": "interleaved XYZ, IEEE 754 little-endian f64",
            "mask_encoding": "one byte per pixel, 0 off stone or 1 on stone",
            "fixed_sample_range": [0, BATCHES_U32 * SPP_PER_BATCH],
            "first_batch_sample_range": [0, SPP_PER_BATCH],
            "independent_batch_spp": SPP_PER_BATCH,
            "independent_gpu_sample_starts": probe.gpu_starts,
            "independent_cpu_salts": probe.cpu_salts,
            "stone_pixels": mask.iter().filter(|&&value| value == 1).count(),
            "details": &probe.details,
            "files": files,
        });
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(|why| why.to_string())?;
        write_new(&directory.join("manifest.json"), &bytes)
    }
}

#[cfg(test)]
impl Probe<'_> {
    fn fixed_frames(&self) -> [(&'static str, &[DVec3]); 4] {
        [
            ("fixed_gpu.bin", self.fixed_gpu),
            ("fixed_cpu.bin", self.fixed_cpu),
            ("paired_gpu.bin", self.paired_gpu),
            ("paired_cpu.bin", self.paired_cpu),
        ]
    }

    fn validate(&self) -> Result<(), String> {
        if !matches!(self.stone, "Diamond" | "Zircon") {
            return Err(format!("unrecognized estimator probe stone {:?}", self.stone));
        }
        for (name, frame) in self.fixed_frames() {
            if frame.len() != PIXELS {
                return Err(format!("{name}: {} pixels, expected {PIXELS}", frame.len()));
            }
        }
        for (side, frames, schedule) in [
            ("GPU", self.independent_gpu, self.gpu_starts),
            ("CPU", self.independent_cpu, self.cpu_salts),
        ] {
            if frames.len() != BATCHES || schedule.len() != BATCHES {
                return Err(format!("{side}: expected {BATCHES} independent frames and schedule entries"));
            }
            if let Some((index, frame)) = frames.iter().enumerate().find(|(_, frame)| frame.len() != PIXELS) {
                return Err(format!("{side} frame {index}: {} pixels, expected {PIXELS}", frame.len()));
            }
        }
        if self.mask.len() != PIXELS || !self.mask.iter().any(|&inside| inside) {
            return Err("the evidence needs a full nonempty stone mask".to_owned());
        }
        if self.gpu_starts.iter().any(|start| start.checked_add(SPP_PER_BATCH).is_none()) {
            return Err("an independent GPU sample range overflows".to_owned());
        }
        Ok(())
    }
}

fn encode(frame: &[DVec3]) -> Vec<u8> {
    frame.iter().flat_map(DVec3::to_array).flat_map(f64::to_le_bytes).collect()
}

fn store(directory: &Path, name: &str, bytes: &[u8], files: &mut BTreeMap<String, Value>) -> Result<(), String> {
    write_new(&directory.join(name), bytes)?;
    let checksum = digest_hex(Sha256::digest(bytes).as_slice())?;
    files.insert(name.to_owned(), json!({"bytes": bytes.len(), "sha256": checksum}));
    Ok(())
}

fn digest_hex(digest: &[u8]) -> Result<String, String> {
    let mut checksum = String::with_capacity(64);
    for byte in digest {
        write!(&mut checksum, "{byte:02x}").map_err(|why| why.to_string())?;
    }
    Ok(checksum)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::File::create_new(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(|why| format!("{}: {why}", path.display()))
}
