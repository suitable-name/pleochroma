//! Checks of the font files themselves: that they are the files the crate says they are, that
//! no byte of them changed, and that they hold the letters the apps need.
//!
//! The small table reader in this file exists only for these checks.

use super::{FAMILY, FONT_VERSION, LICENSE_TEXT, Weight};

/// The sum of every whole OpenType file when it is added up as big-endian 32-bit words.
const WHOLE_FILE_SUM: u32 = 0xB1B0_AFBA;

/// The big-endian `u16` at byte `at`.
fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    <[u8; 2]>::try_from(bytes).ok().map(u16::from_be_bytes)
}

/// The big-endian `u32` at byte `at`.
fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    <[u8; 4]>::try_from(bytes).ok().map(u32::from_be_bytes)
}

/// The bytes of the table `tag`, found through the table directory at the start of the file.
fn table(font: &[u8], tag: [u8; 4]) -> Option<&[u8]> {
    let count = usize::from(u16_at(font, 4)?);
    (0..count).find_map(|index| {
        let record = 12 + 16 * index;
        if font.get(record..record + 4)? != tag.as_slice() {
            return None;
        }
        let offset = usize::try_from(u32_at(font, record + 8)?).ok()?;
        let length = usize::try_from(u32_at(font, record + 12)?).ok()?;
        font.get(offset..offset.checked_add(length)?)
    })
}

/// The whole file added up as big-endian 32-bit words (the last word padded with zeros).
fn whole_file_sum(font: &[u8]) -> u32 {
    font.chunks(4).fold(0, |sum: u32, chunk| {
        let mut word = [0_u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The Windows English (United States) string `name_id` of the name table.
fn english_name(font: &[u8], name_id: u16) -> Option<String> {
    let names = table(font, *b"name")?;
    let count = usize::from(u16_at(names, 2)?);
    let strings = usize::from(u16_at(names, 4)?);
    (0..count).find_map(|index| {
        let record = 6 + 12 * index;
        let wanted = u16_at(names, record)? == 3
            && u16_at(names, record + 4)? == 0x0409
            && u16_at(names, record + 6)? == name_id;
        if !wanted {
            return None;
        }
        let length = usize::from(u16_at(names, record + 8)?);
        let first = strings + usize::from(u16_at(names, record + 10)?);
        let units: Vec<u16> = names
            .get(first..first + length)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        String::from_utf16(&units).ok()
    })
}

/// The Windows Unicode subtable (basic plane, format 4) of the character map.
fn unicode_subtable(character_map: &[u8]) -> Option<&[u8]> {
    let count = usize::from(u16_at(character_map, 2)?);
    (0..count).find_map(|index| {
        let record = 4 + 8 * index;
        let platform = u16_at(character_map, record)?;
        let encoding = u16_at(character_map, record + 2)?;
        let offset = usize::try_from(u32_at(character_map, record + 4)?).ok()?;
        let subtable = character_map.get(offset..)?;
        (platform == 3 && encoding == 1 && u16_at(subtable, 0)? == 4).then_some(subtable)
    })
}

/// The glyph a format 4 subtable maps `code` to; `0` is the missing-glyph box.
fn glyph_of(subtable: &[u8], code: u16) -> Option<u16> {
    let segments = usize::from(u16_at(subtable, 6)?) / 2;
    let end_codes = 14;
    let first_codes = end_codes + 2 * segments + 2;
    let id_deltas = first_codes + 2 * segments;
    let range_offsets = id_deltas + 2 * segments;
    let segment = (0..segments)
        .find(|&index| u16_at(subtable, end_codes + 2 * index).is_some_and(|end| end >= code))?;
    let first = u16_at(subtable, first_codes + 2 * segment)?;
    if first > code {
        return Some(0);
    }
    let delta = u16_at(subtable, id_deltas + 2 * segment)?;
    let range_offset = usize::from(u16_at(subtable, range_offsets + 2 * segment)?);
    if range_offset == 0 {
        return Some(code.wrapping_add(delta));
    }
    let slot = range_offsets + 2 * segment + range_offset + 2 * usize::from(code - first);
    let glyph = u16_at(subtable, slot)?;
    Some(if glyph == 0 {
        0
    } else {
        glyph.wrapping_add(delta)
    })
}

/// Whether the font maps `letter` to a glyph of its own.
fn has_glyph(font: &[u8], letter: char) -> bool {
    let Ok(code) = u16::try_from(u32::from(letter)) else {
        return false;
    };
    table(font, *b"cmap")
        .and_then(unicode_subtable)
        .and_then(|subtable| glyph_of(subtable, code))
        .is_some_and(|glyph| glyph != 0)
}

#[test]
fn each_weight_is_a_whole_truetype_font() {
    let needed: [&[u8; 4]; 11] = [
        b"cmap", b"glyf", b"loca", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"post", b"OS/2",
        b"GPOS",
    ];
    for weight in Weight::ALL {
        let font = weight.font_data();
        assert_eq!(
            u32_at(font, 0),
            Some(0x0001_0000),
            "{weight:?}: the file must hold TrueType outlines"
        );
        for tag in needed {
            assert!(
                table(font, *tag).is_some(),
                "{weight:?}: table {} is missing",
                String::from_utf8_lossy(tag)
            );
        }
        assert_eq!(
            whole_file_sum(font),
            WHOLE_FILE_SUM,
            "{weight:?}: a byte of the font file changed"
        );
    }
}

#[test]
fn the_files_are_the_family_weight_and_version_the_crate_names() {
    for weight in Weight::ALL {
        let font = weight.font_data();
        assert_eq!(english_name(font, 1).as_deref(), Some(FAMILY), "{weight:?}");
        assert_eq!(
            english_name(font, 6).as_deref(),
            Some(weight.postscript_name()),
            "{weight:?}"
        );
        let version = english_name(font, 5).unwrap_or_default();
        assert!(
            version.contains(FONT_VERSION),
            "{weight:?}: the file states `{version}`"
        );
        let stated_class = table(font, *b"OS/2").and_then(|os2| u16_at(os2, 4));
        assert_eq!(stated_class, Some(weight.class()), "{weight:?}");
    }
}

#[test]
fn the_weights_are_different_files() {
    assert!(Weight::Regular.font_data() != Weight::Bold.font_data());
}

/// Embedding permissions (`fsType`) of 0 mean the font may be embedded in a document without
/// restriction; the cutting sheet depends on that.
#[test]
fn the_fonts_may_be_embedded_in_a_document() {
    for weight in Weight::ALL {
        let permissions = table(weight.font_data(), *b"OS/2").and_then(|os2| u16_at(os2, 8));
        assert_eq!(permissions, Some(0), "{weight:?}");
    }
}

#[test]
fn latin_cyrillic_and_greek_letters_have_glyphs() {
    let letters = "AZaz09 ÄÖÜäöüßéèñçøåłžşğő ПриветЖщюяЁґєї αβγδΩ °µ×±№€";
    for weight in Weight::ALL {
        let font = weight.font_data();
        let missing: String = letters
            .chars()
            .filter(|&letter| !has_glyph(font, letter))
            .collect();
        assert!(missing.is_empty(), "{weight:?} has no glyph for: {missing}");
    }
}

/// The scope of the family, and a check that `has_glyph` can say no.
#[test]
fn scripts_outside_the_family_have_no_glyph() {
    for weight in Weight::ALL {
        let font = weight.font_data();
        // An Arabic, a Hebrew, a Chinese and a Japanese letter, written as code points so the
        // line reads left to right in every editor.
        for letter in ['\u{0628}', '\u{05D0}', '\u{4E2D}', '\u{3042}'] {
            assert!(
                !has_glyph(font, letter),
                "{weight:?}: U+{:04X}",
                u32::from(letter)
            );
        }
    }
}

#[test]
fn the_license_text_is_the_open_font_license_of_the_noto_project() {
    assert!(LICENSE_TEXT.contains("SIL OPEN FONT LICENSE Version 1.1"));
    assert!(LICENSE_TEXT.contains("The Noto Project Authors"));
}
