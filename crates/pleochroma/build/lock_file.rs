//! Reads the governing Cargo lock graph for the dependencies used by this package.
//!
//! The SIMD twins mirror glam's `DMat3` operations bit for bit. The source hash includes
//! the selected package's lock identity. Cargo's directory source replacement (vendoring)
//! preserves registry source IDs and checksums, so reading Cargo's cache is unnecessary.
//! Path packages have no source fingerprint in the lock, including local patches.

use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use toml::{Table, Value};

pub struct Resolution {
    pub inputs: BTreeSet<PathBuf>,
    pub lock_path: Option<PathBuf>,
    lock: Option<Table>,
    manifest: Option<Table>,
    workspace_manifest: Option<Table>,
}

pub struct SelectedPackage<'a> {
    name: &'a str,
    pub version: &'a str,
    source: Option<&'a str>,
    checksum: Option<&'a str>,
}

impl SelectedPackage<'_> {
    /// A versioned, path-independent identity for an immutable Cargo source.
    #[must_use]
    pub fn verified_record(&self) -> Option<String> {
        let source = self.source?;
        let checksum = self.checksum.unwrap_or_default();
        let verified = if source.starts_with("registry+") || source.starts_with("sparse+") {
            checksum.len() == 64 && is_hex(checksum)
        } else {
            source.starts_with("git+")
                && source
                    .rsplit_once('#')
                    .is_some_and(|(_, commit)| matches!(commit.len(), 40 | 64) && is_hex(commit))
        };
        verified.then(|| {
            format!(
                "cargo-lock-dependency-v1\0{}\0{}\0{source}\0{checksum}\0",
                self.name, self.version
            )
        })
    }
}

fn valid_source(source: &str) -> bool {
    let Some((kind, url)) = source.split_once('+') else {
        return false;
    };
    matches!(kind, "registry" | "sparse" | "git")
        && url.split_once("://").is_some_and(|(scheme, location)| {
            !scheme.is_empty()
                && !location.is_empty()
                && !location.starts_with('#')
                && !location.contains(['(', ')'])
        })
}

fn valid_version(version: &str) -> bool {
    let (version, build) = version
        .split_once('+')
        .map_or((version, None), |(version, build)| (version, Some(build)));
    let (release, pre) = version.split_once('-').unwrap_or((version, ""));
    let numeric = |part: &str| {
        !part.is_empty()
            && (part == "0" || !part.starts_with('0'))
            && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let identifiers = |value: &str, check_numeric: bool| {
        value.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                && (!check_numeric
                    || !part.bytes().all(|byte| byte.is_ascii_digit())
                    || numeric(part))
        })
    };
    let mut parts = release.split('.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| numeric(part) && part.parse::<u64>().is_ok())
    }) && parts.next().is_none()
        && (!version.contains('-') || identifiers(pre, true))
        && build.is_none_or(|build| identifiers(build, false))
}

fn is_hex(value: &str) -> bool {
    value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Resolution {
    /// Reports the manifest requirement of an unconditional normal dependency.
    #[must_use]
    pub fn dependency_requirement(&self, name: &str) -> Option<&str> {
        let manifest = self.manifest.as_ref()?;
        let mut dependency = manifest.get("dependencies")?.as_table()?.get(name)?;
        if dependency.get("workspace").and_then(Value::as_bool) == Some(true) {
            let workspace = self.workspace_manifest.as_ref().unwrap_or(manifest);
            dependency = workspace
                .get("workspace")?
                .as_table()?
                .get("dependencies")?
                .as_table()?
                .get(name)?;
        }
        let requirement = dependency
            .as_str()
            .or_else(|| field(dependency.as_table()?, "version"))?;
        (!requirement.is_empty()
            && requirement
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' '))
        .then_some(requirement)
    }

    /// Resolves one dependency edge of the source-less package being built.
    ///
    /// Cargo omits the version/source in an edge when that shorter package ID is unique.
    /// Multiple direct edges of the same name (for example different target versions)
    /// are unverified without a unique selection.
    #[must_use]
    pub fn selected(&self, package_version: &str, name: &str) -> Option<SelectedPackage<'_>> {
        let packages = self.lock.as_ref()?.get("package")?.as_array()?;
        let packages: Vec<_> = packages
            .iter()
            .map(Value::as_table)
            .collect::<Option<_>>()?;
        let package = self.manifest.as_ref()?.get("package")?.as_table()?;
        let package_name = field(package, "name")?;
        let owner = unique(packages.iter().copied().filter(|package| {
            field(package, "name") == Some(package_name)
                && field(package, "version") == Some(package_version)
                && !package.contains_key("source")
        }))?;
        let edges = owner.get("dependencies")?.as_array()?;
        let edges: Vec<_> = edges.iter().map(Value::as_str).collect::<Option<_>>()?;
        let edge = unique(
            edges
                .into_iter()
                .filter(|edge| edge.split_ascii_whitespace().next() == Some(name)),
        )?;
        let mut words = edge.split_ascii_whitespace();
        let _ = words.next();
        let version = words.next();
        let source = match words.next() {
            Some(source) => Some(source.strip_prefix('(')?.strip_suffix(')')?),
            None => None,
        };
        if words.next().is_some()
            || version.is_some_and(|version| !valid_version(version))
            || source.is_some_and(|source| !valid_source(source))
        {
            return None;
        }
        let package = unique(packages.into_iter().filter(|package| {
            field(package, "name") == Some(name)
                && version.is_none_or(|version| field(package, "version") == Some(version))
                && source.is_none_or(|source| {
                    field(package, "source")
                        .is_some_and(|candidate| source_matches(source, candidate))
                })
        }))?;
        Some(SelectedPackage {
            name: token(package.get("name")?)?,
            version: token(package.get("version")?).filter(|version| valid_version(version))?,
            source: match optional_token(package, "source")? {
                OptionalToken::Present(source) if !valid_source(source) => return None,
                source => source.into_option(),
            },
            checksum: optional_token(package, "checksum")?.into_option(),
        })
    }
}

fn field<'a>(table: &'a Table, key: &str) -> Option<&'a str> {
    table.get(key)?.as_str()
}

fn token(value: &Value) -> Option<&str> {
    let value = value.as_str()?;
    (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic())).then_some(value)
}

/// A lock field that may be absent; a present field must be a valid token.
enum OptionalToken<'a> {
    Absent,
    Present(&'a str),
}

impl<'a> OptionalToken<'a> {
    const fn into_option(self) -> Option<&'a str> {
        match self {
            Self::Absent => None,
            Self::Present(value) => Some(value),
        }
    }
}

/// `None` when the field is present but not a valid token.
fn optional_token<'a>(table: &'a Table, key: &str) -> Option<OptionalToken<'a>> {
    match table.get(key) {
        Some(value) => Some(OptionalToken::Present(token(value)?)),
        None => Some(OptionalToken::Absent),
    }
}

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let selected = matches.next()?;
    matches.next().is_none().then_some(selected)
}

fn source_matches(edge: &str, candidate: &str) -> bool {
    // A Git edge may omit the precise commit that the locked package itself carries.
    edge == candidate
        || (edge.starts_with("git+")
            && candidate
                .rsplit_once('#')
                .is_some_and(|(base, _)| base == edge))
}

#[must_use]
pub fn resolve(manifest_dir: &Path) -> Resolution {
    let mut inputs = BTreeSet::from([manifest_dir.join("Cargo.toml")]);
    let manifest = read_manifest(manifest_dir, &mut inputs).ok().flatten();
    let workspace = manifest
        .as_ref()
        .and_then(|manifest| governing_workspace(manifest_dir, manifest, &mut inputs));
    let lock_path = workspace.as_ref().map(|(dir, _)| dir.join("Cargo.lock"));
    let lock = lock_path.as_ref().and_then(|path| {
        inputs.insert(path.clone());
        let text = fs::read_to_string(path).ok()?;
        let lock: Table = toml::from_str(&text).ok()?;
        matches!(lock.get("version")?.as_integer()?, 3 | 4).then_some(lock)
    });
    Resolution {
        inputs,
        lock_path,
        lock,
        manifest,
        workspace_manifest: workspace.and_then(|(_, manifest)| manifest),
    }
}

fn read_manifest(dir: &Path, inputs: &mut BTreeSet<PathBuf>) -> Result<Option<Table>, ()> {
    let path = dir.join("Cargo.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => {
            inputs.insert(path);
            return Err(());
        }
    };
    inputs.insert(path);
    toml::from_str(&text).map(Some).map_err(|_| ())
}

fn governing_workspace(
    dir: &Path,
    manifest: &Table,
    inputs: &mut BTreeSet<PathBuf>,
) -> Option<(PathBuf, Option<Table>)> {
    let package = manifest.get("package")?.as_table()?;
    if let Some(explicit) = package.get("workspace") {
        let explicit = dir.join(explicit.as_str()?);
        let root = explicit.canonicalize().ok()?;
        let root_manifest = read_manifest(&root, inputs).ok()??;
        root_manifest.get("workspace")?.as_table()?;
        return Some((root, Some(root_manifest)));
    }
    if let Some(workspace) = manifest.get("workspace") {
        workspace.as_table()?;
        return Some((dir.to_path_buf(), None));
    }
    for ancestor in dir.ancestors().skip(1) {
        let Some(manifest) = read_manifest(ancestor, inputs).ok()? else {
            continue;
        };
        if let Some(workspace) = manifest.get("workspace") {
            let workspace = workspace.as_table()?;
            let relative = dir.strip_prefix(ancestor).ok()?;
            if path_list_matches(workspace, "exclude", relative, true)? {
                return Some((dir.to_path_buf(), None));
            }
            // Membership inferred through other packages or complex glob patterns needs
            // more information than these manifests provide.
            return path_list_matches(workspace, "members", relative, false)?
                .then(|| (ancestor.to_path_buf(), Some(manifest)));
        }
    }
    Some((dir.to_path_buf(), None))
}

fn path_list_matches(table: &Table, key: &str, path: &Path, prefix: bool) -> Option<bool> {
    let Some(list) = table.get(key) else {
        return Some(false);
    };
    let mut unknown = false;
    for entry in list.as_array()? {
        let entry = Path::new(entry.as_str()?.trim_start_matches("./"));
        match path_matches(entry, path, prefix) {
            Some(true) => return Some(true),
            Some(false) => {}
            None => unknown = true,
        }
    }
    (!unknown).then_some(false)
}

fn path_matches(pattern: &Path, path: &Path, prefix: bool) -> Option<bool> {
    let mut actual = path.components();
    for component in pattern.components() {
        let expected = component.as_os_str().to_str()?;
        if expected != "*" && expected.contains(['*', '?', '[']) {
            return None;
        }
        let Some(found) = actual.next() else {
            return Some(false);
        };
        if expected != "*" && component != found {
            return Some(false);
        }
    }
    Some(prefix || actual.next().is_none())
}

#[cfg(test)]
mod tests;
