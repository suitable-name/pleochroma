//! Checks of the font subset for documents and of the web font face made from it.

use font_types::Tag;
use read_fonts::{FontRef, TableProvider};
use skrifa::MetadataProvider;

use crate::{TextRenderer, Weight};

const TEXT: &str = "Грань 1";

fn renderer() -> TextRenderer {
    TextRenderer::new().expect("the compiled-in fonts open")
}

/// The glyph ids the shaper uses for `TEXT`, and the pairs (character, glyph).
fn used(renderer: &mut TextRenderer, weight: Weight) -> (Vec<u16>, Vec<(char, u16)>) {
    let run = renderer.shape(TEXT, weight, 20.0);
    let ids = run.glyphs.iter().map(|glyph| glyph.id).collect();
    let characters = TEXT
        .chars()
        .filter_map(|letter| Some((letter, renderer.face(weight).glyph_of(letter)?)))
        .collect();
    (ids, characters)
}

/// The regression test of the blank-cell and `?` bugs for documents: the glyphs of a Cyrillic
/// title are in a font file that is small and still a font.
#[test]
fn the_subset_of_a_cyrillic_title_is_a_small_font_of_exactly_those_glyphs() {
    let mut renderer = renderer();
    for weight in Weight::ALL {
        let (ids, _) = used(&mut renderer, weight);
        let subset = renderer.subset(weight, &ids).expect("the subset");
        assert!(
            subset.data.len() < 20_000,
            "{weight:?}: {} bytes",
            subset.data.len()
        );
        let font = FontRef::new(&subset.data).expect("the subset parses as a font");
        let mut distinct = ids.clone();
        distinct.sort_unstable();
        distinct.dedup();
        // The seven distinct glyphs of the title and the missing-glyph box.
        assert_eq!(distinct.len(), 7);
        assert_eq!(subset.glyphs.len(), distinct.len() + 1, "{weight:?}");
        assert_eq!(
            usize::from(font.maxp().expect("maxp").num_glyphs()),
            subset.glyphs.len(),
            "{weight:?}: the file holds those glyphs and nothing else"
        );
        assert_eq!(subset.glyphs[0], (0, 0), "the missing-glyph box keeps id 0");
        for (position, &(_, new)) in subset.glyphs.iter().enumerate() {
            assert_eq!(usize::from(new), position, "ids are dense and in order");
        }
        for &id in &ids {
            assert!(subset.new_id(id).is_some());
        }
        assert_eq!(subset.new_id(u16::MAX), None);
        assert_eq!(subset.advances.len(), subset.glyphs.len());
    }
}

#[test]
fn the_width_table_holds_the_advances_of_the_font() {
    let mut renderer = renderer();
    let (ids, _) = used(&mut renderer, Weight::Regular);
    let subset = renderer.subset(Weight::Regular, &ids).expect("the subset");
    let units = f32::from(subset.units_per_em);
    for (&(old, _), &advance) in subset.glyphs.iter().zip(&subset.advances) {
        let nominal = renderer
            .face(Weight::Regular)
            .nominal_advance(old)
            .expect("advance");
        assert!((f32::from(advance) - nominal).abs() < 0.5, "glyph {old}");
        assert!(advance > 0 && f32::from(advance) < units * 2.0);
    }
}

#[test]
fn glyph_ids_may_repeat_and_come_in_any_order() {
    let renderer = renderer();
    let a = renderer.face(Weight::Bold).glyph_of('a').expect("a");
    let b = renderer.face(Weight::Bold).glyph_of('b').expect("b");
    let one = renderer
        .subset(Weight::Bold, &[b, a, b, 0, a])
        .expect("subset");
    assert_eq!(one.glyphs.len(), 3);
    assert_eq!(one.glyphs[0], (0, 0));
    assert!(one.new_id(a).is_some() && one.new_id(b).is_some());
    let none = renderer.subset(Weight::Bold, &[]).expect("subset");
    assert_eq!(none.glyphs, vec![(0, 0)]);
}

#[test]
fn a_glyph_that_is_not_in_the_font_is_an_error() {
    let renderer = renderer();
    assert!(renderer.subset(Weight::Regular, &[u16::MAX]).is_err());
}

#[test]
fn the_web_face_has_every_table_a_browser_needs_and_the_characters() {
    let mut renderer = renderer();
    for weight in Weight::ALL {
        let (ids, characters) = used(&mut renderer, weight);
        let subset = renderer.subset(weight, &ids).expect("the subset");
        let bytes = subset
            .web_face(&mut renderer, &characters)
            .expect("the web face");
        let font = FontRef::new(&bytes).expect("the web face parses as a font");
        for tag in [
            b"cmap", b"OS/2", b"head", b"hhea", b"maxp", b"hmtx", b"loca", b"glyf", b"name",
            b"post", b"GPOS", b"GSUB", b"GDEF",
        ] {
            assert!(
                font.table_data(Tag::new(tag)).is_some(),
                "{weight:?}: table {} is missing",
                String::from_utf8_lossy(tag)
            );
        }
        // The face keeps the glyph numbering of the full font, so its layout tables apply.
        let full = FontRef::new(weight.font_data()).expect("the full font");
        assert_eq!(
            font.maxp().expect("maxp").num_glyphs(),
            full.maxp().expect("maxp").num_glyphs()
        );
        let charmap = font.charmap();
        for &(letter, old) in &characters {
            let mapped = charmap.map(letter).map(skrifa::GlyphId::to_u32);
            assert_eq!(
                mapped,
                Some(u32::from(old)),
                "{weight:?}: {letter} maps to the glyph of the full font"
            );
        }
        // Only the glyphs of the subset have an outline: the face stays small.
        let glyf_len = font
            .table_data(Tag::new(b"glyf"))
            .expect("glyf")
            .as_bytes()
            .len();
        let full_len = full
            .table_data(Tag::new(b"glyf"))
            .expect("glyf")
            .as_bytes()
            .len();
        assert!(
            glyf_len * 20 < full_len,
            "{weight:?}: {glyf_len} of {full_len} bytes"
        );
        assert!(
            charmap.map('Ä').is_none(),
            "a character that was not asked for is not mapped"
        );
    }
}

/// The subset states what a PDF font descriptor needs (the box of the font, the ascent, the
/// descent and the capital height), and states it as the full font's metrics do.
#[test]
fn the_subset_states_the_metrics_of_the_font_for_a_descriptor() {
    let mut renderer = renderer();
    for weight in Weight::ALL {
        let (ids, _) = used(&mut renderer, weight);
        let subset = renderer.subset(weight, &ids).expect("the subset");
        let run = renderer.shape("H", weight, f32::from(subset.units_per_em));
        assert!(subset.ascent > 0, "{weight:?}: ascent {}", subset.ascent);
        assert!(subset.descent < 0, "{weight:?}: descent {}", subset.descent);
        assert!((f32::from(subset.ascent) - run.ascent).abs() < 1.0);
        assert!((f32::from(subset.descent) + run.descent).abs() < 1.0);
        assert!((f32::from(subset.cap_height) - run.cap_height).abs() < 1.0);
        let [x_min, y_min, x_max, y_max] = subset.bbox;
        assert!(x_min <= 0 && x_max > 0, "{weight:?}: {:?}", subset.bbox);
        assert!(
            y_min < 0 && y_max >= subset.ascent.min(subset.cap_height),
            "{:?}",
            subset.bbox
        );
    }
}
