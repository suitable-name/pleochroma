//! Staging and publication inside a reserved screenshot verification directory.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::BufReader,
    path::Path,
};

/// One registered shot with the source path spelling of its callback.
#[derive(Clone, Copy, Debug)]
pub struct RegisteredShot<F> {
    pub name: &'static str,
    symbol: &'static str,
    pub run: F,
}

impl<F> RegisteredShot<F> {
    #[must_use]
    pub const fn new(name: &'static str, symbol: &'static str, run: F) -> Self {
        Self { name, symbol, run }
    }
}

fn symbols<F>(
    shots: &[RegisteredShot<F>],
    registry: &str,
) -> Result<BTreeMap<&'static str, &'static str>, String> {
    let mut symbols = BTreeMap::new();
    for shot in shots {
        if symbols.insert(shot.name, shot.symbol).is_some() {
            return Err(format!("duplicate screenshot {:?} in {registry}", shot.name));
        }
    }
    Ok(symbols)
}

/// Keeps published order, followed by look-only shots. An alias must name the same source callback.
///
/// # Errors
///
/// A registry repeats a shot ID, or two registries attach different callbacks to the same ID.
pub fn canonical_registry<F: Copy>(
    published: &[RegisteredShot<F>],
    look: &[RegisteredShot<F>],
) -> Result<Vec<RegisteredShot<F>>, String> {
    let published_symbols = symbols(published, "SHOTS")?;
    let look_symbols = symbols(look, "LOOK_SHOTS")?;
    for (name, symbol) in look_symbols {
        if published_symbols.get(name).is_some_and(|known| *known != symbol) {
            return Err(format!("screenshot {name:?} names different callbacks in SHOTS and LOOK_SHOTS"));
        }
    }
    let mut registry = published.to_vec();
    registry.extend(look.iter().filter(|shot| !published_symbols.contains_key(shot.name)).copied());
    Ok(registry)
}

/// Writes a private stage, checks its PNG and publishes it only at a new destination.
///
/// # Errors
///
/// The ID is invalid, staging or encoding fails, the PNG is invalid or has the wrong size,
/// or its final path is already occupied or cannot be written.
pub fn publish_verification_png(
    directory: &Path,
    name: &str,
    dimensions: (u32, u32),
    encode: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if name.is_empty() || !name.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
    }) {
        return Err("invalid verification screenshot ID".to_owned());
    }
    let stage = tempfile::Builder::new().prefix(".shot-").suffix(".png")
        .tempfile_in(directory).map_err(|error| format!("stage the verification PNG: {error}"))?
        .into_temp_path();
    encode(&stage)?;
    let source = File::open(&stage).map_err(|error| format!("read the staged verification PNG: {error}"))?;
    let picture = image::ImageReader::with_format(BufReader::new(source), image::ImageFormat::Png)
        .decode().map_err(|error| format!("decode the staged verification PNG: {error}"))?;
    let (width, height) = (picture.width(), picture.height());
    if (width, height) != dimensions {
        let (expected_width, expected_height) = dimensions;
        return Err(format!(
            "the staged verification PNG has size {width} × {height}, expected {expected_width} × {expected_height}"
        ));
    }
    let destination = directory.join(format!("{name}.png"));
    // Both names are in the same directory. A hard link fails if any entry occupies the exact
    // destination. Dropping the staging name leaves only the completed, validated picture.
    fs::hard_link(&stage, &destination).map_err(|error| format!("publish the verification PNG: {error}"))?;
    Ok(())
}
