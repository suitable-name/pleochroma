//! The web face is drawn by a browser the way the shaper of this crate measured it.

use harfrust::{Buffer, Direction, Font, ShapeOptions, ShaperFont, shape};
use read_fonts::{
    FontRef as ReadFontRef, TableProvider, tables::kern::SubtableKind,
    types::GlyphId as ReadGlyphId,
};

use crate::{TextRenderer, Weight, numeric::round_i32};

/// One shaped glyph in font units: id, advance, horizontal and vertical offset.
type Placed = (u32, i32, i32, i32);

/// `text` shaped over the font file `bytes` the way [`crate::TextRenderer::shape`] shapes it.
fn shaped(bytes: &[u8], text: &str) -> Vec<Placed> {
    let font = Font::new(bytes.to_vec(), 0).expect("a font file");
    let mut buffer = Buffer::new();
    for (offset, letter) in text.char_indices() {
        buffer.push(
            u32::from(letter),
            u32::try_from(offset).expect("a short text"),
        );
    }
    buffer.guess_segment_properties();
    buffer.set_direction(Direction::LeftToRight);
    shape(&ShaperFont::new(&font), &mut buffer, ShapeOptions::new()).expect("shaped");
    buffer
        .glyph_infos()
        .iter()
        .zip(buffer.glyph_positions())
        .map(|(info, place)| {
            (
                info.glyph_id,
                place.x_advance,
                place.x_offset,
                place.y_offset,
            )
        })
        .collect()
}

/// The web face of `text` in `weight`: the subset of the glyphs the shaper uses for it and the
/// characters of the text mapped to their glyphs.
fn web_face_of(renderer: &mut TextRenderer, weight: Weight, text: &str) -> (Vec<u8>, f32) {
    let run = renderer.shape(text, weight, 1000.0);
    let ids: Vec<u16> = run.glyphs.iter().map(|glyph| glyph.id).collect();
    let characters: Vec<(char, u16)> = text
        .chars()
        .filter_map(|letter| Some((letter, renderer.face(weight).glyph_of(letter)?)))
        .collect();
    let subset = renderer.subset(weight, &ids).expect("the subset");
    assert_eq!(
        subset.units_per_em, 1000,
        "the size 1000 is one unit per font unit"
    );
    (
        subset
            .web_face(renderer, &characters)
            .expect("the web face"),
        run.advance,
    )
}

/// A kerned word and a letter with a combining mark are placed by the web face exactly as by
/// the full font and as the text crate's run measured them: the same glyphs, advances and mark
/// offsets. Fails with the web face of the dense subset without layout tables, where the
/// word is drawn unkerned and the glyph numbers are not the font's.
#[test]
fn a_browser_places_the_web_face_as_the_shaper_measured_it() {
    let mut renderer = TextRenderer::new().expect("the compiled-in fonts open");
    for weight in Weight::ALL {
        for text in [
            "AVATAR Toy",
            "Te",
            "e\u{301} o\u{308}",
            "x\u{301}",
            "Грань 1",
        ] {
            let (face, measured) = web_face_of(&mut renderer, weight, text);
            let through_face = shaped(&face, text);
            let through_font = shaped(weight.font_data(), text);
            assert!(
                through_font.iter().all(|placed| placed.0 != 0),
                "{weight:?} {text:?}"
            );
            assert_eq!(through_face, through_font, "{weight:?} {text:?}");
            let advance: i32 = through_face.iter().map(|&(_, advance, _, _)| advance).sum();
            assert!(
                (f32::from(i16::try_from(advance).unwrap_or(i16::MAX)) - measured).abs() < 0.01,
                "{weight:?} {text:?}: the face is {advance} wide, the run {measured}"
            );
        }
    }
}

/// The word of the test above is kerned at all: its run is narrower than its nominal advances,
/// so the equality of the face and the run is not the equality of two unkerned widths.
#[test]
fn the_test_word_is_kerned_and_the_web_face_carries_the_kerning() {
    let mut renderer = TextRenderer::new().expect("the compiled-in fonts open");
    let run = renderer.shape("AVATAR Toy", Weight::Regular, 1000.0);
    let nominal: f32 = run.glyphs.iter().map(|glyph| glyph.nominal_advance).sum();
    assert!(
        nominal - run.advance >= 20.0,
        "nominal {nominal}, kerned {}",
        run.advance
    );
    let (face, _) = web_face_of(&mut renderer, Weight::Regular, "AVATAR Toy");
    let through_face: i32 = shaped(&face, "AVATAR Toy")
        .iter()
        .map(|&(_, advance, _, _)| advance)
        .sum();
    assert!(
        (f32::from(i16::try_from(through_face).unwrap_or(i16::MAX)) - run.advance).abs() < 0.01,
        "{through_face} against {}",
        run.advance
    );
}

/// The web face of a kerned pair carries the kerning as a format-0 `kern` table whose value is
/// the advance of the pair the shaper measured minus the advances of the two letters alone.
/// Fails with a web face that carries no `kern` table.
#[test]
fn the_web_face_keeps_the_kerning_of_a_kerned_pair() {
    let mut renderer = TextRenderer::new().expect("the compiled-in fonts open");
    for weight in Weight::ALL {
        let size = renderer.face(weight).units_per_em;
        let pair = renderer.shape("AV", weight, size);
        let a = renderer.shape("A", weight, size);
        let v = renderer.shape("V", weight, size);
        let difference = round_i32(pair.advance - a.advance - v.advance);
        assert!(difference != 0, "{weight:?}: AV is kerned in Noto Sans");
        let expected = i32::from(i16::try_from(difference).expect("a kern value in range"));
        let glyph_a = renderer.face(weight).glyph_of('A').expect("A");
        let glyph_v = renderer.face(weight).glyph_of('V').expect("V");
        let subset = renderer
            .subset(weight, &[glyph_a, glyph_v])
            .expect("the subset");
        let face = subset
            .web_face(&mut renderer, &[('A', glyph_a), ('V', glyph_v)])
            .expect("the web face");
        let font = ReadFontRef::new(&face).expect("the web face parses as a font");
        let kern = font.kern().expect("the kern table");
        let subtables: Vec<_> = kern
            .subtables()
            .map(|subtable| subtable.expect("a kern subtable"))
            .collect();
        let [subtable] = subtables.as_slice() else {
            panic!("{weight:?}: one kern subtable, found {}", subtables.len());
        };
        assert!(subtable.is_horizontal(), "{weight:?}: horizontal kerning");
        let SubtableKind::Format0(format0) = subtable.kind().expect("a format 0 subtable") else {
            panic!("{weight:?}: a format 0 kern subtable");
        };
        let value = format0
            .kerning(
                ReadGlyphId::new(u32::from(glyph_a)),
                ReadGlyphId::new(u32::from(glyph_v)),
            )
            .expect("the A/V pair is in the kern table");
        assert_eq!(
            value, expected,
            "{weight:?}: the kern table states the shaped pair difference"
        );
        let keys: Vec<(u32, u32)> = format0
            .pairs()
            .iter()
            .map(|entry| (entry.left().to_u32(), entry.right().to_u32()))
            .collect();
        assert!(
            keys.windows(2).all(|window| window[0] < window[1]),
            "{weight:?}: pairs are sorted and unique: {keys:?}"
        );
    }
}
