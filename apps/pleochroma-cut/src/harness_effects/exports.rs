//! What is wrong with a file the Export menus wrote.
//!
//! The PNG and the `.gcs` are read back with the readers of the app. A PDF and a cutting sheet
//! page have no reader here, so their end and the parts every sheet has are looked at. Plain
//! rules with no window, for tests and for the harness only.

use image::ImageFormat;
use pleochroma_formats::gcs::parse_gcs_bytes;

/// How far from the end of a PDF its end marker stands at the latest.
const PDF_TAIL: usize = 1024;
/// How many shaded renderings a cutting sheet page holds.
const SHEET_PICTURES: usize = 4;
/// The start of a PNG inside a page.
const SHEET_PICTURE: &str = "data:image/png;base64,iVBORw0KGgo";

/// What is wrong with the exported file of `extension` that holds `bytes`.
///
/// `None` when the file reads back as the kind it claims to be, else a sentence that names the
/// fault. A kind without a check is a problem too.
#[must_use]
pub fn export_problem(extension: &str, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some("the file is empty".to_owned());
    }
    let check: fn(&[u8]) -> Option<String> = match extension {
        "pdf" => pdf_problem,
        "png" => png_problem,
        "html" => html_problem,
        "gcs" => gcs_problem,
        _ => return Some(format!("there is no check for .{extension} files")),
    };
    check(bytes)
}

/// Where `needle` stands in `bytes`.
fn places<'a>(bytes: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    bytes
        .windows(needle.len())
        .enumerate()
        .filter(move |(_, window)| *window == needle)
        .map(|(at, _)| at)
}

/// The number after the first `/Count `; 0 when it is missing or unreadable.
fn listed_pages(bytes: &[u8]) -> usize {
    const COUNT: &[u8] = b"/Count ";
    let Some(at) = places(bytes, COUNT).next() else {
        return 0;
    };
    let digits: String = bytes[at + COUNT.len()..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .map(|&byte| char::from(byte))
        .collect();
    digits.parse().unwrap_or(0)
}

/// How many page objects the file holds (`/Type /Pages` is the tree, not a page).
fn held_pages(bytes: &[u8]) -> usize {
    const PAGE: &[u8] = b"/Type /Page";
    places(bytes, PAGE)
        .filter(|at| {
            bytes
                .get(at + PAGE.len())
                .is_none_or(|next| !next.is_ascii_alphabetic())
        })
        .count()
}

fn pdf_problem(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"%PDF-") {
        return Some("the pdf file does not start as one".to_owned());
    }
    let tail = &bytes[bytes.len().saturating_sub(PDF_TAIL)..];
    if places(tail, b"%%EOF").next().is_none() {
        return Some("the pdf file is cut off".to_owned());
    }
    let (listed, held) = (listed_pages(bytes), held_pages(bytes));
    (listed == 0 || listed != held)
        .then(|| format!("the pdf file lists {listed} page(s) and holds {held}"))
}

fn png_problem(bytes: &[u8]) -> Option<String> {
    image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .err()
        .map(|error| format!("the png file does not decode: {error}"))
}

fn html_problem(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|text| text.starts_with("<!DOCTYPE html>"));
    let Some(text) = text else {
        return Some("the html file does not start as one".to_owned());
    };
    if !text.trim_end().ends_with("</html>") {
        return Some("the html file is cut off".to_owned());
    }
    if !text.contains("<table class=\"rows\">") {
        return Some("the html sheet has no cutting instructions".to_owned());
    }
    let pictures = text.matches(SHEET_PICTURE).count();
    (pictures != SHEET_PICTURES)
        .then(|| format!("the html sheet holds {pictures} of {SHEET_PICTURES} pictures"))
}

fn gcs_problem(bytes: &[u8]) -> Option<String> {
    parse_gcs_bytes(bytes).map_or_else(
        |error| Some(format!("the gcs file cannot be read back: {error}")),
        |design| (design.facet_plane_count() == 0).then(|| "the gcs file holds no facet".to_owned()),
    )
}

#[cfg(test)]
mod tests;
