//! The printed layout's print rules, the screen-only bar and the screen sheet look.

use super::*;

/// The print rules set US Letter with the template's margins, print the grey bands, and keep a
/// tier's lines together.
#[test]
fn the_print_rules_set_letter_and_keep_tiers_together() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(html.contains("@page { size: letter; margin: 0.4in; }"));
    assert!(html.contains("print-color-adjust: exact;"));
    assert!(html.contains("table.rows tr.shaded td { background: #d9d9d9; }"));
    assert!(html.contains("table.rows tbody { break-inside: avoid; page-break-inside: avoid; }"));
}

// ---- Screen view and additional information ----------------------------------------------

/// The screen-only bar (the heading, then "Cutting instructions · Pleochroma") comes right after
/// `<body>`, before the template's `<main>` and outside it, so the printed template is unchanged.
#[test]
fn the_screen_bar_is_outside_the_template() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Bar & Co".to_string(),
        ..SheetDetails::default()
    };
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let bar = "<header class=\"screen-bar\"><span class=\"bar-title\">Bar &amp; Co</span>\
               <span class=\"bar-what\">Cutting instructions \u{b7} Pleochroma</span></header>";
    positions_in_order(
        &html,
        &[
            "<body>\n",
            bar,
            "<main class=\"template\">",
            "</main>",
            "<section class=\"extra\">",
        ],
    );
    assert_eq!(html.matches("<header").count(), 1);
    let template = html
        .split("<main class=\"template\">")
        .nth(1)
        .and_then(|rest| rest.split("</main>").next())
        .expect("the template");
    assert!(!template.contains("screen-bar"), "{template}");
    assert!(!template.contains("Pleochroma"), "{template}");
}

/// On screen every printed page is a white Letter sheet with a shadow on a grey ground; the print
/// rules hide the screen bar and take the sheet look away again (white, no shadow, no padding, no
/// minimum height), so the printout is the plain Letter pages with the `@page` margins.
#[test]
fn print_hides_the_screen_only_parts() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    let (screen, print) = html
        .split_once("@media print {")
        .expect("the sheet has print rules");
    let print = print
        .split("</style>")
        .next()
        .expect("the stylesheet closes");
    for rule in [
        "header.screen-bar {",
        "main.template, section.extra {",
        "width: 8.5in; min-height: 11in;",
        "box-shadow: 0 1px 3px",
        "background: #e5e7eb;",
    ] {
        assert!(screen.contains(rule), "screen rule {rule}");
    }
    for rule in [
        "header.screen-bar { display: none; }",
        "body { margin: 0; padding: 0; background: #ffffff; }",
        "width: auto; min-height: 0; margin: 0; padding: 0; background: #ffffff; box-shadow: none;",
    ] {
        assert!(print.contains(rule), "print rule {rule}\n{print}");
    }
    // The additional information still starts a printed page of its own.
    assert!(html.contains("section.extra { break-before: page; page-break-before: always; }"));
}
