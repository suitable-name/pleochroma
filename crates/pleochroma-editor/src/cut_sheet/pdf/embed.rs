//! The font objects of the sheet's PDF: for each weight a `Type0` font with the `Identity-H`
//! encoding over a `CIDFontType2` descendant, the subset as `FontFile2`, the widths from the
//! shaped advances, a `ToUnicode` map so the text can still be searched and copied, and the
//! font descriptor with its stem width and the flag that says whether the subset leaves the
//! standard Latin set.
//!
//! With the Identity-H encoding a character code is two bytes and is the glyph id in the subset
//! (`CIDToGIDMap` is `Identity`), which is what the content streams of [`super`] write.

use crate::cut_sheet::pdf_font::{Embedded, Font};
use pdf_writer::{
    Finish, Name, Pdf, Rect, Ref, Str,
    types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap},
};
use pleochroma_text::{Subset, Weight};
use std::collections::BTreeMap;

/// The object number of the first font object; the catalog and the page tree come before.
pub(super) const FIRST_FONT_REF: i32 = 3;
/// How many objects one font takes: Type0 font, CID font, descriptor, font file, `ToUnicode`
/// (in this order from the font's first object).
pub(super) const REFS_PER_FONT: i32 = 5;
/// How many objects the two fonts take together.
pub(super) const FONT_REFS: i32 = REFS_PER_FONT * 2;
/// The object number the first page takes, after the fonts.
pub(super) const FIRST_PAGE_REF: i32 = FIRST_FONT_REF + FONT_REFS;

/// The Type0 font dictionary of `font`: what a page's resources name.
pub(super) fn font_ref(font: Font) -> Ref {
    Ref::new(first_ref(font))
}

/// The object number of the first object of `font`.
fn first_ref(font: Font) -> i32 {
    let index = i32::try_from(font.index()).unwrap_or(0);
    FIRST_FONT_REF + REFS_PER_FONT * index
}

/// The name of `subset` in the file: the six capital letters the PDF standard asks of a subset,
/// a plus sign and the PostScript name of the font.
///
/// The letters come from the weight and the glyphs of the subset (FNV-1a), so the same sheet
/// always gives the same name and two subsets of the sheet differ.
fn subset_name(subset: &Subset) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |value: u16| {
        for byte in value.to_be_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(subset.weight.class());
    for &(old, new) in &subset.glyphs {
        mix(old);
        mix(new);
    }
    let mut tag = String::with_capacity(6);
    for _ in 0..6 {
        let letter = u8::try_from(hash % 26).unwrap_or(0);
        tag.push(char::from(b'A' + letter));
        hash /= 26;
    }
    format!("{tag}+{}", subset.weight.postscript_name())
}

/// `value` font units as thousandths of an em.
fn thousandths(value: i16, units_per_em: u16) -> f32 {
    f32::from(value) * 1000.0 / f32::from(units_per_em.max(1))
}

/// The `StemV` of a font descriptor, which PDF requires for a TrueType font: the dominant
/// vertical stem width in thousandths of an em. The font file does not state it, so it is
/// estimated from the weight class as `50 + (class / 65)^2`: 88 for Regular (class 400) and
/// 166 for Bold (class 700). Readers use it only to substitute a missing font.
const fn stem_v(weight: Weight) -> u16 {
    match weight {
        Weight::Regular => 88,
        Weight::Bold => 166,
    }
}

/// The characters a `WinAnsiEncoding` font covers beyond printable ASCII and Latin-1: the euro
/// sign, the curly quotes and dashes, the florin, the per-mille, the trademark sign and the
/// other symbols that encoding adds.
const WIN_ANSI_EXTRAS: [char; 27] = [
    '\u{20AC}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{017D}', '\u{2018}', '\u{2019}', '\u{201C}',
    '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
    '\u{0153}', '\u{017E}', '\u{0178}',
];

/// Whether `c` is in the standard Latin set: printable ASCII, Latin-1 (U+00A0 to U+00FF) or
/// one of the [`WIN_ANSI_EXTRAS`].
fn is_standard_latin(c: char) -> bool {
    (' '..='~').contains(&c)
        || ('\u{00A0}'..='\u{00FF}').contains(&c)
        || WIN_ANSI_EXTRAS.contains(&c)
}

/// The flag of a font descriptor: [`FontFlags::SYMBOLIC`] when the text shown in the subset
/// holds a character outside the standard Latin set (a Cyrillic or Greek letter, say), else
/// [`FontFlags::NON_SYMBOLIC`].
fn font_flags(texts: &BTreeMap<u16, String>) -> FontFlags {
    let all_latin = texts
        .values()
        .all(|text| text.chars().all(is_standard_latin));
    if all_latin {
        FontFlags::NON_SYMBOLIC
    } else {
        FontFlags::SYMBOLIC
    }
}

/// Writes the objects of both fonts into `pdf`.
pub(super) fn write_fonts(pdf: &mut Pdf, embedded: &Embedded) {
    for font in Font::ALL {
        write_font(
            pdf,
            font,
            &embedded.subsets[font.index()],
            embedded,
            first_ref(font),
        );
    }
}

/// The five objects of one font, numbered from `first`.
fn write_font(pdf: &mut Pdf, font: Font, subset: &Subset, embedded: &Embedded, first: i32) {
    let (type0, cid, descriptor, file, to_unicode) = (
        Ref::new(first),
        Ref::new(first + 1),
        Ref::new(first + 2),
        Ref::new(first + 3),
        Ref::new(first + 4),
    );
    let name = subset_name(subset);
    pdf.type0_font(type0)
        .base_font(Name(name.as_bytes()))
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(to_unicode);

    let mut cid_font = pdf.cid_font(cid);
    cid_font
        .subtype(CidFontType::Type2)
        .base_font(Name(name.as_bytes()))
        .system_info(SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        })
        .font_descriptor(descriptor)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    write_widths(&mut cid_font, subset);
    cid_font.finish();

    let units = subset.units_per_em;
    let [x_min, y_min, x_max, y_max] = subset.bbox.map(|value| thousandths(value, units));
    pdf.font_descriptor(descriptor)
        .name(Name(name.as_bytes()))
        .flags(font_flags(&embedded.texts[font.index()]))
        .bbox(Rect::new(x_min, y_min, x_max, y_max))
        .italic_angle(0.0)
        .ascent(thousandths(subset.ascent, units))
        .descent(thousandths(subset.descent, units))
        .cap_height(thousandths(subset.cap_height, units))
        .stem_v(f32::from(stem_v(font.weight())))
        .font_file2(file);

    let length = i32::try_from(subset.data.len()).unwrap_or(i32::MAX);
    pdf.stream(file, &subset.data)
        .pair(Name(b"Length1"), length)
        .finish();

    let cmap = to_unicode_map(&embedded.texts[font.index()]);
    pdf.cmap(to_unicode, &cmap).finish();
}

/// The `W` array: the advance of every glyph of the subset in thousandths of an em, as the
/// shaper's advances give it, in runs of consecutive glyph ids.
fn write_widths(cid_font: &mut pdf_writer::writers::CidFont<'_>, subset: &Subset) {
    let units = subset.units_per_em.max(1);
    let mut widths = cid_font.widths();
    let mut start = 0;
    while start < subset.glyphs.len() {
        let first = subset.glyphs[start].1;
        let mut end = start + 1;
        while end < subset.glyphs.len()
            && usize::from(subset.glyphs[end].1) == usize::from(first) + (end - start)
        {
            end += 1;
        }
        widths.consecutive(
            first,
            subset.advances[start..end]
                .iter()
                .map(|&advance| f32::from(advance) * 1000.0 / f32::from(units)),
        );
        start = end;
    }
    widths.finish();
}

/// The `ToUnicode` map: each glyph id of the subset and the text it stands for. A glyph
/// without text has no entry; a run that shows it states its text as `ActualText` instead.
fn to_unicode_map(texts: &BTreeMap<u16, String>) -> Vec<u8> {
    let mut cmap = UnicodeCmap::new(
        Name(b"Adobe-Identity-UCS"),
        SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"UCS"),
            supplement: 0,
        },
    );
    for (&glyph, text) in texts {
        let mut letters = text.chars();
        match (letters.next(), letters.next()) {
            (None, _) => {}
            (Some(letter), None) => cmap.pair(glyph, letter),
            _ => cmap.pair_with_multiple(glyph, text.chars()),
        }
    }
    cmap.finish().to_vec()
}
