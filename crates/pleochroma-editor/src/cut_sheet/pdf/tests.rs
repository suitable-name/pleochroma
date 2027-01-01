//! Unit tests of the PDF sheet's drawing helpers: sections across pages, two-line rows, breaking
//! and shrinking text. The text on a page is read back through the font's `ToUnicode` map.

use super::{
    test_reader::{Op, count, ops, pdf_ops},
    views::NOTE_PITCH,
    *,
};
use crate::{
    cut_sheet::{
        SectionLine, SheetDetails, SheetMaterials, VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH,
        render_vector_cut_views, scale::NOTE_PT, tests::round_brilliant_design,
    },
    ri_range::{RiSource, RiStatement},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;

/// The layout constants keep the value their plain expressions give, to the last bit: the
/// content width is the page less both margins, and the views grid starts a fraction of the
/// content width after the left margin.
#[test]
fn the_layout_constants_keep_their_values_to_the_last_bit() {
    assert_eq!(MARGINS.to_bits(), (2.0_f32 * MARGIN).to_bits());
    assert_eq!(
        CONTENT_WIDTH.to_bits(),
        2.0_f32.mul_add(-MARGIN, PAGE_WIDTH).to_bits()
    );
    // The constant is the sum of two rounded parts (a fused multiply-add would move the last
    // bit), so the expected value is built from the same two steps.
    let views_offset = 0.42_f32 * CONTENT_WIDTH;
    assert_eq!(VIEWS_X.to_bits(), (MARGIN + views_offset).to_bits());
    assert!((CONTENT_WIDTH - 554.4).abs() < 1e-3, "{CONTENT_WIDTH}");
}

/// `draw` on a measuring canvas, then on one that writes: what `draw` returned the second time
/// and the texts of each page.
fn drawn<R>(draw: impl Fn(&mut Canvas) -> R) -> (R, Vec<Vec<Op>>) {
    let mut first = Canvas::new().expect("the fonts open");
    draw(&mut first);
    let measured = first
        .into_parts()
        .expect("the first pass shows nothing the subsets lack")
        .1
        .embed()
        .expect("the subsets can be cut");
    let mut canvas = Canvas::with(measured);
    let result = draw(&mut canvas);
    let (pages, typesetter) = canvas
        .into_parts()
        .expect("the second pass shows what the first one did");
    let embedded = typesetter.embedded().expect("the fonts are cut");
    let pages = pages
        .into_iter()
        .map(|page| ops(&page.finish(), &embedded.texts))
        .collect();
    (result, pages)
}

/// Draw the same planned column as the sheet without its views or sections.
fn left_column(canvas: &mut Canvas, layout: &SheetLayout) -> (f32, bool) {
    let column = Column::measure(canvas, layout);
    column.draw_first(canvas);
    column.draw_continuations(canvas);
    (column.grid_bottom(), column.title_cut())
}

/// Whether some text of `page` is exactly `text`.
fn has(page: &[Op], text: &str) -> bool {
    page.iter().any(|op| op.text == text)
}

/// A section that starts near the foot of a page keeps its heading with its first tier, and
/// the rest continues on a new page under the heading and "(continued)".
#[test]
fn a_section_that_does_not_fit_continues_under_its_heading() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let lines = layout.pavilion_lines();
    // Room for the heading and one tier only.
    let (end, pages) = drawn(|canvas| draw_section(canvas, "Pavilion", &lines, BOTTOM - 70.0));
    assert!(end < BOTTOM);
    assert_eq!(pages.len(), 2);
    assert!(has(&pages[0], "Pavilion"));
    assert!(has(&pages[1], "Pavilion (continued)"));
}

/// A heading with no room for its first tier moves to the next page whole.
#[test]
fn a_heading_never_stands_alone_at_the_foot_of_a_page() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let lines = layout.crown_lines();
    let (_, pages) = drawn(|canvas| draw_section(canvas, "Crown", &lines, BOTTOM - 30.0));
    assert_eq!(pages.len(), 2);
    assert!(
        pages[0].iter().all(|op| !op.text.starts_with("Crown")),
        "the first page stays empty"
    );
    assert!(has(&pages[1], "Crown"));
}

/// A Design Data value on two lines adds one line pitch to its block for its second line, and
/// a line that does not fit its cell at the print minimum wraps and adds one more for each
/// further line: no text goes below [`MIN_PRINT_PT`]. At 6 pt the second line is wider than
/// its cell, so it wraps and the row grows by the lines it takes.
#[test]
fn a_two_line_value_wraps_at_the_print_minimum_and_grows_its_row() {
    let second = "(Pleochroma estimate; Sapphire 1.768)";
    let (flat, _) = drawn(|canvas| draw_design_row(canvas, 100.0, "RI range", "1.768 (Sapphire)"));
    let (tall, pages) = drawn(|canvas| {
        draw_design_row(canvas, 100.0, "RI range", &format!("1.63 and up\n{second}"))
    });
    assert!((flat - (100.0 + ROW_PITCH)).abs() < 1e-3, "{flat}");

    // The second line does not fit its cell in one line at the minimum.
    let room = cell_room(0.75);
    let mut canvas = Canvas::new().expect("the fonts open");
    assert!(canvas.width(second, Font::Regular, MIN_PRINT_PT) > room);

    // So it prints as several lines at the minimum, all of them in the cell and in order.
    let texts: Vec<&Op> = pages[0].iter().filter(|op| op.font == 0).collect();
    let at = texts
        .iter()
        .position(|op| op.text == "1.63 and up")
        .expect("the first line");
    let pieces: Vec<&Op> = texts[at + 1..]
        .iter()
        .take_while(|op| op.size < 10.0 + 1e-3 && (op.size - MIN_PRINT_PT).abs() < 1e-3)
        .copied()
        .collect();
    assert!(pieces.len() >= 2, "{} pieces", pieces.len());
    let joined: Vec<&str> = pieces.iter().map(|op| op.text.as_str()).collect();
    assert_eq!(joined.join(" "), second);
    for piece in &pieces {
        assert!(
            canvas.width(&piece.text, Font::Regular, piece.size) <= room + 0.01,
            "{:?} is wider than its cell",
            piece.text
        );
    }
    // The row is one line pitch taller for the second line and one more for each wrap.
    let lines = 1 + pieces.len();
    let expected = ((lines - 1) as f32).mul_add(LINE_PITCH, flat);
    assert!((tall - expected).abs() < 1e-3, "{tall} against {expected}");
    // No text of the page is below the print minimum.
    for op in pages.iter().flatten() {
        assert!(
            op.size >= MIN_PRINT_PT - 1e-3,
            "{:?} at {}",
            op.text,
            op.size
        );
    }
}

#[test]
fn index_lists_break_after_a_dash_and_words_after_a_space() {
    assert_eq!(break_units("96-24-48"), ["96-", "24-", "48"]);
    assert_eq!(break_units("Meet P1, P2"), ["Meet ", "P1, ", "P2"]);
    let mut canvas = Canvas::new().expect("the fonts open");
    let wrapped = wrap(
        &mut canvas,
        "95-01-11-13-23-25-35-37-47-49-59-61-71-73-83-85",
        Font::Regular,
        10.0,
        120.0,
    );
    assert!(wrapped.len() > 1, "{wrapped:?}");
    assert!(wrapped.iter().all(|line| !line.starts_with('-')));
    assert_eq!(
        wrapped.concat(),
        "95-01-11-13-23-25-35-37-47-49-59-61-71-73-83-85"
    );
    assert_eq!(wrap(&mut canvas, "", Font::Regular, 10.0, 100.0), [""]);
    // A unit longer than the width breaks between characters, and the pieces still spell it.
    let broken = wrap(
        &mut canvas,
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
        Font::Regular,
        10.0,
        30.0,
    );
    assert!(broken.len() > 1, "{broken:?}");
    for line in &broken {
        assert!(
            canvas.width(line, Font::Regular, 10.0) <= 30.0 + 1e-3,
            "{line:?} is wider than the width"
        );
    }
    assert_eq!(broken.concat(), "ABCDEFGHIJKLMNOPQRSTUVWXYZ");
}

/// A minus sign stays with the number it belongs to: a dash ends a unit only when a character
/// that is not whitespace stands before it. An index list still breaks after every dash.
#[test]
fn a_minus_sign_stays_with_its_number() {
    assert_eq!(break_units("tilt -41.5 deg"), ["tilt ", "-41.5 ", "deg"]);
    assert_eq!(break_units("96-24"), ["96-", "24"]);
    assert_eq!(break_units("-3"), ["-3"]);
}

/// A text shrunk to fit is measured to fit: at every width the returned size is either the
/// floor or a size at which the text is measured no wider than the width.
#[test]
fn a_shrunk_text_is_measured_to_fit_its_width() {
    let list = "95-01-11-13-23-25-35-37-47-49-59-61-71-73-83-85";
    let mut canvas = Canvas::new().expect("the fonts open");
    let mut checked = 0;
    for step in 0..=216 {
        let width = 0.37_f32.mul_add(step as f32, 150.0);
        assert!(width <= 230.0 + 1e-3, "{width}");
        let size = shrink_to_fit(
            &mut canvas,
            list,
            Font::Regular,
            ROW_FONT,
            MIN_INDEX_FONT,
            width,
        );
        if size > MIN_INDEX_FONT {
            let measured = canvas.width(list, Font::Regular, size);
            assert!(
                measured <= width,
                "at width {width}: the size {size} measures {measured}"
            );
            checked += 1;
        }
    }
    assert!(checked > 50, "{checked} widths shrunk above the floor");
}

/// A section line whose index list is shrunk above the index floor stays on one line; only a
/// list that reached the floor wraps.
#[test]
fn a_list_shrunk_above_the_floor_stays_on_one_line() {
    let mut canvas = Canvas::new().expect("the fonts open");
    let mut shrunk = 0;
    for count in 13..=20 {
        let indices = (1..=count)
            .map(|number| format!("{number:02}"))
            .collect::<Vec<_>>()
            .join("-");
        let line = SectionLine {
            code: "P1".to_string(),
            angle: "40.00\u{b0}".to_string(),
            indices,
            instruction: "Meet P1".to_string(),
            shaded: true,
            tool: false,
        };
        let (size, lines) = measured_indices(&mut canvas, &line);
        if size > MIN_INDEX_FONT {
            assert_eq!(lines.len(), 1, "{count} indices at {size} pt: {lines:?}");
            if size < ROW_FONT {
                shrunk += 1;
            }
        }
    }
    assert!(shrunk >= 1, "some lists shrink above the index floor");
}

#[test]
fn a_long_index_list_shrinks_before_it_wraps() {
    // Sixteen two-digit positions are about 231 pt at 10 pt, wider than the column.
    let list = "95-01-11-13-23-25-35-37-47-49-59-61-71-73-83-85";
    let mut canvas = Canvas::new().expect("the fonts open");
    let size = shrink_to_fit(
        &mut canvas,
        list,
        Font::Regular,
        ROW_FONT,
        MIN_INDEX_FONT,
        INDEX_WIDTH,
    );
    assert!((MIN_INDEX_FONT..ROW_FONT).contains(&size), "{size}");
    assert_eq!(
        wrap(&mut canvas, list, Font::Regular, size, INDEX_WIDTH).len(),
        1
    );
}

/// The layout constants are the derivations their docs give: the content width is the page
/// less both margins, and the views grid starts 42 % of the content width from the left margin.
#[test]
fn the_layout_constants_are_their_derivation() {
    assert!((MARGIN.mul_add(2.0, CONTENT_WIDTH) - PAGE_WIDTH).abs() < 1e-3);
    assert!((0.42_f32.mul_add(CONTENT_WIDTH, MARGIN) - VIEWS_X).abs() < 1e-3);
}

/// The views of `design` placed on the PDF page of `layout`, at the sheet's own scale.
fn placed_views(design: &Design, solved: &[SolvedTier], layout: &SheetLayout) -> [VectorView; 4] {
    render_vector_cut_views(
        design,
        solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        view_scale(layout).expect("the fonts open"),
    )
    .expect("the stone closes")
}

/// The round brilliant's design, solved masts and layout for `details`.
fn round_sheet(details: &SheetDetails) -> (Design, Vec<SolvedTier>, SheetLayout) {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), details)
        .expect("the solve fits");
    (design, solved, layout)
}

/// A title without a space or a dash breaks between its characters, and every line of it (and
/// every other bold line of the left column) stays inside the column.
#[test]
fn an_unbreakable_title_stays_inside_the_left_column() {
    let details = SheetDetails {
        title: "Portuguese_Cut_Modified_For_Quartz_v2".to_string(),
        ..SheetDetails::default()
    };
    let (_, _, layout) = round_sheet(&details);
    let (result, pages) = drawn(|canvas| left_column(canvas, &layout));
    let (bottom, title_cut) = result;
    assert!(!title_cut, "the title fits in the column's lines");
    assert!(bottom <= BOTTOM, "{bottom}");
    let mut measure = Canvas::new().expect("the fonts open");
    let bold: Vec<&Op> = pages[0].iter().filter(|op| op.font == 1).collect();
    assert!(
        bold.iter().any(|op| op.text.contains("Portuguese")),
        "the title is drawn"
    );
    for op in bold {
        let width = measure.width(&op.text, Font::Bold, op.size);
        assert!(op.x >= MARGIN - 0.01, "{:?} starts at {}", op.text, op.x);
        assert!(
            op.x + width <= MARGIN + LEFT_WIDTH + 0.01,
            "{:?} runs to {}",
            op.text,
            op.x + width
        );
    }
}

/// A long author and a long Design Data value shrink no lower than the print minimum, wrap at
/// it, and every line stays inside its cell's room around the cell's centre.
#[test]
fn a_long_author_and_a_long_material_wrap_inside_their_cells() {
    let mut design = round_brilliant_design();
    design.material.name = Some("Hand Mixed Lead Glass From The Workshop".to_string());
    design.material.refractive_index_override = Some(1.544);
    let solved = design.solve().expect("every tier is pinned");
    let author = "Alexandria Hartwell-Worthington the Third Senior";
    let details = SheetDetails {
        author: author.to_string(),
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve fits");
    let material = "1.544 (Hand Mixed Lead Glass From The Workshop)";
    assert_eq!(layout.design_data[0].1, material);
    let (_, pages) = drawn(|canvas| left_column(canvas, &layout));
    let mut measure = Canvas::new().expect("the fonts open");
    let author_centre = 0.25_f32.mul_add(LEFT_WIDTH, MARGIN);
    let value_centre = 0.75_f32.mul_add(LEFT_WIDTH, MARGIN);
    let mut author_pieces: Vec<&Op> = Vec::new();
    let mut value_pieces: Vec<&Op> = Vec::new();
    for op in &pages[0] {
        assert!(
            op.size >= MIN_PRINT_PT - 1e-3,
            "{:?} at {} pt",
            op.text,
            op.size
        );
        let width = measure.width(&op.text, Font::Regular, op.size);
        let centre_x = width.mul_add(0.5, op.x);
        if op.font == 0 && op.size < 10.0 - 1e-3 {
            if (centre_x - author_centre).abs() < 0.05 {
                author_pieces.push(op);
            } else if (centre_x - value_centre).abs() < 0.05 {
                value_pieces.push(op);
            }
        }
    }
    let author_room = LEFT_WIDTH / 2.0 - 6.0;
    assert!(
        author_pieces.len() >= 2,
        "the author wraps: {:?}",
        author_pieces
            .iter()
            .map(|op| op.text.as_str())
            .collect::<Vec<_>>()
    );
    for op in &author_pieces {
        let width = measure.width(&op.text, Font::Regular, op.size);
        assert!(
            width <= author_room + 0.01,
            "{:?} is wider than its room",
            op.text
        );
    }
    let squash = |text: &str| -> String { text.split_whitespace().collect() };
    let author_text: String = author_pieces.iter().map(|op| op.text.as_str()).collect();
    assert_eq!(squash(&author_text), squash(author));
    let value_room = cell_room(0.75);
    assert!(
        value_pieces.len() >= 2,
        "the material value wraps: {:?}",
        value_pieces
            .iter()
            .map(|op| op.text.as_str())
            .collect::<Vec<_>>()
    );
    for op in &value_pieces {
        let width = measure.width(&op.text, Font::Regular, op.size);
        assert!(
            width <= value_room + 0.01,
            "{:?} is wider than its room",
            op.text
        );
    }
    let joined = value_pieces
        .iter()
        .map(|op| op.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(joined, material);
}

/// No text of the whole sheet, the long RI second line included, is set below the print
/// minimum.
#[test]
fn no_text_of_the_sheet_is_set_below_six_points() {
    let mut design = round_brilliant_design();
    design.material.name = Some("Chrysoberyl".to_string());
    design.material.refractive_index_override = Some(1.746);
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        ri_range: Some(RiStatement {
            low: 1.63,
            high: None,
            source: RiSource::Estimate,
        }),
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve fits");
    assert!(
        layout.design_data[0]
            .1
            .contains("(Pleochroma estimate; Chrysoberyl 1.746)"),
        "{:?}",
        layout.design_data[0].1
    );
    let views = placed_views(&design, &solved, &layout);
    let (pdf, _) = sheet_pdf(
        &layout,
        move |_| Ok(views),
        Typesetter::new().expect("the fonts open"),
    )
    .expect("the fonts are cut");
    for op in pdf_ops(&pdf).iter().flatten() {
        assert!(
            op.size >= MIN_PRINT_PT - 1e-3,
            "{:?} is set at {} pt, below the print minimum",
            op.text,
            op.size
        );
    }
}

/// A note naming many unlabelled tiers wraps across the content width inside the page margins,
/// and the returned bottom is the bottom of its last line.
#[test]
fn a_long_unlabelled_note_wraps_inside_the_page() {
    let (design, solved, layout) = round_sheet(&SheetDetails::default());
    let mut views = placed_views(&design, &solved, &layout);
    views[0].unlabelled = (1..=40).map(|number| format!("P{number}")).collect();
    let (result, pages) = drawn(|canvas| draw_unlabelled_note(canvas, &views, 400.0));
    let ops = &pages[0];
    assert!(ops.len() > 1, "{} lines", ops.len());
    let mut measure = Canvas::new().expect("the fonts open");
    for op in ops {
        let width = measure.width(&op.text, Font::Regular, op.size);
        assert!(op.x >= MARGIN - 0.01, "{:?} starts at {}", op.text, op.x);
        assert!(
            op.x + width <= PAGE_WIDTH - MARGIN + 0.01,
            "{:?} runs to {}",
            op.text,
            op.x + width
        );
    }
    let joined = ops
        .iter()
        .map(|op| op.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(joined.contains("P1,"), "{joined}");
    assert!(joined.contains("P40."), "{joined}");
    let expected = NOTE_PITCH.mul_add((ops.len() - 1) as f32, 400.0 + NOTE_PT + 6.0);
    assert!(
        (result - expected).abs() < 1e-3,
        "{result} against {expected}"
    );
}

/// The views may reach the bottom margin. The note moves to the next page
/// and leaves the comments below its last line on that same page.
#[test]
fn the_unlabelled_note_continues_above_the_comments() {
    let (design, solved, layout) = round_sheet(&SheetDetails::default());
    let mut views = placed_views(&design, &solved, &layout);
    for view in &mut views {
        view.unlabelled.clear();
    }
    let codes: Vec<_> = (1..=80).map(|number| format!("P{number}")).collect();
    views[0].unlabelled.clone_from(&codes);
    let (bottom, pages) = drawn(|canvas| {
        let bottom = draw_unlabelled_note(canvas, &views, BOTTOM - 1.0);
        draw_comments(canvas, &["After the note".to_string()], bottom);
        bottom
    });
    assert_eq!(pages.len(), 2);
    assert!(pages[0].is_empty());
    let page = &pages[1];
    let at = page
        .iter()
        .position(|op| op.text == "Comments")
        .expect("heading");
    assert!(at > 1, "the note wraps");
    let lines = &page[..at];
    let text = lines
        .iter()
        .map(|op| op.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        text,
        format!(
            "Not labelled in the drawings, too small: {}.",
            codes.join(", ")
        )
    );
    for op in page {
        assert!((MARGIN..=BOTTOM).contains(&op.y), "{} at {}", op.text, op.y);
    }
    let last = Canvas::flip(lines[at - 1].y);
    assert!(last < bottom && bottom < Canvas::flip(page[at].y));
    assert!(has(&page[at..], "After the note"));
}

/// One section line whose instruction is 600 words: its row is taller than a page.
fn tall_line() -> SectionLine {
    let instruction = (0..600)
        .map(|index| format!("word{index}"))
        .collect::<Vec<_>>()
        .join(" ");
    SectionLine {
        code: "P1".to_string(),
        angle: "40.00\u{b0}".to_string(),
        indices: "96-12".to_string(),
        instruction,
        shaded: true,
        tool: false,
    }
}

/// A row taller than a whole page breaks between its text lines: the first page holds the
/// heading and the lines that fit, the next page starts with the continued heading, and no
/// baseline falls below the page's text area.
#[test]
fn a_row_taller_than_a_page_breaks_between_its_lines() {
    let line = tall_line();
    let (_, pages) =
        drawn(|canvas| draw_section(canvas, "Pavilion", std::slice::from_ref(&line), MARGIN));
    assert_eq!(pages.len(), 2, "{} pages", pages.len());
    assert!(has(&pages[0], "Pavilion"));
    assert!(pages[0].iter().any(|op| op.text.starts_with("word")));
    assert_eq!(pages[1][0].text, "Pavilion (continued)");
    for op in pages.iter().flatten() {
        assert!(
            op.y >= MARGIN - 0.01,
            "{:?} has its baseline at {}",
            op.text,
            op.y
        );
    }
    let spoken: Vec<&str> = pages
        .iter()
        .flatten()
        .filter(|op| op.text.starts_with("word"))
        .map(|op| op.text.as_str())
        .collect();
    assert_eq!(spoken.join(" "), line.instruction);
}

/// A concave tier's facet line and tool line are one group: with an instruction of 600 words
/// the group is taller than a page, the facet line breaks between its text lines across pages,
/// the tool line follows the facet's last instruction line on the last page, and no baseline
/// falls below the page's text area.
#[test]
fn a_concave_group_taller_than_a_page_keeps_its_tool_line_after_its_facet_line() {
    let facet = tall_line();
    let tool = SectionLine {
        code: "C1".to_string(),
        angle: "+10.00\u{b0}".to_string(),
        indices: "0.40 0.00 0.00".to_string(),
        instruction: "D/W = 0.400, reciprocating".to_string(),
        shaded: true,
        tool: true,
    };
    let lines = [facet.clone(), tool];
    let (_, pages) = drawn(|canvas| draw_section(canvas, "Pavilion", &lines, MARGIN));
    assert!(pages.len() >= 2, "{} pages", pages.len());
    for op in pages.iter().flatten() {
        assert!(
            op.y >= MARGIN - 0.01,
            "{:?} has its baseline at {}",
            op.text,
            op.y
        );
    }
    let spoken: Vec<&str> = pages
        .iter()
        .flatten()
        .filter(|op| op.text.starts_with("word"))
        .map(|op| op.text.as_str())
        .collect();
    assert_eq!(spoken.join(" "), facet.instruction);
    let last_page = pages.len() - 1;
    let tool_page = pages
        .iter()
        .position(|page| page.iter().any(|op| op.text == "C1"))
        .expect("the tool line is drawn");
    assert_eq!(tool_page, last_page, "the tool line is on the last page");
    let tool_at = pages[tool_page]
        .iter()
        .position(|op| op.text == "C1")
        .expect("the tool line's code is on the last page");
    assert!(
        pages[tool_page][tool_at..]
            .iter()
            .any(|op| op.text == "D/W = 0.400, reciprocating"),
        "the tool line's fields follow its code"
    );
    let (word_page, word_at, word_y) = pages
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, page)| {
            page.iter()
                .rposition(|op| op.text.starts_with("word"))
                .map(|at| (index, at, page[at].y))
        })
        .expect("the facet's instruction is drawn");
    assert!(
        word_page < tool_page || (word_at < tool_at && word_y > pages[tool_page][tool_at].y),
        "the tool line comes after the facet's last instruction line"
    );
}

/// A section that starts at the top of a page draws its heading there without starting another
/// page, even when its first row is taller than a page.
#[test]
fn a_heading_at_the_top_of_a_page_does_not_start_another() {
    let line = tall_line();
    let (_, pages) =
        drawn(|canvas| draw_section(canvas, "Pavilion", std::slice::from_ref(&line), MARGIN));
    assert!(
        has(&pages[0], "Pavilion"),
        "the heading stands at the top of the first page"
    );
    assert!(
        pages[0].iter().any(|op| op.text.starts_with("word")),
        "the first lines of the row follow the heading on the same page"
    );
}

/// The Comments heading keeps with the first comment line: at the foot of a page it moves to
/// the next page together with that line.
#[test]
fn the_comments_heading_moves_with_its_first_line() {
    let comments = ["One line.".to_string()];
    let (_, pages) = drawn(|canvas| draw_comments(canvas, &comments, BOTTOM - 10.0));
    assert_eq!(pages.len(), 2, "{} pages", pages.len());
    assert!(
        !has(&pages[0], "Comments"),
        "no heading at the foot of page 0"
    );
    assert!(has(&pages[1], "Comments"));
    assert!(has(&pages[1], "One line."));
}

/// A title too tall for the left column is cut to the lines that fit: its last line ends with
/// "…", the column ends inside the page, and the whole title is printed under Comments.
#[test]
fn a_title_too_long_for_the_page_is_cut_and_kept_in_the_comments() {
    let details = SheetDetails {
        title: "WWWW ".repeat(600),
        ..SheetDetails::default()
    };
    let (design, solved, layout) = round_sheet(&details);
    let ((bottom, title_cut), pages) = drawn(|canvas| left_column(canvas, &layout));
    assert!(
        title_cut,
        "a title of 3,000 wide characters does not fit the left column"
    );
    assert!(
        bottom <= BOTTOM,
        "the left column ends inside the page: {bottom}"
    );
    let titles: Vec<&Op> = pages[0]
        .iter()
        .filter(|op| op.font == 1 && op.text.starts_with('W'))
        .collect();
    let last = titles.last().expect("the title's kept lines are drawn");
    assert!(last.text.ends_with('…'), "{:?}", last.text);
    let views = placed_views(&design, &solved, &layout);
    let (pdf, _) = sheet_pdf(
        &layout,
        move |_| Ok(views),
        Typesetter::new().expect("the fonts open"),
    )
    .expect("the fonts are cut");
    let texts: Vec<String> = pdf_ops(&pdf)
        .into_iter()
        .flatten()
        .map(|op| op.text)
        .collect();
    assert!(
        texts.iter().any(|text| text.starts_with("Title: ")),
        "the whole title is printed under Comments"
    );
}

/// The heading height constants are exactly what the heading functions add from their `y` to
/// the top of the first row.
#[test]
fn the_heading_height_constants_are_what_the_headings_add() {
    let mut canvas = Canvas::new().expect("the fonts open");
    let after_section = section_heading(&mut canvas, "Pavilion", 0.0);
    assert!(
        (after_section - HEADING_HEIGHT).abs() < 1e-6,
        "{after_section} against {HEADING_HEIGHT}"
    );
    let after_block = block_heading(&mut canvas, "Comments", MARGIN, LEFT_WIDTH, 0.0);
    assert!(
        (after_block - COMMENTS_HEADING).abs() < 1e-6,
        "{after_block} against {COMMENTS_HEADING}"
    );
}

/// The views grid is drawn with its frame as one rectangle and then the two dividers: the
/// content holds one `re` and two `l` path operators, so no corner of the frame is two
/// butt-capped strokes.
#[test]
fn the_views_frame_is_one_rectangle() {
    let (design, solved, layout) = round_sheet(&SheetDetails::default());
    let mut views = placed_views(&design, &solved, &layout);
    for view in &mut views {
        view.lines.clear();
        view.labels.clear();
    }
    let mut canvas = Canvas::new().expect("the fonts open");
    draw_views(&mut canvas, &views, 400.0);
    let (mut pages, _) = canvas
        .into_parts()
        .expect("the measuring pass writes no text");
    assert_eq!(pages.len(), 1);
    let bytes = pages.remove(0).finish();
    let stream = String::from_utf8_lossy(&bytes);
    assert_eq!(count(&bytes, b" re\n"), 1, "{stream}");
    assert_eq!(count(&bytes, b" l\n"), 2, "{stream}");
}
