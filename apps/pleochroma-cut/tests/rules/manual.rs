//! The user manual held against the program: the names it prints, its quotes and references,
//! and its shape.

mod marks;
mod retired_names;
mod screen_names;
mod shape;
#[cfg(test)]
mod tests;

use pleochroma_cut::gui::help::manual::ManualChapter;
use pleochroma_editor::help::markdown::{BlockKind, plain_text};
use pleochroma_rules::{Breach, flat};

use self::{
    marks::{Kind, Mark},
    screen_names::{Found, ScreenNames},
};

/// A bold name that the program does not show.
pub const MANUAL_NAME: &str = "manual_name";
/// A bold name that only a screen reader says.
pub const MANUAL_SPOKEN_NAME: &str = "manual_spoken_name";
/// A control of the Advanced interface whose section does not say so.
pub const MANUAL_ADVANCED: &str = "manual_advanced";
/// A quoted text that the program does not show.
pub const MANUAL_QUOTE: &str = "manual_quote";
/// A reference to a chapter or heading that is not there.
pub const MANUAL_REFERENCE: &str = "manual_reference";
/// A heading that is not in Title Case, or a figure that is only a comment.
pub const MANUAL_HEADING: &str = "manual_heading";
/// An old name of a thing.
pub const RETIRED_NAME: &str = "retired_name";
/// A feature that only a special build has.
pub const MANUAL_SPECIAL_BUILD: &str = "manual_special_build";

/// What only a special build draws, in lower case. Code spans count for the feature names alone.
const SPECIAL_BUILD: [&str; 2] = ["adaptive sampling", "path cache"];
const SPECIAL_FEATURES: [&str; 2] = ["adaptive-sampling", "physical-color"];

/// One breach per place of `source` (a chapter's text) that names a feature the shipped program
/// lacks.
///
/// A name that runs over a line break is found once, at the line where it begins.
fn special_build_breaches(stem: &str, source: &str) -> Vec<Breach> {
    let plain: Vec<String> = source.lines().map(marks::without_code).collect();
    let mut found = Vec::new();
    for (index, (raw, line)) in source.lines().zip(&plain).enumerate() {
        let here = line.trim().to_lowercase();
        let next = plain
            .get(index + 1)
            .map_or_default(|below| below.trim().to_lowercase());
        let joined = format!("{here} {next}");
        let controls = SPECIAL_BUILD.iter().flat_map(|&name| {
            let here_length = here.len();
            joined
                .match_indices(name)
                .filter(move |&(at, _)| at < here_length)
                .map(move |_| name)
        });
        let written = raw.to_lowercase();
        let features = SPECIAL_FEATURES
            .iter()
            .flat_map(|&name| std::iter::repeat_n(name, written.matches(name).count()));
        found.extend(controls.chain(features).map(|name| Breach {
            path: format!("docs/manual/{stem}.md"),
            line: index + 1,
            rule: MANUAL_SPECIAL_BUILD,
            text: name.to_owned(),
            words: Vec::new(),
        }));
    }
    found
}

/// The sections that speak of the phone and the web app: stem and anchor.
const OTHER_APPS: &[(&str, &str)] = &[
    ("25-crystal-axis", "mobile-and-web"),
    ("30-the-coordinator-window", "on-the-phone"),
    ("30-the-coordinator-window", "notes-for-the-android-app"),
];

/// Whether the section `section` of `chapter` speaks of the phone or the web app.
fn speaks_of_other_apps(chapter: &ManualChapter, section: usize) -> bool {
    chapter.parsed.sections.get(section).is_some_and(|found| {
        OTHER_APPS
            .iter()
            .any(|&(stem, anchor)| stem == chapter.stem && found.slug == anchor)
    })
}

const LIBRARY_HEADER_NAME: &str = "More Actions";
const LIBRARY_HEADER_CUE: &str =
    "Look for the three-dot button in that header. A screen reader calls it More Actions.";

struct LibraryHeaderInstruction {
    stem: &'static str,
    section: &'static str,
    route: &'static str,
    item: &'static str,
}

const LIBRARY_HEADER_INSTRUCTIONS: &[LibraryHeaderInstruction] = &[
    LibraryHeaderInstruction {
        stem: "17-preferences-and-accessibility",
        section: "simple-and-advanced",
        route: "**More Actions > Export Gem Cut Studio File** in a library design's header.",
        item: "Export Gem Cut Studio File",
    },
    LibraryHeaderInstruction {
        stem: "22-tutorials",
        section: "building-a-tutorial-from-a-library-design",
        route: "Click **More Actions** in the design header and choose **Build This Design**.",
        item: "Build This Design",
    },
];

/// The named header instruction identifies the icon for a sighted reader and gives its
/// accessible name in the same list item. A use elsewhere is still a spoken-only name.
fn names_library_header_icon(chapter: &ManualChapter, mark: &Mark, marks: &[Mark]) -> bool {
    if mark.text != LIBRARY_HEADER_NAME {
        return false;
    }
    let Some(instruction) = LIBRARY_HEADER_INSTRUCTIONS
        .iter()
        .find(|instruction| instruction.stem == chapter.stem)
    else {
        return false;
    };
    let section = chapter.parsed.sections.get(mark.section);
    let block = chapter.parsed.blocks.get(mark.block);
    section.is_some_and(|section| section.slug == instruction.section)
        && block.is_some_and(|block| {
            block.kind == BlockKind::ListItem
                && flat(&block.text)
                    .ends_with(&format!("{} {LIBRARY_HEADER_CUE}", instruction.route))
        })
        && marks.iter().filter(|other| {
            other.kind == Kind::Control
                && other.block == mark.block
                && other.text == LIBRARY_HEADER_NAME
        }).count() == 1
}

/// The bold names that are not drawn, or that are Advanced without a word of it. `others` holds
/// the names of the phone and the web app.
fn control_breaches(
    names: &ScreenNames,
    others: &ScreenNames,
    chapter: &ManualChapter,
    source: &str,
    marks: &[Mark],
) -> Vec<Breach> {
    marks
        .iter()
        .filter(|mark| mark.kind == Kind::Control)
        .filter_map(|mark| {
            let found = names.find(&mark.text);
            if found != (Found::Drawn { advanced_only: false })
                && speaks_of_other_apps(chapter, mark.section)
                && matches!(others.find(&mark.text), Found::Drawn { .. })
            {
                return None;
            }
            let rule = match found {
                Found::Missing => MANUAL_NAME,
                Found::SpokenOnly if names_library_header_icon(chapter, mark, marks) => return None,
                Found::SpokenOnly => MANUAL_SPOKEN_NAME,
                Found::Drawn {
                    advanced_only: true,
                } if !says_advanced(chapter, mark) => MANUAL_ADVANCED,
                Found::Drawn { .. } => return None,
            };
            Some(breach(chapter, source, rule, &mark.text))
        })
        .collect()
}

/// The quoted texts that the program does not show.
fn quote_breaches(
    names: &ScreenNames,
    others: &ScreenNames,
    chapter: &ManualChapter,
    source: &str,
    marks: &[Mark],
) -> Vec<Breach> {
    marks
        .iter()
        .filter(|mark| mark.kind == Kind::Quote && !names.says(&mark.text))
        .filter(|mark| {
            !(speaks_of_other_apps(chapter, mark.section) && others.says(&mark.text))
        })
        .map(|mark| breach(chapter, source, MANUAL_QUOTE, &mark.text))
        .collect()
}

/// The references of a chapter that lead nowhere: one breach for each missing chapter and one
/// for a missing heading.
fn reference_breaches(
    chapters: &[ManualChapter],
    chapter: &ManualChapter,
    source: &str,
    marks: &[Mark],
) -> Vec<Breach> {
    let numbered = |number: usize| {
        chapters
            .iter()
            .find(|chapter| chapter_number(chapter) == Some(number))
    };
    let mut found = Vec::new();
    for mark in marks.iter().filter(|mark| mark.kind == Kind::Reference) {
        let (head, quoted) = match mark.text.split_once('"') {
            Some((head, rest)) => (head, Some(rest.strip_suffix('"').unwrap_or(rest))),
            None => (mark.text.as_str(), None),
        };
        let wrong = if head.starts_with("Chapter") {
            let numbers = chapter_numbers(head);
            let missing = numbers
                .iter()
                .filter(|&&number| numbered(number).is_none())
                .count();
            let heading_gone = quoted
                .zip(numbers.first().and_then(|&number| numbered(number)))
                .is_some_and(|(heading, of)| !has_heading(of, heading));
            missing + usize::from(heading_gone)
        } else {
            usize::from(quoted.is_some_and(|heading| !has_heading(chapter, heading)))
        };
        found.extend(
            std::iter::repeat_with(|| breach(chapter, source, MANUAL_REFERENCE, &mark.text))
                .take(wrong),
        );
    }
    found
}

/// The chapters a reference names; `N to M` names every number of the range.
fn chapter_numbers(head: &str) -> Vec<usize> {
    let numbers: Vec<usize> = head
        .split(|ch: char| !ch.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
        .collect();
    match numbers[..] {
        [first, last] if head.contains(" to ") => (first..=last).collect(),
        _ => numbers,
    }
}

/// The number in a chapter's title; an appendix has none.
fn chapter_number(chapter: &ManualChapter) -> Option<usize> {
    chapter
        .parsed
        .title
        .split_once('.')
        .and_then(|(number, _)| number.parse().ok())
}

fn has_heading(chapter: &ManualChapter, heading: &str) -> bool {
    let heading = plain_text(heading).to_lowercase();
    chapter
        .parsed
        .sections
        .iter()
        .any(|section| section.title.to_lowercase() == heading)
}

/// Whether the word "Advanced" stands in the mark's block, earlier in its section, or in a
/// heading above it.
fn says_advanced(chapter: &ManualChapter, mark: &Mark) -> bool {
    let says = |text: &str| {
        text.split(|ch: char| !ch.is_alphanumeric())
            .any(|word| word == "Advanced")
    };
    let parsed = &chapter.parsed;
    let in_section = parsed
        .blocks
        .iter()
        .take(mark.block + 1)
        .any(|block| block.section == mark.section && says(&block.plain_text()));
    if in_section {
        return true;
    }
    let Some(own) = parsed.sections.get(mark.section) else {
        return false;
    };
    let mut lowest = own.level;
    parsed.sections[..mark.section].iter().rev().any(|section| {
        if section.level >= lowest {
            return false;
        }
        lowest = section.level;
        says(&section.title)
    })
}

/// A breach at the first line that holds the text, else its first three words, else line 1.
fn breach(chapter: &ManualChapter, source: &str, rule: &'static str, text: &str) -> Breach {
    let line_with = |needle: &str| source.lines().position(|line| line.contains(needle));
    let start = text.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    let line = line_with(text)
        .or_else(|| line_with(&start))
        .map_or(1, |index| index + 1);
    Breach {
        path: format!("docs/manual/{}.md", chapter.stem),
        line,
        rule,
        text: text.to_owned(),
        words: Vec::new(),
    }
}
