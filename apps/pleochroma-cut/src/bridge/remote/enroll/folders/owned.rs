//! Positive ownership and locking for a generated certificate bundle.

use same_file::Handle;
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{super::create_bundle_file, ORPHAN_AGE, lock_legacy_markers};

pub(super) const PREFIX: &str = "v2-";
pub(super) const RANDOM_BYTES: usize = 16;
pub(in super::super) const OWNER: &str = ".pleochroma-bundle-v2";
pub(in super::super) const CERTIFICATES: [&str; 3] = ["ca.pem", "client.pem", "client.key"];
pub(in super::super) type Files = BTreeMap<&'static str, Handle>;

pub(super) fn generated_name(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|random| {
        random.len() == RANDOM_BYTES && random.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

fn uncertain() -> io::Error {
    io::Error::other("The certificate folder, its ownership record, or its contents changed.")
}

#[cfg(windows)]
fn is_reparse(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
const fn is_reparse(_meta: &Metadata) -> bool {
    false
}

fn plain(path: &Path) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_symlink() || is_reparse(&meta) {
        return Err(uncertain());
    }
    Ok(meta)
}

pub(in super::super) fn regular(path: &Path) -> io::Result<Handle> {
    if !plain(path)?.is_file() {
        return Err(uncertain());
    }
    let file = Handle::from_path(path)?;
    if !plain(path)?.is_file() || file != Handle::from_path(path)? {
        return Err(uncertain());
    }
    Ok(file)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Directory {
    path: PathBuf,
    id: Handle,
}

impl Directory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        if !plain(path)?.is_dir() {
            return Err(uncertain());
        }
        let dir = Self {
            path: path.to_owned(),
            id: Handle::from_path(path)?,
        };
        dir.check()?;
        Ok(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn check(&self) -> io::Result<()> {
        if !plain(&self.path)?.is_dir() || self.id != Handle::from_path(&self.path)? {
            return Err(uncertain());
        }
        Ok(())
    }

    pub(super) fn same_directory(&self, other: &Self) -> bool {
        self.id == other.id
    }

    #[cfg(unix)]
    fn tag(&self) -> io::Result<String> {
        self.check()?;
        Ok(format!("{:x}-{:x}", self.id.dev(), self.id.ino()))
    }

    #[cfg(windows)]
    fn tag(&self) -> io::Result<String> {
        use std::{hash::Hasher, os::windows::fs::MetadataExt};

        self.check()?;
        let created = plain(&self.path)?.creation_time();
        if created == 0 {
            return Err(uncertain());
        }
        // same-file hashes the volume and file index on Windows. The creation time also
        // distinguishes reissued indices. If this representation changes, preserve old bundles.
        let mut identity = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&self.id, &mut identity);
        Ok(format!("{created:x}-{:x}", identity.finish()))
    }

    #[cfg(not(any(unix, windows)))]
    fn tag(&self) -> io::Result<String> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Location {
    root: Directory,
    dir: Directory,
    name: String,
    tag: String,
}

impl Location {
    fn open(root: Directory, dir: Directory) -> io::Result<Self> {
        let name = dir
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| generated_name(name))
            .ok_or_else(uncertain)?
            .to_owned();
        if dir.path.parent() != Some(root.path.as_path()) {
            return Err(uncertain());
        }
        root.check()?;
        let tag = dir.tag()?;
        Ok(Self {
            root,
            dir,
            name,
            tag,
        })
    }

    fn record(&self) -> String {
        format!(
            "pleochroma-certificate-bundle-v2\n{}\n{}\n",
            self.name, self.tag
        )
    }

    fn lock_path(&self) -> PathBuf {
        self.root.path.join(format!(
            ".pleochroma-bundle-{}-{}.lock",
            self.name, self.tag
        ))
    }

    fn check(&self) -> io::Result<()> {
        self.root.check()?;
        self.dir.check()
    }

    fn read_record(&self) -> io::Result<Handle> {
        let path = self.dir.path.join(OWNER);
        let id = regular(&path)?;
        let expected = self.record();
        let file = File::open(&path)?;
        let limit = expected.len() as u64 + 1;
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes)?;
        if bytes != expected.as_bytes() || id != regular(&path)? {
            return Err(uncertain());
        }
        Ok(id)
    }
}

/// A shared lease for a staging attempt or saved endpoint, or an exclusive cleanup lease.
/// The lock has a separate path beside the bundle. Deleting the record and directory on
/// Windows never requires removing a file that has a lock held on it.
#[derive(Debug)]
pub(in super::super) struct Ownership {
    location: Location,
    record: Handle,
    lock: File,
    lock_id: Handle,
}

impl Ownership {
    pub(super) fn create(root: Directory, dir: Directory) -> io::Result<Self> {
        let location = Location::open(root, dir)?;
        let record_path = location.dir.path.join(OWNER);
        let lock_path = location.lock_path();
        let lock = create_bundle_file(&lock_path)?;
        // An independent open, so keeping the identity after dropping the lease does not
        // prolong the shared lock on Unix.
        let lock_id = regular(&lock_path)?;
        if lock_id != Handle::from_file(lock.try_clone()?)? {
            return Err(uncertain());
        }
        let record = (|| {
            lock.sync_all()?;
            lock.try_lock_shared().map_err(lock_error)?;
            location.check()?;
            let mut file = create_bundle_file(&record_path)?;
            let id = Handle::from_file(file.try_clone()?)?;
            let saved = file
                .write_all(location.record().as_bytes())
                .and_then(|()| file.sync_all());
            if let Err(error) = saved {
                remove_if_same(&record_path, &id)?;
                return Err(error);
            }
            Ok(id)
        })();
        let record = match record {
            Ok(id) => id,
            Err(error) => {
                drop(lock);
                if location.check().is_ok() {
                    let _ = remove_if_same(&lock_path, &lock_id);
                    let _ = fs::remove_dir(&location.dir.path);
                }
                return Err(error);
            }
        };
        let owned = Self {
            location,
            record,
            lock,
            lock_id,
        };
        owned.check()?;
        Ok(owned)
    }

    pub(super) fn name(&self) -> &str {
        &self.location.name
    }

    pub(super) fn shared(root: &Path, path: &Path) -> io::Result<Self> {
        Self::open(root, path, false)
    }

    fn open(root: &Path, path: &Path, exclusive: bool) -> io::Result<Self> {
        let location = Location::open(Directory::open(root)?, Directory::open(path)?)?;
        let lock_path = location.lock_path();
        let lock_id = regular(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(exclusive)
            .open(&lock_path)?;
        if exclusive {
            lock.try_lock().map_err(lock_error)?;
        } else {
            lock.try_lock_shared().map_err(lock_error)?;
        }
        if lock_id != Handle::from_file(lock.try_clone()?)? {
            return Err(uncertain());
        }
        location.check()?;
        let record = location.read_record()?;
        let owned = Self {
            location,
            record,
            lock,
            lock_id,
        };
        owned.check()?;
        Ok(owned)
    }

    fn check(&self) -> io::Result<()> {
        self.location.check()?;
        if self.lock_id != regular(&self.location.lock_path())?
            || self.lock.metadata()?.len() != 0
            || self.record != self.location.read_record()?
        {
            return Err(uncertain());
        }
        Ok(())
    }

    pub(in super::super) fn verify_staged(&self, written: &Files) -> io::Result<()> {
        if self.inventory()? != *written {
            return Err(uncertain());
        }
        Ok(())
    }

    fn inventory(&self) -> io::Result<Files> {
        self.check()?;
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(&self.location.dir.path)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == OWNER {
                continue;
            }
            let name = CERTIFICATES
                .into_iter()
                .find(|key| name == *key)
                .ok_or_else(uncertain)?;
            found.insert(name, regular(&entry.path())?);
        }
        self.check()?;
        Ok(found)
    }

    /// The attempt has no published settings. Keep anything it cannot prove it wrote.
    pub(in super::super) fn abandon(self, written: &Files) -> io::Result<()> {
        let Self {
            location,
            record,
            lock,
            lock_id,
        } = self;
        drop(lock);
        let removal = Self::open(&location.root.path, &location.dir.path, true)?;
        if removal.location != location || removal.record != record || removal.lock_id != lock_id {
            return Err(uncertain());
        }
        removal.remove(Some(written))
    }

    pub(super) fn remove_saved(
        root: &Directory,
        dir: &Directory,
        sweep_at: Option<SystemTime>,
    ) -> io::Result<()> {
        let removal = Self::open(root.path(), dir.path(), true)?;
        if removal.location.root != *root || removal.location.dir != *dir {
            return Err(uncertain());
        }
        if let Some(now) = sweep_at {
            let modified = plain(dir.path())?.modified()?;
            if !now
                .duration_since(modified)
                .is_ok_and(|age| age > ORPHAN_AGE)
            {
                return Err(io::Error::other(
                    "The certificate bundle has not reached the cleanup age.",
                ));
            }
        }
        removal.remove(None)
    }

    fn remove(self, staged: Option<&Files>) -> io::Result<()> {
        let _legacy = lock_legacy_markers(&self.location.root, &self.location.name)?;
        let mut files = self.inventory()?;
        if staged.map_or(files.len() != CERTIFICATES.len(), |written| {
            *written != files
        }) {
            return Err(uncertain());
        }
        // Recheck the entire inventory before each unlink. New/changed entries make the
        // remainder uncertain. There is deliberately no recursive removal.
        while let Some((name, id)) = files.pop_first() {
            self.check()?;
            remove_if_same(&self.location.dir.path.join(name), &id)?;
            self.verify_staged(&files)?;
        }
        self.verify_staged(&files)?;
        remove_if_same(&self.location.dir.path.join(OWNER), &self.record)?;
        self.location.check()?;
        fs::remove_dir(&self.location.dir.path)?;
        self.location.root.check()?;
        let lock_path = self.location.lock_path();
        // The bundle is gone before releasing exclusion. The sidecar can now be unlinked
        // without relying on deletion of a locked file on Windows.
        drop(self.lock);
        remove_if_same(&lock_path, &self.lock_id)
    }
}

fn lock_error(error: fs::TryLockError) -> io::Error {
    match error {
        fs::TryLockError::WouldBlock => io::ErrorKind::WouldBlock.into(),
        fs::TryLockError::Error(error) => error,
    }
}

fn remove_if_same(path: &Path, id: &Handle) -> io::Result<()> {
    if *id != regular(path)? {
        return Err(uncertain());
    }
    fs::remove_file(path)
}

pub(super) fn lock_legacy_marker(path: &Path) -> io::Result<File> {
    let id = regular(path)?;
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    file.try_lock().map_err(lock_error)?;
    if id != Handle::from_file(file.try_clone()?)? || id != regular(path)? {
        return Err(uncertain());
    }
    // Never edit a legacy marker here. Keep this lock until bundle cleanup has ended.
    Ok(file)
}
