//! Checks of the embedded fonts of the PDF sheet: the subsets it holds, how their widths and
//! descriptor metrics are stated, and how the text reads back through the `ToUnicode` map and
//! `ActualText`. The reader of the PDF file and its content streams is [`super::test_reader`].

use super::{
    ANGLE_RIGHT, MARGIN, ROW_FONT,
    test_reader::{cmap, count, dict, font_object, pdf_ops, stream_bytes, widths},
};
use crate::cut_sheet::{
    SheetDetails, SheetError, SheetLayout, SheetMaterials, SheetPdf, cutting_sheet_pdf_with,
    pdf_font::{Font, Typesetter},
    tests::round_brilliant_design,
};
use pdf_writer::Content;
use pleochroma_text::{TextRenderer, Weight};

/// The PDF of the round brilliant with `title`.
fn round_sheet(title: &str) -> SheetPdf {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: title.to_string(),
        ..SheetDetails::default()
    };
    cutting_sheet_pdf_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the stone closes")
}

/// Supported titles need neither fallback boxes nor a notice.
fn round_pdf(title: &str) -> Vec<u8> {
    let sheet = round_sheet(title);
    assert!(sheet.missing_characters.is_empty(), "{title:?}");
    assert_eq!(sheet.notice(), None, "{title:?}");
    sheet.bytes
}

/// The size budget of the round brilliant's sheet in plain Latin text with both subsets
/// embedded.
const ASCII_SHEET_MAX_BYTES: usize = 97_084;

/// A title in Cyrillic with an umlaut prints as its own characters: the page holds the glyph
/// ids of its letters in the bold font, and the font's `ToUnicode` map gives the text back.
#[test]
fn a_title_in_cyrillic_prints_as_glyphs_that_read_back() {
    let pdf = round_pdf("Грань Ä1");
    assert_eq!(count(&pdf, b"/ActualText"), 0);
    let pages = pdf_ops(&pdf);
    let title = pages[0]
        .iter()
        .find(|op| op.text == "Грань Ä1")
        .expect("the title reads back through the ToUnicode map");
    assert_eq!(title.font, 1, "the title is bold");
    assert_eq!(title.gids.len(), "Грань Ä1".chars().count());
    assert!(
        title.gids.iter().all(|&glyph| glyph != 0),
        "{:?}",
        title.gids
    );
    assert!(!title.text.contains('?'));
    // The eight characters are eight different glyphs of the subset.
    let mut distinct = title.gids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 8);
}

/// The bold title prints boxes at the given positions. Only the letters around them have
/// entries in the font map. The marked span must supply the entire title exactly once.
fn check_title_with_boxes(sheet: &SheetPdf, expected: &str, boxes: &[usize], mapped: &str) {
    let pages = pdf_ops(&sheet.bytes);
    let title = pages[0]
        .iter()
        .find(|op| op.font == 1 && op.gids.contains(&0))
        .expect("a bold title with a missing-glyph box");
    assert_eq!(title.gids.len(), expected.chars().count());
    for (index, &glyph) in title.gids.iter().enumerate() {
        assert_eq!(
            glyph == 0,
            boxes.contains(&index),
            "{expected:?} at {index}"
        );
    }
    let map = cmap(&sheet.bytes, title.font);
    assert!(!map.contains_key(&0));
    let letters: String = title
        .gids
        .iter()
        .filter_map(|glyph| map.get(glyph).map(String::as_str))
        .collect();
    assert_eq!(letters, mapped);
    assert_eq!(title.text, expected);
    let copies: usize = pages
        .iter()
        .flatten()
        .map(|op| op.text.matches(expected).count())
        .sum();
    assert_eq!(copies, 1, "{expected:?}");
}

/// A single missing character is unambiguous. Omitting its `ActualText` loses it on copy.
#[test]
fn a_character_without_a_glyph_prints_the_missing_glyph_box() {
    let sheet = round_sheet("A漢B");
    check_title_with_boxes(&sheet, "A漢B", &[1], "AB");
    assert_eq!(sheet.missing_characters, ['漢']);
    assert_eq!(
        sheet.notice().as_deref(),
        Some(
            "The PDF's font has no letters for 漢, so they print as boxes. The HTML sheet shows them."
        )
    );
}

#[test]
fn a_missing_initial_copies_before_the_rest_of_the_title() {
    let sheet = round_sheet("翡 Oval");
    check_title_with_boxes(&sheet, "翡 Oval", &[0], " Oval");
    assert_eq!(sheet.missing_characters, ['翡']);
}

/// Repetition alone does not make glyph 0 ambiguous. Distinct characters share that same
/// glyph, but the copied text preserves their order and the notice lists each only once.
#[test]
fn repeated_missing_characters_copy_in_order_and_are_reported_once() {
    let repeated = round_sheet("A漢漢B");
    check_title_with_boxes(&repeated, "A漢漢B", &[1, 2], "AB");
    assert_eq!(repeated.missing_characters, ['漢']);

    let distinct = round_sheet("A漢汉漢汉B");
    check_title_with_boxes(&distinct, "A漢汉漢汉B", &[1, 2, 3, 4], "AB");
    assert_eq!(distinct.missing_characters, ['汉', '漢']);
    assert_eq!(
        distinct.notice().as_deref(),
        Some(
            "The PDF's font has no letters for 汉 漢, so they print as boxes. The HTML sheet shows them."
        )
    );
}

#[test]
fn the_notice_lists_twelve_characters_and_counts_the_rest() {
    let sheet = round_sheet("一丁丂七丄丅丆万丈三上下丌不");
    assert_eq!(sheet.missing_characters, ('一'..='不').collect::<Vec<_>>());
    assert_eq!(
        sheet.notice().as_deref(),
        Some(
            "The PDF's font has no letters for 一 丁 丂 七 丄 丅 丆 万 丈 三 上 下 and 2 more, \
             so they print as boxes. The HTML sheet shows them."
        )
    );
}

/// The file holds exactly two embedded font files, TrueType data of the stated length, as
/// `Type0` / `CIDFontType2` fonts with the `Identity-H` encoding, named with a six-letter subset
/// tag, and no standard font and no `WinAnsiEncoding`.
#[test]
fn the_pdf_embeds_two_font_files_and_no_standard_font() {
    let pdf = round_pdf("Round Test");
    assert_eq!(count(&pdf, b"/FontFile2"), 2);
    assert_eq!(count(&pdf, b"/CIDFontType2"), 2);
    assert_eq!(count(&pdf, b"/Identity-H"), 2);
    assert_eq!(count(&pdf, b"/ToUnicode"), 2);
    for absent in [&b"Helvetica"[..], b"WinAnsiEncoding", b"/Type1"] {
        assert_eq!(
            count(&pdf, absent),
            0,
            "{}",
            String::from_utf8_lossy(absent)
        );
    }
    for (font, name) in [(0, "NotoSans-Regular"), (1, "NotoSans-Bold")] {
        let file = stream_bytes(&pdf, font_object(font, 3));
        assert_eq!(&file[..4], [0, 1, 0, 0], "TrueType outlines");
        assert!(dict(&pdf, font_object(font, 3)).contains(&format!("/Length1 {}", file.len())));
        let type0 = dict(&pdf, font_object(font, 0));
        let tag = type0
            .split("/BaseFont /")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("a base font");
        let (letters, rest) = tag.split_at(6);
        assert!(
            letters.chars().all(|letter| letter.is_ascii_uppercase()),
            "{tag}"
        );
        assert_eq!(rest, format!("+{name}"));
    }
}

/// Each entry of `W` is the advance `pleochroma-text` reports for that glyph, in thousandths
/// of an em.
#[test]
fn every_width_entry_is_the_advance_the_text_crate_reports() {
    let pdf = round_pdf("Round Test");
    let mut renderer = TextRenderer::new().expect("the fonts open");
    let mut checked = 0;
    for (font, weight) in [(0, Weight::Regular), (1, Weight::Bold)] {
        let widths = widths(&pdf, font);
        assert!(widths.contains_key(&0), "the missing-glyph box has a width");
        for (&glyph, text) in &cmap(&pdf, font) {
            let run = renderer.shape(text, weight, 1000.0);
            let [shaped] = run.glyphs.as_slice() else {
                continue;
            };
            let width = widths.get(&glyph).expect("every shown glyph has a width");
            assert!(
                (width - shaped.nominal_advance).abs() < 1e-3,
                "{text:?}: W {width}, advance {}",
                shaped.nominal_advance
            );
            checked += 1;
        }
    }
    assert!(checked > 30, "{checked} widths compared");
}

/// The plain Latin sheet of the round brilliant, both subsets embedded, stays within its size
/// budget of [`ASCII_SHEET_MAX_BYTES`] bytes.
#[test]
fn an_ascii_sheet_stays_within_its_size_budget() {
    let pdf = round_pdf("Round Test");
    assert!(
        pdf.len() <= ASCII_SHEET_MAX_BYTES,
        "{} bytes against a budget of {ASCII_SHEET_MAX_BYTES}",
        pdf.len()
    );
}

/// The angles of the rows end on the angle column's right edge, `MARGIN + ANGLE_RIGHT`, within
/// half a point of their real width. The real width is read back from the file: the `W` widths
/// of the glyphs written, less the adjustments, at the size.
#[test]
fn right_aligned_angles_end_on_the_angle_columns_edge() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Round Test".to_string(),
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve fits");
    let angles: Vec<String> = layout
        .pavilion_lines()
        .into_iter()
        .chain(layout.crown_lines())
        .map(|line| line.angle)
        .collect();
    let pdf = round_pdf("Round Test");
    let regular = widths(&pdf, 0);
    let pages = pdf_ops(&pdf);
    let edge = MARGIN + ANGLE_RIGHT;
    let at_edge = pages[0]
        .iter()
        .filter(|op| op.font == 0 && (op.size - ROW_FONT).abs() < 1e-3)
        .filter(|op| angles.contains(&op.text))
        .filter(|op| {
            let units: f32 = op.gids.iter().map(|glyph| regular[glyph]).sum();
            let right = op.x + (units - op.adjust) * op.size / 1000.0;
            (right - edge).abs() < 0.5
        })
        .count();
    assert!(!angles.is_empty(), "the sheet has angles to compare");
    assert!(
        at_edge >= angles.len(),
        "{at_edge} of {} angles end at {edge}",
        angles.len()
    );
}

/// A word with a combining mark and a plain letter reads back unchanged through the
/// `ToUnicode` map: each glyph of a paired cluster stands for its own character. Nothing
/// needs `ActualText` here: the clusters pair.
#[test]
fn a_word_with_a_combining_acute_reads_back_unchanged() {
    for word in ["Re\u{301}e", "e\u{301}", "o\u{308}o"] {
        let pdf = round_pdf(word);
        let pages = pdf_ops(&pdf);
        let title = pages[0]
            .iter()
            .find(|op| op.font == 1 && op.text == word)
            .unwrap_or_else(|| panic!("{word:?} reads back through the ToUnicode map"));
        assert!(
            title.gids.iter().all(|&glyph| glyph != 0),
            "{:?}",
            title.gids
        );
        assert_eq!(count(&pdf, b"/ActualText"), 0, "{word:?} pairs per cluster");
    }
}

/// After the subsets are cut, a glyph that was not shown in the first pass is an error and
/// not the missing-glyph box: a typesetter embedded for `A` and asked to show `B` fails.
#[test]
fn showing_a_glyph_the_subsets_lack_is_an_error_and_not_the_missing_glyph_box() {
    let mut typesetter = Typesetter::new().expect("the fonts open");
    let mut scratch = Content::new();
    typesetter
        .show(&mut scratch, Font::Regular, 10.0, (0.0, 0.0), "A")
        .expect("the first pass records");
    let mut typesetter = typesetter.embed().expect("the subsets are cut");
    let mut content = Content::new();
    typesetter
        .show(&mut content, Font::Regular, 10.0, (0.0, 0.0), "A")
        .expect("A was shown in the first pass");
    let failed = typesetter.show(&mut content, Font::Regular, 10.0, (0.0, 0.0), "B");
    let Err(SheetError::Font(reason)) = failed else {
        panic!("a glyph the subsets lack must be an error: {failed:?}");
    };
    assert!(reason.contains("was not in the subsets"), "{reason}");
}

/// The glyph ids of `text` in the regular font, from the shaper, for building runs as data.
fn regular_run(text: &str) -> pleochroma_text::Run {
    let shaped = TextRenderer::new()
        .expect("the fonts open")
        .shape(text, Weight::Regular, 10.0);
    pleochroma_text::Run::clone(&shaped)
}

/// The content `typesetter` wrote for `runs` in the second pass, as text, after the first pass
/// recorded them.
fn written_for(runs: &[(&str, pleochroma_text::Run)]) -> (String, Typesetter) {
    let mut typesetter = Typesetter::new().expect("the fonts open");
    let mut scratch = Content::new();
    for (text, run) in runs {
        typesetter
            .show_run(&mut scratch, Font::Regular, (0.0, 0.0), text, run)
            .expect("the first pass records");
    }
    let mut typesetter = typesetter.embed().expect("the subsets are cut");
    let mut content = Content::new();
    for (text, run) in runs {
        typesetter
            .show_run(&mut content, Font::Regular, (0.0, 0.0), text, run)
            .expect("every glyph was shown in the first pass");
    }
    let bytes = content.finish();
    (String::from_utf8_lossy(&bytes).into_owned(), typesetter)
}

/// Two glyphs for three characters pair no glyph with a character, so the text is written as
/// one `ActualText` span around the glyphs and the `ToUnicode` map has no entry for either
/// glyph. Fails when the run is written without the span: the text is then not in the content
/// at all.
#[test]
fn a_cluster_that_pairs_no_glyph_with_a_character_is_written_as_actual_text() {
    let mut run = regular_run("AB");
    assert_eq!(run.glyphs.len(), 2);
    // Both glyphs stand for the one cluster that starts at the first character of "xyz".
    for glyph in &mut run.glyphs {
        glyph.cluster = 0;
    }
    let (written, typesetter) = written_for(&[("xyz", run.clone())]);
    assert_eq!(count(written.as_bytes(), b"/ActualText"), 1, "{written}");
    assert_eq!(count(written.as_bytes(), b" BDC"), 1, "{written}");
    assert_eq!(count(written.as_bytes(), b"EMC"), 1, "{written}");
    assert!(
        written.contains("(xyz)"),
        "the text is the span's: {written}"
    );
    let bdc = written.find("BDC").expect("a span");
    let emc = written.find("EMC").expect("a span end");
    let glyphs = written.find("TJ").expect("the glyphs");
    assert!(
        bdc < glyphs && glyphs < emc,
        "the glyphs are inside the span"
    );
    let embedded = typesetter.embedded().expect("embedded");
    assert!(
        embedded.texts[0].is_empty(),
        "no entry for glyphs of an unpaired cluster: {:?}",
        embedded.texts[0]
    );

    // The same glyphs with a text that pairs (two characters for two glyphs) need no span.
    let mut paired = run;
    paired.glyphs[1].cluster = 1;
    let (written, typesetter) = written_for(&[("xy", paired)]);
    assert_eq!(count(written.as_bytes(), b"/ActualText"), 0, "{written}");
    assert_eq!(typesetter.embedded().expect("embedded").texts[0].len(), 2);
}

/// A base letter and a combining mark copy as their own characters: the base glyph maps to the
/// letter alone and the mark glyph to the mark, so a plain `m` copies as `m` too. Fails when
/// every glyph of a multi-glyph cluster maps to the whole cluster text: the title then reads
/// `m\u{304}m\u{304} m\u{304}`.
#[test]
fn a_letter_with_a_combining_mark_copies_as_its_characters() {
    let word = "m\u{304} m";
    let pdf = round_pdf(word);
    let pages = pdf_ops(&pdf);
    let title = pages[0]
        .iter()
        .find(|op| op.font == 1 && op.text == word)
        .unwrap_or_else(|| panic!("{word:?} reads back through the ToUnicode map"));
    assert!(
        title.gids.iter().all(|&glyph| glyph != 0),
        "{:?}",
        title.gids
    );
    assert_eq!(count(&pdf, b"/ActualText"), 0, "{word:?} pairs per cluster");
}

/// A glyph that also sits in a shared cluster keeps the text of a sighting it fills alone: the
/// `m` shown first with a combining mark and then on its own copies as `m`, not as the marked
/// cluster's two characters. Fails when the shared cluster records its whole text for the
/// glyph and the later one-to-one sighting does not replace it.
#[test]
fn a_one_to_one_sighting_wins_over_a_shared_cluster() {
    let marked = regular_run("m\u{304}");
    assert_eq!(marked.glyphs.len(), 2, "the mark is its own glyph");
    let plain = regular_run("m");
    assert_eq!(plain.glyphs.len(), 1);
    let (written, typesetter) = written_for(&[("m\u{304}", marked), ("m", plain.clone())]);
    let embedded = typesetter.embedded().expect("embedded");
    let old = plain.glyphs[0].id;
    let new_id = embedded.subsets[0]
        .glyphs
        .iter()
        .find(|(glyph, _)| *glyph == old)
        .map(|(_, new)| *new)
        .expect("the `m` glyph is in the subset");
    assert_eq!(
        embedded.texts[0].get(&new_id).map(String::as_str),
        Some("m")
    );
    assert_eq!(count(written.as_bytes(), b"/ActualText"), 0, "{written}");
}

/// A glyph that stood for two different texts has no `ToUnicode` entry and every place that
/// shows it states its text as `ActualText`; a glyph that is the same everywhere keeps its
/// entry and needs no span.
#[test]
fn a_glyph_with_two_texts_has_no_map_entry_and_is_written_as_actual_text() {
    let a = regular_run("A");
    let b = regular_run("B");
    let glyph = a.glyphs[0].id;
    let (written, typesetter) = written_for(&[("x", a.clone()), ("y", a), ("B", b)]);
    // The glyph of `A` stood for "x" in one place and "y" in the other.
    assert_eq!(count(written.as_bytes(), b"/ActualText"), 2, "{written}");
    assert!(
        written.contains("(x)") && written.contains("(y)"),
        "{written}"
    );
    let embedded = typesetter.embedded().expect("embedded");
    let new_id = embedded.subsets[0]
        .glyphs
        .iter()
        .find(|(old, _)| *old == glyph)
        .map(|(_, new)| *new)
        .expect("the glyph is in the subset");
    assert!(
        !embedded.texts[0].contains_key(&new_id),
        "{:?}",
        embedded.texts[0]
    );
    assert!(
        embedded.texts[0].values().any(|text| text == "B"),
        "the glyph with one text keeps its entry: {:?}",
        embedded.texts[0]
    );
}

/// A font that cannot be opened is [`SheetError::Font`] from the typesetter.
#[test]
fn a_font_that_cannot_be_opened_is_a_font_error_from_the_typesetter() {
    let failed =
        Typesetter::from_renderer(Err(pleochroma_text::TextError::Font("damaged".to_string())));
    assert!(matches!(failed, Err(SheetError::Font(reason)) if reason.contains("damaged")));
}

/// Each font descriptor states its stem width, estimated from the weight class by
/// `50 + (class / 65)^2`: `88` for Regular (class 400) and `166` for Bold (class 700).
#[test]
fn each_font_descriptor_states_its_stem_width() {
    let pdf = round_pdf("Round Test");
    let stem = |font: usize| -> f64 {
        let descriptor = dict(&pdf, font_object(font, 2));
        let value = descriptor
            .split("/StemV ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("/StemV is in {descriptor}"));
        value.parse().expect("a number")
    };
    for (font, weight, expected) in [(0, Weight::Regular, 88.0_f64), (1, Weight::Bold, 166.0)] {
        let class = f64::from(weight.class());
        let ratio = class / 65.0;
        let estimate = ratio.mul_add(ratio, 50.0).round();
        assert_eq!(estimate, expected, "the weight class gives the constant");
        assert_eq!(stem(font), expected, "the {weight:?} descriptor's /StemV");
    }
}

/// A subset whose text stays inside the standard Latin set is flagged non-symbolic; the bold
/// subset that holds the Cyrillic title is flagged symbolic. The regular font's own text is
/// ASCII, so it stays non-symbolic.
#[test]
fn a_subset_outside_the_latin_set_is_flagged_symbolic() {
    let pdf = round_pdf("Грань");
    let flags = |font: usize| -> i32 {
        let descriptor = dict(&pdf, font_object(font, 2));
        descriptor
            .split("/Flags ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_else(|| panic!("/Flags is in {descriptor}"))
            .parse()
            .expect("a number")
    };
    assert_eq!(flags(1), 4, "the bold subset holds the Cyrillic title");
    assert_eq!(flags(0), 32, "the regular subset stays inside Latin");
}

/// The font file of the PDF decodes: it is a TrueType file whose glyph count is the number of
/// glyphs of the subset, the glyph ids the content writes are all below it, and the `W` widths
/// cover every glyph written.
#[test]
fn an_embedded_face_decodes_and_holds_the_glyphs_the_content_writes() {
    let pdf = round_pdf("Round Test");
    let pages = pdf_ops(&pdf);
    for font in 0..2 {
        let file = stream_bytes(&pdf, font_object(font, 3));
        let tables = usize::from(u16::from_be_bytes([file[4], file[5]]));
        let maxp = (0..tables)
            .find_map(|index| {
                let record = 12 + 16 * index;
                (&file[record..record + 4] == b"maxp").then(|| {
                    u32::from_be_bytes(file[record + 8..record + 12].try_into().expect("4"))
                        as usize
                })
            })
            .expect("a maxp table");
        let glyph_count = u16::from_be_bytes([file[maxp + 4], file[maxp + 5]]);
        let widths = widths(&pdf, font);
        let written: Vec<u16> = pages
            .iter()
            .flatten()
            .filter(|op| op.font == font)
            .flat_map(|op| op.gids.iter().copied())
            .collect();
        assert_ne!(written.len(), 0);
        for glyph in written {
            assert!(glyph < glyph_count, "glyph {glyph} of {glyph_count}");
            assert!(widths.contains_key(&glyph), "glyph {glyph} has a width");
        }
    }
}

/// The shaper's kerning is written as an adjustment of the pen. `AV` is kerned in Noto Sans
/// Bold, so its array holds the adjustment that moves the `V` under the `A` by the difference
/// of the font's advance and the kerned one.
#[test]
fn kerning_is_written_as_an_adjustment() {
    let mut renderer = TextRenderer::new().expect("the fonts open");
    let run = renderer.shape("AV", Weight::Bold, 18.0);
    let kerning = run.glyphs[0].nominal_advance - run.glyphs[0].advance;
    assert!(kerning.abs() > 0.1, "the font kerns AV: {kerning}");
    let pdf = round_pdf("AV");
    let pages = pdf_ops(&pdf);
    let title = pages[0]
        .iter()
        .find(|op| op.font == 1 && op.text == "AV")
        .expect("the title");
    let expected = kerning / 18.0 * 1000.0;
    assert!(
        (title.adjust - expected).abs() < 0.05,
        "{} against {expected}",
        title.adjust
    );
}
