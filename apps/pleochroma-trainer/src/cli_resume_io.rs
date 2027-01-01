//! Crash-consistent publication and verification of immutable CLI snapshots.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub(super) use super::stamps::{read_json, write_json_stamped};
use super::{
    ResumePhase, ResumeResult, RunIdentity,
    native::file_id,
    outputs::{OutputPlan, Role},
    stamps::{FileStamp, HASH, StampedPayload, stamp_file, sync_file},
};

const REQUIRED_PAYLOADS: [&str; 7] = [
    "resume.json",
    "model.ckpt.json",
    "runner-state.mpk",
    "replay.mpk",
    "trainer.json",
    "trainer-model.bpk",
    "trainer-optimizer.bpk",
];
const SCHEMA: u32 = 1;
const INVENTORY_SCHEMA: u32 = 1;
const INVENTORY: &str = "inventory.json";
const STAGING_OWNER: &str = "staging-owner.json";

/// One committed generation with what verifies it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Bundle {
    generation: String,
    iteration: usize,
    files: BTreeMap<String, FileStamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inventory: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    schema: u32,
    iteration: usize,
    generation: String,
    previous: Option<String>,
    files: BTreeMap<String, FileStamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inventory: Option<u32>,
    /// Stamps of `previous`, so a damaged latest generation can fall back to it; absent in
    /// older manifests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_bundle: Option<Bundle>,
}

impl Manifest {
    fn bundle(&self) -> Bundle {
        Bundle {
            generation: self.generation.clone(),
            iteration: self.iteration,
            files: self.files.clone(),
            inventory: self.inventory,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Inventory {
    schema: u32,
    phase: ResumePhase,
    #[serde(default)]
    identity: Option<RunIdentity>,
    bundle: Bundle,
    #[serde(default)]
    previous: Option<Bundle>,
}

#[derive(Deserialize)]
struct Counter {
    iteration: usize,
    phase: ResumePhase,
    #[serde(default)]
    identity: Option<RunIdentity>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    PayloadSync,
    PayloadReadback,
    InventoryWrite,
    StageSync,
    GenerationRename,
    RootSync,
    PointerWrite,
    PointerSync,
    PointerReplace,
    PointerParentSync,
    FallbackPromotion,
    RetiredPrune,
}

#[derive(Default)]
struct Fault(Option<Boundary>);

impl Fault {
    fn at(&self, boundary: Boundary) -> io::Result<()> {
        if self.0 == Some(boundary) {
            return Err(io::Error::other("injected snapshot failure"));
        }
        Ok(())
    }
}

pub(super) fn begin(root: &Path) -> ResumeResult<tempfile::TempDir> {
    let pending = tempfile::Builder::new()
        .prefix("staging-")
        .tempdir_in(root)?;
    write_json_stamped(&pending.path().join(STAGING_OWNER), &root.canonicalize()?)?;
    sync_directory(pending.path())?;
    sync_directory(root)?;
    Ok(pending)
}

pub(super) struct Guard<'a> {
    pub(super) plan: &'a OutputPlan,
    pub(super) verify_root: &'a dyn Fn() -> io::Result<()>,
}

pub(super) fn publish(
    pending: &tempfile::TempDir,
    root: &Path,
    manifest_path: &Path,
    iteration: usize,
    stamped: Option<&StampedPayload>,
    guard: Option<&Guard<'_>>,
) -> ResumeResult<()> {
    publish_at(
        pending,
        root,
        manifest_path,
        iteration,
        stamped,
        guard,
        &Fault::default(),
    )
}

fn publish_at(
    pending: &tempfile::TempDir,
    root: &Path,
    manifest_path: &Path,
    iteration: usize,
    stamped: Option<&StampedPayload>,
    guard: Option<&Guard<'_>>,
    fault: &Fault,
) -> ResumeResult<()> {
    if let Some(guard) = guard {
        (guard.verify_root)()?;
        guard.plan.check(Role::Latest, manifest_path)?;
    }
    let old = read_optional_manifest(manifest_path)?;
    let (fallback, retired) = old.as_ref().map_or_else(
        || Ok((None, None)),
        |manifest| verified_retention(root, manifest),
    )?;
    let token = pending
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("staging-"))
        .ok_or("recovery requires an owned staging directory")?;
    let generation = format!("generation-{iteration:08}-{token}");
    let marker = pending.path().join(STAGING_OWNER);
    if read_json::<PathBuf>(&marker)? != root.canonicalize()? {
        return Err("staging belongs to a different recovery directory".into());
    }
    fs::remove_file(marker)?;
    let files = collect_payloads(pending.path(), stamped, fault)?;
    let bundle = Bundle {
        generation,
        iteration,
        files,
        inventory: Some(INVENTORY_SCHEMA),
    };
    let counter = check_payloads(pending.path(), &bundle, true, false)?;
    let inventory = Inventory {
        schema: INVENTORY_SCHEMA,
        phase: counter.phase,
        identity: counter.identity.clone(),
        bundle,
        previous: fallback.clone(),
    };
    fault.at(Boundary::InventoryWrite)?;
    write_json_stamped(&pending.path().join(INVENTORY), &inventory)?;
    verify_inventory(pending.path(), &inventory.bundle, &counter)?;
    fault.at(Boundary::StageSync)?;
    sync_directory(pending.path())?;
    fault.at(Boundary::GenerationRename)?;
    if let Some(guard) = guard {
        (guard.verify_root)()?;
    }
    let destination = root.join(&inventory.bundle.generation);
    if metadata(&destination)?.is_some() {
        return Err("recovery generation name is occupied".into());
    }
    fs::rename(pending.path(), &destination)?;
    fault.at(Boundary::RootSync)?;
    sync_directory(root)?;
    if let Some(previous) = &fallback {
        verify(root, previous)?;
        if !independent(root, &inventory.bundle, previous)? {
            return Err("new recovery payloads share file identities with the fallback".into());
        }
    }
    let manifest = pointer(inventory.bundle, fallback);
    atomic_json(manifest_path, &manifest, guard, fault)?;
    if let Some(old) = retired
        && let Err(error) = prune_retired(root, &old, &manifest, fault)
    {
        eprintln!("warning: latest recovery is committed; old snapshot cleanup failed: {error}");
    }
    Ok(())
}

fn collect_payloads(
    pending: &Path,
    stamped: Option<&StampedPayload>,
    fault: &Fault,
) -> ResumeResult<BTreeMap<String, FileStamp>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(pending)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 recovery payload name")?;
        if !entry.file_type()?.is_file() || !REQUIRED_PAYLOADS.contains(&name.as_str()) {
            return Err(format!("unexpected recovery payload {name}").into());
        }
        fault.at(Boundary::PayloadSync)?;
        sync_file(&entry.path())?;
        fault.at(Boundary::PayloadReadback)?;
        let stamp = stamp_file(&entry.path(), HASH)?;
        if stamped.is_some_and(|known| known.name == name && known.stamp != stamp) {
            return Err(
                format!("recovery payload {name} differs from its serialized bytes").into(),
            );
        }
        files.insert(name, stamp);
    }
    Ok(files)
}

fn pointer(bundle: Bundle, previous_bundle: Option<Bundle>) -> Manifest {
    Manifest {
        schema: SCHEMA,
        iteration: bundle.iteration,
        generation: bundle.generation,
        previous: previous_bundle
            .as_ref()
            .map(|previous| previous.generation.clone()),
        files: bundle.files,
        inventory: bundle.inventory,
        previous_bundle,
    }
}

fn verified_retention(
    root: &Path,
    manifest: &Manifest,
) -> ResumeResult<(Option<Bundle>, Option<Bundle>)> {
    let latest = manifest.bundle();
    let previous = manifest.previous_bundle.as_ref();
    check_distinct(root, &latest, previous)?;
    let current_ok = verified_or_damaged(root, &latest)?;
    let previous_ok = match previous {
        Some(bundle) => verified_or_damaged(root, bundle)?,
        None => false,
    };
    if current_ok {
        // If a legacy pair shares payloads, keep its earlier copy through this commit.
        let retired = if let Some(previous) = previous.filter(|_| previous_ok) {
            independent(root, &latest, previous)?.then(|| previous.clone())
        } else {
            None
        };
        return Ok((Some(latest), retired));
    }
    if let Some(previous) = previous.filter(|_| previous_ok) {
        return Ok((Some(previous.clone()), None));
    }
    Err("existing recovery pointer has no verified generation; preserve it and inspect available recovery candidates".into())
}

fn verified_or_damaged(root: &Path, bundle: &Bundle) -> ResumeResult<bool> {
    match verify(root, bundle) {
        Ok(_) => Ok(true),
        Err(error) if corruption(error.as_ref()) => {
            eprintln!(
                "warning: recovery generation {} is unusable: {error}",
                bundle.generation
            );
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn corruption(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(io) = error.downcast_ref::<io::Error>() {
        return matches!(
            io.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::InvalidData
        );
    }
    error
        .downcast_ref::<serde_json::Error>()
        .is_some_and(|json| {
            json.is_data()
                || json.is_syntax()
                || json.is_eof()
                || json.io_error_kind() == Some(io::ErrorKind::NotFound)
        })
}

pub(super) struct Selection {
    pub(super) directory: PathBuf,
    warnings: Vec<String>,
    repair: Option<Repair>,
}

struct Repair {
    bundle: Bundle,
    previous: Option<Bundle>,
    damaged: Option<String>,
}

impl Selection {
    pub(super) fn activate(
        &self,
        root: &Path,
        manifest_path: &Path,
        guard: Option<&Guard<'_>>,
    ) -> ResumeResult<Vec<String>> {
        self.activate_at(root, manifest_path, guard, &Fault::default())
    }

    fn activate_at(
        &self,
        root: &Path,
        manifest_path: &Path,
        guard: Option<&Guard<'_>>,
        fault: &Fault,
    ) -> ResumeResult<Vec<String>> {
        let mut warnings = self.warnings.clone();
        let Some(Repair {
            bundle,
            previous,
            damaged,
        }) = &self.repair
        else {
            return Ok(warnings);
        };
        let counter = verify(root, bundle)?;
        if let Some(previous) = previous {
            verify(root, previous)?;
        }
        fault.at(Boundary::FallbackPromotion)?;
        atomic_json(
            manifest_path,
            &pointer(bundle.clone(), previous.clone()),
            guard,
            fault,
        )?;
        if let Some(damaged) = damaged {
            let from = root.join(damaged);
            let aside = root.join(format!("damaged-{damaged}"));
            warnings.push(format!(
                "warning: recovered iteration {} ({:?}) from {}; keeping suspect data from {damaged}",
                bundle.iteration, counter.phase, bundle.generation
            ));
            if let Err(error) = quarantine(root, &from, &aside) {
                warnings.push(format!(
                    "warning: could not quarantine {}: {error}",
                    from.display()
                ));
            }
        }
        Ok(warnings)
    }
}

fn quarantine(root: &Path, from: &Path, aside: &Path) -> ResumeResult<()> {
    if metadata(from)?.is_some() && metadata(aside)?.is_none() {
        fs::rename(from, aside)?;
        sync_directory(root)?;
    }
    Ok(())
}

pub(super) fn select(
    root: &Path,
    manifest_path: &Path,
    explicit: Option<&str>,
) -> ResumeResult<Selection> {
    let recorded = read_optional_manifest(manifest_path)?;
    match (recorded, explicit) {
        (None, Some(generation)) => choose_inventory(root, generation),
        (None, None) => Err(format!(
            "recovery pointer {} is missing. {}",
            manifest_path.display(),
            inventory_options(root)?
        )
        .into()),
        (Some(_), Some(_)) => {
            Err("--recover-generation requires a missing recovery pointer".into())
        }
        (Some(manifest), None) => select_recorded(root, &manifest),
    }
}

#[cfg(test)]
pub(super) fn read_committed(root: &Path, manifest_path: &Path) -> ResumeResult<PathBuf> {
    let selection = select(root, manifest_path, None)?;
    selection.activate(root, manifest_path, None)?;
    Ok(selection.directory)
}

fn select_recorded(root: &Path, manifest: &Manifest) -> ResumeResult<Selection> {
    let latest = manifest.bundle();
    check_distinct(root, &latest, manifest.previous_bundle.as_ref())?;
    match verify(root, &latest) {
        Ok(_) => {
            let mut warnings = Vec::new();
            if let Some(previous) = &manifest.previous_bundle {
                if !verified_or_damaged(root, previous)? || !independent(root, &latest, previous)? {
                    warnings.push(format!(
                        "warning: recovery redundancy is degraded for {}",
                        latest.generation
                    ));
                }
            } else {
                warnings.push(format!(
                    "warning: {} has no independently verifiable fallback",
                    latest.generation
                ));
            }
            Ok(Selection {
                directory: root.join(latest.generation),
                warnings,
                repair: None,
            })
        }
        Err(error) if corruption(error.as_ref()) => {
            let previous = manifest.previous_bundle.as_ref().ok_or_else(|| {
                format!("latest recovery {} failed verification ({error}); no verifiable previous generation is recorded", latest.generation)
            })?;
            verify(root, previous).map_err(|failure| format!(
                "latest recovery {} failed verification ({error}); previous {} also failed ({failure})",
                latest.generation, previous.generation,
            ))?;
            Ok(Selection {
                directory: root.join(&previous.generation),
                warnings: Vec::new(),
                repair: Some(Repair {
                    bundle: previous.clone(),
                    previous: None,
                    damaged: Some(latest.generation),
                }),
            })
        }
        Err(error) => Err(error),
    }
}

fn choose_inventory(root: &Path, generation: &str) -> ResumeResult<Selection> {
    generation_iteration(generation)?;
    let Inventory {
        bundle,
        previous,
        identity,
        ..
    } = read_inventory(root, generation)?;
    if identity.is_none() {
        return Err("independent inventory lacks a recorded run identity and destination plan; keep the directory and restore its external pointer from backup".into());
    }
    verify(root, &bundle)?;
    check_distinct(root, &bundle, previous.as_ref())?;
    let previous = if let Some(previous) = previous {
        if verified_or_damaged(root, &previous)? && independent(root, &bundle, &previous)? {
            Some(previous)
        } else {
            None
        }
    } else {
        None
    };
    Ok(Selection {
        directory: root.join(generation),
        warnings: Vec::new(),
        repair: Some(Repair {
            bundle,
            previous,
            damaged: None,
        }),
    })
}

fn read_inventory(root: &Path, generation: &str) -> ResumeResult<Inventory> {
    let directory = root.join(generation);
    if !fs::symlink_metadata(&directory)?.is_dir() {
        return Err(invalid("recovery generation is not a regular directory").into());
    }
    let path = directory.join(INVENTORY);
    let meta = metadata(&path)?.ok_or("independent inventory is missing; the original external manifest or a backup is required for this legacy generation")?;
    if !meta.is_file() {
        return Err(invalid("recovery inventory is not a regular file").into());
    }
    let found: Inventory = read_json(&path)?;
    if found.bundle.generation != generation {
        return Err(invalid("recovery inventory belongs to a different generation").into());
    }
    if let Some(previous) = &found.previous {
        check_bundle_name(previous)?;
        if previous.iteration > found.bundle.iteration
            || previous.generation == found.bundle.generation
        {
            return Err(invalid("inventory fallback has invalid generation linkage").into());
        }
    }
    Ok(found)
}

fn inventory_options(root: &Path) -> ResumeResult<String> {
    let mut options = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if generation_iteration(&name).is_err() {
            continue;
        }
        match read_inventory(root, &name).and_then(|inventory| {
            if inventory.identity.is_none() {
                return Err(
                    "independent inventory lacks a recorded run identity and destination plan"
                        .into(),
                );
            }
            verify(root, &inventory.bundle)
        }) {
            Ok(counter) => options.push(format!(
                "{name}: iteration {} ({:?})",
                counter.iteration, counter.phase
            )),
            Err(error) => options.push(format!("{name}: {error}")),
        }
    }
    options.sort();
    let list = if options.is_empty() {
        "No published candidates were found.".to_owned()
    } else {
        options.join("; ")
    };
    Ok(format!(
        "Select a verified candidate with --recover-generation NAME. {list}"
    ))
}

pub(super) fn require_fresh(root: &Path, manifest: &Path) -> ResumeResult<()> {
    if read_optional_manifest(manifest)?.is_some() {
        return Err(format!(
            "{} already has a recovery checkpoint; use --resume or select a new output name",
            manifest.display()
        )
        .into());
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name() == "writer.lock" && entry.file_type()?.is_file() {
            continue;
        }
        return Err(format!(
            "{} contains prior run data ({}); use --resume to inspect recovery or select a new output name",
            root.display(), entry.path().display()
        ).into());
    }
    Ok(())
}

fn read_optional_manifest(path: &Path) -> ResumeResult<Option<Manifest>> {
    let Some(meta) = metadata(path)? else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Err(invalid("recovery pointer must be a regular file").into());
    }
    let manifest: Manifest = read_json(path)?;
    if manifest.schema != SCHEMA {
        return Err(format!("unsupported latest-checkpoint schema {}", manifest.schema).into());
    }
    check_bundle_name(&manifest.bundle())?;
    if let Some(previous) = &manifest.previous
        && (generation_iteration(previous)? > manifest.iteration
            || *previous == manifest.generation)
    {
        return Err(invalid("invalid recovery fallback generation linkage").into());
    }
    if let Some(previous) = &manifest.previous_bundle {
        check_bundle_name(previous)?;
        if Some(&previous.generation) != manifest.previous.as_ref() {
            return Err(invalid(
                "fallback stamps do not belong to the recorded previous generation",
            )
            .into());
        }
    }
    Ok(Some(manifest))
}

fn check_bundle_name(bundle: &Bundle) -> ResumeResult<()> {
    if generation_iteration(&bundle.generation)? != bundle.iteration {
        return Err(invalid("recovery generation name and recorded iteration disagree").into());
    }
    Ok(())
}

fn verify(root: &Path, bundle: &Bundle) -> ResumeResult<Counter> {
    check_bundle_name(bundle)?;
    let directory = root.join(&bundle.generation);
    if !fs::symlink_metadata(&directory)?.is_dir() {
        return Err(invalid("recovery generation is not a regular directory").into());
    }
    let has_inventory = bundle.inventory.is_some();
    let counter = check_payloads(&directory, bundle, has_inventory, has_inventory)?;
    if has_inventory {
        verify_inventory(&directory, bundle, &counter)?;
    }
    Ok(counter)
}

fn verify_inventory(directory: &Path, bundle: &Bundle, counter: &Counter) -> ResumeResult<()> {
    let path = directory.join(INVENTORY);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(invalid("recovery inventory is not a regular file").into());
    }
    let inventory: Inventory = read_json(&path)?;
    if inventory.schema != INVENTORY_SCHEMA || bundle.inventory != Some(INVENTORY_SCHEMA) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unsupported recovery inventory schema",
        )
        .into());
    }
    if inventory.bundle != *bundle
        || inventory.phase != counter.phase
        || inventory.identity != counter.identity
    {
        return Err(invalid("recovery inventory disagrees with the verified payloads").into());
    }
    Ok(())
}

fn check_payloads(
    directory: &Path,
    bundle: &Bundle,
    exact: bool,
    inventory: bool,
) -> ResumeResult<Counter> {
    for required in REQUIRED_PAYLOADS {
        if !bundle.files.contains_key(required) {
            return Err(invalid(format!("recovery generation does not include {required}")).into());
        }
    }
    if exact {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let found = entry.file_name();
            if !entry.file_type()?.is_file()
                || !found.to_str().is_some_and(|name| {
                    bundle.files.contains_key(name) || (inventory && name == INVENTORY)
                })
            {
                return Err(invalid(format!(
                    "unexpected recovery member {}",
                    entry.path().display()
                ))
                .into());
            }
        }
    }
    for (name, expected) in &bundle.files {
        validate_leaf(name)?;
        let hash = expected
            .hash()
            .ok_or_else(|| invalid("malformed recovery payload stamp"))?;
        let path = directory.join(name);
        if !fs::symlink_metadata(&path)?.is_file() || stamp_file(&path, hash)? != *expected {
            return Err(invalid(format!(
                "recovery payload {} is corrupt or incomplete",
                path.display()
            ))
            .into());
        }
    }
    let counter: Counter = read_json(&directory.join("resume.json"))?;
    if counter.iteration != bundle.iteration {
        return Err(invalid("recovery manifest and resume state disagree on iteration").into());
    }
    Ok(counter)
}

fn check_distinct(root: &Path, latest: &Bundle, previous: Option<&Bundle>) -> ResumeResult<()> {
    if let Some(previous) = previous {
        let left = root.join(&latest.generation);
        let right = root.join(&previous.generation);
        if metadata(&left)?.is_some_and(|meta| meta.is_dir())
            && metadata(&right)?.is_some_and(|meta| meta.is_dir())
            && file_id(&left)? == file_id(&right)?
        {
            return Err(invalid(
                "current and previous recovery generations reference the same directory",
            )
            .into());
        }
    }
    Ok(())
}

fn independent(root: &Path, current: &Bundle, previous: &Bundle) -> ResumeResult<bool> {
    let ids = |bundle: &Bundle| -> io::Result<Vec<_>> {
        let directory = root.join(&bundle.generation);
        bundle
            .files
            .keys()
            .map(|name| file_id(&directory.join(name)))
            .collect()
    };
    let current_ids = ids(current)?;
    Ok(!ids(previous)?.iter().any(|id| current_ids.contains(id)))
}

fn prune_retired(
    root: &Path,
    retired: &Bundle,
    live: &Manifest,
    fault: &Fault,
) -> ResumeResult<()> {
    if retired.generation == live.generation || live.previous.as_ref() == Some(&retired.generation)
    {
        return Err("refusing to prune a retained recovery generation".into());
    }
    let fallback = live
        .previous_bundle
        .as_ref()
        .ok_or("no verifiable fallback; earlier data was preserved")?;
    verify(root, &live.bundle())?;
    verify(root, fallback)?;
    verify(root, retired)?;
    check_payloads(
        &root.join(&retired.generation),
        retired,
        retired.inventory.is_some(),
        retired.inventory.is_some(),
    )?;
    fault.at(Boundary::RetiredPrune)?;
    remove_flat_directory(root, &root.join(&retired.generation))?;
    sync_directory(root)?;
    Ok(())
}

pub(super) fn write_binding(path: &Path, value: &super::RunIdentity) -> ResumeResult<()> {
    if let Some(meta) = metadata(path)? {
        if !meta.is_file() {
            return Err(invalid("destination binding is not a regular file").into());
        }
        super::native::check_single_link(path)?;
    }
    atomic_json(path, value, None, &Fault::default())
}

fn atomic_json(
    path: &Path,
    value: &impl Serialize,
    guard: Option<&Guard<'_>>,
    fault: &Fault,
) -> ResumeResult<()> {
    let parent = path
        .parent()
        .ok_or("latest checkpoint needs a parent directory")?;
    fault.at(Boundary::PointerWrite)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut writer = BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
    }
    fault.at(Boundary::PointerSync)?;
    file.as_file().sync_all()?;
    fault.at(Boundary::PointerReplace)?;
    if let Some(guard) = guard {
        (guard.verify_root)()?;
        guard.plan.check(Role::Latest, path)?;
    }
    if guard.is_some() && cfg!(unix) {
        file.as_file().try_lock()?;
    }
    let installed = file.persist(path).map_err(|error| error.error)?;
    if let Some(guard) = guard {
        guard.plan.installed(path, installed)?;
    }
    fault.at(Boundary::PointerParentSync)?;
    sync_directory(parent)?;
    Ok(())
}

pub(super) fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn validate_leaf(name: &str) -> io::Result<()> {
    let mut components = Path::new(name).components();
    if !matches!(components.next(), Some(Component::Normal(_)))
        || components.next().is_some()
        || name.contains(['/', '\\'])
    {
        return Err(invalid("recovery manifest contains an invalid file name"));
    }
    Ok(())
}

fn generation_iteration(name: &str) -> io::Result<usize> {
    validate_leaf(name)?;
    let (iteration, token) = name
        .strip_prefix("generation-")
        .and_then(|rest| rest.split_once('-'))
        .ok_or_else(|| invalid("invalid recovery generation name"))?;
    if iteration.len() < 8
        || !iteration.bytes().all(|byte| byte.is_ascii_digit())
        || token.is_empty()
        || !token.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return Err(invalid("invalid recovery generation name"));
    }
    iteration
        .parse()
        .map_err(|_| invalid("invalid recovery generation iteration"))
}

fn remove_flat_directory(root: &Path, path: &Path) -> ResumeResult<()> {
    if !fs::symlink_metadata(path)?.is_dir()
        || fs::canonicalize(path)?.parent() != Some(fs::canonicalize(root)?.as_path())
    {
        return Err("not a direct child directory of the run directory".into());
    }
    let entries = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
    if entries
        .iter()
        .any(|entry| entry.file_type().map_or(true, |kind| !kind.is_file()))
    {
        return Err("directory contains unexpected non-file entries".into());
    }
    for entry in entries {
        fs::remove_file(entry.path())?;
    }
    fs::remove_dir(path)?;
    Ok(())
}

/// A Windows file flush cannot guarantee a durable directory entry using the standard API.
#[cfg(not(unix))]
fn report_directory_flush_limit() {
    static REPORTED: std::sync::Once = std::sync::Once::new();
    REPORTED.call_once(|| {
        eprintln!("warning: this platform cannot flush recovery directory metadata; renames may be lost after sudden power failure");
    });
}

pub(super) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(not(unix))]
    report_directory_flush_limit();
    if cfg!(unix) {
        File::open(path)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "cli_resume_storage_tests.rs"]
mod tests;
