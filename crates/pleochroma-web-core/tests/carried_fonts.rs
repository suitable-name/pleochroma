//! The font files the browser app carries are the unchanged ones of their release, and its
//! README says so truly.

mod common;

use pleochroma_web_core::storage_keys::sha256_hex;
use std::{fs, path::Path};

/// Path, size and checksum of a table row of the README's Fonts section.
fn row(line: &str) -> Option<(String, usize, String)> {
    if !line.starts_with("| `ui/fonts/") {
        return None;
    }
    let cells: Vec<String> = line
        .split('|')
        .map(|cell| cell.replace('`', "").trim().to_owned())
        .collect();
    let size = cells.get(3)?.replace(',', "").parse().ok()?;
    Some((cells.get(1)?.clone(), size, cells.get(4)?.clone()))
}

/// The section of `readme` from `## Fonts` to the next heading of that level.
fn fonts_section(readme: &str) -> &str {
    let (_, rest) = readme
        .split_once("## Fonts")
        .expect("the README has a Fonts section");
    rest.split_once("\n## ").map_or(rest, |(section, _)| section)
}

#[test]
fn the_font_files_are_the_ones_the_readme_records() {
    let Some(app) = common::web_app() else {
        return;
    };
    let readme = fs::read_to_string(app.join("README.md")).expect("the browser app's README");
    let section = fonts_section(&readme);
    let rows: Vec<(String, usize, String)> = section.lines().filter_map(row).collect();
    let expected = [
        (
            "ui/fonts/DejaVuSansMono.ttf",
            340_712,
            "b4a6c3e4faab8773f4ff761d56451646409f29abedd68f05d38c2df667d3c582",
        ),
        (
            "ui/fonts/DejaVu-LICENSE.txt",
            8_816,
            "7a083b136e64d064794c3419751e5c7dd10d2f64c108fe5ba161eae5e5958a93",
        ),
    ];
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for ((path, size, sum), (named, length, checksum)) in rows.iter().zip(expected) {
        assert_eq!((path.as_str(), *size, sum.as_str()), (named, length, checksum));
        let bytes = fs::read(app.join(Path::new(path))).expect("a font file");
        assert_eq!(bytes.len(), *size, "{path}");
        assert_eq!(sha256_hex(&bytes), *sum, "{path}");
    }
    let files = fs::read_dir(app.join("ui/fonts"))
        .expect("the fonts folder")
        .count();
    assert_eq!(files, expected.len(), "no third file");
    let licenses = common::sources(&app, "ui/fonts", "txt");
    assert!(
        licenses[0].1.contains("Bitstream"),
        "the license text carries its notices"
    );
    assert!(section.contains("version 2.37"), "{section}");
    assert!(section.contains("dejavu-fonts-ttf-2.37.tar.bz2"), "{section}");

    let attributes = fs::read_to_string(app.join("../../.gitattributes")).expect(".gitattributes");
    assert!(
        attributes
            .lines()
            .any(|line| line == "apps/pleochroma-web/ui/fonts/** -text")
    );

    assert_eq!(row("| `ui/fonts/x.ttf` | text | many | `00` |"), None);
    assert_eq!(row("text"), None);
}
