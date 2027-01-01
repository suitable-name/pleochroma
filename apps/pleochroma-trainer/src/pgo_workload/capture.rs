//! Retain and restore a real incomplete recovery without modifying its payloads.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use super::{Result, files};

const REQUIRED: [&str; 7] = [
    "resume.json",
    "model.ckpt.json",
    "runner-state.mpk",
    "replay.mpk",
    "trainer.json",
    "trainer-model.bpk",
    "trainer-optimizer.bpk",
];
const INVENTORY: &str = "inventory.json";
const INVENTORY_SCHEMA: u32 = 1;

#[derive(Clone, Deserialize, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    #[serde(default)]
    fnv1a: Option<u64>,
    #[serde(default)]
    mul_rotate64: Option<u64>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
struct Generation {
    #[serde(rename = "generation")]
    name: String,
    iteration: usize,
    files: BTreeMap<String, Stamp>,
    #[serde(default)]
    inventory: Option<u32>,
}

#[derive(Deserialize)]
struct Inventory {
    schema: u32,
    #[serde(default)]
    identity: Option<serde_json::Value>,
    bundle: Generation,
}

#[derive(Deserialize)]
pub(super) struct Manifest {
    schema: u32,
    pub(super) iteration: usize,
    pub(super) generation: String,
    files: BTreeMap<String, Stamp>,
    #[serde(default)]
    inventory: Option<u32>,
    #[serde(default)]
    previous_bundle: Option<Generation>,
}

fn valid_generation_name(name: &str) -> bool {
    files::leaf(name) && name.starts_with("generation-")
}

impl Manifest {
    pub(super) fn validate(&self) -> Result<()> {
        if self.schema != 1
            || !valid_generation_name(&self.generation)
            || !REQUIRED.iter().all(|name| self.files.contains_key(*name))
            || !self.files.keys().all(|name| files::leaf(name))
            || self
                .inventory
                .is_some_and(|schema| schema != INVENTORY_SCHEMA)
            || self.previous_bundle.as_ref().is_some_and(|previous| {
                !valid_generation_name(&previous.name)
                    || !REQUIRED
                        .iter()
                        .all(|name| previous.files.contains_key(*name))
                    || !previous.files.keys().all(|name| files::leaf(name))
                    || previous
                        .inventory
                        .is_some_and(|schema| schema != INVENTORY_SCHEMA)
            })
        {
            return Err("Unsupported recovery manifest; update the profiling workload".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
pub(super) struct State {
    pub(super) iteration: usize,
    pub(super) phase: String,
}

pub(super) struct Capture {
    directory: PathBuf,
    total: usize,
    saved: Option<(usize, tempfile::TempDir)>,
}

impl Capture {
    pub(super) fn new(directory: &Path, total: usize) -> Self {
        Self {
            directory: directory.to_owned(),
            total,
            saved: None,
        }
    }

    pub(super) fn poll(&mut self) -> Result<()> {
        match self.try_capture() {
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
            {
                Ok(())
            }
            result => result,
        }
    }

    fn try_capture(&mut self) -> Result<()> {
        let manifest_path = self.directory.join("run.latest.json");
        files::regular_file(&manifest_path)?;
        let bytes = fs::read(manifest_path)?;
        let manifest: Manifest = serde_json::from_slice(&bytes)?;
        manifest.validate()?;
        if manifest.iteration >= self.total
            || self
                .saved
                .as_ref()
                .is_some_and(|(iteration, _)| *iteration >= manifest.iteration)
        {
            return Ok(());
        }
        let root = self.directory.join("run.run");
        files::regular_directory(&root)?;
        let source = root.join(&manifest.generation);
        files::regular_directory(&source)?;
        let state: State = files::read_json(&source.join("resume.json"))?;
        if state.iteration != manifest.iteration || state.phase != "Training" {
            return Ok(());
        }
        let latest = Generation {
            name: manifest.generation.clone(),
            iteration: manifest.iteration,
            files: manifest.files.clone(),
            inventory: manifest.inventory,
        };
        if latest.inventory.is_some() {
            validate_inventory(&root, &latest)?;
        }
        let pending = tempfile::Builder::new()
            .prefix("capture-")
            .tempdir_in(&self.directory)?;
        copy_generation(
            &source,
            &pending.path().join(&latest.name),
            &latest.files,
            latest.inventory,
        )?;
        if let Some(previous) = &manifest.previous_bundle
            && let Err(error) = capture_generation(&root, previous, pending.path())
        {
            // A concurrent commit replaces the pointer before pruning the retired previous
            // generation; retry from the newer pointer instead of failing the capture.
            if fs::read(self.directory.join("run.latest.json"))? != bytes {
                return Ok(());
            }
            return Err(error);
        }
        // Exact manifest bytes retain the checksums, which the actual trainer verifies
        // during recovery. No phase, iteration, paths, RNG or model state is altered.
        fs::write(pending.path().join("manifest.json"), bytes)?;
        // Replace the previous owned temporary copy only after the new one is complete.
        // Dropping that old copy keeps capture storage bounded for long profiles.
        self.saved = Some((manifest.iteration, pending));
        Ok(())
    }

    pub(super) fn restore(self) -> Result<usize> {
        let (iteration, saved) = self
            .saved
            .ok_or("no incomplete recovery was captured; refusing a completed-run no-op resume")?;
        let manifest_path = saved.path().join("manifest.json");
        let manifest: Manifest = files::read_json(&manifest_path)?;
        manifest.validate()?;
        let root = self.directory.join("run.run");
        files::regular_directory(&root)?;
        let archive = self.directory.join("first-pass-recovery");
        if archive.try_exists()? {
            return Err("first-pass recovery archive already exists".into());
        }
        // The whole tree includes journals for later model weights. Restoring into
        // a fresh tree prevents those completed cases being reused after this rewind.
        fs::rename(&root, archive)?;
        fs::create_dir(&root)?;
        files::copy_flat(
            &saved.path().join(&manifest.generation),
            &root.join(&manifest.generation),
        )?;
        if let Some(previous) = &manifest.previous_bundle {
            files::copy_flat(
                &saved.path().join(&previous.name),
                &root.join(&previous.name),
            )?;
        }
        let mut pending = tempfile::NamedTempFile::new_in(&self.directory)?;
        io::copy(&mut fs::File::open(manifest_path)?, pending.as_file_mut())?;
        pending.as_file().sync_all()?;
        pending
            .persist(self.directory.join("run.latest.json"))
            .map_err(|error| error.error)?;
        // Retain just this replayed capture as evidence beside the first-pass archive.
        let _retained = saved.keep();
        Ok(iteration)
    }
}

fn capture_generation(root: &Path, generation: &Generation, pending: &Path) -> Result<()> {
    files::regular_directory(&root.join(&generation.name))?;
    if generation.inventory.is_some() {
        validate_inventory(root, generation)?;
    }
    copy_generation(
        &root.join(&generation.name),
        &pending.join(&generation.name),
        &generation.files,
        generation.inventory,
    )
}

fn validate_inventory(root: &Path, generation: &Generation) -> Result<()> {
    let path = root.join(&generation.name).join(INVENTORY);
    let inventory: Inventory = match files::read_json(&path) {
        Ok(inventory) => inventory,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
        {
            return Err(format!("recovery inventory is missing for {}", generation.name).into());
        }
        Err(error) => return Err(error),
    };
    if inventory.schema != INVENTORY_SCHEMA
        || inventory.identity.is_none()
        || generation.inventory != Some(INVENTORY_SCHEMA)
        || inventory.bundle != *generation
    {
        return Err("Unsupported recovery inventory; update the profiling workload".into());
    }
    Ok(())
}

fn copy_generation(
    source: &Path,
    destination: &Path,
    stamps: &BTreeMap<String, Stamp>,
    inventory: Option<u32>,
) -> Result<()> {
    files::regular_directory(source)?;
    fs::create_dir(destination)?;
    let mut copied = BTreeMap::new();
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "recovery capture requires UTF-8 member names")?;
        files::regular_file(&entry.path())?;
        if name == INVENTORY && inventory.is_none() {
            continue;
        }
        let bytes = fs::copy(entry.path(), destination.join(&name))?;
        copied.insert(name, bytes);
    }
    if stamps
        .iter()
        .any(|(name, stamp)| copied.get(name) != Some(&stamp.bytes))
    {
        return Err("recovery capture size mismatch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn stamp(bytes: u64) -> Stamp {
        Stamp {
            bytes,
            fnv1a: None,
            mul_rotate64: None,
        }
    }

    fn manifest(generation: &str, iteration: usize, schema: u32) -> Manifest {
        let files = REQUIRED
            .iter()
            .map(|name| ((*name).to_owned(), stamp(1)))
            .collect();
        Manifest {
            schema,
            iteration,
            generation: generation.into(),
            files,
            inventory: None,
            previous_bundle: None,
        }
    }

    type Files = BTreeMap<String, Value>;

    fn write_generation(
        root: &Path,
        generation: &str,
        iteration: usize,
        with_inventory: bool,
    ) -> Files {
        let directory = root.join(generation);
        fs::create_dir(&directory).unwrap();
        let mut files = Files::new();
        for name in REQUIRED {
            let bytes = if name == "resume.json" {
                serde_json::to_vec(&json!({"iteration": iteration, "phase": "Training"})).unwrap()
            } else {
                format!("{generation} {name}").into_bytes()
            };
            fs::write(directory.join(name), &bytes).unwrap();
            files.insert(
                (*name).to_owned(),
                json!({"bytes": bytes.len(), "mul_rotate64": 17}),
            );
        }
        if with_inventory {
            let inventory = json!({
                "schema": 1,
                "phase": "Training",
                "identity": {"run": generation},
                "bundle": {
                    "generation": generation,
                    "iteration": iteration,
                    "files": files.clone(),
                    "inventory": 1,
                },
                "previous": null,
            });
            fs::write(
                directory.join(INVENTORY),
                serde_json::to_vec(&inventory).unwrap(),
            )
            .unwrap();
        }
        files
    }

    fn snapshot(directory: &Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().into_string().unwrap(),
                    fs::read(entry.path()).unwrap(),
                )
            })
            .collect()
    }

    /// P1-04: capture and restore keep the complete committed generation set, including both
    /// inventories, so the restored tree stays resumable.
    #[test]
    fn capture_restore_leaves_a_resumable_generation() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        let root = directory.join("run.run");
        fs::create_dir(&root).unwrap();
        let latest = "generation-00000020-latest";
        let previous = "generation-00000019-previous";
        let latest_files = write_generation(&root, latest, 20, true);
        let previous_files = write_generation(&root, previous, 19, true);
        let pointer = json!({
            "schema": 1,
            "iteration": 20,
            "generation": latest,
            "previous": previous,
            "files": latest_files,
            "inventory": 1,
            "previous_bundle": {
                "generation": previous,
                "iteration": 19,
                "files": previous_files,
                "inventory": 1,
            },
        });
        let manifest_bytes = serde_json::to_vec(&pointer).unwrap();
        fs::write(directory.join("run.latest.json"), &manifest_bytes).unwrap();
        let captured = [
            (latest, snapshot(&root.join(latest))),
            (previous, snapshot(&root.join(previous))),
        ];
        let mut capture = Capture::new(directory, 100);
        capture.poll().unwrap();
        assert_eq!(capture.restore().unwrap(), 20);
        assert_eq!(
            fs::read(directory.join("run.latest.json")).unwrap(),
            manifest_bytes
        );
        for (generation, before) in captured {
            let restored = root.join(generation);
            assert!(
                restored.join(INVENTORY).is_file(),
                "{generation} inventory is restored"
            );
            assert_eq!(
                snapshot(&restored),
                before,
                "{generation} is restored verbatim"
            );
        }
    }

    /// P1-04: a legacy generation has no inventory flag, so a stray inventory.json is left out
    /// of the capture and the restore.
    #[test]
    fn legacy_generation_capture_omits_a_stray_inventory() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        let root = directory.join("run.run");
        fs::create_dir(&root).unwrap();
        let generation = "generation-00000020-legacy";
        let files = write_generation(&root, generation, 20, true);
        assert!(root.join(generation).join(INVENTORY).is_file());
        let pointer = json!({
            "schema": 1,
            "iteration": 20,
            "generation": generation,
            "previous": null,
            "files": files,
        });
        fs::write(
            directory.join("run.latest.json"),
            serde_json::to_vec(&pointer).unwrap(),
        )
        .unwrap();
        let before = snapshot(&root.join(generation));
        let mut capture = Capture::new(directory, 100);
        capture.poll().unwrap();
        assert_eq!(capture.restore().unwrap(), 20);
        let restored = root.join(generation);
        for name in REQUIRED {
            assert_eq!(&fs::read(restored.join(name)).unwrap(), &before[name]);
        }
        assert!(
            !restored.join(INVENTORY).exists(),
            "a stray legacy inventory must not be copied"
        );
    }

    #[test]
    fn a_complete_manifest_validates_and_every_contract_violation_is_refused() {
        let good = manifest("generation-1", 3, 1);
        assert!(good.validate().is_ok(), "the complete manifest is valid");

        let bad_schema = manifest("generation-1", 3, 2);
        assert!(bad_schema.validate().is_err());
        let bad_generation = manifest("../generation-1", 3, 1);
        assert!(bad_generation.validate().is_err());
        let missing = {
            let mut value = manifest("generation-1", 3, 1);
            value.files.remove("trainer.json");
            value
        };
        assert!(missing.validate().is_err());
        let dirty_name = {
            let mut value = manifest("generation-1", 3, 1);
            value.files.insert("dir/file".into(), stamp(1));
            value
        };
        assert!(dirty_name.validate().is_err());
    }

    /// P1-04: an inventory manifest must name a valid leaf for its recorded previous generation.
    #[test]
    fn previous_bundle_requires_a_valid_generation_name_with_inventory() {
        let mut valid = manifest("generation-00000020-latest", 20, 1);
        valid.inventory = Some(1);
        valid.previous_bundle = Some(Generation {
            name: "generation-00000019-previous".into(),
            iteration: 19,
            files: valid.files.clone(),
            inventory: Some(1),
        });
        assert!(valid.validate().is_ok());
        for bad in [
            "../generation-00000019-previous",
            "generation-00000019/previous",
            "other-00000019",
        ] {
            let mut value = manifest("generation-00000020-latest", 20, 1);
            value.inventory = Some(1);
            let mut previous = valid.previous_bundle.clone().unwrap();
            previous.name = bad.into();
            value.previous_bundle = Some(previous);
            assert!(value.validate().is_err(), "{bad} must be refused");
        }
    }
}
