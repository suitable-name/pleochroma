//! Facts about the developer document on the color from photos.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{
    app_source::{self, source, sources},
    markdown::Page,
};
use pleochroma_editor::help::markdown::{Block, BlockKind, parse_chapter};
use pleochroma_rules::SlintTree;

/// The document, as the app folder names it.
const DOC: &str = "docs/alpha/rough-color-from-photos.md";

/// The headings the document holds, in this order, between others.
const HEADINGS: [&str; 19] = [
    "Rough Color from Photos",
    "What You Will Do",
    "What It Does and What It Cannot Do",
    "What You Need",
    "Capturing the Photos",
    "Opening the Wizard",
    "Step 1: Checklist",
    "Step 2: Photos",
    "Step 3: Calibration",
    "Step 4: Masks",
    "Step 5: Surfaces",
    "Step 6: Fit",
    "Step 7: Compare",
    "Step 8: Accept",
    "Reading the Result",
    "Using the Color in the Planner",
    "Checking Against Reality",
    "Troubleshooting",
    "Limitations",
];

/// The titles of the headings of `text`, leaving out what stands in code fences.
fn headings(text: &str) -> Vec<&str> {
    let mut fenced = false;
    text.lines()
        .filter_map(|line| {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                return None;
            }
            (!fenced && line.starts_with('#')).then(|| line.trim_start_matches('#').trim())
        })
        .collect()
}

#[test]
fn the_rough_color_document_is_whole_and_says_what_it_is() {
    let text = app_source::read(DOC);
    let found = headings(&text);
    let mut rest = found.iter();
    for wanted in HEADINGS {
        assert!(rest.any(|&title| title == wanted), "{wanted}: {found:?}");
    }
    assert!(
        found
            .iter()
            .all(|title| *title != "Next Steps" && !title.contains("Ametrine")),
        "{found:?}"
    );

    let page = Page::open(DOC);
    let flat = page.flat();
    assert!(
        flat.starts_with("# Rough Color from Photos This tool is alpha."),
        "{flat}"
    );
    for said in [
        "[Locating Inclusions from Photos](locating-inclusions-from-photos.md)",
        "The tilt curves of a zoned stone are computed with its zones",
    ] {
        assert!(flat.contains(said), "{said}");
    }
    for gone in [
        "older version",
        "every build",
        concat!("Planned Stone ", "Width"),
        "(Chapter ",
        "This manual",
    ] {
        assert!(!flat.contains(gone), "{gone}");
    }

    assert!(!app_source::read("README.md").contains("rough-color-from-photos"));
    assert!(
        manual::CHAPTERS
            .iter()
            .all(|chapter| !chapter.stem.contains("rough-color"))
    );
}

/// The wizard takes a new rig or alignment at once and asks first when work would go.
#[test]
fn the_wizard_text_says_that_rigs_arrive_at_once() {
    let section = Page::open(DOC).section("Step 1: Checklist");
    assert!(
        section.contains(
            "A rig you save and an alignment you accept there arrive here at once. If this \
             window already holds brush marks or a fit you have not accepted, it asks before it \
             uses the new alignment."
        ),
        "{section}"
    );
}

/// The two buttons that forget the frames of one kind are named as the row draws them.
#[test]
fn the_photos_step_of_the_document_names_the_two_buttons() {
    let section = Page::open(DOC).section("Step 2: Photos");
    assert!(
        section.contains("**Clear White** and **Clear Dark** forget the frames of one kind."),
        "{section}"
    );
    let row = source(concat!(
        "ui/components/rough_",
        "col",
        "our",
        "/photo_files_row.slint"
    ));
    for label in ["Clear White", "Clear Dark"] {
        assert!(
            row.code_and_strings().contains(&format!("\"{label}\"")),
            "{label}"
        );
    }
}

/// The document promises that a closed step says why in its hover note, and the step strip does.
#[test]
fn the_document_keeps_its_promise_about_closed_steps() {
    let page = Page::open(DOC);
    assert!(
        page.flat()
            .contains("a step you cannot open yet says why in its hover note")
    );
    let strip = source(concat!(
        "ui/components/rough_",
        "col",
        "our",
        "/step_strip.slint"
    ));
    assert!(strip.code().contains("reason: root.reasons[i];"));
    for file in sources("ui", "slint") {
        assert!(
            !file.code_and_strings().contains("finish the earlier steps first"),
            "{}",
            file.path()
        );
    }
}

/// The document states when Use Color replaces the material it made before.
#[test]
fn the_text_says_when_use_color_replaces_a_material() {
    let section = Page::open(DOC).section("Using the Color in the Planner");
    assert!(
        section.contains(
            "Pressing it again for the same plan and design replaces that material, unless \
             you edited it: an edited material is yours, and **Use Color** asks you to rename \
             it first."
        ),
        "{section}"
    );
}

/// The document states that the arrow of a plane turns it about the point it stands on.
#[test]
fn the_text_says_that_a_plane_turns_about_its_arrow() {
    let section = Page::open(DOC).section("Zones");
    assert!(
        section.contains(
            "A locked number has no handle. The tip of a plane's normal turns the plane about \
             the point the arrow stands on, so it needs the plane's offset unlocked too."
        ),
        "{section}"
    );
}

/// The button that clears the cache is described in the step whose page draws it.
#[test]
fn the_cache_button_is_described_in_the_step_that_shows_it() {
    let accept = source(concat!("ui/rough_", "col", "our", "_window/accept.slint"));
    let tree = SlintTree::new(&accept);
    let buttons: Vec<_> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|(id, block)| {
            block.kind == "RoughPill"
                && tree.bindings(*id).into_iter().any(|binding| {
                    binding.name == "text" && binding.value == "\"Clear Rough-Color Cache\""
                })
        })
        .map(|(id, _)| id)
        .collect();
    let [button] = buttons.as_slice() else {
        panic!("one Clear Rough-Color Cache button in the Accept step: {buttons:?}");
    };
    assert!(tree.ancestors(*button).into_iter().any(|id| {
        tree.blocks()[id].component.as_deref() == Some("ColourAcceptStep")
    }));
    assert!(pleochroma_rules::flat(tree.text(*button)).contains("root.clear_trace_cache();"));

    let window = source(concat!("ui/rough_", "col", "our", "_window.slint"));
    assert!(window.code_and_strings().contains(concat!(
        "import { ColourAcceptStep } from \"rough_", "col", "our", "_window/accept.slint\";"
    )));
    let mounted = SlintTree::new(&window);
    let steps: Vec<_> = mounted
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "ColourAcceptStep" && block.component.is_none())
        .map(|(id, _)| id)
        .collect();
    let [accept_step] = steps.as_slice() else {
        panic!("one mounted Accept step: {steps:?}");
    };
    let step = 7;
    assert_eq!(mounted.condition(*accept_step).as_deref(), Some("root.step == 7"));
    assert!(pleochroma_rules::flat(mounted.text(*accept_step))
        .contains("clear_trace_cache => { root.clear_trace_cache(); }"));

    let text = app_source::read(DOC);
    let start = format!("Step {}:", step + 1);
    let heading = headings(&text)
        .into_iter()
        .find(|title| title.starts_with(&start));
    assert_eq!(heading, Some("Step 8: Accept"));

    let page = Page::open(DOC);
    let accept = page.section("Step 8: Accept");
    assert!(
        accept.contains("**Clear Rough-Color Cache** deletes every cached trace"),
        "{accept}"
    );
    let fit = page.section("Start Fit and Refine Geometry");
    assert!(
        fit.contains("**Clear Rough-Color Cache** in the last step"),
        "{fit}"
    );
    assert!(!fit.contains("in the Fit step"), "{fit}");
}

#[test]
fn refine_geometry_is_a_paragraph_of_its_own() {
    let chapter = parse_chapter(&app_source::read(DOC));
    let starting = |start: &str| -> Vec<String> {
        chapter
            .blocks
            .iter()
            .map(Block::plain_text)
            .filter(|text| text.starts_with(start))
            .collect()
    };
    assert_eq!(starting("Refine Geometry moves").len(), 1);
    let traces = starting("Where the traces are stored.");
    assert_eq!(traces.len(), 1);
    assert!(!traces[0].contains("Refine Geometry"), "{}", traces[0]);
}

/// The color tiles, the menu item and the two poses have their drawn names, and the point about
/// Use Color is five paragraphs.
#[test]
fn the_rough_color_document_describes_use_color_as_it_is_drawn() {
    for (path, names) in [
        (
            "../../crates/pleochroma-editor/src/color_pattern/form.rs",
            &["Along c", "Across c"][..],
        ),
        (
            "ui/components/rough_planner/result_card.slint",
            &["Use Color", "Planner Pose", "Best Color"][..],
        ),
    ] {
        let literals = source(path).literals();
        for name in names {
            assert!(
                literals.iter().any(|literal| literal.text == *name),
                "{path}: {name}"
            );
        }
    }

    let section = Page::open(DOC).section("Using the Color in the Planner");
    for said in [
        "with an **Along c** and an **Across c** color tile",
        "**Use Color** in the **...** menu of a design card",
        "offers **Planner Pose** and **Best Color**",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for gone in [
        "**Colors** menu",
        "Along and Across",
        "on a design row",
        "Keep Planner Pose",
    ] {
        assert!(!section.contains(gone), "{gone}: {section}");
    }

    let chapter = parse_chapter(&app_source::read(DOC));
    let first = chapter
        .blocks
        .iter()
        .position(|block| {
            block
                .plain_text()
                .starts_with("Use Color in the ... menu")
        })
        .expect("the point about Use Color");
    assert_eq!(chapter.blocks[first].kind, BlockKind::ListItem);
    let more = chapter.blocks[first + 1..]
        .iter()
        .take_while(|block| block.indent == 1 && block.kind == BlockKind::Paragraph)
        .count();
    assert_eq!(more, 4);
    for block in &chapter.blocks[first..=first + more] {
        let length = block.plain_text().chars().count();
        assert!(length <= 1_400, "{length}: {}", block.plain_text());
    }
}
