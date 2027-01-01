//! The file walker: which files of a crate or app the rules look at.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    Breach,
    check::{Rules, check_source},
    wiring::unwired_files,
};

/// The directories that [`Scan::standard`] walks when they exist.
pub const STANDARD_DIRS: [&str; 4] = ["src", "tests", "benches", "examples"];

/// The single files that [`Scan::standard`] takes when they exist.
pub const STANDARD_FILES: [&str; 3] = ["build.rs", "Cargo.toml", "README.md"];

/// The extensions of the files a walk collects from a directory.
pub const DEFAULT_EXTENSIONS: [&str; 5] = ["rs", "md", "slint", "toml", "wgsl"];

/// What to check: explicit roots below a base directory, and which rules apply to them.
///
/// Paths of the breaches are relative to `base`, with `/` as separator. A directory root is
/// walked recursively; a directory `target` outside `src` and `tests` (Cargo's output) and names
/// that start with a dot are never entered. A file root is taken whatever its extension.
#[derive(Clone, Debug)]
pub struct Scan {
    base: PathBuf,
    dirs: Vec<String>,
    files: Vec<String>,
    module_roots: Vec<String>,
    extensions: Vec<String>,
    length_extensions: Vec<String>,
    thread_spawn_roots: Vec<String>,
    path_attribute: bool,
}

impl Scan {
    /// No roots yet; add them with [`Scan::dir`] and [`Scan::file`].
    #[must_use]
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self {
            base: base.into(),
            dirs: Vec::new(),
            files: Vec::new(),
            module_roots: Vec::new(),
            extensions: DEFAULT_EXTENSIONS.map(str::to_owned).to_vec(),
            length_extensions: Rules::DEFAULT
                .length_extensions
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect(),
            thread_spawn_roots: Vec::new(),
            path_attribute: false,
        }
    }

    /// The standard crate roots: `src`, `tests`, `benches`, `examples`, `build.rs`,
    /// `Cargo.toml` and `README.md`, each only when it exists. The path-attribute rule is on
    /// ([`Scan::forbid_path_attribute`]): a crate scanned this way is `#[path]`-free, so no
    /// crate's rules test can leave it out by accident.
    #[must_use]
    pub fn standard(base: impl Into<PathBuf>) -> Self {
        let mut scan = Self::new(base).forbid_path_attribute();
        for dir in STANDARD_DIRS {
            if scan.base.join(dir).is_dir() {
                scan.dirs.push(dir.to_owned());
            }
        }
        for file in STANDARD_FILES {
            if scan.base.join(file).is_file() {
                scan.files.push(file.to_owned());
            }
        }
        scan
    }

    /// Adds a directory root, relative to the base (`.` is the base itself).
    #[must_use]
    pub fn dir(mut self, dir: &str) -> Self {
        self.dirs.push(dir.trim_end_matches('/').to_owned());
        self
    }

    /// Adds a single file, relative to the base.
    #[must_use]
    pub fn file(mut self, file: &str) -> Self {
        self.files.push(file.to_owned());
        self
    }

    /// Names a crate root outside the standard layout, relative to the base: the `[lib] path` of
    /// a crate whose root file sits in a scanned directory (`build/lib.rs`). The wiring rule
    /// starts there like at `src/lib.rs`, and the child modules of the file sit next to it.
    #[must_use]
    pub fn module_root(mut self, file: &str) -> Self {
        self.module_roots.push(file.to_owned());
        self
    }

    /// Adds extensions (without the dot) that the walk collects from directories, for example
    /// the packaging files `iss` or `yml`.
    #[must_use]
    pub fn with_extensions(mut self, extensions: &[&str]) -> Self {
        self.extensions
            .extend(extensions.iter().map(|ext| (*ext).to_owned()));
        self
    }

    /// Replaces the extensions whose files are held to the file length limit.
    #[must_use]
    pub fn length_extensions(mut self, extensions: &[&str]) -> Self {
        self.length_extensions = extensions.iter().map(|ext| (*ext).to_owned()).collect();
        self
    }

    /// Turns the thread rule on for everything under `root` (a directory or a file, relative
    /// to the base; `.` is everything).
    #[must_use]
    pub fn forbid_thread_spawn_in(mut self, root: &str) -> Self {
        self.thread_spawn_roots
            .push(root.trim_end_matches('/').to_owned());
        self
    }

    /// Turns the path-attribute rule ([`crate::PATH_ATTRIBUTE`]) on for every file of the scan:
    /// a `#[path = ".."]` or `cfg_attr(.., path = "..")` in code is a breach.
    #[must_use]
    pub const fn forbid_path_attribute(mut self) -> Self {
        self.path_attribute = true;
        self
    }

    /// The base directory.
    #[must_use]
    pub fn base(&self) -> &Path {
        &self.base
    }

    fn thread_rule_applies(&self, path: &str) -> bool {
        self.thread_spawn_roots.iter().any(|root| {
            root == "."
                || path == root
                || path
                    .strip_prefix(root.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    /// Every file of the roots, sorted by path, each once.
    ///
    /// # Errors
    ///
    /// Fails when a root does not exist or a directory or file cannot be read.
    pub fn walk(&self) -> io::Result<Vec<SourceFile>> {
        let mut found: Vec<(String, PathBuf)> = Vec::new();
        for dir in &self.dirs {
            let start = if dir == "." {
                self.base.clone()
            } else {
                self.base.join(dir)
            };
            let prefix = if dir == "." { "" } else { dir.as_str() };
            self.collect(&start, prefix, &mut found)?;
        }
        for file in &self.files {
            found.push((file.clone(), self.base.join(file)));
        }
        found.sort();
        found.dedup_by(|a, b| a.0 == b.0);
        found
            .into_iter()
            .map(|(path, full)| Ok(SourceFile::new(path, fs::read(full)?)))
            .collect()
    }

    fn collect(
        &self,
        dir: &Path,
        prefix: &str,
        found: &mut Vec<(String, PathBuf)>,
    ) -> io::Result<()> {
        let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let mut kind = entry.file_type()?;
            if kind.is_symlink() {
                // A source behind a link is read like any other; a linked directory could
                // loop, so it is reported instead of walked. A broken link is an error too.
                let target = fs::metadata(entry.path())?;
                if target.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{rel} is a symbolic link to a directory; scan its target"),
                    ));
                }
                kind = target.file_type();
            }
            if kind.is_dir() {
                if !is_build_output(prefix, &name) {
                    self.collect(&entry.path(), &rel, found)?;
                }
            } else if kind.is_file() && self.has_walked_extension(&name) {
                found.push((rel, entry.path()));
            }
        }
        Ok(())
    }

    fn has_walked_extension(&self, name: &str) -> bool {
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| self.extensions.iter().any(|known| known == ext))
    }

    /// Checks every file of the roots and returns all breaches, sorted.
    ///
    /// # Errors
    ///
    /// Fails when a root or file cannot be read.
    pub fn check(&self) -> io::Result<Vec<Breach>> {
        let length: Vec<&str> = self.length_extensions.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        let files = self.walk()?;
        for file in &files {
            let rules = Rules {
                length_extensions: &length,
                thread_spawn: self.thread_rule_applies(&file.path),
                path_attribute: self.path_attribute,
            };
            out.extend(check_source(&file.path, &file.bytes, &rules));
        }
        out.extend(unwired_files(&files, &self.files, &self.module_roots));
        out.sort();
        Ok(out)
    }
}

/// Whether the folder `name` below `prefix` is Cargo's output: a `target` outside the source
/// folders. A module folder of that name below `src` or `tests` holds sources.
fn is_build_output(prefix: &str, name: &str) -> bool {
    name == "target" && !prefix.split('/').any(|part| part == "src" || part == "tests")
}

/// One file of a walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    /// Path relative to the scan base, with `/` as separator.
    pub path: String,
    /// The raw bytes.
    pub bytes: Vec<u8>,
}

impl SourceFile {
    /// A file from its path (relative, with `/` as separator) and raw bytes.
    #[must_use]
    pub const fn new(path: String, bytes: Vec<u8>) -> Self {
        Self { path, bytes }
    }

    /// The text of the file, without a byte order mark; `None` when it is not valid UTF-8
    /// (the encoding rule reports that).
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        let bytes = self
            .bytes
            .strip_prefix(b"\xEF\xBB\xBF")
            .unwrap_or(&self.bytes);
        std::str::from_utf8(bytes).ok()
    }
}

/// Checks one file by path with the default rules (file length for `.rs` and `.slint`; no
/// thread rule). The breaches name the file by `path` as given.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub fn check_file(path: &Path) -> io::Result<Vec<Breach>> {
    let bytes = fs::read(path)?;
    let name = path.to_string_lossy().replace('\\', "/");
    Ok(check_source(&name, &bytes, &Rules::DEFAULT))
}
