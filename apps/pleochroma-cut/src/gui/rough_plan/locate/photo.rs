//! Loading a photo for a canvas.
//!
//! A photo is read from where it is (its path is remembered, the file is never copied or
//! stored in the database), decoded on a thread of its own, and kept for display at a reduced
//! size ([`display_size`]); the full size travels with it, for comparing the photo's shape with
//! the camera's.

use crate::{
    gui::background::{run_in_background, settled},
    locate_io::overlay::display_size,
};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};

/// A photo decoded off the UI thread: its pixels, reduced for display, and its own size.
pub(super) struct Decoded {
    /// The pixels at display size.
    pub buffer: SharedPixelBuffer<Rgba8Pixel>,
    /// The photo's own width and height in pixels.
    pub full_size: [u32; 2],
}

/// A photo on the UI thread, ready for an `Image` element.
pub(super) struct Photo {
    /// Where the file is.
    pub path: PathBuf,
    /// The picture, at display size.
    pub image: Image,
    /// The photo's own width and height in pixels.
    pub size: [u32; 2],
}

impl Photo {
    /// The photo of a decoded file.
    pub(super) fn new(path: PathBuf, decoded: Decoded) -> Self {
        Self {
            path,
            image: crate::bridge::pixel_buffer::rgba_image(decoded.buffer),
            size: decoded.full_size,
        }
    }

    /// The file's name, for the slot's line.
    pub(super) fn file_name(&self) -> String {
        file_name(&self.path)
    }
}

/// The last component of `path`, or the whole path when it has none.
pub(super) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Reads and decodes the image at `path`, reduced for display. The windows offer PNG and
/// JPEG; a GIF is read as well.
fn decode(path: &Path) -> Result<Decoded, String> {
    let name = file_name(path);
    let reader = image::ImageReader::open(path)
        .map_err(|error| format!("Could not open {name}: {error}"))?
        .with_guessed_format()
        .map_err(|error| format!("Could not read {name}: {error}"))?;
    let decoded = reader.decode().map_err(|error| {
        format!("{name} is not an image the program reads (PNG or JPEG): {error}")
    })?;
    let full_size = [decoded.width(), decoded.height()];
    let [width, height] = display_size(full_size);
    let rgba = if [width, height] == full_size {
        decoded.to_rgba8()
    } else {
        decoded
            .resize_exact(width, height, image::imageops::FilterType::Triangle)
            .to_rgba8()
    };
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    buffer
        .make_mut_slice()
        .copy_from_slice(bytemuck::cast_slice(rgba.as_raw()));
    Ok(Decoded { buffer, full_size })
}

/// Decodes the photo at `path` on a thread of its own. `done` runs once on the window thread
/// while the window lives, with the photo or the sentence why there is none.
pub(super) fn read_photo<W: ComponentHandle + 'static>(
    window: &W,
    path: PathBuf,
    done: impl FnOnce(Result<Photo, String>) + 'static,
) {
    let read = path.clone();
    run_in_background(
        "locate-photo",
        window,
        move || decode(&read),
        move |_window, answer| {
            // The picture is made here: an `Image` cannot cross threads.
            let photo = settled(answer, "The photo could not be read")
                .map(|decoded| Photo::new(path, decoded));
            done(photo);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sentence of a file that gives no photo.
    fn refused(path: &Path) -> String {
        let Err(sentence) = decode(path) else {
            panic!("{} was read", path.display());
        };
        sentence
    }

    /// The full size and the size of the kept picture of `path`.
    fn sizes(path: &Path) -> ([u32; 2], [u32; 2]) {
        let decoded = decode(path).expect("the photo is read");
        (
            decoded.full_size,
            [decoded.buffer.width(), decoded.buffer.height()],
        )
    }

    #[test]
    fn a_damaged_photo_is_a_sentence() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = |name: &str| folder.path().join(name);
        std::fs::write(file("notes.png"), "not a picture").expect("written");
        let whole = file("whole.png");
        image::RgbImage::from_fn(64, 64, |x, y| {
            let [low, ..] = x.wrapping_mul(y).to_le_bytes();
            image::Rgb([low, low.wrapping_add(85), low.wrapping_mul(7)])
        })
        .save(&whole)
        .expect("saved");
        let bytes = std::fs::read(&whole).expect("read");
        std::fs::write(file("half.png"), &bytes[..60]).expect("written");

        let notes = refused(&file("notes.png"));
        assert!(
            notes.starts_with("notes.png is not an image the program reads (PNG or JPEG)"),
            "{notes}"
        );
        let gone = refused(&file("gone.png"));
        assert!(gone.starts_with("Could not open gone.png: "), "{gone}");
        let half = refused(&file("half.png"));
        assert!(
            half.starts_with("half.png is not an image the program reads"),
            "{half}"
        );
    }

    #[test]
    fn the_formats_the_doc_names_are_read() {
        let folder = tempfile::tempdir().expect("a folder");
        for name in ["a.png", "a.jpg", "a.gif"] {
            let path = folder.path().join(name);
            image::RgbImage::new(3, 2).save(&path).expect("saved");
            assert_eq!(sizes(&path), ([3, 2], [3, 2]), "{name}");
        }
        let wide = folder.path().join("wide.png");
        image::RgbImage::new(4800, 2).save(&wide).expect("saved");
        assert_eq!(sizes(&wide), ([4800, 2], [2400, 1]));
    }
}
