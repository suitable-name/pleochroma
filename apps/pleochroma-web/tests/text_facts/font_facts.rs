//! The face the page carries for text in columns.

const MONO: &[u8] = include_bytes!("../../ui/fonts/DejaVuSansMono.ttf");
const FONTS: &str = include_str!("../../ui/components/fonts.slint");

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes([pair[0], pair[1]]))
}

fn be32(bytes: &[u8], at: usize) -> Option<usize> {
    let quad: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(quad)).ok()
}

/// The table `tag` of the font, read from its table directory.
fn table(font: &[u8], tag: [u8; 4]) -> Option<&[u8]> {
    let tables = usize::from(be16(font, 4)?);
    (0..tables).find_map(|number| {
        let record = 12 + number * 16;
        if font.get(record..record + 4)? != tag {
            return None;
        }
        let offset = be32(font, record + 8)?;
        let length = be32(font, record + 12)?;
        font.get(offset..offset + length)
    })
}

/// The family name of the `name` table's Windows record.
fn family_name(names: &[u8]) -> Option<String> {
    let count = usize::from(be16(names, 2)?);
    let storage = usize::from(be16(names, 4)?);
    (0..count).find_map(|number| {
        let record = 6 + number * 12;
        // Platform 3 (Windows), name number 1 (family).
        if be16(names, record)? != 3 || be16(names, record + 6)? != 1 {
            return None;
        }
        let length = usize::from(be16(names, record + 8)?);
        let start = storage + usize::from(be16(names, record + 10)?);
        let units: Vec<u16> = names
            .get(start..start + length)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_be_bytes(pair))
            .collect();
        String::from_utf16(&units).ok()
    })
}

/// Fails when the file is not a fixed-width face, or has another family name than the one the
/// app asks for.
#[test]
fn the_font_for_columns_is_fixed_width_and_has_the_name_the_app_asks_for() {
    assert!(table(MONO, *b"none").is_none());
    let os2 = table(MONO, *b"OS/2").expect("an OS/2 table");
    // The fourth Panose number, the proportion; the numbers begin at byte 32.
    assert_eq!(os2.get(35), Some(&9), "monospaced");
    let names = table(MONO, *b"name").expect("a name table");
    let asked = FONTS
        .split_once("mono: \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(name, _)| name)
        .expect("the name of the face");
    assert_eq!(asked, "DejaVu Sans Mono");
    assert_eq!(family_name(names).as_deref(), Some(asked));
}
