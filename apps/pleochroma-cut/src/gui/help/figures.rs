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
pub(super) fn table_name(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.strip_suffix(".png").unwrap_or(file)
}

/// The compiled-in entry for a manual path.
fn entry(path: &str) -> Option<&'static (&'static str, &'static [u8])> {
    let name = table_name(path);
    FIGURES.iter().find(|(known, _)| *known == name)
}

/// A decoded picture as plain pixels: unlike a Slint [`Image`] it can be made on a worker
/// thread and handed to the UI thread.
pub(super) type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// The picture in `bytes` as pixels, scaled down to [`MAX_WIDTH`] when it is wider.
fn decode_pixels(bytes: &[u8]) -> Option<Pixels> {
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
    Some(Pixels::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

/// The picture a manual path names when it is already decoded; never decodes (the window
/// builds a chapter's page from this, so opening it does not wait on any picture).
pub(super) fn cached(path: &str) -> Option<Image> {
    let (name, _) = entry(path)?;
    DECODED.with(|cache| cache.borrow().get(name).cloned().flatten())
}

/// The table names of the pictures among `paths` that are embedded and not decoded yet, each
/// once, in order.
pub(super) fn pending<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    DECODED.with(|cache| {
        let cache = cache.borrow();
        for path in paths {
            if let Some((name, _)) = entry(path)
                && !cache.contains_key(name)
                && !names.contains(name)
            {
                names.push(*name);
            }
        }
    });
    names
}

/// The names of the first few embedded pictures. Tests only.
#[cfg(test)]
pub(super) fn embedded_names() -> Vec<&'static str> {
    FIGURES.iter().take(3).map(|(name, _)| *name).collect()
}

/// Decodes the embedded picture `name`. Touches no UI state, so a worker thread runs it.
pub(super) fn decode_named(name: &str) -> Option<Pixels> {
    let (_, bytes) = FIGURES.iter().find(|(known, _)| *known == name)?;
    decode_pixels(bytes)
}

/// Keeps the outcome of decoding `name` (`None`: it did not decode, so it is not tried again)
/// and returns the picture. UI thread only.
pub(super) fn store(name: &'static str, pixels: Option<Pixels>) -> Option<Image> {
    let image = pixels.map(Image::from_rgba8);
    DECODED.with(|cache| cache.borrow_mut().insert(name, image.clone()));
    image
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
    use crate::gui::help::manual;
    use pleochroma_editor::help::markdown::BlockKind;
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
    fn the_color_pattern_section_shows_its_picture() {
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == "29-custom-materials-and-color-patterns")
            .expect("chapter 29");
        let parsed = &chapter.parsed;
        let section = parsed
            .section_by_slug("the-color-pattern-section")
            .expect("the section");
        let figures: Vec<_> = parsed
            .section_body(section)
            .iter()
            .filter(|block| block.kind == BlockKind::Figure)
            .collect();
        assert_eq!(figures.len(), 1);
        let figure = figures[0];
        assert_eq!(table_name(&figure.marker), "material_zones");
        // A source package without the pictures has an empty table.
        assert!(FIGURES.is_empty() || entry(&figure.marker).is_some());
        assert_eq!(
            figure.text,
            "The Color Pattern section of the Material Editor with the two halves of Ametrine."
        );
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
            let pixels = decode_pixels(bytes).unwrap_or_else(|| panic!("{name} does not decode"));
            assert!(pixels.width() > 0 && pixels.height() > 0, "{name} is empty");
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
        keep_only(["none.png"]);
        let pixels = decode_named(first).expect("the first picture is embedded");
        store(first, Some(pixels)).expect("it decoded");
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 1);
        keep_only([format!("../../../../assets/{first}.png").as_str()]);
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 1, "still shown");
        keep_only(["no_such_picture.png"]);
        assert_eq!(DECODED.with(|cache| cache.borrow().len()), 0, "dropped");
    }

    /// Building a chapter's page never decodes. A picture is absent
    /// from the cache until the worker's pixels are stored, then the page row can show it.
    #[test]
    fn the_page_reads_only_decoded_pictures_and_the_worker_fills_the_cache() {
        if FIGURES.is_empty() {
            return;
        }
        keep_only(["none.png"]);
        let (name, _) = FIGURES[0];
        let path = format!("../../../../assets/{name}.png");
        assert!(
            cached(&path).is_none(),
            "not decoded yet: the page shows the caption"
        );
        assert_eq!(
            pending([path.as_str(), path.as_str()]),
            [name],
            "asked once"
        );
        let pixels = decode_named(name).expect("embedded pictures decode");
        assert!(pixels.width() > 0);
        assert!(store(FIGURES[0].0, Some(pixels)).is_some());
        assert!(cached(&path).is_some());
        assert_eq!(pending([path.as_str()]).len(), 0);
        keep_only(["none.png"]);
    }

    /// A stored picture is asked for once (no longer pending, read
    /// back from the cache), a failed decode is remembered so it is not retried, and a name
    /// the program does not embed neither decodes nor is pending.
    #[test]
    fn a_picture_is_decoded_once_and_an_unknown_one_is_missing() {
        if FIGURES.is_empty() {
            return;
        }
        keep_only(["none.png"]);
        let (name, _) = FIGURES[0];
        let path = format!("../../../../assets/{name}.png");
        let image = store(name, decode_named(name)).expect("embedded");
        assert_eq!(cached(&path), Some(image));
        assert!(pending([path.as_str()]).is_empty(), "decoded once");
        assert!(decode_named("no_such_picture").is_none());
        assert_eq!(pending(["../../../../assets/no_such_picture.png"]).len(), 0);
        assert!(cached("no_such_picture.png").is_none());
        keep_only(["none.png"]);
    }
}
