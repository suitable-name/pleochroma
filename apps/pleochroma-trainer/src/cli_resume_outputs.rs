//! A run reserves every external file and its complete recovery subtree.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

use super::{
    native::{FileId, file_id, key, opened_id, resolve},
    storage::metadata,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Stats,
    Weights,
    Progress,
    Evaluation,
    Coverage,
    Latest,
    RunDirectory,
    Numbered,
    Best,
    Database,
    DatabaseJournal,
    Corpus,
    WarmStart,
}

impl Role {
    const fn writes(self) -> bool {
        !matches!(
            self,
            Self::Database | Self::DatabaseJournal | Self::Corpus | Self::WarmStart
        )
    }

    const fn tree(self) -> bool {
        matches!(self, Self::RunDirectory | Self::Corpus)
    }

    const fn family(self) -> bool {
        matches!(self, Self::Numbered | Self::Best)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Destination {
    pub(super) prefix: PathBuf,
    pub(super) stats: PathBuf,
    pub(super) weights: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Input {
    pub(super) path: PathBuf,
    pub(super) id: FileId,
    role: Role,
}

impl Input {
    pub(super) fn identify(path: &Path, role: Role) -> io::Result<Self> {
        let path = resolve(path)?;
        let meta = fs::symlink_metadata(&path)?;
        if (role.tree() && !meta.is_dir()) || (!role.tree() && !meta.is_file()) {
            return Err(conflict(format!(
                "{role:?} has an unexpected file type at {}",
                path.display()
            )));
        }
        let id = file_id(&path)?;
        Ok(Self { path, id, role })
    }

    pub(super) const fn role(&self) -> Role {
        self.role
    }

    pub(super) fn verify(&self) -> io::Result<()> {
        if Self::identify(&self.path, self.role)? != *self {
            return Err(conflict(format!(
                "{:?} identity changed at {}",
                self.role,
                self.path.display()
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Claim {
    role: Role,
    path: PathBuf,
    names: Vec<PathBuf>,
    ids: Vec<FileId>,
}

impl Claim {
    fn new(role: Role, path: &Path) -> io::Result<Self> {
        let mut names = Vec::new();
        let mut ids = Vec::new();
        if role.family() {
            if let Some(parent) = path.parent()
                && metadata(parent)?.is_some()
            {
                for entry in fs::read_dir(parent)? {
                    let entry = entry?;
                    if family_contains(role, path, &entry.path()) {
                        collect_member(&entry.path(), false, &mut names, &mut ids)?;
                    }
                }
            }
        } else {
            collect_member(path, role.tree(), &mut names, &mut ids)?;
            if role == Role::RunDirectory && metadata(path)?.is_some() {
                collect_tree(path, true, &mut names, &mut ids)?;
            }
            if role == Role::Corpus {
                collect_tree(path, false, &mut names, &mut ids)?;
            }
        }
        Ok(Self {
            role,
            path: key(&normalized_claim(role, path)?),
            names,
            ids,
        })
    }

    fn includes(&self, path: &Path) -> bool {
        if self.role.tree() {
            key(path).starts_with(&self.path)
        } else if self.role.family() {
            family_contains(self.role, &self.path, path)
        } else {
            self.path == key(path)
        }
    }

    fn overlaps(&self, other: &Self) -> io::Result<()> {
        if !self.role.writes() && !other.role.writes() {
            return Ok(());
        }
        if other.path.ancestors().any(|path| self.includes(path))
            || self.path.ancestors().any(|path| other.includes(path))
            || (self.role == other.role && self.role.family() && self.path == other.path)
            || other.names.iter().any(|name| self.includes(name))
            || self.names.iter().any(|name| other.includes(name))
            || other.ids.iter().any(|id| self.ids.contains(id))
        {
            return Err(conflict(format!(
                "{:?} {} conflicts with {:?} {}",
                self.role,
                self.path.display(),
                other.role,
                other.path.display()
            )));
        }
        Ok(())
    }
}

fn collect_member(
    path: &Path,
    tree: bool,
    names: &mut Vec<PathBuf>,
    ids: &mut Vec<FileId>,
) -> io::Result<()> {
    if metadata(path)?.is_none() {
        return Ok(());
    }
    let resolved = resolve(path)?;
    if (tree && !resolved.is_dir()) || (!tree && !resolved.is_file()) {
        return Err(conflict(format!(
            "unexpected file type at {}",
            path.display()
        )));
    }
    ids.push(file_id(&resolved)?);
    names.push(resolved);
    Ok(())
}

fn collect_tree(
    root: &Path,
    recursive: bool,
    names: &mut Vec<PathBuf>,
    ids: &mut Vec<FileId>,
) -> io::Result<()> {
    let mut pending = vec![root.to_owned()];
    while let Some(parent) = pending.pop() {
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if !recursive && !kind.is_file() && !kind.is_symlink() {
                continue;
            }
            if recursive && kind.is_symlink() {
                return Err(conflict(format!(
                    "symbolic link in recovery directory: {}",
                    entry.path().display()
                )));
            }
            collect_member(&entry.path(), kind.is_dir(), names, ids)?;
            if kind.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    Ok(())
}

fn normalized_claim(role: Role, path: &Path) -> io::Result<PathBuf> {
    if role.family() {
        let parent = path
            .parent()
            .ok_or_else(|| conflict("checkpoint stem needs a directory"))?;
        let stem = path
            .file_name()
            .ok_or_else(|| conflict("checkpoint stem is empty"))?;
        Ok(resolve(parent)?.join(stem))
    } else {
        resolve(path)
    }
}

fn family_contains(role: Role, stem: &Path, path: &Path) -> bool {
    let path = key(path);
    let stem = key(stem);
    if path.parent() != stem.parent() {
        return false;
    }
    let Some(stem) = stem.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some(suffix) = name.strip_prefix(stem) else {
        return false;
    };
    let suffix = suffix.to_ascii_lowercase();
    let Some(body) = suffix.strip_suffix(".json") else {
        return false;
    };
    match role {
        Role::Numbered => body.strip_prefix("-iter").is_some_and(|iteration| {
            !iteration.is_empty() && iteration.bytes().all(|byte| byte.is_ascii_digit())
        }),
        Role::Best => {
            body == "-best-validation-v3"
                || body
                    .strip_prefix("-best-validation-v3.")
                    .is_some_and(|tag| {
                        !tag.is_empty() && tag.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
        }
        _ => false,
    }
}

pub(super) fn suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = OsString::from(path.as_os_str());
    value.push(suffix);
    value.into()
}

#[derive(Debug)]
pub struct OutputPlan {
    claims: Vec<Claim>,
    initial: BTreeMap<PathBuf, FileId>,
    parents: BTreeMap<PathBuf, FileId>,
    // Each successful atomic replacement installs a new identity for that destination.
    written: Mutex<BTreeMap<PathBuf, FileId>>,
    inputs: Vec<Input>,
    leases: Vec<Lease>,
    held: Mutex<BTreeMap<PathBuf, File>>,
}

impl OutputPlan {
    pub(super) fn verify_distinct_destinations(
        moved: &Destination,
        previous: &Destination,
    ) -> io::Result<()> {
        let old = declarations(previous)?
            .into_iter()
            .map(|(role, path)| Claim {
                role,
                path: key(&path),
                names: Vec::new(),
                ids: Vec::new(),
            })
            .collect::<Vec<_>>();
        for (role, path) in declarations(moved)? {
            let new = Claim {
                role,
                path: key(&path),
                names: Vec::new(),
                ids: Vec::new(),
            };
            for previous in &old {
                new.overlaps(previous)?;
            }
        }
        Ok(())
    }

    /// Pure conflict and name validation of a destination and its inputs without creating any
    /// reservation state.
    pub(super) fn validate(dest: &Destination, inputs: &[Input]) -> io::Result<()> {
        claims(dest, inputs).map(|_| ())
    }

    pub(super) fn reserve(dest: &Destination, inputs: Vec<Input>) -> io::Result<Self> {
        let (declarations, claims) = claims(dest, &inputs)?;
        let mut registry_parents = BTreeSet::new();
        let mut parents = BTreeMap::new();
        let mut initial = BTreeMap::new();
        for ((role, path), claim) in declarations.iter().zip(&claims) {
            let parent = path
                .parent()
                .ok_or_else(|| conflict("output parent is missing"))?;
            fs::create_dir_all(parent)?;
            if key(&resolve(parent)?) != key(parent) {
                return Err(conflict(format!(
                    "output directory changed at {}",
                    parent.display()
                )));
            }
            parents.insert(key(parent), file_id(parent)?);
            registry_parents.insert(parent.to_owned());
            if !role.tree() {
                for (name, id) in claim.names.iter().zip(&claim.ids) {
                    initial.insert(key(name), *id);
                }
            }
        }
        let leases = reserve(&registry_parents, &inputs, &claims)?;
        let held = hold_ids(&claims)?;
        let plan = Self {
            claims,
            initial,
            parents,
            written: Mutex::default(),
            inputs,
            leases,
            held: Mutex::new(held),
        };
        plan.verify_inputs()?;
        Ok(plan)
    }

    pub(crate) fn check(&self, role: Role, path: &Path) -> io::Result<()> {
        self.verify_leases()?;
        let normalized = resolve(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| conflict("output parent is missing"))?;
        if key(&normalized) != key(path)
            || self.parents.get(&key(parent)).copied() != Some(file_id(parent)?)
            || !self
                .claims
                .iter()
                .any(|claim| claim.role == role && claim.includes(path))
        {
            return Err(conflict(format!(
                "unreserved or replaced {role:?} destination {}",
                path.display()
            )));
        }
        let current = if let Some(meta) = metadata(path)? {
            if !meta.is_file() {
                return Err(conflict(format!(
                    "nonregular {role:?} destination {}",
                    path.display()
                )));
            }
            super::native::check_single_link(path)?;
            Some(file_id(path)?)
        } else {
            None
        };
        let path_key = key(path);
        let expected = {
            let installed = self
                .written
                .lock()
                .map_err(|_| conflict("output identity tracking failed"))?;
            installed
                .get(&path_key)
                .or_else(|| self.initial.get(&path_key))
                .copied()
        };
        if current != expected {
            return Err(conflict(format!(
                "{role:?} destination identity changed at {}",
                path.display()
            )));
        }
        Ok(())
    }

    pub(crate) fn installed(&self, path: &Path, file: File) -> io::Result<()> {
        let id = opened_id(&file)?;
        if !self
            .claims
            .iter()
            .any(|claim| claim.role.family() && claim.includes(path))
        {
            self.held
                .lock()
                .map_err(|_| conflict("output file lock tracking failed"))?
                .insert(key(path), file);
        }
        self.written
            .lock()
            .map_err(|_| conflict("output identity tracking failed"))?
            .insert(key(path), id);
        Ok(())
    }

    pub(crate) fn write<T, E>(
        &self,
        role: Role,
        path: &Path,
        write: impl FnOnce(&Path) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<io::Error>,
    {
        self.check(role, path)?;
        let parent = path
            .parent()
            .ok_or_else(|| conflict("output needs a parent"))?;
        let staging = tempfile::Builder::new()
            .prefix(".trainer-output-")
            .tempdir_in(parent)?;
        let scratch = staging.path().join(
            path.file_name()
                .ok_or_else(|| conflict("output needs a file name"))?,
        );
        let result = write(&scratch)?;
        let file = OpenOptions::new().read(true).write(true).open(&scratch)?;
        file.sync_all()?;
        if cfg!(unix) {
            file.try_lock().map_err(|error| match error {
                std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
                std::fs::TryLockError::Error(error) => error,
            })?;
        }
        self.check(role, path)?;
        fs::rename(&scratch, path)?;
        self.installed(path, file)?;
        super::storage::sync_directory(parent)?;
        Ok(result)
    }

    pub(crate) fn save_checkpoint(
        &self,
        role: Role,
        path: &Path,
        runner: &crate::runner::TrainingRunner,
    ) -> super::ResumeResult<()> {
        self.check(role, path)?;
        let mut installed = None;
        runner.checkpoint().save_guarded(path, |file| {
            self.check(role, path)?;
            if cfg!(unix) {
                file.try_lock()?;
            }
            installed = Some(file.try_clone()?);
            Ok(())
        })?;
        self.installed(
            path,
            installed.ok_or_else(|| conflict("missing checkpoint publication identity"))?,
        )?;
        Ok(())
    }

    pub(super) fn verify_leases(&self) -> io::Result<()> {
        for lease in &self.leases {
            let directory = lease.directory.path();
            if !fs::symlink_metadata(directory)?.is_dir() {
                return Err(conflict(format!(
                    "output reservation was replaced at {}",
                    directory.display()
                )));
            }
            verify_file(&directory.join("writer.lock"), &lease.lock)?;
        }
        Ok(())
    }

    pub(super) fn verify_inputs(&self) -> io::Result<()> {
        for input in &self.inputs {
            input.verify()?;
        }
        Ok(())
    }
}

type Declaration = (Role, PathBuf);
type Declarations = Vec<Declaration>;

fn declarations(dest: &Destination) -> io::Result<Declarations> {
    let weights = &dest.weights;
    let stem = weights
        .file_stem()
        .ok_or_else(|| conflict("weights need a file stem"))?;
    let stats = &dest.stats;
    Ok(vec![
        (Role::Stats, stats.clone()),
        (Role::Weights, weights.clone()),
        (Role::Progress, suffix(stats, ".progress.json")),
        (Role::Coverage, stats.with_extension("coverage.json")),
        (Role::Evaluation, crate::cli_entry::evaluation_path(stats)),
        (Role::Latest, suffix(&dest.prefix, ".latest.json")),
        (Role::RunDirectory, suffix(&dest.prefix, ".run")),
        (Role::Numbered, weights.with_file_name(stem)),
        (Role::Best, weights.with_file_name(stem)),
    ])
}

fn claims(dest: &Destination, inputs: &[Input]) -> io::Result<(Declarations, Vec<Claim>)> {
    let declarations = declarations(dest)?;
    let mut claims = Vec::<Claim>::new();
    for (role, path) in &declarations {
        let claim = Claim::new(*role, path)?;
        for other in &claims {
            claim.overlaps(other)?;
        }
        claims.push(claim);
    }
    for input in inputs {
        input.verify()?;
        let mut paths = vec![(input.role, input.path.clone())];
        if input.role == Role::Database {
            paths.extend(
                ["-wal", "-shm", "-journal"]
                    .map(|tag| (Role::DatabaseJournal, suffix(&input.path, tag))),
            );
        }
        for (role, path) in paths {
            let claim = Claim::new(role, &path)?;
            for other in &claims {
                claim.overlaps(other)?;
            }
            claims.push(claim);
        }
    }
    reject_unsafe_names(&declarations)?;
    Ok((declarations, claims))
}

fn has_extension(name: &str, suffix: &str) -> bool {
    name.as_bytes().ends_with(suffix.as_bytes())
}

fn reject_unsafe_names(declarations: &[Declaration]) -> io::Result<()> {
    for (role, path) in declarations {
        if path.to_str().is_none() {
            return Err(conflict(format!("{role:?} needs a UTF-8 output path")));
        }
        if path.file_name().is_some_and(|name| {
            let name = name.to_string_lossy().to_ascii_lowercase();
            name == REGISTRY
                || name.starts_with(".checkpoint-export-")
                || name.starts_with(".trainer-output-")
        }) {
            return Err(conflict(format!(
                "{role:?} uses a reserved internal name: {}",
                path.display()
            )));
        }
        if path.parent().is_some_and(|parent| {
            parent.components().any(|component| {
                let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
                has_extension(&name, ".run")
                    || name == REGISTRY
                    || name.starts_with(".checkpoint-export-")
                    || name.starts_with(".trainer-output-")
            })
        }) {
            return Err(conflict(format!(
                "{role:?} is inside a reserved recovery subtree: {}",
                path.display()
            )));
        }
        if !role.family() && metadata(path)?.is_some_and(|meta| meta.is_symlink()) {
            return Err(conflict(format!(
                "{role:?} is a symbolic link at {}",
                path.display()
            )));
        }
        if role.family()
            && let Some(parent) = path.parent()
            && metadata(parent)?.is_some()
        {
            for entry in fs::read_dir(parent)? {
                let entry = entry?;
                if family_contains(*role, path, &entry.path()) && entry.file_type()?.is_symlink() {
                    return Err(conflict(format!(
                        "{role:?} is a symbolic link at {}",
                        entry.path().display()
                    )));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn lock_file(path: &Path) -> io::Result<File> {
    let file = open_lock(path)?;
    file.try_lock()?;
    verify_file(path, &file)?;
    Ok(file)
}

fn open_lock(path: &Path) -> io::Result<File> {
    if metadata(path)?.is_some_and(|meta| !meta.is_file()) {
        return Err(conflict(format!(
            "writer lock is not a regular file: {}",
            path.display()
        )));
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

pub(super) fn verify_file(path: &Path, file: &File) -> io::Result<()> {
    if !metadata(path)?.is_some_and(|meta| meta.is_file()) || file_id(path)? != opened_id(file)? {
        return Err(conflict(format!(
            "writer lock identity changed at {}",
            path.display()
        )));
    }
    Ok(())
}

const REGISTRY: &str = ".pleochroma-trainer-output-reservations-v1";

#[derive(Debug)]
struct Lease {
    lock: File,
    directory: tempfile::TempDir,
}

fn reserve(
    parents: &BTreeSet<PathBuf>,
    inputs: &[Input],
    claims: &[Claim],
) -> io::Result<Vec<Lease>> {
    let mut unique = BTreeMap::new();
    for parent in parents {
        unique.insert(file_id(parent)?, (parent.clone(), true));
    }
    for input in inputs {
        if let Some(parent) = input.path.parent() {
            unique
                .entry(file_id(parent)?)
                .or_insert_with(|| (parent.to_owned(), false));
        }
    }
    let mut gates = Vec::new();
    for (id, (parent, required)) in unique {
        let registry = parent.join(REGISTRY);
        match fs::create_dir(&registry) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error)
                if !required
                    && matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem
                    ) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        }
        if file_id(&parent)? != id || !fs::symlink_metadata(&registry)?.is_dir() {
            return Err(conflict(
                "the output reservation registry is not a regular directory",
            ));
        }
        let gate_path = registry.join("registry.lock");
        let gate = open_lock(&gate_path)?;
        gate.lock()?;
        verify_file(&gate_path, &gate)?;
        gates.push((registry, gate));
    }
    let mut leases = Vec::new();
    for (registry, _gate) in &gates {
        for item in fs::read_dir(registry)? {
            let item = item?;
            if item.file_name().to_string_lossy().starts_with("lease-")
                && item.file_type()?.is_dir()
            {
                inspect_lease(&item.path(), claims)?;
            }
        }
        let directory = tempfile::Builder::new()
            .prefix("lease-")
            .tempdir_in(registry)?;
        let lock = lock_file(&directory.path().join("writer.lock"))?;
        let description = File::create_new(directory.path().join("claims.json"))?;
        serde_json::to_writer(&description, claims)?;
        description.sync_all()?;
        leases.push(Lease { lock, directory });
    }
    Ok(leases)
}

fn inspect_lease(path: &Path, claims: &[Claim]) -> io::Result<()> {
    let lock = path.join("writer.lock");
    if !metadata(&lock)?.is_some_and(|meta| meta.is_file()) {
        return Ok(());
    }
    let file = OpenOptions::new().read(true).write(true).open(&lock)?;
    match file.try_lock() {
        Ok(()) => Ok(()), // A stale lease is harmless and remains available for diagnosis.
        Err(std::fs::TryLockError::WouldBlock) => {
            let description = path.join("claims.json");
            if !fs::symlink_metadata(&description)?.is_file() {
                return Err(conflict(format!(
                    "invalid active output reservation at {}",
                    path.display()
                )));
            }
            let active: Vec<Claim> = serde_json::from_reader(File::open(description)?)?;
            for claim in claims {
                for other in &active {
                    claim.overlaps(other)?;
                }
            }
            Ok(())
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

fn hold_ids(claims: &[Claim]) -> io::Result<BTreeMap<PathBuf, File>> {
    let mut files = BTreeMap::new();
    for claim in claims {
        if !claim.role.writes() || claim.role.tree() {
            continue;
        }
        for (path, id) in claim.names.iter().zip(&claim.ids) {
            super::native::check_single_link(path)?;
            let file = File::open(path)?;
            if opened_id(&file)? != *id {
                return Err(conflict(format!(
                    "{:?} identity changed at {}",
                    claim.role,
                    path.display()
                )));
            }
            if cfg!(unix) {
                file.try_lock()?;
            }
            if !claim.role.family() {
                files.insert(key(path), file);
            }
        }
    }
    Ok(files)
}

fn conflict(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[cfg(test)]
#[path = "cli_resume_outputs_tests.rs"]
mod tests;
