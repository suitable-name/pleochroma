//! Benchmark reports replace the destination only after a complete JSON write.

use crate::publish::FileVersion;
use anyhow::{Context, Result};
use same_file::Handle;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
};

/// The open handle that names the file at `path`, for telling the destination and the design
/// inputs apart.
///
/// A handle holds the file open, and Windows refuses to replace an open file, so every handle
/// is closed again when `check_inputs` returns; the publish of the report depends on it.
fn identity(path: &Path) -> Result<Option<Handle>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(Handle::from_path(path)?)),
        Ok(_) => anyhow::bail!("{} is not a regular file", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn same_location(a: &Path, b: &Path) -> bool {
    a == b
        || (a.file_name() == b.file_name()
            && matches!(
                (parent(a).canonicalize(), parent(b).canonicalize()),
                (Ok(a), Ok(b)) if a == b
            ))
}

fn check_inputs(destination: &Path, designs: [Option<&Path>; 2]) -> Result<()> {
    let report = identity(destination)
        .with_context(|| format!("checking report destination {}", destination.display()))?;
    for design in designs.into_iter().flatten() {
        let aliases = if let Some(report) = &report {
            identity(design)
                .with_context(|| format!("checking design file {}", design.display()))?
                .is_some_and(|design| &design == report)
        } else {
            false
        };
        anyhow::ensure!(
            !aliases && !same_location(destination, design),
            "report destination {} is also the design input {}",
            destination.display(),
            design.display()
        );
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Previous {
    version: FileVersion,
    digest: pleochroma_net::messages::ContentHash,
}

fn previous_report(path: &Path) -> Result<Option<Previous>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            let version = FileVersion::read(path)?
                .with_context(|| format!("report destination {} is gone", path.display()))?;
            let digest = report_digest(&mut fs::File::open(path)?)?;
            Ok(Some(Previous { version, digest }))
        }
        Ok(_) => anyhow::bail!(
            "report destination {} is not a regular file",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn report_digest(input: &mut impl Read) -> std::io::Result<pleochroma_net::messages::ContentHash> {
    let mut digest = Sha256::new();
    let mut block = vec![0; 64 * 1024];
    loop {
        let read = input.read(&mut block)?;
        if read == 0 {
            return Ok(digest.finalize().into());
        }
        digest.update(&block[..read]);
    }
}

pub(super) struct Destination<'a> {
    path: PathBuf,
    designs: [Option<&'a Path>; 2],
    previous: Option<Previous>,
}

impl<'a> Destination<'a> {
    pub(super) fn capture(path: &Path, designs: [Option<&'a Path>; 2]) -> Result<Self> {
        let folder = parent(path).canonicalize()?;
        let name = path.file_name().context("missing report filename")?;
        let path = folder.join(name);
        check_inputs(&path, designs)?;
        let previous = previous_report(&path)?;
        Ok(Self {
            path,
            designs,
            previous,
        })
    }

    pub(super) fn save(self, report: &impl Serialize) -> Result<()> {
        self.stage(|output| {
            serde_json::to_writer_pretty(output, report)?;
            Ok(())
        })
    }

    fn stage(self, write: impl FnOnce(&mut dyn Write) -> Result<()>) -> Result<()> {
        let mut stage = crate::publish::stage_beside(&self.path)?;
        {
            let mut output = BufWriter::new(stage.file()?);
            write(&mut output)?;
            output.flush()?;
        }
        stage.finish()?;
        check_inputs(&self.path, self.designs)?;
        anyhow::ensure!(
            previous_report(&self.path)? == self.previous,
            "report destination {} changed during the benchmark",
            self.path.display()
        );
        let published = if self.previous.is_some() {
            stage.replace(&self.path)
        } else {
            stage.publish_new(&self.path)
        };
        published
            .map_err(std::io::Error::from)
            .with_context(|| format!("publishing report {}", self.path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn save(path: &Path, designs: [Option<&Path>; 2], report: &impl Serialize) -> Result<()> {
        Destination::capture(path, designs)?.save(report)
    }

    #[test]
    fn report_refuses_both_designs_and_a_dot_relative_alias() {
        let dir = tempfile::tempdir_in(".").unwrap();
        let name = dir.path().file_name().unwrap();
        let first = Path::new(".").join(name).join("a.asc");
        let second = dir.path().join("b.asc");
        fs::write(&first, b"design a").unwrap();
        fs::write(&second, b"design b").unwrap();
        let designs = [Some(first.as_path()), Some(second.as_path())];
        for bad in [&first, &second, &first.canonicalize().unwrap()] {
            assert!(save(bad, designs, &json!({})).is_err());
        }
        assert_eq!(fs::read(first).unwrap(), b"design a");
        assert_eq!(fs::read(second).unwrap(), b"design b");
    }

    #[test]
    fn report_refuses_a_hard_link_to_either_design() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("a.asc");
        let second = dir.path().join("b.asc");
        let output = dir.path().join("out.json");
        fs::write(&first, b"a").unwrap();
        fs::write(&second, b"b").unwrap();
        for design in [&first, &second] {
            fs::hard_link(design, &output).unwrap();
            let error = save(&output, [Some(&first), Some(&second)], &json!({})).unwrap_err();
            assert!(error.to_string().contains("is also the design input"));
            fs::remove_file(&output).unwrap();
        }
        assert_eq!(fs::read(first).unwrap(), b"a");
        assert_eq!(fs::read(second).unwrap(), b"b");
    }

    #[cfg(unix)]
    #[test]
    fn report_refuses_a_symlink_to_a_design() {
        let dir = tempfile::tempdir().unwrap();
        let design = dir.path().join("design.asc");
        let output = dir.path().join("out.json");
        fs::write(&design, b"design").unwrap();
        std::os::unix::fs::symlink(&design, &output).unwrap();
        assert!(save(&output, [None, Some(&design)], &json!({})).is_err());
        assert_eq!(fs::read(design).unwrap(), b"design");
        assert!(output.is_symlink());
    }

    #[test]
    fn a_new_or_changed_destination_is_never_replaced_at_completion() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out.json");
        let absent = Destination::capture(&output, [None, None]).unwrap();
        assert!(
            absent
                .stage(|writer| {
                    writer.write_all(b"new report")?;
                    fs::write(&output, b"late file")?;
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(fs::read(&output).unwrap(), b"late file");

        let previous = Destination::capture(&output, [None, None]).unwrap();
        assert!(
            previous
                .stage(|writer| {
                    writer.write_all(b"new report")?;
                    fs::write(&output, b"modified!")?;
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(fs::read(&output).unwrap(), b"modified!");

        let previous = Destination::capture(&output, [None, None]).unwrap();
        assert!(
            previous
                .stage(|writer| {
                    writer.write_all(b"new report")?;
                    fs::rename(&output, dir.path().join("old.json"))?;
                    fs::write(&output, b"replaced!")?;
                    Ok(())
                })
                .is_err()
        );
        assert_eq!(fs::read(&output).unwrap(), b"replaced!");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

        #[cfg(unix)]
        {
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(dir.path().join("missing.json"), &link).unwrap();
            let Err(error) = Destination::capture(&link, [None, None]) else {
                panic!("a symlink that leads nowhere was accepted");
            };
            assert!(error.to_string().contains("is not a regular file"), "{error}");
        }
    }

    #[test]
    fn a_second_report_replaces_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let design = dir.path().join("design.asc");
        let output = dir.path().join("out.json");
        fs::write(&design, b"design").unwrap();
        for run in [1, 2] {
            save(&output, [Some(&design), None], &json!({ "run": run })).unwrap();
        }
        let actual: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(actual, json!({ "run": 2 }));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(Destination::capture(&output, [Some(&design), None]).is_ok());
    }

    #[test]
    fn a_first_report_is_written_where_hard_links_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("out.json");
        let links = pleochroma_net::atomic_write::refuse_hard_links_in(dir.path());
        save(&output, [None, None], &json!({ "run": 1 })).unwrap();
        let actual: serde_json::Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
        assert_eq!(actual, json!({ "run": 1 }));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(links.refused() > 0);
    }

    #[test]
    fn completing_a_report_serializes_each_stage_exactly_once() {
        use std::cell::Cell;

        struct CountedStage<'a>(&'a Cell<u32>);

        impl Serialize for CountedStage<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                self.0.set(self.0.get() + 1);
                serializer.serialize_str("stage")
            }
        }

        let dir = tempfile::tempdir().unwrap();
        for count in [128, 256] {
            let serialized = Cell::new(0);
            let stages: Vec<_> = (0..count).map(|_| CountedStage(&serialized)).collect();
            save(&dir.path().join("out.json"), [None, None], &stages).unwrap();
            assert_eq!(serialized.get(), count);
        }
    }

    #[test]
    fn an_interrupted_report_leaves_the_previous_report_and_each_input_intact() {
        let dir = tempfile::tempdir().unwrap();
        let design = dir.path().join("design.asc");
        let output = dir.path().join("out.json");
        let previous = br#"{"status":"complete"}"#;
        fs::write(&design, b"design").unwrap();
        fs::write(&output, previous).unwrap();
        assert!(
            Destination::capture(&output, [Some(&design), None])
                .unwrap()
                .stage(|writer| {
                    writer.write_all(br#"{"status":"#)?;
                    writer.flush()?;
                    anyhow::bail!("interrupted")
                })
                .is_err()
        );
        assert_eq!(fs::read(&output).unwrap(), previous);
        assert_eq!(fs::read(&design).unwrap(), b"design");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);

        let completed = json!({"status": "complete", "cases": [1, 2, 3]});
        save(&output, [Some(&design), None], &completed).unwrap();
        let actual: serde_json::Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        assert_eq!(actual, completed);
    }
}
