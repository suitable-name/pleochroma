//! Checks of shaping, measuring and drawing.

use crate::{Canvas, Clip, MAX_SIZE, Run, TextRenderer, Weight};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 80;
const COLOR: [u8; 4] = [200, 30, 60, 255];

fn renderer() -> TextRenderer {
    TextRenderer::new().expect("the compiled-in fonts open")
}

/// A transparent picture of `WIDTH` x `HEIGHT`.
fn blank() -> Vec<u8> {
    vec![0_u8; (WIDTH * HEIGHT * 4) as usize]
}

/// Draws `text` at (8, 50) into a fresh picture and returns the pixels.
fn picture(
    renderer: &mut TextRenderer,
    text: &str,
    weight: Weight,
    size: f32,
    clip: Clip,
) -> Vec<u8> {
    let mut pixels = blank();
    let run = renderer.shape(text, weight, size);
    let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("the buffer fits");
    renderer.draw(&run, &mut canvas, 8.0, 50.0, COLOR, clip);
    pixels
}

fn ink_pixels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .count()
}

/// The blank-cell bug of the pixel font: every letter the apps need must draw ink.
#[test]
fn every_letter_of_the_covered_scripts_draws_ink() {
    let mut renderer = renderer();
    for weight in Weight::ALL {
        for letter in "ÄÖÜäöüßПриветαβγ".chars() {
            assert!(renderer.has_glyph(letter), "{letter} has a glyph");
            let pixels = picture(&mut renderer, &letter.to_string(), weight, 32.0, Clip::ALL);
            assert!(ink_pixels(&pixels) > 20, "{weight:?} {letter} draws ink");
        }
    }
}

/// The `?` bug: a script the font lacks draws the missing-glyph box, not a blank.
#[test]
fn a_missing_character_draws_the_missing_glyph_box() {
    let mut renderer = renderer();
    for letter in ['\u{4E2D}', '\u{0628}', '\u{3042}'] {
        assert!(!renderer.has_glyph(letter), "U+{:04X}", u32::from(letter));
        let run = renderer.shape(&letter.to_string(), Weight::Regular, 32.0);
        assert_eq!(run.glyphs.len(), 1);
        assert_eq!(run.glyphs[0].id, 0, "the missing-glyph box is glyph 0");
        let pixels = picture(
            &mut renderer,
            &letter.to_string(),
            Weight::Regular,
            32.0,
            Clip::ALL,
        );
        assert!(ink_pixels(&pixels) > 20, "the box has ink");
    }
}

#[test]
fn the_run_width_is_the_sum_of_the_glyph_advances() {
    let mut renderer = renderer();
    for text in ["Грань 1", "Ä1 P1", "AVAV To"] {
        let run = renderer.shape(text, Weight::Bold, 17.5);
        let sum: f32 = run.glyphs.iter().map(|glyph| glyph.advance).sum();
        assert_eq!(run.advance, sum, "{text}");
        assert!(run.advance > 0.0);
    }
}

/// The PDF width table holds the nominal advances of the subset glyphs; for a text without
/// kerning they add up to the width of the run.
#[test]
fn the_run_width_equals_the_width_table_of_the_subset() {
    let mut renderer = renderer();
    let size = 20.0;
    let run = renderer.shape("1111 000", Weight::Regular, size);
    let ids: Vec<u16> = run.glyphs.iter().map(|glyph| glyph.id).collect();
    let subset = renderer.subset(Weight::Regular, &ids).expect("the subset");
    let table: f32 = ids
        .iter()
        .map(|&old| {
            let new = subset.new_id(old).expect("the glyph is in the subset");
            let index = subset
                .glyphs
                .iter()
                .position(|&(_, id)| id == new)
                .expect("the glyph is listed");
            f32::from(subset.advances[index]) * size / f32::from(subset.units_per_em)
        })
        .sum();
    assert!(
        (run.advance - table).abs() < 0.01,
        "{} {table}",
        run.advance
    );
}

#[test]
fn kerning_pairs_move_the_pen() {
    let mut renderer = renderer();
    let run = renderer.shape("AV", Weight::Regular, 100.0);
    let nominal: f32 = run.glyphs.iter().map(|glyph| glyph.nominal_advance).sum();
    assert!(
        run.advance < nominal - 1.0,
        "AV is kerned: {} against {nominal}",
        run.advance
    );
}

#[test]
fn a_combining_mark_gives_the_ink_box_of_the_precomposed_letter() {
    let mut renderer = renderer();
    for (composed, decomposed) in [("Ä", "A\u{0308}"), ("ö", "o\u{0308}"), ("é", "e\u{0301}")] {
        let one = renderer.shape(composed, Weight::Regular, 40.0);
        let two = renderer.shape(decomposed, Weight::Regular, 40.0);
        for (a, b) in [
            (one.ink.left, two.ink.left),
            (one.ink.top, two.ink.top),
            (one.ink.right, two.ink.right),
            (one.ink.bottom, two.ink.bottom),
        ] {
            assert!(
                (a - b).abs() <= 1.0,
                "{composed}: {:?} against {:?}",
                one.ink,
                two.ink
            );
        }
    }
}

#[test]
fn clusters_are_byte_offsets_of_the_text() {
    let mut renderer = renderer();
    let run = renderer.shape("ÄÖa", Weight::Regular, 20.0);
    let clusters: Vec<u32> = run.glyphs.iter().map(|glyph| glyph.cluster).collect();
    assert_eq!(clusters, vec![0, 2, 4]);
}

#[test]
fn the_metrics_of_a_capital_are_those_of_the_font() {
    let mut renderer = renderer();
    let run = renderer.shape("H", Weight::Regular, 100.0);
    assert!((60.0..80.0).contains(&run.cap_height), "{}", run.cap_height);
    assert!((run.ink.top + run.cap_height).abs() < 1.5, "{:?}", run.ink);
    assert!(run.ink.bottom.abs() < 1.5);
    assert!(run.ascent > run.cap_height && run.descent > 0.0);
    assert!(run.ink.width() > 40.0 && run.ink.height() > 60.0);
}

#[test]
fn bold_is_wider_than_regular() {
    let mut renderer = renderer();
    let regular = renderer.shape("Грань", Weight::Regular, 30.0);
    let bold = renderer.shape("Грань", Weight::Bold, 30.0);
    assert!(bold.advance > regular.advance);
}

#[test]
fn drawing_is_clipped_to_the_clip_and_the_picture() {
    let mut renderer = renderer();
    let clip = Clip::new(20, 30, 50, 60);
    let all = picture(&mut renderer, "Грань", Weight::Bold, 28.0, Clip::ALL);
    let clipped = picture(&mut renderer, "Грань", Weight::Bold, 28.0, clip);
    let mut inside = 0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = ((y * WIDTH + x) * 4) as usize;
            let in_clip = (20..50).contains(&x) && (30..60).contains(&y);
            if in_clip {
                assert_eq!(clipped[at..at + 4], all[at..at + 4], "({x}, {y}) inside");
                inside += usize::from(clipped[at + 3] > 0);
            } else {
                assert_eq!(clipped[at..at + 4], [0, 0, 0, 0], "({x}, {y}) outside");
            }
        }
    }
    assert!(inside > 20, "the clip shows part of the text");
}

#[test]
fn text_outside_the_picture_is_cut_without_a_panic() {
    let mut renderer = renderer();
    let run = renderer.shape("Грань 1", Weight::Regular, 40.0);
    let mut pixels = blank();
    let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
    for (x, y) in [
        (-500.0, 40.0),
        (500.0, 40.0),
        (10.0, -500.0),
        (10.0, 900.0),
        (f32::NAN, 5.0),
    ] {
        renderer.draw(&run, &mut canvas, x, y, COLOR, Clip::ALL);
    }
    renderer.draw(
        &run,
        &mut canvas,
        -20.0,
        30.0,
        COLOR,
        Clip::new(i32::MAX, 0, i32::MIN, 5),
    );
    assert!(
        Canvas::new(&mut [0_u8; 15], 2, 2).is_none(),
        "a short buffer is refused"
    );
}

#[test]
fn the_same_run_drawn_twice_gives_equal_bytes() {
    let mut renderer = renderer();
    let first = picture(&mut renderer, "Ä1 Привет", Weight::Regular, 21.3, Clip::ALL);
    let second = picture(&mut renderer, "Ä1 Привет", Weight::Regular, 21.3, Clip::ALL);
    assert_eq!(first, second);
    let mut fresh = self::renderer();
    let third = picture(&mut fresh, "Ä1 Привет", Weight::Regular, 21.3, Clip::ALL);
    assert_eq!(
        first, third,
        "a renderer with empty caches draws the same pixels"
    );
}

/// Straight alpha over a transparent target: the color of every touched pixel is the color
/// asked for, only its alpha is the coverage.
#[test]
fn blending_into_a_transparent_picture_keeps_the_color() {
    let mut renderer = renderer();
    let pixels = picture(&mut renderer, "Ä", Weight::Bold, 40.0, Clip::ALL);
    let mut partial = 0;
    for pixel in pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
    {
        assert_eq!(&pixel[..3], &COLOR[..3]);
        partial += usize::from(pixel[3] < 255);
    }
    assert!(partial > 10, "the edges are anti-aliased");
}

#[test]
fn a_second_frame_with_the_same_labels_shapes_and_rasterizes_nothing() {
    let mut renderer = renderer();
    let labels = ["Ä1", "Грань", "P1", "Ä1"];
    let frame = |renderer: &mut TextRenderer| {
        let mut pixels = blank();
        let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
        let mut baseline = 16.0_f32;
        for label in labels {
            let run = renderer.shape(label, Weight::Regular, 16.0);
            renderer.draw(&run, &mut canvas, 4.0, baseline, COLOR, Clip::ALL);
            baseline += 14.0;
        }
        pixels
    };
    let first = frame(&mut renderer);
    let after_first = renderer.stats();
    assert_eq!(
        after_first.shaped_runs, 3,
        "the repeated label is shaped once"
    );
    assert!(after_first.rasterized_glyphs > 0);
    let second = frame(&mut renderer);
    assert_eq!(renderer.stats(), after_first, "no shaping, no rasterizing");
    assert_eq!(first, second);
}

#[test]
fn invalid_sizes_and_empty_text_give_an_empty_run() {
    let mut renderer = renderer();
    for size in [
        0.0,
        -3.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        MAX_SIZE * 2.0,
        1.0e30,
    ] {
        let run = renderer.shape("Грань", Weight::Regular, size);
        assert!(run.is_empty(), "size {size}");
        assert_eq!(run.advance, 0.0);
    }
    assert!(renderer.shape("", Weight::Bold, 12.0).is_empty());
    assert_eq!(renderer.stats().shaped_runs, 0);
    let empty = Run::empty(Weight::Bold, 1.0);
    let mut pixels = blank();
    let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
    renderer.draw(&empty, &mut canvas, 0.0, 10.0, COLOR, Clip::ALL);
    assert_eq!(ink_pixels(&pixels), 0);
}

#[test]
fn odd_input_never_panics() {
    let mut renderer = renderer();
    let long = "Ag Ä ".repeat(20_000);
    for text in [
        "\u{0}\u{1}\n\t\r\u{7f}",
        "\u{200d}\u{fe0f}",
        "\u{0308}",
        long.as_str(),
        "😀 \u{10ffff}",
    ] {
        let run = renderer.shape(text, Weight::Regular, 12.0);
        let mut pixels = blank();
        let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
        renderer.draw(&run, &mut canvas, 1.0, 20.0, COLOR, Clip::ALL);
    }
}

/// A glyph that needs a bitmap above `MAX_BITMAP_SIDE` is not drawn, and the report says so:
/// the same run at a normal size reports every glyph drawn and none skipped, and a blank glyph
/// (a space) is neither. Fails when `draw` returns nothing about the dropped glyph.
#[test]
fn a_glyph_too_large_to_draw_is_reported_and_not_silently_dropped() {
    let mut renderer = renderer();
    let mut pixels = blank();
    let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
    let normal = renderer.shape("H ", Weight::Regular, 20.0);
    let report = renderer.draw(&normal, &mut canvas, 8.0, 50.0, COLOR, Clip::ALL);
    assert_eq!((report.drawn, report.skipped), (1, 0), "the space is blank");

    let huge = renderer.shape("H H", Weight::Regular, 3000.0);
    assert_eq!(huge.glyphs.len(), 3);
    let report = renderer.draw(&huge, &mut canvas, 8.0, 50.0, COLOR, Clip::ALL);
    assert_eq!(
        report.skipped, 2,
        "both capitals need more than 2048 pixels"
    );
    assert_eq!(report.drawn, 0);
}

#[test]
fn blank_glyphs_advance_without_ink_at_both_sizes_and_weights() {
    let mut renderer = renderer();
    let mut pixels = blank();
    for weight in Weight::ALL {
        for size in [20.0, 3000.0] {
            let run = renderer.shape(" ", weight, size);
            assert!(run.advance > 0.0);
            let mut canvas = Canvas::new(&mut pixels, WIDTH, HEIGHT).expect("fits");
            let report = renderer.draw(&run, &mut canvas, 8.0, 50.0, COLOR, Clip::ALL);
            assert_eq!((report.drawn, report.skipped), (0, 0));
            assert_eq!(ink_pixels(&pixels), 0);
        }
    }
}

#[test]
fn the_caches_stay_bounded() {
    let mut renderer = renderer();
    for number in 0..(crate::MAX_CACHED_RUNS + 50) {
        let run = renderer.shape(&format!("Ä{number}"), Weight::Regular, 12.0);
        assert!(!run.is_empty());
    }
    let shaped = renderer.stats().shaped_runs;
    assert_eq!(shaped, (crate::MAX_CACHED_RUNS + 50) as u64);
    // The first text was dropped when the cache filled up, so it is shaped again.
    renderer.shape("Ä0", Weight::Regular, 12.0);
    assert_eq!(renderer.stats().shaped_runs, shaped + 1);
    // A recent one is still there.
    renderer.shape("Ä0", Weight::Regular, 12.0);
    assert_eq!(renderer.stats().shaped_runs, shaped + 1);
}
