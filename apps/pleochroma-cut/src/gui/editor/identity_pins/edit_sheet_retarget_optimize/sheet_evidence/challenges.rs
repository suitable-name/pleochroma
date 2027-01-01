//! Changes made to the bytes of a page, which the comparison part by part has to refuse and
//! name.

use std::{fmt::Write as _, io::Cursor};

use image::{ImageFormat, Rgba, RgbaImage};

use super::super::proposals::pin_verdict;
use super::{FONT_URI, PICTURE_URI, SheetParts, sheet_parts, sheet_verdict, table_tags};

/// The length of the closing chunk of a PNG.
const PNG_END: usize = 12;

/// One fixture's page as the sheet writer lays it out, with the bytes of its parts.
#[derive(Clone)]
struct Page {
    fonts: [Vec<u8>; 2],
    drawings: [String; 4],
    pictures: [Vec<u8>; 4],
}

/// A font with one table: header, directory and four bytes of glyph data.
fn font(weight: u8) -> Vec<u8> {
    let mut bytes = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    bytes.extend_from_slice(b"glyf");
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&28_u32.to_be_bytes());
    bytes.extend_from_slice(&4_u32.to_be_bytes());
    bytes.extend_from_slice(&[weight, 2, 3, 4]);
    bytes
}

fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("a PNG in memory");
    bytes.into_inner()
}

fn decoded(png: &[u8]) -> RgbaImage {
    image::load_from_memory_with_format(png, ImageFormat::Png)
        .expect("a PNG")
        .to_rgba8()
}

fn picture(seed: u8) -> Vec<u8> {
    png(&RgbaImage::from_fn(4, 3, |x, y| {
        Rgba([seed, x.to_le_bytes()[0], y.to_le_bytes()[0], 255])
    }))
}

/// The first pixel, row by row, at which two pictures of one size differ.
fn first_differing_pixel(one: &[u8], other: &[u8]) -> Option<(u32, u32)> {
    let (one, other) = (decoded(one), decoded(other));
    assert_eq!(one.dimensions(), other.dimensions(), "picture sizes");
    one.enumerate_pixels()
        .zip(other.pixels())
        .find(|((_, _, left), right)| left != right)
        .map(|((x, y, _), _)| (x, y))
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// `png` with a text chunk before its end: other bytes, the same picture.
fn with_text_chunk(png: &[u8]) -> Vec<u8> {
    let (body, end) = png.split_at(png.len() - PNG_END);
    let chunk = b"tEXtComment\0metadata only";
    let length = u32::try_from(chunk.len() - 4).expect("a short chunk");
    let mut bytes = body.to_vec();
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(chunk);
    bytes.extend_from_slice(&crc32(chunk).to_be_bytes());
    bytes.extend_from_slice(end);
    bytes
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut block = [0_u8; 3];
        block[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, block[0], block[1], block[2]]);
        for at in 0..4 {
            if at <= chunk.len() {
                let index = usize::try_from((bits >> (18 - 6 * at)) & 63).expect("six bits");
                text.push(char::from(ALPHABET[index]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

impl Page {
    fn new(fixture: u8) -> Self {
        Self {
            fonts: [font(fixture), font(fixture + 100)],
            drawings: std::array::from_fn(|at| {
                format!("<svg id=\"{fixture}\"><path d=\"M {at}.5 2 L 3 4\"/></svg>")
            }),
            pictures: [0, 1, 2, 3].map(|at| picture(10 * fixture + at)),
        }
    }

    fn parts(&self) -> SheetParts {
        let mut html = String::from("<html>");
        for font in &self.fonts {
            write!(html, "url({FONT_URI}{})", base64_encode(font)).expect("into a string");
        }
        for drawing in &self.drawings {
            html.push_str(drawing);
        }
        for picture in &self.pictures {
            write!(html, "<img src=\"{PICTURE_URI}{}\"/>", base64_encode(picture))
                .expect("into a string");
        }
        sheet_parts(&html, &picture(200)).expect("a complete page")
    }
}

fn fixtures() -> [Page; 3] {
    [Page::new(0), Page::new(1), Page::new(2)]
}

/// The starts of the verdict's lines after `change` to the second fixture.
fn refused(change: impl FnOnce(&mut Page)) -> Vec<String> {
    let recorded = fixtures();
    let mut got = recorded.clone();
    change(&mut got[1]);
    let message = sheet_verdict(
        &got.map(|page| page.parts()),
        &recorded.map(|page| page.parts()),
        true,
    )
    .expect_err("the change is refused");
    message
        .lines()
        .map(|line| line.split(':').next().unwrap_or_default().to_owned())
        .collect()
}

/// One glyph byte, one coordinate and one pixel, each leaving the font's tables, the element
/// count and the picture size as they were. Fails when a part is left out of the hashes.
#[test]
fn one_glyph_byte_coordinate_or_pixel_is_refused_by_fixture_and_part() {
    let recorded = fixtures().map(|page| page.parts());
    assert_eq!(sheet_verdict(&recorded, &recorded, true), Ok(()));

    let lines = refused(|page| {
        let tags: Vec<Vec<u8>> = table_tags(&page.fonts[0])
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect();
        *page.fonts[0].last_mut().expect("glyph data") ^= 1;
        assert_eq!(table_tags(&page.fonts[0]), tags);
    });
    assert_eq!(lines, ["fixture 1, font 0"]);

    let lines = refused(|page| {
        page.drawings[2] = page.drawings[2].replacen("L 3 4", "L 3 5", 1);
    });
    assert_eq!(lines, ["fixture 1, drawing 2"]);

    let lines = refused(|page| {
        let mut image = decoded(&page.pictures[3]);
        image.put_pixel(2, 1, Rgba([0, 0, 0, 255]));
        let changed = png(&image);
        assert_eq!(
            first_differing_pixel(&page.pictures[3], &changed),
            Some((2, 1))
        );
        page.pictures[3] = changed;
    });
    assert_eq!(lines, ["fixture 1, picture 3"]);
}

/// Added metadata moves the bytes and no pixel.
#[test]
fn a_metadata_chunk_is_refused_as_bytes_and_moves_no_pixel() {
    let lines = refused(|page| {
        let tagged = with_text_chunk(&page.pictures[0]);
        assert_ne!(tagged, page.pictures[0]);
        assert_eq!(first_differing_pixel(&page.pictures[0], &tagged), None);
        page.pictures[0] = tagged;
    });
    assert_eq!(lines, ["fixture 1, picture 0"]);
}

/// Fails when pictures or drawings are compared as a set instead of by their place.
#[test]
fn two_outputs_swapped_inside_a_fixture_are_both_named() {
    let lines = refused(|page| page.pictures.swap(0, 1));
    assert_eq!(lines, ["fixture 1, picture 0", "fixture 1, picture 1"]);
    let lines = refused(|page| page.drawings.swap(1, 3));
    assert_eq!(lines, ["fixture 1, drawing 1", "fixture 1, drawing 3"]);
}

/// A passing retarget comparison says nothing about an absent sheet, nor the reverse.
#[test]
fn neither_the_retarget_pin_nor_the_sheet_parts_stand_in_for_the_other() {
    let recorded = fixtures().map(|page| page.parts());
    assert_eq!(pin_verdict(&[1], Some(&[1])), Ok(()));
    assert!(sheet_verdict(&[], &recorded, true).is_err());
    assert_eq!(sheet_verdict(&recorded, &recorded, true), Ok(()));
    assert!(pin_verdict(&[], Some(&[1])).is_err());
}
