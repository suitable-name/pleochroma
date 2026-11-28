//! The manual's pictures, built into the program.
//!
//! Every `![...](...assets/<name>.png)` of the manual is compiled in with `include_bytes!`,
//! so the help window shows its figures in an installed build whether or not any file was
//! copied next to the program. The table below is only reachable from the help window's
//! code, so the command-line program, which links this crate without opening a window,
//! carries none of the picture bytes.
//!
//! The pictures live in this crate's own `assets/help/` folder (copies of the repository's
//! `assets/` screenshots, at most [`MAX_WIDTH`] pixels wide). `build.rs` lists the folder into
//! `$OUT_DIR/help_figures.rs`, so a source package that leaves the folder out (see `exclude` in
//! `Cargo.toml`: the pictures would push the package over the registry's size limit) still
//! builds, with captions in place of the pictures.
//!
//! A picture is decoded the first time the chapter that shows it is opened. The help window
//! drops every decoded picture the newly opened chapter does not show ([`keep_only`]), so the
//! decoded pixels held at any time are those of one chapter.
//!
//! To add a picture, put the PNG into `assets/help/` (at most [`MAX_WIDTH`] pixels wide; a test
//! fails otherwise). A test fails while a picture the manual refers to has no file, or a file is
//! no longer used.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::{cell::RefCell, collections::HashMap};

/// The widest a decoded picture is kept: wider ones are scaled down while decoding, so a large
/// screenshot never holds tens of megabytes of pixels.
const MAX_WIDTH: u32 = 1600;

/// Every picture the manual shows: the file name without `.png`, and the file's bytes. Written
/// by `build.rs` from the files in `assets/help/`.
const FIGURES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/help_figures.rs"));

thread_local! {
    /// The pictures decoded for the open chapter, by table name. `None` marks a picture that did
    /// not decode, so it is not tried again.
    static DECODED: RefCell<HashMap<&'static str, Option<Image>>> = RefCell::new(HashMap::new());
}

/// The table name a manual path refers to: the file name without its folders and `.png`.
fn table_name(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.strip_suffix(".png").unwrap_or(file)
}

/// The compiled-in entry for a manual path.
fn entry(path: &str) -> Option<&'static (&'static str, &'static [u8])> {
    let name = table_name(path);
    FIGURES.iter().find(|(known, _)| *known == name)
}

/// The picture in `bytes` as a Slint image, scaled down to [`MAX_WIDTH`] when it is wider.
fn decode(bytes: &[u8]) -> Option<Image> {
    let mut rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    if rgba.width() > MAX_WIDTH {
        let height = u64::from(rgba.height()) * u64::from(MAX_WIDTH) / u64::from(rgba.width());
        rgba = image::imageops::resize(
            &rgba,
            MAX_WIDTH,
            u32::try_from(height).ok()?.max(1),
            image::imageops::FilterType::Lanczos3,
        );
    }
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    );
    Some(Image::from_rgba8(buffer))
}

/// The picture a manual path (`../../../../assets/tier_form.png`) names, decoded on first
/// use. `None` when the program has no such picture; the viewer then shows the caption.
pub(super) fn image_for(path: &str) -> Option<Image> {
    let (name, bytes) = entry(path)?;
    DECODED.with(|cache| {
        cache
            .borrow_mut()
            .entry(name)
            .or_insert_with(|| decode(bytes))
            .clone()
    })
}

/// Forgets every decoded picture except the ones in `paths` (manual image paths): called when
/// the help window opens another chapter, with the pictures that chapter shows.
pub(super) fn keep_only<'a>(paths: impl IntoIterator<Item = &'a str>) {
    let keep: Vec<&str> = paths.into_iter().map(table_name).collect();
    DECODED.with(|cache| {
        cache
            .borrow_mut()
            .retain(|name, _| keep.iter().any(|kept| kept == name));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::help::{manual, markdown::BlockKind};
    use std::collections::BTreeSet;

    fn manual_figure_paths() -> BTreeSet<String> {
        manual::chapters()
            .iter()
            .flat_map(|chapter| chapter.parsed.blocks.iter())
            .filter(|block| block.kind == BlockKind::Figure)
            .map(|block| block.marker.clone())
            .collect()
    }

    #[test]
    fn every_picture_of_the_manual_is_in_the_table() {
        if FIGURES.is_empty() {
            return; // a source package without the pictures
        }
        let missing: Vec<String> = manual_figure_paths()
            .into_iter()
            .filter(|path| entry(path).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "put a PNG named like each of these into apps/pleochroma-cut/assets/help/: {missing:?}"
        );
    }

    #[test]
    fn every_table_entry_is_used_by_the_manual() {
        if FIGURES.is_empty() {
            return;
        }
        let used: BTreeSet<String> = manual_figure_paths()
            .iter()
            .map(|path| table_name(path).to_owned())
            .collect();
        let unused: Vec<&str> = FIGURES
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| !used.contains(*name))
            .collect();
        assert!(unused.is_empty(), "no chapter shows: {unused:?}");
    }

    #[test]
    fn the_table_names_are_unique() {
        let names: BTreeSet<&str> = FIGURES.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.len(), FIGURES.len());
    }

    #[test]
    fn a_manual_path_maps_to_its_file_name() {
        assert_eq!(table_name("../../../../assets/tier_form.png"), "tier_form");
        assert_eq!(table_name("assets\\cad.png"), "cad");
        assert_eq!(table_name("cad"), "cad");
    }

    #[test]
    fn every_embedded_picture_decodes_to_a_real_size() {
        for (name, bytes) in FIGURES {
            let image = decode(bytes).unwrap_or_else(|| panic!("{name} does not decode"));
            let size = image.size();
            assert!(size.width > 0 && size.height > 0, "{name} is empty");
        }
    }

    #[test]
    fn every_embedded_picture_is_within_the_width_cap() {
        for (name, bytes) in FIGURES {
            let width = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .unwrap_or_else(|_| panic!("{name} does not decode"))
                .width();
            assert!(
                width <= MAX_WIDTH,
                "{name} is {width} px wide; shrink the copy in assets/help/ to {MAX_WIDTH}"
            );
        }
    }

    #[test]
    fn a_figure_is_kept_only_while_its_chapter_is_shown() {
        if FIGURES.is_empty() {
            return;
        }
        let first = FIGURES[0].0;
        image_for(first).expect("the first picture is embedded");
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 1);
        keep_only([format!("../../../../assets/{first}.png").as_str()]);
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 1, "still shown");
        keep_only(["no_such_picture.png"]);
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 0, "dropped");
    }

    #[test]
    fn a_picture_is_decoded_once_and_an_unknown_one_is_missing() {
        if FIGURES.is_empty() {
            return;
        }
        let first = image_for("../../../../assets/cad.png").expect("cad is embedded");
        let second = image_for("cad.png").expect("cad is embedded");
        assert_eq!(first, second);
        assert!(image_for("../../../../assets/no_such_picture.png").is_none());
    }
}
