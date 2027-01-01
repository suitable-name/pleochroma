//! Exclusive destinations for diagnostic captures.
//!
//! The manifest lists files created by the run, and a new run reserves its folder and removes its
//! own older runs.

use pleochroma_net::atomic_write::StagedFile;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs::{self, File},
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_RUN: AtomicU64 = AtomicU64::new(0);
const MANIFEST: &str = "owned-files.txt";
/// How many runs of one id stay, the new one included.
const KEPT_RUNS: usize = 3;

#[derive(Clone, Copy)]
pub enum Category {
    Debug,
    Failures,
}

pub struct CaptureFiles {
    directory: PathBuf,
    manifest: File,
    logs: BTreeMap<String, File>,
}

impl CaptureFiles {
    /// Reserves a fresh run directory in the real capture folder without using any previous run.
    ///
    /// Older runs of the same id and category go, all but the newest three. A run folder that
    /// holds anything the run did not list stays, and a failed removal is no error.
    ///
    /// # Errors
    ///
    /// Returns an error when `id` is empty or holds anything but ASCII letters, digits and
    /// hyphens, when the capture folder cannot be resolved or resolves outside its designated
    /// path, or when the run directory or its manifest cannot be created.
    pub fn reserve(output: &Path, category: Category, id: &str) -> io::Result<Self> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "capture id must contain only ASCII letters, digits, and hyphens",
            ));
        }
        let output = output.canonicalize()?;
        let parent = output.join(match category {
            Category::Debug => "debug",
            Category::Failures => "failures",
        });
        match fs::create_dir(&parent) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        if parent.canonicalize()? != parent {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "capture folder resolves outside its designated path",
            ));
        }
        let directory = reserve_directory(&parent, id)?;
        let mut manifest = match File::create_new(directory.join(MANIFEST)) {
            Ok(manifest) => manifest,
            Err(error) => {
                let _ = fs::remove_dir(&directory);
                return Err(error);
            }
        };
        writeln!(manifest, "{MANIFEST}")?;
        drop_old_runs(&parent, id, &directory);
        Ok(Self {
            directory,
            manifest,
            logs: BTreeMap::new(),
        })
    }

    pub fn run_name(&self) -> &str {
        self.directory
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
    }

    /// Creates a new artifact and records ownership before its caller writes any content.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a plain new file name in the run directory, or when
    /// the file or its manifest entry cannot be written.
    pub fn create(&mut self, name: &str) -> io::Result<File> {
        create_artifact(&self.directory, &mut self.manifest, name)
    }

    /// Appends `contents` to the journal `name` through its original file handle: the cost of an
    /// entry is its own size, whatever the journal holds.
    ///
    /// # Errors
    ///
    /// Returns an error when the journal cannot be created, or when seeking to its end or
    /// writing `contents` fails.
    pub fn append_log(&mut self, name: &str, contents: &[u8]) -> io::Result<()> {
        use std::collections::btree_map::Entry;
        let file = match self.logs.entry(name.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                entry.insert(create_artifact(&self.directory, &mut self.manifest, name)?)
            }
        };
        file.seek(SeekFrom::End(0))?;
        file.write_all(contents)?;
        file.flush()
    }

    /// Publishes the finished log `name` in one step.
    ///
    /// It is written into a stage file, synced and put in place, so a reader sees no
    /// half-written log. A `name` that exists is refused, also when it appears at the last
    /// moment.
    ///
    /// # Errors
    ///
    /// Returns an error when `name` is not a plain file name or exists already, or when writing,
    /// syncing or placing the file fails; no stage file stays behind then. The manifest entry can
    /// fail after the log is in place.
    pub fn publish_log(&mut self, name: &str, contents: &[u8]) -> io::Result<()> {
        check_name(&self.directory, name)?;
        let target = self.directory.join(name);
        let mut stage = StagedFile::beside(&target)?;
        stage.write_all(contents)?;
        stage.publish_new(&target).map_err(io::Error::from)?;
        writeln!(self.manifest, "{name}")
    }
}

/// Refuses a `name` that is not one plain file name, and a run folder that leads elsewhere.
fn check_name(directory: &Path, name: &str) -> io::Result<()> {
    if Path::new(name).file_name() != Some(OsStr::new(name))
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || directory.canonicalize()? != directory
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid capture destination",
        ));
    }
    Ok(())
}

fn create_artifact(directory: &Path, manifest: &mut File, name: &str) -> io::Result<File> {
    check_name(directory, name)?;
    let file = File::create_new(directory.join(name))?;
    writeln!(manifest, "{name}")?;
    Ok(file)
}

/// The time, process and run number of the folder `name`, when it is a run folder of `id`.
pub(crate) fn run_stamp(name: &str, id: &str) -> Option<(u128, u32, u64)> {
    let mut parts = name.strip_prefix(id)?.strip_prefix('-')?.split('-');
    let stamp = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(stamp)
}

/// Removes the runs of `id` in `parent` beyond the newest [`KEPT_RUNS`], `own` among those.
///
/// `own` is the run that was just reserved; it stays even when the clock stepped back. A run
/// that cannot be removed is tried again by the next one.
fn drop_old_runs(parent: &Path, id: &str, own: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    let mut older: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let stamp = run_stamp(entry.file_name().to_str()?, id)?;
            let path = entry.path();
            (path != own).then_some((stamp, path))
        })
        .collect();
    older.sort_unstable();
    let surplus = older.len().saturating_sub(KEPT_RUNS - 1);
    for (_, directory) in older.into_iter().take(surplus) {
        // Another process may hold a file: the next run tries again.
        let _ = remove_run(&directory);
    }
}

/// Deletes a run folder that holds nothing but plain files its manifest lists.
///
/// Anything else leaves the whole folder as it is. The manifest goes last, so that a removal
/// that stopped half way goes on at the next run. No link is followed.
fn remove_run(directory: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Ok(());
    }
    let manifest = directory.join(MANIFEST);
    let list = fs::read_to_string(&manifest)?;
    if list.lines().next() != Some(MANIFEST) {
        return Ok(());
    }
    let owned: BTreeSet<&str> = list.lines().collect();
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let listed = entry
            .file_name()
            .to_str()
            .is_some_and(|name| owned.contains(name));
        if !listed || !fs::symlink_metadata(&path)?.is_file() {
            return Ok(());
        }
        if path != manifest {
            files.push(path);
        }
    }
    for file in files {
        fs::remove_file(file)?;
    }
    fs::remove_file(manifest)?;
    fs::remove_dir(directory)
}

pub(super) fn reserve_directory(parent: &Path, id: &str) -> io::Result<PathBuf> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let pid = std::process::id();
    loop {
        let run = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{id}-{time}-{pid}-{run}"));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}
