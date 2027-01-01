//! Embeds the recorded figure golden, so that a driver without a filesystem (the browser build,
//! a phone) reads it from its own binary.
//!
//! The record is `crates/pleochroma/tests/data/figure_golden.json`. Without that file the
//! embedded text is empty, and the reading test says how to write it.

use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../pleochroma/tests/data");
    // The folder, not the file: a missing file as a watched path would rebuild on every run.
    println!("cargo:rerun-if-changed={}", data.display());
    let recorded = match fs::read(data.join("figure_golden.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let out = env::var_os("OUT_DIR")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "OUT_DIR is not set"))?;
    fs::write(PathBuf::from(out).join("figure_golden.json"), recorded)?;
    for name in ["TARGET", "OPT_LEVEL"] {
        let value = env::var(name).unwrap_or_else(|_| "unknown".to_owned());
        println!("cargo:rustc-env=FIGURE_GOLDEN_{name}={value}");
    }
    Ok(())
}
