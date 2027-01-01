//! The printed views measure their text with the font the sheet prints it in: the box of
//! a label comes from the shaped run, a label too wide for its facet by that width goes to a
//! leader, and every text carries its string and weight for the sheet to draw.

use super::{
    sizes::{Measurer, TEXT_WEIGHT, TextSizes},
    tests::{
        TEST_POINTS_PER_UNIT, config, draw_pieces, layout_of, octahedron, pentalume,
        pentalume_config, print, square, style_of,
    },
    *,
};
use pleochroma_text::TextRenderer;

/// The names the box test measures: Latin, Latin with an umlaut and Cyrillic.
const SAMPLES: [&str; 4] = ["G1", "W10", "Ä1", "Грань"];

/// The width per character, in ems, that the printed views assumed before they measured real
/// text. It is here only to build a facet that this estimate would hold the label in.
const OLD_EM_PER_CHAR: f32 = 0.62;

/// The tolerance of comparing two numbers that come from the same shaping.
const SAME: f32 = 1e-4;

/// The box of a label is at least as wide as the advance of its shaped run and at
/// most one drawing unit wider, at every size the views use, for Latin, an umlaut and Cyrillic.
/// The baseline is half the font's cap height below the centre. Fails when the box comes from an
/// estimate per character: `G1` and `W10` are wider than that, `Ä1` and `Грань` are not within a
/// unit of it.
#[test]
fn a_label_box_is_as_wide_as_the_shaped_run_and_at_most_one_unit_wider() {
    let mut measurer = Measurer::new().expect("the font opens");
    let mut renderer = TextRenderer::new().expect("the font opens");
    for text in SAMPLES {
        for size in [12.0_f32, 17.92, 40.0] {
            let run = renderer.shape(text, TEXT_WEIGHT, size);
            let label = measurer.measure(text, size).label(text, (100.0, 100.0));
            let at = format!("{text} at {size}");
            assert!(run.advance > 0.0, "{at}: the run has a width");
            assert!((label.advance - run.advance).abs() < SAME, "{at}");
            assert!(
                label.box_width >= run.advance,
                "{at}: box {} < advance {}",
                label.box_width,
                run.advance
            );
            assert!(
                label.box_width <= run.advance + 1.0,
                "{at}: box {} > advance {} + 1",
                label.box_width,
                run.advance
            );
            assert!(
                (label.baseline_drop - run.cap_height / 2.0).abs() < SAME,
                "{at}"
            );
            assert!(
                label.box_height > run.cap_height,
                "{at}: the box is taller than the capitals"
            );
            assert_eq!(label.weight, TEXT_WEIGHT, "{at}");
            assert_eq!(label.text, text, "{at}");
        }
    }
}

/// A label that fits its facet by an estimate of 0.62 em per character but is
/// wider than the facet by its real width goes to a leader. `W10` is wider than three average
/// characters; the facet is as wide as the midpoint of the estimate and the real width. On a side
/// view the full size is the only one tried, so the label cannot shrink into the facet. Fails
/// when the width is estimated: the label then sits inside.
#[test]
fn a_label_that_fitted_by_the_estimate_but_not_by_the_real_width_goes_to_a_leader() {
    let sizes = TextSizes::new(560.0, 600.0, TEST_POINTS_PER_UNIT);
    let text = "W10";
    let measure = Measurer::new()
        .expect("the font opens")
        .measure(text, sizes.full);
    let real = measure.half.0 * 2.0;
    let estimate = OLD_EM_PER_CHAR * sizes.full * 3.0;
    assert!(
        real > estimate + 1.0,
        "the premise: real {real}, estimate {estimate}"
    );
    let side = f32::midpoint(real, estimate);
    assert!(
        measure.half.1 * 2.0 < side,
        "the label is low enough to fit by its height"
    );
    let drawn = draw_pieces(
        &[square(0, 200.0, 200.0, side)],
        &layout_of(PanelKind::Profile),
        &config(),
        &style_of(&[text]),
        &print(),
    )
    .expect("finite");
    assert_eq!(drawn.leaders.len(), 1, "{:?}", drawn.view.labels);
    let labels: Vec<&VectorLabel> = drawn
        .view
        .labels
        .iter()
        .filter(|l| l.text == text)
        .collect();
    assert_eq!(labels.len(), 1, "{labels:?}");
    let on_the_facet = (200.0..=200.0 + side).contains(&labels[0].x)
        && (200.0..=200.0 + side).contains(&labels[0].y);
    assert!(!on_the_facet, "{:?} sits on the facet", labels[0]);
    assert_eq!(
        labels[0], &drawn.leaders[0].label,
        "the one label is the leader's"
    );
}

/// Every text of a view carries its string and weight, the advance and box of the run it
/// was measured with, and the SVG names the family of `pleochroma-text` and no other font.
#[test]
fn every_text_names_its_string_weight_and_font() {
    let Some((mesh, style, tiers)) = pentalume() else {
        return;
    };
    let views = render_vector_views(&mesh, &pentalume_config(), &style, &tiers).expect("views");
    let mut renderer = TextRenderer::new().expect("the font opens");
    let mut checked = 0;
    for view in &views {
        let svg = view_to_svg(view);
        assert!(
            svg.contains(&format!("font-family=\"{FAMILY}, sans-serif\"")),
            "{}",
            view.caption
        );
        assert!(!svg.contains("Helvetica"), "{}", view.caption);
        for label in view
            .labels
            .iter()
            .chain(std::iter::once(&view.caption_label))
        {
            let run = renderer.shape(&label.text, label.weight, label.size);
            let at = format!("{}: {}", view.caption, label.text);
            assert_eq!(label.weight, Weight::Regular, "{at}");
            assert!((label.advance - run.advance).abs() < SAME, "{at}");
            assert!(label.box_width >= label.advance, "{at}");
            assert!(
                (label.baseline_drop - run.cap_height / 2.0).abs() < SAME,
                "{at}"
            );
            checked += 1;
        }
    }
    // Every text of every view was visited, and there are many (the library Pentalume prints 81;
    // an earlier fixture printed more than 100), so the loop cannot pass on a handful.
    let expected: usize = views.iter().map(|view| view.labels.len() + 1).sum();
    assert_eq!(checked, expected, "every text was checked");
    assert!(checked >= 60, "{checked} texts");
}

/// Names with an umlaut and with Cyrillic letters are measured by their glyphs (a box
/// wider than the number of characters would give for a plain digit) and written to the SVG
/// unchanged, and the views still label every facet they show.
#[test]
fn non_ascii_labels_are_measured_and_written_unchanged() {
    let names: Vec<String> = (0..8)
        .map(|i| {
            if i % 2 == 0 {
                "Ä1".to_string()
            } else {
                "Грань".to_string()
            }
        })
        .collect();
    let style = DiagramStyle {
        facet_labels: names,
        ..DiagramStyle::default()
    };
    let views = render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    let crown = &views[0];
    let mut renderer = TextRenderer::new().expect("the font opens");
    for text in ["Ä1", "Грань"] {
        let label = crown
            .labels
            .iter()
            .find(|label| label.text == text)
            .unwrap_or_else(|| panic!("the crown prints {text}"));
        let run = renderer.shape(text, label.weight, label.size);
        assert!(label.box_width >= run.advance, "{text}");
        assert!(
            view_to_svg(crown).contains(&format!(">{text}</text>")),
            "{text}"
        );
    }
}

/// One measurer shapes a text once per size: measuring it again, as the full and the
/// smaller size of every spot do, costs no shaping.
#[test]
fn the_same_text_at_the_same_size_is_shaped_once() {
    let mut measurer = Measurer::new().expect("the font opens");
    let first = measurer.measure("W10", 17.92);
    let shaped = measurer.shaped_runs();
    assert_eq!(shaped, 1);
    assert_eq!(measurer.measure("W10", 17.92), first);
    assert_eq!(measurer.shaped_runs(), shaped);
    measurer.measure("W10", 12.0);
    assert_eq!(measurer.shaped_runs(), shaped + 1);
}
