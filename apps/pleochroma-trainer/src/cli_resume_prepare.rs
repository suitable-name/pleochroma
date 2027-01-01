//! Validate resume identity and reserve all destinations before any artifact writer runs.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{cli_args::CliArgs, dataset};

use super::{
    RecoverySession, ResumePhase, ResumeResult, RunIdentity, RunRecords, RunState,
    apply_resume_overrides,
    native::{FileId, file_id, key, resolve},
    outputs::{Destination, Input, OutputPlan, Role, lock_file, suffix, verify_file},
    storage, validate_resume_flags, validate_state,
};

pub fn prepare(mut parsed: CliArgs, raw: &[String]) -> ResumeResult<(CliArgs, RecoverySession)> {
    if parsed.resume.is_some() {
        return resume(&parsed, raw);
    }
    let destination = destinations(&mut parsed)?;
    let database = if parsed.dataset.uses_library() {
        Some(resolve(&dataset::find_db_path()?)?)
    } else {
        None
    };
    let inputs = identify_inputs(&parsed, database.as_deref())?;
    for input in &inputs {
        match input.role() {
            Role::Corpus => {
                let crate::cli_args::DatasetSource::Directory { path, .. } = &mut parsed.dataset
                else {
                    return Err(
                        io::Error::other("a corpus input requires a design directory").into(),
                    );
                };
                *path = utf8(&input.path)?;
            }
            Role::WarmStart => parsed.warm_start = Some(utf8(&input.path)?),
            _ => {}
        }
    }
    OutputPlan::validate(&destination, &inputs)?;
    let handle = open_session(destination.prefix.clone())?;
    storage::require_fresh(&handle.root, &handle.manifest)?;
    let plan = Arc::new(OutputPlan::reserve(&destination, inputs.clone())?);
    let identity = RunIdentity {
        root_id: handle.root_id,
        original: destination.clone(),
        owner: destination,
        inputs,
    };
    let mut session = handle.into_session(identity, plan);
    session.database = database;
    Ok((parsed, session))
}

fn resume(parsed: &CliArgs, raw: &[String]) -> ResumeResult<(CliArgs, RecoverySession)> {
    let overrides = validate_resume_flags(raw)?;
    let selected = resume_prefix(Path::new(
        parsed.resume.as_deref().ok_or("missing resume prefix")?,
    ))?;
    let handle = open_existing_session(selected)?;
    let selection = storage::select(
        &handle.root,
        &handle.manifest,
        parsed.recover_generation.as_deref(),
    )?;
    let state: RunState = storage::read_json(&selection.directory.join("resume.json"))?;
    validate_state(&state)?;

    let mut args = state.args;
    let recorded = destinations(&mut args)?;
    let mut identity = match state.identity {
        Some(identity) => {
            if identity.owner != recorded {
                return Err("recorded destinations and saved run identity disagree".into());
            }
            validate_inputs(&args, state.database.as_deref(), &identity.inputs)?;
            identity
        }
        None => RunIdentity {
            root_id: handle.root_id,
            original: recorded.clone(),
            owner: recorded,
            inputs: identify_inputs(&args, state.database.as_deref())?,
        },
    };
    let binding = handle.root.join("destination-binding.json");
    let previous_binding = read_binding(&binding, &identity)?;
    if let Some(bound) = &previous_binding
        && bound.root_id == handle.root_id
    {
        if key(&bound.owner.prefix) != key(&handle.prefix) {
            return Err("destination binding does not belong to the selected run prefix".into());
        }
        args.stats_path = utf8(&bound.owner.stats)?;
        args.weights_path = Some(utf8(&bound.owner.weights)?);
        identity = bound.clone();
    }
    let fork = apply_destinations(parsed, &mut args, &handle, &mut identity)?;
    if fork && let Some(bound) = &previous_binding {
        OutputPlan::verify_distinct_destinations(&identity.owner, &bound.owner)?;
    }
    let plan = Arc::new(OutputPlan::reserve(
        &identity.owner,
        identity.inputs.clone(),
    )?);
    let mut session = handle.into_session(identity, plan);
    session.database = state.database;
    session.phase = state.phase;
    session.records = state.records;
    args.resume = Some(utf8(&session.prefix)?);
    args.warm_start = None;
    for note in apply_resume_overrides(&mut args, parsed, &overrides)? {
        println!("{note}");
    }
    for warning in selection.activate(
        &session.root,
        &session.manifest,
        Some(&session.storage_guard(&|| session.check_root())),
    )? {
        eprintln!("{warning}");
    }
    if fork {
        session.check_root()?;
        storage::write_binding(&binding, &session.identity)?;
    }
    session.restored = Some(selection.directory);
    session.restored_iteration = Some(state.iteration);
    Ok((args, session))
}

fn apply_destinations(
    given: &CliArgs,
    args: &mut CliArgs,
    handle: &RunHandle,
    identity: &mut RunIdentity,
) -> ResumeResult<bool> {
    let is_copy =
        key(&identity.owner.prefix) != key(&handle.prefix) || identity.root_id != handle.root_id;
    match (&given.fork_stats, &given.fork_weights, is_copy) {
        (None, None, false) => Ok(false),
        (Some(stats), Some(weights), true) => {
            args.stats_path.clone_from(stats);
            args.weights_path = Some(weights.clone());
            let moved = destinations(args)?;
            if key(&moved.prefix) != key(&handle.prefix) {
                return Err("--fork-weights must derive the selected copy's recovery prefix".into());
            }
            OutputPlan::verify_distinct_destinations(&moved, &identity.owner)?;
            if identity.original != identity.owner {
                OutputPlan::verify_distinct_destinations(&moved, &identity.original)?;
            }
            identity.owner = moved;
            identity.root_id = handle.root_id;
            Ok(true)
        }
        (None, None, true) => Err(
            "this recovery belongs to another destination; a copy requires both --fork-stats and --fork-weights"
                .into(),
        ),
        _ => Err("complete fork destinations are accepted only for a copied run".into()),
    }
}

fn read_binding(path: &Path, recorded: &RunIdentity) -> ResumeResult<Option<RunIdentity>> {
    let Some(meta) = storage::metadata(path)? else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Err("destination binding is not a regular file".into());
    }
    let binding: RunIdentity = storage::read_json(path)?;
    if binding.original != recorded.original || binding.inputs != recorded.inputs {
        return Err("destination binding and recovery provenance disagree".into());
    }
    if key(&prefix_from_output(&binding.owner.weights)?) != key(&binding.owner.prefix) {
        return Err("destination binding weights and run prefix disagree".into());
    }
    OutputPlan::verify_distinct_destinations(&binding.owner, &binding.original)?;
    if binding.owner != recorded.owner {
        OutputPlan::verify_distinct_destinations(&binding.owner, &recorded.owner)?;
    }
    Ok(Some(binding))
}

fn destinations(args: &mut CliArgs) -> ResumeResult<Destination> {
    let stats = output_path(Path::new(&args.stats_path))?;
    let weights = match &args.weights_path {
        Some(path) => output_path(Path::new(path))?,
        None => suffix(&prefix_from_output(&stats)?, ".ckpt.json"),
    };
    args.stats_path = utf8(&stats)?;
    args.weights_path = Some(utf8(&weights)?);
    Ok(Destination {
        prefix: prefix_from_output(&weights)?,
        stats,
        weights,
    })
}

fn identify_inputs(args: &CliArgs, database: Option<&Path>) -> ResumeResult<Vec<Input>> {
    let mut inputs = Vec::new();
    for (role, path) in [
        (Role::Database, database),
        (Role::Corpus, args.dataset.directory().map(Path::new)),
        (Role::WarmStart, args.warm_start.as_deref().map(Path::new)),
    ] {
        if let Some(path) = path {
            inputs.push(Input::identify(path, role)?);
        }
    }
    Ok(inputs)
}

fn validate_inputs(args: &CliArgs, database: Option<&Path>, saved: &[Input]) -> ResumeResult<()> {
    let current = identify_inputs(args, database)?;
    for item in &current {
        if !saved.contains(item) {
            return Err(format!("saved input identity changed at {}", item.path.display()).into());
        }
    }
    for item in saved {
        item.verify()?;
    }
    // Warm-start input is retained in the provenance of a resumed run after the option is cleared.
    if saved
        .iter()
        .any(|item| item.role() != Role::WarmStart && !current.contains(item))
    {
        return Err("saved inputs and run configuration disagree".into());
    }
    Ok(())
}

pub(super) struct RunHandle {
    prefix: PathBuf,
    root: PathBuf,
    manifest: PathBuf,
    root_id: FileId,
    lock: File,
}

impl RunHandle {
    fn into_session(self, identity: RunIdentity, plan: Arc<OutputPlan>) -> RecoverySession {
        RecoverySession {
            prefix: self.prefix,
            root: self.root,
            manifest: self.manifest,
            database: None,
            restored: None,
            restored_iteration: None,
            phase: ResumePhase::Training,
            records: RunRecords::default(),
            lock: self.lock,
            identity,
            plan,
        }
    }
}

pub(super) fn open_session(prefix: PathBuf) -> ResumeResult<RunHandle> {
    let root = suffix(&prefix, ".run");
    match fs::create_dir(&root) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    open_existing_session(prefix)
}

fn open_existing_session(prefix: PathBuf) -> ResumeResult<RunHandle> {
    let root = suffix(&prefix, ".run");
    if !fs::symlink_metadata(&root)?.is_dir() || key(&resolve(&root)?) != key(&root) {
        return Err(format!(
            "run directory {} must be a regular directory",
            root.display()
        )
        .into());
    }
    let root_id = file_id(&root)?;
    let lock = lock_file(&root.join("writer.lock"))
        .map_err(|error| format!("cannot lock run {}: {error}", prefix.display()))?;
    check_root(&root, root_id, &lock)?;
    Ok(RunHandle {
        root,
        root_id,
        lock,
        manifest: suffix(&prefix, ".latest.json"),
        prefix,
    })
}

pub(super) fn check_root(root: &Path, expected: FileId, lock: &File) -> io::Result<()> {
    if key(&resolve(root)?) != key(root) || file_id(root)? != expected {
        return Err(io::Error::other(format!(
            "run directory identity changed at {}",
            root.display()
        )));
    }
    verify_file(&root.join("writer.lock"), lock)
}

/// These mutable journals preserve work across interrupted validations. Check their entire
/// reachable subtree before allowing the evaluation writer to reuse it.
pub(super) fn check_journal(path: &Path) -> ResumeResult<()> {
    let mut remaining = vec![path.to_owned()];
    while let Some(directory) = remaining.pop() {
        let Some(meta) = storage::metadata(&directory)? else {
            continue;
        };
        if !meta.is_dir() {
            return Err(format!(
                "journal {} must be a regular directory",
                directory.display()
            )
            .into());
        }
        for item in fs::read_dir(&directory)? {
            let item = item?;
            let kind = item.file_type()?;
            if kind.is_dir() {
                remaining.push(item.path());
            } else if kind.is_file() {
                super::native::check_single_link(&item.path())?;
            } else {
                return Err(format!("nonregular journal member {}", item.path().display()).into());
            }
        }
    }
    Ok(())
}

pub(super) fn resume_prefix(target: &Path) -> ResumeResult<PathBuf> {
    let path = output_path(target)?;
    let text = utf8(&path)?;
    if let Some(prefix) = text
        .strip_suffix(".latest.json")
        .or_else(|| text.strip_suffix(".run"))
    {
        return Ok(PathBuf::from(prefix));
    }
    if storage::metadata(&suffix(&path, ".latest.json"))?.is_some()
        || storage::metadata(&suffix(&path, ".run"))?.is_some()
    {
        return Ok(path);
    }
    let prefix = prefix_from_output(&path)?;
    if storage::metadata(&suffix(&prefix, ".latest.json"))?.is_some()
        || storage::metadata(&suffix(&prefix, ".run"))?.is_some()
    {
        return Ok(prefix);
    }
    if storage::metadata(&path)?.is_some() {
        return Err(format!(
            "{} is a weight-only checkpoint. Use --warm-start {} with the original training flags",
            path.display(),
            path.display()
        )
        .into());
    }
    Err(format!(
        "no recovery checkpoint for {} (expected {})",
        path.display(),
        suffix(&prefix, ".latest.json").display()
    )
    .into())
}

fn prefix_from_output(path: &Path) -> ResumeResult<PathBuf> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("run needs a UTF-8 file name")?;
    let stem = name
        .strip_suffix(".ckpt.json")
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name);
    if stem.is_empty() || stem == "." || stem == ".." {
        return Err("run name is empty".into());
    }
    Ok(path.with_file_name(stem))
}

fn output_path(path: &Path) -> ResumeResult<PathBuf> {
    let path = std::path::absolute(path)?;
    let name = path.file_name().ok_or("output path needs a file name")?;
    let parent = path.parent().ok_or("output path needs a parent")?;
    let path = resolve(parent)?.join(name);
    // Validate the leaf under native path semantics while keeping a symlink observable as such.
    let _ = resolve(&path)?;
    Ok(path)
}

fn utf8(path: &Path) -> ResumeResult<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("path must be UTF-8: {}", path.display()).into())
}
