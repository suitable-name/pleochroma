//! Which images a gallery run keeps and how it replaces one.
//!
//! An image on disk is kept only when it is a complete PNG of the run's size. A new one is
//! written beside it, read back and checked, and only then renamed over it, so a failure leaves
//! the old file as it was.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The `IEND` chunk every complete PNG ends with: length zero, type and checksum. The decoder
/// does not ask for it once it has the pixels.
const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

/// What happened to one image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file on disk was complete and stayed.
    Kept,
    /// A new file was written.
    Rendered,
}

/// How many images a run rendered and kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub rendered: usize,
    pub kept: usize,
}

/// Why `bytes` are not a complete PNG of `size` by `size` pixels.
fn check_png(bytes: &[u8], size: u32) -> Result<(), String> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| format!("not a readable PNG: {error}"))?;
    let (width, height) = image.to_rgb8().dimensions();
    if (width, height) != (size, size) {
        return Err(format!("{width}x{height} pixels, not {size}x{size}"));
    }
    if !bytes.ends_with(&PNG_END) {
        return Err("cut off before its end chunk".to_owned());
    }
    Ok(())
}

/// Writes `png` to `staging`, checks what arrived there and renames it over `path`.
fn replace(path: &Path, staging: &Path, png: &[u8], size: u32) -> Result<(), String> {
    fs::write(staging, png).map_err(|error| format!("writing {}: {error}", staging.display()))?;
    let written = fs::read(staging)
        .map_err(|error| format!("reading {}: {error}", staging.display()))
        .and_then(|bytes| check_png(&bytes, size))
        .and_then(|()| {
            fs::rename(staging, path)
                .map_err(|error| format!("renaming onto {}: {error}", path.display()))
        });
    if written.is_err() {
        // The first failure is the one to report; a leftover is overwritten by the next run.
        fs::remove_file(staging).unwrap_or_default();
    }
    written
}

/// Keeps the image at `path` or writes the one `render` gives.
fn keep_or_render(
    path: &Path,
    size: u32,
    force: bool,
    render: impl FnOnce() -> Vec<u8>,
) -> Result<Outcome, String> {
    if !force {
        match fs::read(path) {
            Ok(bytes) => match check_png(&bytes, size) {
                Ok(()) => return Ok(Outcome::Kept),
                Err(reason) => println!("rendering {} again: {reason}", path.display()),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("reading {}: {error}", path.display())),
        }
    }
    let png = render();
    replace(path, &path.with_extension("png.partial"), &png, size)?;
    Ok(Outcome::Rendered)
}

/// Goes through `paths`: keeps each complete image and writes the others from `render` (PNG
/// bytes for the image of that position), telling `after` what happened to each.
///
/// # Errors
///
/// The first image that cannot be read or replaced; the run stops there.
pub fn run_shots(
    paths: &[PathBuf],
    size: u32,
    force: bool,
    mut render: impl FnMut(usize) -> Vec<u8>,
    mut after: impl FnMut(usize, Outcome),
) -> Result<Tally, String> {
    let mut tally = Tally::default();
    for (position, path) in paths.iter().enumerate() {
        let outcome = keep_or_render(path, size, force, || render(position))?;
        match outcome {
            Outcome::Kept => tally.kept += 1,
            Outcome::Rendered => tally.rendered += 1,
        }
        after(position, outcome);
    }
    Ok(tally)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use super::{Tally, run_shots};
    use crate::gallery_png;

    const SIZE: u32 = 4;

    fn png(shade: u8, size: u32) -> Vec<u8> {
        gallery_png(&vec![shade; (size * size * 3) as usize], size, size)
    }

    fn directory(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pleochroma_gallery_{name}_{}", std::process::id()));
        fs::remove_dir_all(&dir).unwrap_or_default();
        fs::create_dir_all(&dir).expect("the directory can be created");
        dir
    }

    fn pixels(path: &Path) -> Vec<u8> {
        image::load_from_memory_with_format(
            &fs::read(path).expect("the image is there"),
            image::ImageFormat::Png,
        )
        .expect("a PNG")
        .to_rgb8()
        .into_raw()
    }

    /// A missing, a cut off and a wrong-size image are rendered and decode to
    /// the new pixels, a complete one is kept byte for byte, and the counts say so. Fails when
    /// an existing file is kept for existing.
    #[test]
    fn only_complete_images_of_the_run_size_are_kept() {
        let dir = directory("reuse");
        let paths: Vec<PathBuf> = ["valid", "truncated", "no-end", "wrong-size", "missing"]
            .iter()
            .map(|name| dir.join(format!("{name}.png")))
            .collect();
        let old = png(10, SIZE);
        fs::write(&paths[0], &old).expect("write");
        fs::write(&paths[1], &old[..old.len() / 2]).expect("write");
        fs::write(&paths[2], &old[..old.len() - 12]).expect("write");
        fs::write(&paths[3], png(10, SIZE + 1)).expect("write");

        let mut asked = Vec::new();
        let tally = run_shots(
            &paths,
            SIZE,
            false,
            |position| {
                asked.push(position);
                png(200, SIZE)
            },
            |_, _| {},
        );

        assert_eq!(
            tally,
            Ok(Tally {
                rendered: 4,
                kept: 1
            })
        );
        assert_eq!(asked, [1, 2, 3, 4]);
        assert_eq!(fs::read(&paths[0]).expect("read"), old);
        for path in &paths[1..] {
            assert_eq!(pixels(path), vec![200; (SIZE * SIZE * 3) as usize]);
            assert!(!path.with_extension("png.partial").exists());
        }
        fs::remove_dir_all(&dir).expect("the directory can be removed");
    }

    /// The force mode renders over a complete image.
    #[test]
    fn a_forced_run_renders_a_complete_image_again() {
        let dir = directory("force");
        let paths = [dir.join("a.png")];
        fs::write(&paths[0], png(10, SIZE)).expect("write");
        let tally = run_shots(&paths, SIZE, true, |_| png(200, SIZE), |_, _| {});
        assert_eq!(
            tally,
            Ok(Tally {
                rendered: 1,
                kept: 0
            })
        );
        assert_eq!(pixels(&paths[0]), vec![200; (SIZE * SIZE * 3) as usize]);
        fs::remove_dir_all(&dir).expect("the directory can be removed");
    }

    /// A replacement that is cut off, cannot be staged or cannot be renamed
    /// is an error, leaves what was at the path and leaves no staging file of its own. Fails
    /// when the new bytes go straight to the path or are renamed unchecked.
    #[test]
    fn a_failed_replacement_keeps_the_previous_image() {
        let dir = directory("failed");
        let old = png(10, SIZE);

        let cut = [dir.join("cut.png")];
        fs::write(&cut[0], &old).expect("write");
        let new = png(200, SIZE);
        let result = run_shots(&cut, SIZE, true, |_| new[..20].to_vec(), |_, _| {});
        assert!(result.is_err());
        assert_eq!(fs::read(&cut[0]).expect("read"), old);
        assert!(!cut[0].with_extension("png.partial").exists());

        let blocked = [dir.join("blocked.png")];
        fs::write(&blocked[0], &old).expect("write");
        fs::create_dir(blocked[0].with_extension("png.partial")).expect("a directory in the way");
        let result = run_shots(&blocked, SIZE, true, |_| png(200, SIZE), |_, _| {});
        assert!(result.is_err_and(|error| error.starts_with("writing ")));
        assert_eq!(fs::read(&blocked[0]).expect("read"), old);

        let taken = [dir.join("taken.png")];
        fs::create_dir_all(taken[0].join("inside")).expect("a full directory in the way");
        let result = run_shots(&taken, SIZE, true, |_| png(200, SIZE), |_, _| {});
        assert!(result.is_err_and(|error| error.starts_with("renaming onto ")));
        assert!(taken[0].join("inside").is_dir());
        assert!(!taken[0].with_extension("png.partial").exists());

        fs::remove_dir_all(&dir).expect("the directory can be removed");
    }
}
