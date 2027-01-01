use std::{
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::parent_of;

/// The most symbolic links one path is followed through.
const MAX_LINKS: usize = 40;

/// The file a path stands for: the path itself, or the place its symbolic links lead to. That place
/// need not exist (a link to a file that is not there yet).
///
/// # Errors
///
/// A link that cannot be read, or links that lead in a circle.
pub fn real_file(path: &Path) -> io::Result<PathBuf> {
    let mut at = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        match fs::symlink_metadata(&at) {
            Ok(metadata) if metadata.is_symlink() => {
                let to = fs::read_link(&at)?;
                at = parent_of(&at).join(to);
            }
            Ok(_) => return Ok(at),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(at),
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("the links lead in a circle"))
}

/// The observed metadata of a regular file, including its identity on Unix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    length: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
}

impl FileVersion {
    /// Reads the current version of a file, or returns `None` if it is absent.
    ///
    /// # Errors
    ///
    /// Returns an error if the path is occupied by anything other than a regular
    /// file, or if its metadata cannot be read.
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() => Self::from_metadata(&metadata).map(Some),
            Ok(_) => Err(io::Error::other("the destination is not a regular file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn from_metadata(metadata: &Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    /// Checks the file's identity and content metadata, ignoring Unix attribute changes.
    #[must_use]
    pub fn same_file(&self, other: &Self) -> bool {
        #[cfg(unix)]
        let same_identity = self.identity == other.identity;
        #[cfg(not(unix))]
        let same_identity = self.created == other.created;

        same_identity && self.length == other.length && self.modified == other.modified
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    #[cfg(unix)]
    use super::FileVersion;
    use super::real_file;
    use crate::test_dir::TempDir;

    #[test]
    fn a_path_is_followed_to_the_file_it_stands_for() -> io::Result<()> {
        let dir = TempDir::new("real-file");
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a)?;
        fs::create_dir(&b)?;
        let real = b.join("real.psdd");
        fs::write(&real, b"design")?;
        assert_eq!(real_file(&real)?, real);
        let new = b.join("new.psdd");
        assert_eq!(real_file(&new)?, new);

        #[cfg(unix)]
        {
            use std::{os::unix::fs::symlink, path::Path};

            symlink(&real, a.join("link.psdd"))?;
            symlink("../b/real.psdd", a.join("rel.psdd"))?;
            symlink("link.psdd", a.join("two.psdd"))?;
            symlink("../b/new.psdd", a.join("dangling.psdd"))?;
            symlink("y.psdd", a.join("x.psdd"))?;
            symlink("x.psdd", a.join("y.psdd"))?;
            symlink(&b, a.join("folder"))?;
            let canonical = fs::canonicalize(&real)?;
            for name in ["link.psdd", "rel.psdd", "two.psdd"] {
                let found = real_file(&a.join(name))?;
                assert_eq!(fs::canonicalize(found)?, canonical, "{name}");
            }
            let dangling = real_file(&a.join("dangling.psdd"))?;
            assert_eq!(dangling.file_name(), Some(std::ffi::OsStr::new("new.psdd")));
            let parent = dangling.parent().unwrap_or_else(|| Path::new("."));
            assert_eq!(fs::canonicalize(parent)?, fs::canonicalize(&b)?);
            let circle = real_file(&a.join("x.psdd")).expect_err("a circle");
            assert_eq!(circle.to_string(), "the links lead in a circle");
            assert_eq!(real_file(&a.join("folder"))?, b);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_attribute_metadata_does_not_change_file_identity() -> io::Result<()> {
        let dir = TempDir::new("attribute-version");
        let path = dir.path().join("file");
        fs::write(&path, b"one")?;
        let original = FileVersion::read(&path)?.expect("present file");
        let mut changed = original.clone();
        changed.changed.1 ^= 1;
        changed.created = None;
        assert_ne!(original, changed);
        assert!(original.same_file(&changed));
        Ok(())
    }
}
