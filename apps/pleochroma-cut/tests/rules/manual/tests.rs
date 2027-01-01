//! Tests of the manual against the program, and of the judges on written samples.

use std::sync::OnceLock;

use pleochroma_cut::gui::help::manual::{self, CONTENTS_STEM, ManualChapter};
use pleochroma_cut_test_support::app_source::{self, source, sources};
use pleochroma_rules::{Breach, Scan, SlintTree, SourceText, TECHNICAL, retired_in, uncovered};

use super::{
    MANUAL_ADVANCED, MANUAL_HEADING, MANUAL_NAME, MANUAL_QUOTE, MANUAL_REFERENCE,
    LIBRARY_HEADER_INSTRUCTIONS, LIBRARY_HEADER_NAME, MANUAL_SPECIAL_BUILD, MANUAL_SPOKEN_NAME,
    RETIRED_NAME, control_breaches, names_library_header_icon,
    marks::{Kind, Mark, marks},
    quote_breaches, reference_breaches,
    retired_names::{ALLOWED, app_breaches, read_texts},
    screen_names::{Found, ScreenNames},
    shape::{contents_problems, heading_lines, heading_problem, shape_breaches},
    special_build_breaches, speaks_of_other_apps, OTHER_APPS,
};
use crate::known::assert_known;

/// The names of the program.
fn screen() -> &'static ScreenNames {
    static SCREEN: OnceLock<ScreenNames> = OnceLock::new();
    SCREEN.get_or_init(ScreenNames::read)
}

/// The names of the phone and the web app.
fn other_apps() -> &'static ScreenNames {
    static OTHERS: OnceLock<ScreenNames> = OnceLock::new();
    OTHERS.get_or_init(ScreenNames::of_phone_and_web)
}

/// No name at all, for the samples that speak of the desktop alone.
fn no_names() -> ScreenNames {
    ScreenNames::from_sources(&[], &[])
}

/// The marks of the whole manual and what `judge` finds in them.
fn judged(
    judge: impl Fn(&ManualChapter, &str, &[Mark]) -> Vec<Breach>,
) -> (Vec<Mark>, Vec<Breach>) {
    let mut read = Vec::new();
    let mut breaches = Vec::new();
    for (chapter, embedded) in manual::chapters().iter().zip(manual::CHAPTERS) {
        let found = marks(chapter);
        breaches.extend(judge(chapter, embedded.source, &found));
        read.extend(found);
    }
    (read, breaches)
}

fn count(marks: &[Mark], kind: Kind) -> usize {
    marks.iter().filter(|mark| mark.kind == kind).count()
}

/// Fails with every breach of `rule`: the manual has none.
fn assert_none(rule: &str, breaches: &[Breach]) {
    let found: Vec<String> = breaches
        .iter()
        .filter(|hit| hit.rule == rule)
        .map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text))
        .collect();
    assert_eq!(found, [] as [String; 0], "{rule}");
}

fn controls() -> (Vec<Mark>, Vec<Breach>) {
    judged(|chapter, source, marks| {
        control_breaches(screen(), other_apps(), chapter, source, marks)
    })
}

/// Pins that a bold name in the manual is a text that the program draws.
#[test]
fn every_control_the_manual_names_is_drawn_on_screen() {
    let (read, breaches) = controls();
    assert!(read.len() > 3_000, "only {} marks", read.len());
    assert_none(MANUAL_NAME, &breaches);
    assert_none(MANUAL_SPOKEN_NAME, &breaches);
    assert_the_library_header_instructions_identify_the_icon();
}

/// The two instructions locate a three-dot button in the library design header by its
/// accessible name. Each leads to a different visible item of that button's menu.
fn assert_the_library_header_instructions_identify_the_icon() {
    assert_eq!(screen().find(LIBRARY_HEADER_NAME), Found::SpokenOnly);

    let header = source("ui/components/detail_header_actions.slint");
    let tree = SlintTree::new(&header);
    let labeled = |kind, property, label| {
        let quoted = format!("\"{label}\"");
        tree.blocks()
            .iter()
            .enumerate()
            .find(|(id, block)| {
                block.kind == kind && tree.bindings(*id).into_iter().any(|binding| {
                    binding.name == property && binding.value == quoted
                })
            })
            .map(|(id, _)| id)
            .expect("the named header control")
    };
    let button = labeled("HeaderAction", "label", LIBRARY_HEADER_NAME);
    assert!(tree.bindings(button).into_iter().any(|binding| {
        binding.name == "icon" && binding.value == "@image-url(\"../icons/more.svg\")"
    }));
    assert!(tree.code(button).contains("more_popup.show()"));
    let button_definition = tree.blocks().iter()
        .position(|block| block.component.as_deref() == Some("HeaderAction"))
        .expect("the header icon button");
    assert!(tree.bindings(button_definition).into_iter().any(|binding| {
        binding.name == "accessible-label" && binding.value == "root.label"
    }));
    assert!(app_source::read("docs/manual/02-catalogue-and-viewing.md")
        .contains("the **...** button is announced as More Actions."));

    let chapters = manual::chapters();
    for instruction in LIBRARY_HEADER_INSTRUCTIONS {
        let item = labeled("KitMenuItem", "text", instruction.item);
        assert!(
            tree.ancestors(item).into_iter().any(|id| {
                let block = &tree.blocks()[id];
                block.kind == "PopupWindow" && block.name == "more-popup"
            }),
            "{}",
            instruction.item
        );
        let chapter = chapters.iter().find(|chapter| chapter.stem == instruction.stem)
            .expect("the chapter with the header instruction");
        let read = marks(chapter);
        let matching = read.iter().filter(|mark| {
            mark.kind == Kind::Control && names_library_header_icon(chapter, mark, &read)
        }).count();
        assert_eq!(matching, 1, "{}", instruction.stem);
    }
}

/// Pins that a reader of the Simple interface is told that a control is an Advanced one.
#[test]
fn a_control_of_the_advanced_interface_is_marked_so() {
    assert_none(MANUAL_ADVANCED, &controls().1);
}

/// Pins that a quoted text is one the program can show.
#[test]
fn every_quoted_text_of_the_manual_is_a_text_of_the_program() {
    let (read, breaches) = judged(|chapter, source, marks| {
        quote_breaches(screen(), other_apps(), chapter, source, marks)
    });
    let quotes = count(&read, Kind::Quote);
    assert!(quotes > 1_000, "only {quotes} quotes");
    assert_none(MANUAL_QUOTE, &breaches);
}

/// Pins that "Chapter N" exists and that a quoted heading is a heading of that chapter.
#[test]
fn every_chapter_reference_names_a_real_chapter_and_heading() {
    let (read, breaches) = judged(|chapter, source, marks| {
        reference_breaches(manual::chapters(), chapter, source, marks)
    });
    let references = count(&read, Kind::Reference);
    assert!(references > 300, "only {references} references");
    assert_none(MANUAL_REFERENCE, &breaches);
}

const ROW: &str = r#"command("x", "Copy Cutting Instructions", Category::File,
    "cutting schedule copy", Some("Ctrl+K"), NONE, run)"#;
const STEPS_ROW: &str = r#"command("x", "Copy Cutting Instructions", Category::File,
    "schedule steps", None, NONE, run)"#;

/// A file, its text, and the old names a user reads in it.
const READ_CASES: &[(&str, &str, &[&str])] = &[
    (
        "a.slint",
        r#"text: "Copy Cutting Schedule";"#,
        &["Schedule"],
    ),
    ("a.rs", r#"start_thread("export-schedule", run)"#, &[]),
    ("a.slint", r#"text: "from schedule";"#, &["schedule"]),
    ("a.slint", "// Copy Cutting Schedule", &[]),
    (
        "a.slint",
        r#"text: "Edit Instructions as Text...";"#,
        &["Edit Instructions as Text"],
    ),
    ("src/gui/commands/table.rs", ROW, &[]),
    ("src/gui/other.rs", ROW, &["schedule"]),
    ("src/gui/commands/table.rs", STEPS_ROW, &[]),
    ("a.rs", r#"tracing::warn!("no thumbnail");"#, &[]),
    ("a.rs", r#"let a = "a Thumbnail";"#, &["Thumbnail"]),
];

/// The text after Cancel Solve is one constant of the editor crate, so no file of the app
/// writes it, and nothing calls a cancelled solve abandoned.
#[test]
fn cancel_is_worded_in_one_place() {
    // Put together here, so that no file of the app's sources holds them.
    let sentence = concat!("Solve cancelled. ", "Press Solve");
    let old = concat!("Solve ", "abandoned");
    for file in sources("src/", "rs") {
        let text = file.code_and_strings();
        assert!(!text.contains(sentence), "{}", file.path());
        assert!(!text.contains(old), "{}", file.path());
    }
}

/// Pins that what a user reads uses the one name of a thing, and which strings count as read.
#[test]
fn no_text_uses_a_retired_name() {
    let (open, problems) = uncovered(&app_breaches(), &[], ALLOWED);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_known(RETIRED_NAME, &open);

    for &(path, text, expected) in READ_CASES {
        let source = SourceText::new(path, text).unwrap_or_else(|| panic!("read {path}"));
        let found: Vec<_> = read_texts(&source)
            .iter()
            .flat_map(|(_, text)| retired_in(text))
            .map(|retired| retired.old)
            .collect();
        assert_eq!(found, expected, "{path}: {text}");
    }

    // A permission for an identifier that is gone would let the next one pass.
    for technical in TECHNICAL {
        let held = source(&format!("../../{}", technical.place))
            .literals()
            .iter()
            .any(|literal| literal.text == technical.literal);
        assert!(held, "{}: {}", technical.place, technical.literal);
    }
}

/// A text, and the number of places of it that name a feature of a special build.
const SPECIAL_BUILD_CASES: &[(&str, usize)] = &[
    ("The **Path Cache** box", 1),
    ("the path cache", 1),
    ("Adaptive sampling stops", 1),
    ("the path\ncache folder", 1),
    ("Path Cache and Adaptive Sampling", 2),
    ("`--path-cache` keeps light paths", 0),
    ("``path cache``", 0),
    ("a build with the `adaptive-sampling` feature", 1),
    ("`physical-color`", 1),
    ("The cache of the shaders", 0),
    ("", 0),
];

/// Pins that the manual describes only what the shipped program draws.
#[test]
fn the_manual_names_no_feature_of_a_special_build() {
    for &(text, expected) in SPECIAL_BUILD_CASES {
        assert_eq!(special_build_breaches("sample", text).len(), expected, "{text}");
    }
    let wrapped = special_build_breaches("sample", "the path\ncache folder");
    assert_eq!(wrapped.iter().map(|hit| hit.line).collect::<Vec<_>>(), [1]);

    let breaches: Vec<Breach> = manual::CHAPTERS
        .iter()
        .flat_map(|chapter| special_build_breaches(chapter.stem, chapter.source))
        .collect();
    assert_none(MANUAL_SPECIAL_BUILD, &breaches);
}

/// Pins why those passages are not in the manual: the controls stand under conditions that the
/// shipped program never meets.
#[test]
fn the_special_build_controls_are_hidden_in_a_standard_build() {
    let tree = SlintTree::new(&source(
        "ui/components/performance_graph/tilt_video_quality.slint",
    ));
    for (kind, expected) in [
        ("AdaptiveSamplingControls", "adaptive_sampling_build"),
        ("PathCacheControls", "path_cache_available"),
    ] {
        let id = (0..tree.blocks().len())
            .find(|&id| tree.blocks()[id].kind == kind)
            .unwrap_or_else(|| panic!("no {kind}"));
        let condition = tree
            .condition(id)
            .unwrap_or_else(|| panic!("{kind} stands under no condition"))
            .replace('-', "_");
        assert!(condition.contains(expected), "{kind}: {condition}");
    }
    let accelerators = source("src/gui/render/output_defaults/accelerators.rs").code();
    assert!(accelerators.contains("default_estimator() == Estimator::Branching"));
    let manifest = app_source::read("Cargo.toml");
    assert!(
        !manifest
            .lines()
            .any(|line| line.starts_with("default = ") && line.contains("adaptive-sampling"))
    );
}

/// Whether a chapter sends its reader to a file of the source tree.
fn names_a_repository_file(page: &str) -> bool {
    page.contains("`docs/")
}

/// Pins that no chapter names a document that the installed program does not have.
#[test]
fn the_manual_sends_nobody_to_a_file_of_the_repository() {
    let found: Vec<&str> = manual::CHAPTERS
        .iter()
        .filter(|chapter| names_a_repository_file(chapter.source))
        .map(|chapter| chapter.stem)
        .collect();
    assert_eq!(found, [] as [&str; 0]);

    assert!(names_a_repository_file("see `docs/x.md`"));
    assert!(!names_a_repository_file("see [Solving](05-solving.md)"));
}

const PAGE_CHAPTERS: &[(&str, &str)] = &[
    ("01-a", "1. One"),
    ("02-b", "2. Two"),
    ("appendix-c", "Appendix C: Three"),
];
const ONE: &str = "1. [One](01-a.md)\n";
const TWO: &str = "2. [Two](02-b.md)\n";
const THREE: &str = "- [Appendix C:\nThree](appendix-c.md)\n";

/// Pins that the contents page and the chapters of the program are one list.
#[test]
fn the_contents_page_lists_every_chapter_once_in_order() {
    let listed: Vec<(&str, &str)> = manual::chapters()
        .iter()
        .filter(|chapter| chapter.stem != CONTENTS_STEM)
        .map(|chapter| (chapter.stem, chapter.parsed.title.as_str()))
        .collect();
    let contents = manual::CHAPTERS
        .iter()
        .find(|chapter| chapter.stem == CONTENTS_STEM)
        .map_or("", |chapter| chapter.source);
    let real = contents_problems(contents, &listed);
    assert!(real.is_empty(), "{}", real.join("\n"));

    let page = |links: &[&str]| format!("# M\n\n## Contents\n\n{}", links.concat());
    let cases: &[(String, &[&str])] = &[
        (page(&[ONE, TWO, THREE]), &[]),
        (page(&[ONE, THREE]), &["02-b: not listed"]),
        (page(&[ONE, ONE, TWO, THREE]), &["01-a: listed twice"]),
        (page(&[TWO, ONE, THREE]), &["02-b: listed before 01-a"]),
        (
            page(&["1. [Uno](01-a.md)\n", TWO, THREE]),
            &["01-a: the link reads \"Uno\", the title is \"One\""],
        ),
        (
            page(&[ONE, TWO, THREE, "- [Nine](09-z.md)\n"]),
            &["09-z: no such chapter"],
        ),
        (page(&[ONE, TWO, "\n### Appendices\n\n", THREE]), &[]),
        (page(&[ONE, TWO, THREE, "\n## Next\n\n[One](01-a.md)\n"]), &[]),
        (
            page(&[ONE, TWO, "- [Three](appendix-c.md)\n"]),
            &["appendix-c: the link reads \"Three\", the title is \"Appendix C: Three\""],
        ),
        (
            [ONE, TWO, THREE].concat(),
            &[
                "01-a: not listed",
                "02-b: not listed",
                "appendix-c: not listed",
            ],
        ),
    ];
    for (contents, expected) in cases {
        assert_eq!(
            contents_problems(contents, PAGE_CHAPTERS),
            *expected,
            "{contents}"
        );
    }
}

const HEADINGS: &[(&str, &str)] = &[
    ("Choose The Renderer", "Choose the Renderer"),
    ("Unsaved changes", "Unsaved Changes"),
    ("Where To Go", "Where to Go"),
    ("what Solve Does", "What Solve Does"),
    ("Colors: the Basics", "Colors: The Basics"),
    ("Things to Look for", "Things to Look For"),
    (
        "A Machine With a Centered Arm",
        "A Machine with a Centered Arm",
    ),
    ("Keys \u{2014} the Side Panel", "Keys \u{2014} The Side Panel"),
];

const RIGHT_HEADINGS: &[&str] = &[
    "When a Command Refuses",
    "`.asc` \u{2014} The Plain File",
    "5. Solving",
    "The \"This cut away\" Notice",
    "Path-traced Pictures",
    "`lower`",
    "Option A: Enter the Folder Manually",
    "Appendix A: Glossary",
    "Ctrl+Alt+1 / 2 / 3 \u{2014} The Side Panel",
    "",
];

/// Pins that headings are in Title Case and that no figure note stays in a chapter.
#[test]
fn every_heading_is_in_title_case_and_no_figure_is_only_a_comment() {
    let breaches: Vec<Breach> = manual::CHAPTERS
        .iter()
        .flat_map(|chapter| shape_breaches(MANUAL_HEADING, chapter.stem, chapter.source))
        .collect();
    assert_none(MANUAL_HEADING, &breaches);

    for &(title, expected) in HEADINGS {
        assert_eq!(heading_problem(title).as_deref(), Some(expected), "{title}");
    }
    for title in RIGHT_HEADINGS {
        assert_eq!(heading_problem(title), None, "{title}");
    }
    let fenced = "# One\n\n```\n# not a heading\n```\n## Two\n";
    assert_eq!(heading_lines(fenced), [(1, "One"), (6, "Two")]);
    let noted = shape_breaches(MANUAL_HEADING, "05-x", "# X\n<!-- figure: y -->\n");
    assert_eq!(noted.len(), 1);
    assert_eq!((noted[0].line, noted[0].text.as_str()), (2, "<!-- figure: y -->"));
}

fn sample_screen(slint: &str) -> ScreenNames {
    let source = SourceText::new("sample.slint", slint).unwrap_or_else(|| panic!("read sample"));
    ScreenNames::from_sources(&[source], &[])
}

const CONTROLS: &str = r#"
Text { text: "Solve"; }
Text { text: "File"; }
Text { accessible-label: "Heard"; }
Text { accessible-label: "More Actions"; }
if root.advanced: Text { text: "Adopt"; }
"#;

/// The text below the title of a chapter, and the rule and text of each breach in it.
const CONTROL_CASES: &[(&str, &[(&str, &str)])] = &[
    ("## S\nClick **Solve**.", &[]),
    ("## S\nClick **Slove**.", &[(MANUAL_NAME, "Slove")]),
    ("## S\nClick **Heard**.", &[(MANUAL_SPOKEN_NAME, "Heard")]),
    (
        "## S\nClick **More Actions** in the status strip.",
        &[(MANUAL_SPOKEN_NAME, "More Actions")],
    ),
    ("## S\nClick **Adopt**.", &[(MANUAL_ADVANCED, "Adopt")]),
    ("## S (Advanced)\nClick **Adopt**.", &[]),
    ("## S\nIn the Advanced interface click **Adopt**.", &[]),
    ("## S\nAn Advanced list.\n\nClick **Adopt**.", &[]),
    (
        "## S\nClick **Adopt**.\n\nIt is Advanced.",
        &[(MANUAL_ADVANCED, "Adopt")],
    ),
    (
        "## A\nAdvanced.\n## B\nClick **Adopt**.",
        &[(MANUAL_ADVANCED, "Adopt")],
    ),
    ("## Advanced Tools\n### B\nClick **Adopt**.", &[]),
    ("## Advanced Tools\n### B\n#### C\nClick **Adopt**.", &[]),
    (
        "### Advanced Tools\n## B\nClick **Adopt**.",
        &[(MANUAL_ADVANCED, "Adopt")],
    ),
    ("## S\nClick **File > Slove**.", &[(MANUAL_NAME, "Slove")]),
];

fn controls_of(body: &str) -> Vec<Breach> {
    let source = format!("# 5. T\n{body}\n");
    let chapter = ManualChapter::from_source("05-solving", &source);
    let found = marks(&chapter);
    control_breaches(
        &sample_screen(CONTROLS),
        &no_names(),
        &chapter,
        &source,
        &found,
    )
}

/// Pins that each kind of wrong control name has its rule and its line, and nothing else is a
/// breach.
#[test]
fn a_wrong_control_name_is_a_breach_of_its_rule() {
    for &(body, expected) in CONTROL_CASES {
        let breaches = controls_of(body);
        let found: Vec<_> = breaches
            .iter()
            .map(|hit| (hit.rule, hit.text.as_str()))
            .collect();
        assert_eq!(found, expected, "{body}");
    }
    for (body, line) in [
        ("## S\nClick **Slove**.", 3),
        ("## S\nClick **One Two Three\nFour**.", 3),
        ("## S\nClick **Save\nAll**.", 1),
    ] {
        let breaches = controls_of(body);
        assert_eq!(breaches.len(), 1, "{body}");
        assert_eq!(breaches[0].path, "docs/manual/05-solving.md");
        assert_eq!(breaches[0].line, line, "{body}");
    }
}

#[test]
fn the_library_header_name_needs_its_icon_cue_on_the_right_instruction() {
    const TUTORIALS: &str = "22-tutorials";
    const SECTION: &str = "## Building a Tutorial from a Library Design\n\n";
    const ROUTE: &str = "- Click **More Actions** in the design header and choose **Build This Design**.";
    const CUE: &str =
        "Look for the three-dot button in that header. A screen reader calls it More Actions.";

    let names = sample_screen(
        r#"Text { accessible-label: "More Actions"; }
           Text { accessible-label: "Heard"; }
           Text { text: "Build This Design"; }"#,
    );
    let spoken = |stem, body: &str| {
        let source = format!("# T\n\n{body}\n");
        let chapter = ManualChapter::from_source(stem, &source);
        let read = marks(&chapter);
        control_breaches(&names, &no_names(), &chapter, &source, &read)
            .into_iter()
            .filter(|hit| hit.rule == MANUAL_SPOKEN_NAME)
            .map(|hit| hit.text)
            .collect::<Vec<_>>()
    };

    let valid = format!("{SECTION}{ROUTE}\n  {CUE}");
    assert_eq!(spoken(TUTORIALS, &valid), [] as [String; 0]);
    assert_eq!(spoken("05-solving", &valid), ["More Actions"]);
    for invalid in [
        format!("{SECTION}{ROUTE}"),
        format!("{SECTION}{ROUTE}\n\n{CUE}"),
        format!("## Status Strip\n\n{ROUTE}\n  {CUE}"),
    ] {
        assert_eq!(spoken(TUTORIALS, &invalid), ["More Actions"], "{invalid}");
    }
    let mixed = format!(
        "{SECTION}Click **More Actions** or **Heard** in the status strip.\n\n{ROUTE}\n  {CUE}"
    );
    assert_eq!(spoken(TUTORIALS, &mixed), ["More Actions", "Heard"]);
}

/// A chapter with the same names in a section about the phone and in another one.
const TWO_PLACES: &str = "# 30. T\n\n## On the Phone\n\n**Enter details by hand**, \"Press Back again to exit\", **Rename**, **Nowhere**\n\n## Tools\n\n**Enter details by hand**, \"Press Back again to exit\", **Rename**\n";

/// The control and the quote breaches of [`TWO_PLACES`] under `stem`, as texts.
fn two_places(stem: &'static str) -> (Vec<String>, Vec<String>) {
    let desktop = sample_screen("component A { Text { text: \"Rename\"; } }");
    let phone = sample_screen(
        "component B { Text { text: \"Enter details by hand\"; } Text { text: \"Press Back again to exit\"; } }",
    );
    let chapter = ManualChapter::from_source(stem, TWO_PLACES);
    let found = marks(&chapter);
    let texts = |breaches: Vec<Breach>| breaches.into_iter().map(|hit| hit.text).collect();
    (
        texts(control_breaches(&desktop, &phone, &chapter, TWO_PLACES, &found)),
        texts(quote_breaches(&desktop, &phone, &chapter, TWO_PLACES, &found)),
    )
}

/// Pins that a name of the phone app is right in a section about the phone and a breach
/// everywhere else.
#[test]
fn a_phone_name_counts_only_in_the_sections_about_the_phone() {
    let (controls, quotes) = two_places("30-the-coordinator-window");
    assert_eq!(controls, ["Nowhere", "Enter details by hand"]);
    assert_eq!(quotes, ["Press Back again to exit"]);

    let (controls, quotes) = two_places("31-design-paths");
    assert_eq!(
        controls,
        ["Enter details by hand", "Nowhere", "Enter details by hand"]
    );
    assert_eq!(
        quotes,
        ["Press Back again to exit", "Press Back again to exit"]
    );

    // A name of the phone that the desktop draws in the Advanced interface only.
    let desktop = sample_screen("component A { if root.advanced: Text { text: \"More\"; } }");
    let phone = sample_screen("component B { Text { text: \"More\"; } }");
    let text = "# 30. T\n\n## On the Phone\n\n**More**\n\n## Tools\n\n**More**\n";
    for (stem, hits) in [("30-the-coordinator-window", 1), ("31-design-paths", 2)] {
        let chapter = ManualChapter::from_source(stem, text);
        let found = marks(&chapter);
        let breaches = control_breaches(&desktop, &phone, &chapter, text, &found);
        assert_eq!(breaches.len(), hits, "{stem}");
    }

    let chapter = ManualChapter::from_source("30-the-coordinator-window", TWO_PLACES);
    let slugs: Vec<bool> = (0..chapter.parsed.sections.len())
        .filter(|&section| !chapter.parsed.sections[section].slug.is_empty())
        .map(|section| speaks_of_other_apps(&chapter, section))
        .filter(|&listed| listed)
        .collect();
    assert_eq!(slugs, [true]);
}

/// Pins that a renamed heading cannot switch the exception off unseen, and that the phone and
/// web names are read.
#[test]
fn the_sections_about_other_apps_exist() {
    for &(stem, anchor) in OTHER_APPS {
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == stem)
            .unwrap_or_else(|| panic!("no chapter {stem}"));
        assert!(
            chapter.parsed.section_by_slug(anchor).is_some(),
            "{stem}#{anchor}"
        );
    }
    for name in ["Enter details by hand", "Linked to Design", "Scan QR code"] {
        assert!(
            matches!(other_apps().find(name), Found::Drawn { .. }),
            "{name}"
        );
    }
}

/// The stem under which a developer document is read; its file name is kept for the message.
const ALPHA: &str = "alpha";

/// Every bold name of `text`, the document `file`, that the program does not draw.
fn alpha_problems(names: &ScreenNames, file: &str, text: &str) -> Vec<String> {
    let chapter = ManualChapter::from_source(ALPHA, text);
    marks(&chapter)
        .into_iter()
        .filter(|mark| mark.kind == Kind::Control)
        .filter(|mark| !matches!(names.find(&mark.text), Found::Drawn { .. }))
        .map(|mark| format!("{file}: {}", mark.text))
        .collect()
}

/// Pins that every bold name in a developer document about the photo tools is drawn on screen.
#[test]
fn the_alpha_documents_name_controls_that_exist() {
    let documents = Scan::new(app_source::app_root())
        .dir("docs/alpha")
        .walk()
        .expect("the folder of the documents");
    let files: Vec<&str> = documents
        .iter()
        .filter_map(|document| document.path.strip_prefix("docs/alpha/"))
        .filter(|name| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|kind| kind == "md")
        })
        .collect();
    assert!(files.len() >= 2, "{files:?}");
    let problems: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let text = app_source::read(&format!("docs/alpha/{file}"));
            alpha_problems(screen(), file, &text)
        })
        .collect();
    assert_eq!(problems, [] as [String; 0]);

    let fixture = sample_screen(
        "component A { Text { text: \"Use Color\"; } Button { reader-label: \"Keep Planner Pose\"; } }",
    );
    let text = "# T\n\n**Use Color** and **Keep Planner Pose** and **Colors**.\n\n**Note.** x\n";
    assert_eq!(
        alpha_problems(&fixture, "f", text),
        ["f: Keep Planner Pose", "f: Colors"]
    );
}

const QUOTE: &str = MANUAL_QUOTE;
const REFERENCE: &str = MANUAL_REFERENCE;

/// A paragraph of chapter 5, and the rule and text of each breach in it.
const QUOTE_CASES: &[(&str, &[(&str, &str)])] = &[
    ("it reads \"Not solved\"", &[]),
    ("it reads \"Not solved,\"", &[]),
    ("it reads \"Unsolved\"", &[(QUOTE, "Unsolved")]),
    ("> Not solved", &[]),
    ("> Never said", &[(QUOTE, "Never said")]),
    ("see \"What Solve Does\"", &[]),
    ("See \"what solve does\"", &[]),
    ("see \"Gone\"", &[(REFERENCE, "see \"Gone\"")]),
    ("see \"Other\"", &[(REFERENCE, "see \"Other\"")]),
    ("\"What Solve Does\" explains it", &[]),
    ("Chapter 5", &[]),
    ("Chapter 9", &[(REFERENCE, "Chapter 9")]),
    ("Chapters 5 and 9", &[(REFERENCE, "Chapters 5 and 9")]),
    ("Chapters 5, 6 and 9", &[(REFERENCE, "Chapters 5, 6 and 9")]),
    ("Chapters 5 to 7", &[(REFERENCE, "Chapters 5 to 7")]),
    ("Chapter 5, \"what solve does\"", &[]),
    ("Chapter 6, \"Other\"", &[]),
    (
        "Chapter 6, \"What Solve Does\"",
        &[(REFERENCE, "Chapter 6, \"What Solve Does\"")],
    ),
    (
        "Chapter 5, \"Gone\"",
        &[(REFERENCE, "Chapter 5, \"Gone\"")],
    ),
    (
        "Chapter 9, \"Gone\"",
        &[(REFERENCE, "Chapter 9, \"Gone\"")],
    ),
];

/// Pins how a quote and each form of a reference are judged.
#[test]
fn a_wrong_quote_or_reference_is_a_breach() {
    let names = sample_screen("Text { text: \"Not solved\"; }");
    for &(body, expected) in QUOTE_CASES {
        let source = format!("# 5. Solving\n\n## What `Solve` Does\n\n{body}\n");
        let chapters = [
            ManualChapter::from_source("05-solving", &source),
            ManualChapter::from_source("06-next", "# 6. Next\n\n## Other\n"),
            ManualChapter::from_source("appendix-a-glossary", "# Appendix A: Glossary\n"),
        ];
        let found = marks(&chapters[0]);
        let mut breaches = quote_breaches(&names, &no_names(), &chapters[0], &source, &found);
        breaches.extend(reference_breaches(&chapters, &chapters[0], &source, &found));
        let breaches: Vec<_> = breaches
            .iter()
            .map(|hit| (hit.rule, hit.text.as_str()))
            .collect();
        assert_eq!(breaches, expected, "{body}");
    }
}
