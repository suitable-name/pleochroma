//! The manual's texts about the optical figures, compared with the app and the figure model.
//!
//! Each test reads a section by its heading, never by a line range: [`section`] finds the
//! boundary by the heading's level, [`flat`] then joins the wrapped lines. The other
//! chapters are tested in `manual_figures_chapters.rs`.

mod changed_texts;
mod earlier_model;
mod figure_hints;
mod measured_times;

use pleochroma_cut_test_support::markdown::{flat, glossary_entry, missing, section, section_lines};
use pleochroma::{
    color::metrics::{
        CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, DARK_LUMINANCE_FACTOR, FACE_GRID, ROCK_DEG,
        STANDARD_HEAD_DEG, WINDOW_LEAK_SHARE,
    },
    optics::raytracer::{DEFAULT_HEAD_SHADOW_COSINES, LightingPreset},
};
use pleochroma_cut::gui::help::{
    manual::{self, ManualChapter},
    topics,
};
use pleochroma_editor::rating::caption_material_suffix;
use pleochroma_vault::model::design_lighting::DEFAULT_HEAD_SHADOW_DEG;

const STEM: &str = "32-how-the-figures-are-measured";
const HEADING: &str = "32. How the Figures Are Measured";
const CHAPTER: &str = include_str!("../docs/manual/02-catalogue-and-viewing.md");
const FIGURES: &str = include_str!("../docs/manual/32-how-the-figures-are-measured.md");
const PANEL: &str = include_str!("../docs/manual/33-the-side-panel.md");
const POPOVER: &str = include_str!("../ui/components/gem_viewport/figures_help.slint");
const HELP_MODEL: &str = include_str!("../ui/models/help.slint");

/// The measurement section states the model's grid and its two identities.
///
/// Fails on the section of the earlier model (18 by 18 spots, 900 rays, 10 bounces).
#[test]
fn the_figures_chapter_describes_the_model() {
    let text = section(FIGURES, HEADING);
    for wanted in [
        "48 by 48",
        "Brilliance + Glare + Head shadow + Leak + Dark sky + Unresolved = 100 %",
        "Windowing + Extinction + Lit = 100 %",
        "The tray is not rated",
    ] {
        assert!(text.contains(wanted), "the section does not say {wanted:?}");
    }
    for stale in [
        "18 by 18",
        "900 rays",
        "five slightly different",
        "10 bounces",
    ] {
        assert!(!text.contains(stale), "the section still says {stale:?}");
    }
}

/// Which of the earlier heading and the earlier name of the copy control stand in `text`.
fn earlier_names(text: &str) -> Vec<&'static str> {
    let text = flat(text);
    [
        concat!("How the Face-Up Figures ", "Are Measured"),
        concat!("Copy the Face-Up", " Figures"),
    ]
    .into_iter()
    .filter(|name| text.contains(name))
    .collect()
}

/// No chapter quotes the earlier heading or the earlier name of the copy control.
///
/// Fails when a chapter keeps either, also wrapped over lines; every chapter is read.
#[test]
fn no_chapter_quotes_the_earlier_heading_or_control() {
    let hits: Vec<String> = manual::CHAPTERS
        .iter()
        .flat_map(|chapter| {
            earlier_names(chapter.source)
                .into_iter()
                .map(move |name| format!("{}: {name}", chapter.stem))
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
    let read = manual::CHAPTERS.len();
    assert!(read > 30, "the manual chapters were read ({read})");

    let wrapped = concat!("How the Face-Up Figures\n", "Are Measured");
    assert_eq!(
        earlier_names(wrapped),
        [concat!("How the Face-Up Figures ", "Are Measured")]
    );
    let control = concat!("Press Copy the Face-Up", " Figures.");
    assert_eq!(
        earlier_names(control),
        [concat!("Copy the Face-Up", " Figures")]
    );
    assert_eq!(earlier_names("Copy the Figures."), [] as [&str; 0]);
}

/// The popover's link and the Slint topic list name the renamed section.
///
/// Fails when either file keeps the earlier topic id.
#[test]
fn the_popover_opens_the_renamed_section() {
    let wanted = "32-how-the-figures-are-measured";
    let old = concat!("#how-the-face-up-", "figures-are-measured");
    for (name, source, sent) in [
        ("the popover", POPOVER, "HelpTopics.face-up-figures"),
        ("the topic list", HELP_MODEL, wanted),
    ] {
        assert!(source.contains(sent), "{name} lacks {sent}");
        assert!(!source.contains(old), "{name} keeps {old}");
    }
}

/// The card's bullet names both titles and the copy control.
///
/// Fails on a bullet that knows only the face-up card.
#[test]
fn the_card_is_described_with_both_titles() {
    let viewport = section(CHAPTER, "The Picture of the Stone");
    let (_, from_card) = viewport
        .split_once("- **Left:**")
        .expect("the card's bullet");
    let (card, _) = from_card
        .split_once("- **Bottom right:**")
        .expect("the bullet after it");
    for wanted in ["FACE-UP", "THIS VIEW", "Copy the Figures"] {
        assert!(card.contains(wanted), "the card's bullet lacks {wanted:?}");
    }
}

/// The value cell of the row `label` of the constants table.
fn value_of<'a>(rows: &[(&str, &'a str)], label: &str) -> &'a str {
    let found: Vec<&str> = rows
        .iter()
        .filter(|(name, _)| *name == label)
        .map(|&(_, value)| value)
        .collect();
    assert_eq!(found.len(), 1, "rows labelled {label:?}: {found:?}");
    found[0]
}

/// A fraction as the percentage the manual prints.
fn percent(fraction: f32) -> String {
    format!("{} %", (f64::from(fraction) * 1000.0).round() / 10.0)
}

/// The angle in degrees of a cosine, to one decimal.
fn degrees(cosine: f32) -> String {
    let angle = f64::from(cosine).acos().to_degrees();
    format!("{}\u{b0}", (angle * 10.0).round() / 10.0)
}

/// Each row of "The constants of the model" equals its constant, in its own unit.
///
/// Fails when a number of the table differs from the code, when a share is printed as a
/// fraction, and when a row is added that no constant is compared with.
#[test]
fn the_manual_model_table_equals_the_constants() {
    let lines = section_lines(FIGURES, HEADING);
    let rows: Vec<(&str, &str)> = lines
        .iter()
        .skip_while(|line| !line.contains("**The constants of the model.**"))
        .skip_while(|line| !line.starts_with('|'))
        .take_while(|line| line.starts_with('|'))
        // The header and the rule under it.
        .skip(2)
        .filter_map(|line| {
            let mut cells = line.trim_matches('|').split('|').map(str::trim);
            Some((cells.next()?, cells.next()?))
        })
        .collect();
    // The `[outer, inner]` cosines: the head is fully dark within the inner angle and gone by
    // the outer one.
    let [outer, inner] = DEFAULT_HEAD_SHADOW_COSINES;
    let expected = [
        (
            "Spots across the grid",
            format!("{FACE_GRID} by {FACE_GRID}"),
        ),
        (
            "A path is followed until less than this share of the spot's light is left",
            percent(CHAIN_CUTOFF),
        ),
        (
            "Segments of one path inside the stone, at most",
            CHAIN_MAX_SEGMENTS.to_string(),
        ),
        (
            "Head shadow of the rated figures",
            format!("{STANDARD_HEAD_DEG}\u{b0}"),
        ),
        ("Fully dark within", degrees(inner)),
        ("Gone by", degrees(outer)),
        (
            "A window from this share of leaking light",
            percent(WINDOW_LEAK_SHARE),
        ),
        (
            "Dark below this share of white",
            percent(DARK_LUMINANCE_FACTOR),
        ),
        ("Rock for Scintillation", format!("{ROCK_DEG}\u{b0}")),
    ];
    assert_eq!(rows.len(), expected.len(), "the rows: {rows:?}");
    for (label, value) in expected {
        assert_eq!(value_of(&rows, label), value, "{label}");
    }
}

/// The topic id the popover's "Open in the Manual" sends.
fn popover_topic() -> &'static str {
    assert!(
        POPOVER.contains("HelpModel.open_topic(HelpTopics.face-up-figures)"),
        "the popover opens a topic"
    );
    let (_, rest) = HELP_MODEL
        .split_once("face-up-figures: \"")
        .expect("the topic list names it");
    rest.split_once('"').expect("a closed string").0
}

/// The popover's own topic opens the figures chapter, and the topic of the tilt curves
/// resolves to the chart's section, below the chapter's top.
///
/// Fails when the heading is renamed without its id: the resolver then opens the chapter at its
/// top, which the two controls (a missing anchor, and the renamed chapter) show it does. A
/// section reader that ran past the next heading would find the phrase of the fixture.
#[test]
fn rename_only_breaks_exact_resolution() {
    let popover = topics::resolve(popover_topic()).expect("the chapter exists");
    assert_eq!(manual::chapters()[popover.chapter].stem, STEM);
    assert_eq!((popover.section, popover.exact), (0, true));

    let id = topics::TILT_CURVES;
    let title = "Reading the Tilt Chart";
    let target = topics::resolve(id).expect("the chapter exists");
    let chapter = &manual::chapters()[target.chapter];
    assert_eq!(chapter.stem, STEM);
    assert!(target.exact, "{id} names no section");
    assert!(target.section > 0, "{id} opens the top of the chapter");
    assert_eq!(chapter.parsed.sections[target.section].title, title);
    let body = chapter.parsed.section_plain_text(target.section);
    assert!(body.contains("724 values"), "{body}");

    let missing = topics::resolve(&format!("{STEM}#no-such-section")).expect("the chapter exists");
    assert_eq!((missing.section, missing.exact), (0, false));

    let source = manual::CHAPTERS
        .iter()
        .find(|chapter| chapter.stem == STEM)
        .expect("the figures chapter is embedded")
        .source;
    let renamed = source.replacen(&format!("## {title}"), "## Reading Tilt Charts", 1);
    assert_ne!(renamed, source);
    let renamed = [ManualChapter::from_source(STEM, &renamed)];
    let fallen = topics::resolve_in(&renamed, id).expect("the chapter exists");
    assert_eq!((fallen.section, fallen.exact), (0, false));

    let fixture = format!("# Two\n\n## {title}\n\nNothing.\n\n## Next\n\n724 values\n");
    assert!(!section(&fixture, title).contains("724 values"));
    assert!(section(&fixture, "Next").contains("724 values"));
    let fixture = [ManualChapter::from_source(STEM, &fixture)];
    let found = topics::resolve_in(&fixture, id).expect("the chapter exists");
    assert!(found.exact);
    let body = fixture[0].parsed.section_plain_text(found.section);
    assert!(!body.contains("724 values"), "{body}");
}

const COMPARISON: &str = "Why Another Program Shows Another Number";
const AGAIN: &str = "When the Figures Are Measured Again";

/// The names of the two compared programs and of their makers that stand in `text`, in any
/// case. The repository names a maker for one of the two only.
///
/// The quoted label of the export entry names a file format, not a compared program.
fn named_products(text: &str) -> Vec<&'static str> {
    let label = concat!("**export gem cut", " studio file**");
    let text = flat(text).to_lowercase().replace(label, "");
    [
        concat!("Gem", "Ray"),
        concat!("Gem Cut", " Studio"),
        concat!("GemCut", "Studio"),
        concat!("Strick", "land"),
    ]
    .into_iter()
    .filter(|name| text.contains(&name.to_lowercase()))
    .collect()
}

/// Both subsections stand between the start of the figures chapter and its tilt chart, and
/// neither that chapter nor chapter 2 names a compared program or a maker of one.
///
/// Fails when a heading is missing or out of place, and on a product name anywhere in the
/// two chapters.
#[test]
fn the_two_new_subsections_exist_and_name_no_product() {
    let at = |heading: &str| {
        FIGURES
            .lines()
            .position(|line| line.trim_end() == heading)
            .unwrap_or_else(|| panic!("no line {heading:?}"))
    };
    let order = [
        at(&format!("# {HEADING}")),
        at(&format!("## {COMPARISON}")),
        at(&format!("## {AGAIN}")),
        at("## Reading the Tilt Chart"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    assert_eq!(named_products(CHAPTER), [] as [&str; 0]);
    assert_eq!(named_products(FIGURES), [] as [&str; 0]);
    let wrapped = concat!("as Gem Cut", "\nStudio shows it");
    assert_eq!(named_products(wrapped), [concat!("Gem Cut", " Studio")]);
    let entry = concat!("- **Export Gem Cut", "\n  Studio File** (Advanced)");
    assert_eq!(named_products(entry), [] as [&str; 0]);
    let beside = concat!("**Export Gem Cut", " Studio File**, as Gem Cut", " Studio does");
    assert_eq!(named_products(beside), [concat!("Gem Cut", " Studio")]);
}

/// The subsection on measuring again says which material each card describes during a
/// preview and for a library design.
///
/// Fails when either sentence is missing from that subsection.
#[test]
fn the_subsection_on_measuring_again_says_what_a_preview_changes() {
    let text = section(FIGURES, AGAIN);
    for wanted in [
        "keeps describing the design in its own material",
        "ends with the material's name",
    ] {
        assert!(
            text.contains(wanted),
            "the subsection does not say {wanted:?}"
        );
    }
}

/// Each subsection states its own claims.
///
/// Fails when the comparison leaves out the glare, the head, the light, the motion or the
/// sampling; when the other subsection leaves out which material is scored, the sentence that
/// ends a preview or the ending of a library design's caption; on a heading alone; and on a
/// text that says the editor's card scores the previewed material.
#[test]
fn comparison_and_preview_have_specific_content() {
    let grid = format!("{FACE_GRID} by {FACE_GRID} grid");
    let comparison = [
        "Brilliance leaves the glare out",
        "head shadows of 10\u{b0}, 16\u{b0}, 23\u{b0} and 30\u{b0}",
        "the Grading tray is the evenly lit dome",
        "rock the stone in your hand under a light that stays with you",
        "**Compare Motions** adds the curves for walking around a stone",
        grid.as_str(),
        "along one line of sight",
    ];
    // The caption's ending and the message come from the code that shows them.
    let ending = caption_material_suffix("Ruby");
    let message = "The view follows the design's material again.";
    assert!(include_str!("../src/gui/render/material.rs").contains(message));
    let preview = [
        "keeps describing the design in its own material",
        "the Previewing badge names the material of the picture",
        message,
        "describes the stone in that material",
        "ends with the material's name",
        ending.as_str(),
    ];
    for (heading, claims) in [(COMPARISON, &comparison[..]), (AGAIN, &preview[..])] {
        let text = section(FIGURES, heading);
        assert_eq!(missing(&text, claims), [] as [&str; 0], "{heading}");
        let bare = format!("### {heading}\n\n### Next\n\n{text}\n");
        assert_eq!(
            missing(&section(&bare, heading), claims),
            claims,
            "{heading}"
        );
    }

    let text = section(FIGURES, AGAIN);
    let reversed = text.replace(
        "keeps describing the design in its own material",
        "describes the design in the material of the preview",
    );
    assert_ne!(reversed, text);
    assert_eq!(missing(&reversed, &preview), [preview[0]]);
}

const LIGHTING_TAB: &str = include_str!("../ui/components/parameters_panel/lighting_tab.slint");
const APP_SETTINGS: &str = include_str!("../src/settings/model/app_settings.rs");

/// The text of the Slint string literal that begins with `start`, its line breaks as spaces.
fn slint_string(source: &str, start: &str) -> String {
    let (_, rest) = source
        .split_once(&format!("\"{start}"))
        .unwrap_or_else(|| panic!("no string begins with {start:?}"));
    let (body, _) = rest.split_once('"').expect("a closed string");
    flat(&format!("{start}{body}").replace("\\n", " "))
}

/// The manual's entry on the Head Shadow slider.
fn slider_entry(chapter: &str) -> String {
    let (_, rest) = chapter
        .split_once("- **Head Shadow**")
        .expect("the slider's entry");
    flat(rest.split("\n- **").next().unwrap_or(rest))
}

/// The doc comment of the setting `head_shadow_deg`.
fn setting_doc(source: &str) -> String {
    let (before, _) = source
        .split_once("pub head_shadow_deg: f32")
        .expect("the setting");
    let (_, doc) = before
        .rsplit_once("/// Angular radius in degrees of the viewer's head shadow")
        .expect("its doc comment");
    let lines: Vec<&str> = doc
        .lines()
        .filter_map(|line| line.trim().strip_prefix("///"))
        .collect();
    flat(&lines.join(" "))
}

/// Which of the four texts do not name the distance of 30 cm, or still name the other one.
fn distance_problems(tab: &str, chapter: &str, settings: &str) -> Vec<&'static str> {
    let stale = concat!("arm", "'s length");
    [
        (
            "tooltip",
            slint_string(tab, "How much of the sky the viewer's head hides"),
        ),
        ("reset hint", slint_string(tab, "Put the head shadow back")),
        ("manual", slider_entry(chapter)),
        ("setting", setting_doc(settings)),
    ]
    .into_iter()
    .filter(|(_, text)| !text.contains("30 cm") || text.contains(stale))
    .map(|(name, _)| name)
    .collect()
}

/// The slider's tooltip, the reset hint, the manual and the setting
/// describe the default of 16 degrees as a head about 30 cm away.
///
/// Fails while any one of the four names the other distance; the four fixtures put it back
/// into one text each. A head 172 mm wide has a half width of 86 mm, and atan(86 / 300) is
/// 16.0 degrees.
#[test]
fn the_head_slider_names_one_distance() {
    let angle = (86.0_f64 / 300.0).atan().to_degrees();
    assert!(
        (angle - f64::from(DEFAULT_HEAD_SHADOW_DEG)).abs() < 0.05,
        "{angle}"
    );

    assert_eq!(
        distance_problems(LIGHTING_TAB, CHAPTER, APP_SETTINGS),
        [] as [&str; 0]
    );
    let stale = concat!("at arm", "'s length");
    for text in [LIGHTING_TAB, CHAPTER, APP_SETTINGS] {
        let read = flat(&text.replace("\\n", " "));
        assert!(!read.contains(stale), "a file still says {stale:?}");
    }

    let put_back = |text: &str, from: &str| {
        let changed = text.replacen(from, &from.replace("about 30 cm away", stale), 1);
        assert_ne!(changed, text, "{from:?}");
        changed
    };
    let tooltip = put_back(LIGHTING_TAB, "about 30 cm away; 0 turns it off");
    assert_eq!(
        distance_problems(&tooltip, CHAPTER, APP_SETTINGS),
        ["tooltip"]
    );
    let hint = put_back(LIGHTING_TAB, "16 degrees, a head about 30 cm away");
    assert_eq!(
        distance_problems(&hint, CHAPTER, APP_SETTINGS),
        ["reset hint"]
    );
    let manual = put_back(CHAPTER, "is a head about 30 cm away");
    assert_eq!(
        distance_problems(LIGHTING_TAB, &manual, APP_SETTINGS),
        ["manual"]
    );
    let settings = put_back(APP_SETTINGS, "a head about 30 cm away");
    assert_eq!(
        distance_problems(LIGHTING_TAB, CHAPTER, &settings),
        ["setting"]
    );
}

/// The two retarget sentences and the three hints of a candidate define their figures as
/// the figure model does. The tilt batch still explains how it compares with previews.
///
/// Fails when one of the five texts loses its clause, or the batch dialog names 1.4 seconds.
#[test]
fn the_definitions_outside_the_cards_have_their_exact_wording() {
    let columns = include_str!("../ui/components/retarget_dialog/parts.slint");
    let verdict = include_str!("../ui/components/retarget_dialog/verdict_section.slint");
    for (source, pose) in [
        (columns, "as the stone is tilted"),
        (verdict, "with the table facing up"),
    ] {
        let wanted = format!(
            "Windowing is the part of the face that is see-through, brilliance is light that \
             comes back through the stone to the eye {pose}, extinction is the part of the \
             face that reads dark"
        );
        assert!(source.contains(&wanted), "no sentence {wanted:?}");
    }
    let row = include_str!("../ui/components/editor_inspector/candidate_row.slint");
    for wanted in [
        "Tilt brilliance: the light that comes back through the stone\\nto the eye as it is \
         tilted, ",
        "Windowing: the part of the face that is see-through.\\nLower is better.",
        "Extinction: the part of the face that reads dark and is not a window.\\nLower is \
         better.",
    ] {
        assert!(row.contains(wanted), "no hint {wanted:?}");
    }
    let batch = include_str!("../ui/components/tilt_batch_dialog.slint");
    assert!(batch.contains("This takes much longer than making preview images"));
    assert!(!batch.contains("1.4 seconds"));
}

const SOLVING: &str = include_str!("../docs/manual/05-solving.md");
const RENDERING: &str = include_str!("../docs/manual/09-rendering-and-export.md");
const JOBS: &str = include_str!("../docs/manual/23-render-jobs.md");
const GLOSSARY: &str = include_str!("../docs/manual/appendix-a-glossary.md");

/// The list entry of `chapter` whose first line begins with `marker`: that line and the lines
/// indented below it, as one flat text.
fn list_entry(chapter: &str, marker: &str) -> String {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut lines = chapter
        .lines()
        .skip_while(|line| !line.trim_start().starts_with(marker));
    let first = lines
        .next()
        .unwrap_or_else(|| panic!("no entry {marker:?}"));
    let own = indent(first);
    let rest = lines.take_while(|line| line.trim().is_empty() || indent(line) > own);
    flat(
        &std::iter::once(first)
            .chain(rest)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

const GRADING_MARKER: &str = "- **Grading Tray (D65";
const CONTRAST_MARKER: &str = "- **Contrast View (ASET-Style)**";

const GRADING_CLAIMS: [&str; 5] = [
    "an evenly lit half sky on your side of the stone",
    "The built-in view uses white paper.",
    "With As Lit, the ground behind the stone is black.",
    "The light and the tray stay with you: turning the view turns the stone in front of them, \
     as when you rock a stone in your hand.",
    "The tilt curves rate exactly this.",
];

const CONTRAST_CLAIMS: [&str; 7] = [
    "Each zone's elevation is measured above the plane across your line of sight.",
    "The zones stay with you as you turn the stone.",
    "**green** from 0\u{b0} (the horizon) to 45\u{b0}",
    "**red** from 45\u{b0} to 75\u{b0}",
    "**blue** from 75\u{b0} to 90\u{b0} (the center, where your head is)",
    "With As Lit, everything below the horizon is **black**.",
    "A White, Gray or Black backdrop puts its lit tray behind the stone instead.",
];

/// The claims the two entries of the viewer lightings do not state, each in its own entry.
fn viewer_light_problems(chapter: &str) -> Vec<&'static str> {
    let mut problems = missing(&list_entry(chapter, GRADING_MARKER), &GRADING_CLAIMS);
    problems.extend(missing(
        &list_entry(chapter, CONTRAST_MARKER),
        &CONTRAST_CLAIMS,
    ));
    problems
}

/// The Grading tray and the Contrast view are described as lights that stay with the
/// viewer, with their zone ranges, horizon and center, the white paper of the built-in view and
/// the dark ground of As Lit.
///
/// Fails when an entry drops a claim, when a claim stands in the other entry, when an angle
/// range is the complementary one and on a sentence of a light fixed over the stone.
#[test]
fn the_manual_says_the_grading_tray_stays_with_the_viewer() {
    assert!(LightingPreset::IsoHemisphere.stays_with_viewer());
    assert!(LightingPreset::Aset.stays_with_viewer());
    assert_eq!(viewer_light_problems(CHAPTER), [] as [&str; 0]);

    let chapter = flat(CHAPTER);
    for stale in [
        concat!("stay ", "overhead"),
        concat!("fixed ", "overhead"),
        concat!("girdle ", "plane"),
        concat!("above the girdle ", "evenly lit"),
        concat!("nothing below ", "the girdle"),
        concat!("none worth ", "drawing"),
        concat!("no tilt curve ", "yet"),
    ] {
        assert!(!chapter.contains(stale), "chapter 2 says {stale:?}");
    }
    assert!(!flat(SOLVING).contains(concat!("stay ", "overhead")));
    for term in ["Zones (ASET-style)", "Backdrop"] {
        let entry = glossary_entry(GLOSSARY, term).unwrap_or_else(|| panic!("no entry {term}"));
        for stale in [concat!("girdle ", "plane"), concat!("below ", "the girdle")] {
            assert!(!entry.contains(stale), "{term} says {stale:?}");
        }
    }

    let grading = list_entry(CHAPTER, GRADING_MARKER);
    let contrast = list_entry(CHAPTER, CONTRAST_MARKER);
    let both = |grading: &str, contrast: &str| format!("    {grading}\n    {contrast}\n");
    assert_eq!(
        viewer_light_problems(&both(&grading, &contrast)),
        [] as [&str; 0]
    );
    for claim in [CONTRAST_CLAIMS[2], CONTRAST_CLAIMS[5]] {
        let without = contrast.replacen(claim, "", 1);
        assert_ne!(without, contrast, "{claim}");
        let moved = both(&format!("{grading} {claim}"), &without);
        assert_eq!(viewer_light_problems(&moved), [claim]);
    }
    let reversed = contrast.replacen(
        CONTRAST_CLAIMS[2],
        "**green** from 45\u{b0} (the horizon) to 90\u{b0}",
        1,
    );
    assert_ne!(reversed, contrast);
    assert_eq!(
        viewer_light_problems(&both(&grading, &reversed)),
        [CONTRAST_CLAIMS[2]]
    );
}

const RETENTION: &str = "Under the Grading tray and in the Contrast view your choice is kept \
                         and applies again under a studio light.";
const POSE: &str = "Under the Grading tray and in the Contrast view the tray stays with you like \
                    the light, so the pose turns the stone in front of both and there is no \
                    shadow or reflection to follow.";
const DIMMED_LIST: &str = "the Grading tray or \"Contrast View (ASET-Style)\"";

/// Each entry of chapters 2 and 33 that says where the tray options work, with what it has to
/// state.
const OPTION_CLAIMS: [(&str, &[&str]); 6] = [
    (
        "- **Stone Shadow** (Lighting tab",
        &[RETENTION, DIMMED_LIST],
    ),
    (
        "- **Tray Reflection** (Lighting tab",
        &[RETENTION, DIMMED_LIST],
    ),
    (
        "- *Stone Pose* (Lighting tab",
        &[POSE, "(an HDR map, As Lit, the Grading tray,"],
    ),
    (
        "- *Views* (Lighting tab",
        &["under the Grading tray it is not available"],
    ),
    (
        "- **Backdrop** (Lighting tab",
        &["Under the Grading tray the tray stays behind the stone in every view"],
    ),
    (
        "- **SURROUNDINGS**",
        &["it keeps only its last part: Design shows the posed stone too"],
    ),
];

/// The entries of [`OPTION_CLAIMS`] that lack a claim, as "marker: claim".
fn option_problems(chapter: &str) -> Vec<String> {
    OPTION_CLAIMS
        .iter()
        .flat_map(|&(marker, claims)| {
            missing(&list_entry(chapter, marker), claims)
                .into_iter()
                .map(move |claim| format!("{marker}: {claim}"))
        })
        .collect()
}

/// The Stone Shadow, Tray Reflection, Stone Pose, built-in views, Backdrop and tab
/// entries say what the Grading tray and the Contrast view do not offer and that the choice is
/// kept; chapters 9 and 23 quote the reason chips as the Lighting tab writes them.
///
/// Fails when an entry drops its sentence, when the sentence stands in another entry only, and
/// on the chip texts "(not used with this light)".
#[test]
fn the_manual_says_where_the_tray_options_are_not_available() {
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        assert!(!preset.tray_options_apply(), "{preset:?}");
    }
    assert!(LightingPreset::LightTent.tray_options_apply());
    let pages = format!("{CHAPTER}\n{PANEL}");
    assert_eq!(option_problems(&pages), [] as [String; 0]);

    let entries: Vec<String> = OPTION_CLAIMS
        .iter()
        .map(|&(marker, _)| list_entry(&pages, marker))
        .collect();
    assert_eq!(option_problems(&entries.join("\n")), [] as [String; 0]);
    let mut moved = entries.clone();
    moved[0] = moved[0].replacen(RETENTION, "", 1);
    assert_ne!(moved[0], entries[0]);
    moved[1].push(' ');
    moved[1].push_str(RETENTION);
    assert_eq!(
        option_problems(&moved.join("\n")),
        [format!("{}: {RETENTION}", OPTION_CLAIMS[0].0)]
    );

    for (term, claim) in [
        ("Stone Pose", POSE),
        ("Stone Shadow", RETENTION),
        ("Tray Reflection", RETENTION),
    ] {
        let entry = glossary_entry(GLOSSARY, term).unwrap_or_else(|| panic!("no entry {term}"));
        assert!(
            entry.contains(claim),
            "the glossary's {term} lacks {claim:?}"
        );
    }

    let chips = ["not with HDR", "needs a backdrop", "not with this light"];
    for chip in chips {
        assert!(LIGHTING_TAB.contains(&format!("\"{chip}\"")), "{chip}");
    }
    for (name, text) in [
        ("chapter 9", section(RENDERING, "Tray Reflection")),
        ("chapter 23", flat(JOBS)),
    ] {
        for chip in chips {
            assert!(
                text.contains(&format!("\"{chip}\"")),
                "{name} lacks {chip:?}"
            );
        }
        assert!(
            !text.contains(concat!("(not used with ", "this light)")),
            "{name}"
        );
    }
}
