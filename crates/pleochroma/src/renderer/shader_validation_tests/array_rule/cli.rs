//! Native validation of the same complete units with the release-mandated Naga CLI.

use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::PathBuf,
    process::{self, Command},
};

use super::scanned_units;

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> io::Result<Self> {
        for sequence in 0.. {
            let path = std::env::temp_dir().join(format!(
                "pleochroma-shader-validation-{}-{sequence}",
                process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        unreachable!("scratch directory sequence exhausted")
    }

    fn shader(&self) -> PathBuf {
        self.0.join("unit.wgsl")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.shader());
        let _ = fs::remove_dir(&self.0);
    }
}

/// The major version of the wgpu this build selected (the build script reports it with the
/// `gpu` feature); wgpu and its naga are released in lockstep, so it is the naga major too.
fn linked_naga_major() -> String {
    let Some(wgpu) = option_env!("PLEOCHROMA_WGPU_VERSION") else {
        panic!("the build reports the selected wgpu version with the gpu feature");
    };
    wgpu.split('.')
        .next()
        .expect("a version has a major")
        .to_owned()
}

#[test]
#[ignore = "requires the naga CLI of the linked wgpu in PATH; run explicitly with all features"]
fn every_distinct_final_shader_validates_with_the_naga_cli_of_the_linked_wgpu() -> io::Result<()> {
    let major = linked_naga_major();
    let version = Command::new("naga")
        .arg("--version")
        .output()
        .expect("the naga CLI of the linked wgpu must be installed as naga in PATH");
    let version_text = String::from_utf8_lossy(&version.stdout);
    let cli_major = version_text
        .split_whitespace()
        .last()
        .and_then(|number| number.split('.').next());
    assert!(
        version.status.success() && cli_major == Some(major.as_str()),
        "expected the naga CLI of major {major}, got status {}, stdout {:?}, stderr {:?}",
        version.status,
        version_text,
        String::from_utf8_lossy(&version.stderr)
    );

    let scratch = Scratch::create()?;
    let path = scratch.shader();
    let mut seen = HashSet::new();
    let mut failures = Vec::new();
    let mut stdout = io::stdout().lock();
    for (name, source) in scanned_units() {
        if !seen.insert(source.as_str()) {
            continue;
        }
        fs::write(&path, source)?;
        let result = Command::new("naga")
            .arg(&path)
            .output()
            .unwrap_or_else(|error| panic!("{name}: failed to start naga: {error}"));
        writeln!(stdout, "{name}: {}", result.status)?;
        if !result.status.success() {
            failures.push(format!(
                "{name}: {}\n{}\n{}",
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            ));
        }
    }
    writeln!(
        stdout,
        "naga {major}: {} distinct complete shader units, {} passed, {} failed",
        seen.len(),
        seen.len() - failures.len(),
        failures.len()
    )?;
    stdout.flush()?;
    assert!(!seen.is_empty(), "the complete shader inventory is empty");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    Ok(())
}
