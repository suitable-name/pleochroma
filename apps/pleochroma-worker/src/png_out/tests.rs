use super::{PngTarget, tonemap_to_rgba, write_png};
use crate::test_support::TempDir;
use glam::Vec3;
use image::ImageFormat;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn grey_8x8() -> Vec<u8> {
    tonemap_to_rgba(8, 8, 1, &vec![Vec3::new(0.5, 0.5, 0.5); 64])
}

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("readable folder")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn tonemap_produces_the_right_number_of_bytes() {
    let sums = vec![Vec3::new(1.0, 2.0, 3.0); 16];
    let rgba = tonemap_to_rgba(4, 4, 8, &sums);
    assert_eq!(rgba.len(), 4 * 4 * 4);
}

#[test]
fn tonemap_alpha_channel_is_always_opaque() {
    let sums = vec![Vec3::ZERO; 4];
    let rgba = tonemap_to_rgba(2, 2, 1, &sums);
    for px in rgba.as_chunks::<4>().0 {
        assert_eq!(px[3], 255);
    }
}

#[test]
fn write_png_round_trips_a_tiny_image() {
    let dir = TempDir::new("png-round-trip");
    let path = dir.join("tiny.png");

    // Every pixel differs from its neighbours and the channels differ from each other, so a
    // flipped row, a swapped channel or an all-black picture cannot decode to the same bytes.
    let mut rgba = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8_u8 {
        for x in 0..8_u8 {
            rgba.extend_from_slice(&[x * 30 + 1, y * 30 + 2, x * 7 + y * 11 + 3, 255]);
        }
    }

    write_png(8, 8, &rgba, &path).unwrap();
    let img = image::open(&path).expect("written file must be a valid, readable PNG");
    assert_eq!(img.width(), 8);
    assert_eq!(img.height(), 8);
    assert_eq!(
        img.to_rgba8().into_raw(),
        rgba,
        "the decoded bytes are the bytes that were written"
    );
}

/// The file is always a PNG; the extension of the name (or its absence) does not pick
/// the format.
#[test]
fn the_output_is_a_png_whatever_the_extension_is() {
    let dir = TempDir::new("png-any-extension");
    for name in ["result", "picture.jpg", "picture.PNG", "picture.bmp"] {
        let path = dir.join(name);
        write_png(8, 8, &grey_8x8(), &path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(PNG_SIGNATURE), "{name} is not a PNG");
        let decoded = image::load_from_memory_with_format(&bytes, ImageFormat::Png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (8, 8), "{name}");
    }
}

/// The folder and the file to write are made when the target is opened, before any
/// picture exists, and the final path is not touched until the picture is complete.
#[test]
fn the_target_is_opened_and_the_folder_created_before_the_picture_exists() {
    let dir = TempDir::new("png-open-first");
    let out = dir.join("a").join("b").join("render.png");

    let target = PngTarget::open(&out).unwrap();
    assert!(
        out.parent().unwrap().is_dir(),
        "the folder is created at open"
    );
    assert!(
        target.partial_path().is_file(),
        "the temporary file is open"
    );
    assert_eq!(target.partial_path().parent(), out.parent());
    assert!(
        !out.exists(),
        "the final path appears only with the complete picture"
    );

    target.write(8, 8, &grey_8x8()).unwrap();
    assert!(out.is_file());
    assert_eq!(
        entries(out.parent().unwrap()),
        ["render.png"],
        "no temporary file is left after a complete write"
    );
}

/// A run that ends without a picture (a failure or a cancel) leaves no file behind.
#[test]
fn a_target_dropped_without_a_picture_leaves_nothing_behind() {
    let dir = TempDir::new("png-dropped");
    let out = dir.join("render.png");

    let target = PngTarget::open(&out).unwrap();
    let partial = target.partial_path().to_path_buf();
    drop(target);

    assert!(!partial.exists());
    assert!(!out.exists());
    assert_eq!(entries(dir.path()), Vec::<String>::new());
}

/// A run that stops before the picture is complete (a cancel, a quit) leaves the
/// picture that was there intact and no temporary file. Fails if the target were written in
/// place.
#[test]
fn a_target_dropped_without_a_picture_keeps_the_picture_that_was_there() {
    let dir = TempDir::new("png-dropped-keeps");
    let out = dir.join("render.png");
    std::fs::write(&out, b"previous picture").unwrap();

    let target = PngTarget::open(&out).unwrap();
    assert_eq!(
        std::fs::read(&out).unwrap(),
        b"previous picture",
        "opening the target must not touch the picture"
    );
    drop(target);

    assert_eq!(std::fs::read(&out).unwrap(), b"previous picture");
    assert_eq!(
        entries(dir.path()),
        ["render.png"],
        "no temporary file is left"
    );
}

/// A write that fails never truncates or replaces a picture that was already there.
#[test]
fn a_failed_write_keeps_the_picture_that_was_there() {
    let dir = TempDir::new("png-failed-write");
    let out = dir.join("render.png");
    std::fs::write(&out, b"previous picture").unwrap();

    let target = PngTarget::open(&out).unwrap();
    let err = target.write(8, 8, &[0_u8; 10]).unwrap_err();
    assert!(err.contains("pixel buffer size"), "{err}");

    assert_eq!(std::fs::read(&out).unwrap(), b"previous picture");
    assert_eq!(entries(dir.path()), ["render.png"]);
}

/// An encoding that fails after the file was opened (here a picture of no pixels) leaves
/// the earlier picture as it was. Fails when the picture is encoded straight into the output.
#[test]
fn an_encoding_that_fails_leaves_the_earlier_picture_untouched() {
    let dir = TempDir::new("png-encode-fails");
    let out = dir.join("render.png");
    std::fs::write(&out, b"previous picture").unwrap();

    let target = PngTarget::open(&out).unwrap();
    let err = target.write(0, 0, &[]).unwrap_err();
    assert!(err.contains("failed to write PNG"), "{err}");

    assert_eq!(std::fs::read(&out).unwrap(), b"previous picture");
    assert_eq!(entries(dir.path()), ["render.png"]);
}

/// A finished write replaces the picture that was there.
#[test]
fn a_finished_write_replaces_an_existing_picture() {
    let dir = TempDir::new("png-replace");
    let out = dir.join("render.png");
    std::fs::write(&out, b"previous picture").unwrap();

    write_png(8, 8, &grey_8x8(), &out).unwrap();

    assert!(std::fs::read(&out).unwrap().starts_with(PNG_SIGNATURE));
}

/// An output that cannot be written is refused at open, with the reason.
#[test]
fn an_output_that_cannot_be_written_is_refused_when_the_target_is_opened() {
    let dir = TempDir::new("png-unwritable");
    // A file where the parent folder should be.
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"a file").unwrap();
    let err = PngTarget::open(&blocker.join("render.png")).unwrap_err();
    assert!(err.contains("could not create output directory"), "{err}");

    // The output path is itself a folder.
    let folder = dir.create_dir("taken");
    let err = PngTarget::open(&folder).unwrap_err();
    assert!(err.contains("is a folder"), "{err}");
}
