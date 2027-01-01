//! The manual chapters the lessons send the learner to.
//!
//! A lesson may point to a manual chapter in one form: "Chapter N of the manual: <the
//! chapter's heading>." The desktop manual's files are named `NN-<slug>.md` and open with
//! `# N. <heading>`, so a renumbered or renamed chapter fails this test instead of sending
//! the learner to the wrong place. Every built-in lesson is read as the desktop and as the
//! browser show it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pleochroma_editor::guide::{
    CURRICULUM, Guide, GuideCatalog, StepField, WebLibrary, screen_text, welcome_tour_guide,
};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every manual file's name and first line, sorted by name.
fn chapters() -> Vec<(String, String)> {
    let dir = workspace().join("apps/pleochroma-cut/docs/manual");
    let entries = fs::read_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    let mut files: Vec<(String, String)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let first = text.lines().next().unwrap_or_default().to_owned();
            (name, first)
        })
        .collect();
    files.sort();
    assert!(
        files.len() > 30,
        "read only {} manual files from {}",
        files.len(),
        dir.display()
    );
    files
}

/// Every chapter reference in `text`, as `(number, title)`. A reference in any other form
/// than "Chapter N of the manual: <title>." fails the test with the text that holds it.
fn chapter_references(text: &str) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("Chapter ") {
        rest = &rest[at + "Chapter ".len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let number: u32 = digits
            .parse()
            .unwrap_or_else(|_| panic!("a Chapter without a number in {text:?}"));
        let after = &rest[digits.len()..];
        let body = after.strip_prefix(" of the manual: ").unwrap_or_else(|| {
            panic!(
                "a chapter is named in another form than \"Chapter N of the manual: Title.\": \
                 {text:?}"
            )
        });
        let end = body
            .find('.')
            .unwrap_or_else(|| panic!("a chapter reference has no sentence end: {text:?}"));
        found.push((number, body[..end].to_owned()));
        rest = &body[end..];
    }
    found
}

/// The bold titles that open a list point, joined by commas and "and".
fn opening_titles(point: &str) -> Vec<String> {
    let mut titles = Vec::new();
    let mut rest = point;
    while let Some((title, after)) = rest
        .strip_prefix("**")
        .and_then(|open| open.split_once("**"))
    {
        titles.push(title.to_owned());
        let Some(next) = [", and ", ", ", " and "]
            .into_iter()
            .find_map(|joint| after.strip_prefix(joint))
        else {
            break;
        };
        rest = next;
    }
    titles
}

/// The sections of the tutorial list in the tutorials chapter, each with its lessons' titles.
fn listed_lessons(chapter: &str) -> Vec<(String, Vec<String>)> {
    let (_, after) = chapter
        .split_once("## The Tutorials, Area by Area")
        .expect("the list of lessons");
    let list = after.split("\n## ").next().unwrap_or(after);
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for block in list.split("\n\n") {
        let block = block.trim();
        if let Some(rest) = block.strip_prefix("Section **") {
            let name = rest.split("**").next().unwrap_or_default();
            sections.push((name.to_owned(), Vec::new()));
        } else if let Some(points) = block.strip_prefix("- ")
            && let Some((_, titles)) = sections.last_mut()
        {
            for point in points.split("\n- ") {
                let line = point.split_whitespace().collect::<Vec<_>>().join(" ");
                titles.extend(opening_titles(&line));
            }
        }
    }
    sections
}

#[test]
fn the_reader_of_the_lesson_list_takes_the_opening_titles_only() {
    let chapter = "# 22. Tutorials\n\n\
## The Tutorials, Area by Area\n\n\
An introduction with a **Bold** word.\n\n\
Section **One**:\n\n\
- **First Lesson** opens **Preferences**.\n\
- **A Title Over\n  Two Lines** does it.\n\n\
### Next Part\n\n\
Section **Two**:\n\n\
- **Interface Scale**, **High Contrast** and **Larger Handles** each change one setting.\n\n\
## The Guide Panel\n\n\
- **Next** goes on.\n";
    let section = |name: &str, titles: &[&str]| {
        (
            name.to_owned(),
            titles.iter().map(|title| (*title).to_owned()).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        listed_lessons(chapter),
        vec![
            section("One", &["First Lesson", "A Title Over Two Lines"]),
            section(
                "Two",
                &["Interface Scale", "High Contrast", "Larger Handles"]
            ),
        ]
    );
}

#[test]
fn the_manual_lists_every_lesson_in_its_section_and_no_other() {
    let text = fs::read_to_string(workspace().join("apps/pleochroma-cut/docs/manual/22-tutorials.md"))
        .expect("the chapter")
        .replace("\r\n", "\n");
    let catalog = GuideCatalog::new();
    let expected: Vec<(String, Vec<String>)> = CURRICULUM
        .iter()
        .map(|(category, ids)| {
            let titles = ids
                .iter()
                .map(|id| {
                    catalog
                        .get(id)
                        .unwrap_or_else(|| panic!("no lesson {id}"))
                        .title
                        .clone()
                })
                .collect();
            (category.label().to_owned(), titles)
        })
        .collect();
    let listed = listed_lessons(&text);
    let names = |sections: &[(String, Vec<String>)]| {
        sections
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&listed), names(&expected), "the sections of the list");
    for ((section, titles), (_, wanted)) in listed.iter().zip(&expected) {
        assert_eq!(titles, wanted, "the lessons of the section {section:?}");
    }
    let total: usize = listed.iter().map(|(_, titles)| titles.len()).sum();
    assert!(total > 90, "only {total} lessons are listed");
}

/// The numbered points of the welcome tour's list in the tutorials chapter, each as one line.
fn tour_points(chapter: &str) -> Vec<String> {
    let (_, after) = chapter
        .split_once("## The Welcome Tour")
        .expect("the section of the welcome tour");
    let section = after.split("\n### ").next().unwrap_or(after);
    let mut points: Vec<String> = Vec::new();
    let mut inside = false;
    for line in section.lines() {
        let numbered = line.split_once(". ").filter(|(number, _)| {
            !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit())
        });
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((_, rest)) = numbered {
            points.push(words(rest));
            inside = true;
        } else if inside
            && line.starts_with(' ')
            && let Some(point) = points.last_mut()
        {
            point.push(' ');
            point.push_str(&words(line));
        } else {
            inside = false;
        }
    }
    points
}

/// Fails when the list of the tour's steps is not the tour, or its third or sixth point leaves
/// out a control the step names.
#[test]
fn the_manual_lists_the_steps_of_the_welcome_tour() {
    let text = fs::read_to_string(workspace().join("apps/pleochroma-cut/docs/manual/22-tutorials.md"))
        .expect("the chapter")
        .replace("\r\n", "\n");
    let points = tour_points(&text);
    let openers: Vec<String> = points
        .iter()
        .map(|point| {
            let bold = point.split("**").nth(1).unwrap_or_default();
            bold.trim_end_matches('.').to_owned()
        })
        .collect();
    let tour = welcome_tour_guide();
    let titles: Vec<String> = tour.steps.iter().map(|step| step.title.clone()).collect();
    assert_eq!(openers, titles, "the points of the manual and the steps of the tour");
    assert_eq!(
        titles,
        [
            "Welcome to Pleochroma Cut",
            "The library",
            "The command bar",
            "The tier table",
            "The inspector",
            "The picture",
            "Simple and Advanced",
            "Help and the command palette",
        ]
    );

    // The names marked in the action of the step `title` that starts with `start`.
    let names_of = |title: &str, start: &str| -> Vec<String> {
        let step = tour
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("no step {title:?}"));
        let at = step
            .actions
            .iter()
            .position(|action| action.starts_with(start))
            .unwrap_or_else(|| panic!("{title:?}: no action starts with {start:?}"));
        step.field_control_names(StepField::Action(at))
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    let menu = names_of("The command bar", "The File menu at the right holds");
    assert_eq!(
        menu,
        ["File", "New Design...", "Open...", "Load Selected", "Save"]
    );
    for name in &menu {
        assert!(points[2].contains(name.as_str()), "{name}: {}", points[2]);
    }
    let buttons = names_of("The picture", "The buttons choose");
    for name in ["Solid", "Path-Traced", "Ray-Traced", "Diagram"] {
        assert!(buttons.iter().any(|found| found == name), "{name}: {buttons:?}");
        assert!(points[5].contains(name), "{name}: {}", points[5]);
    }
    assert!(points[5].contains("1 to 5"), "{}", points[5]);
    assert!(
        tour.steps[5]
            .actions
            .iter()
            .any(|action| action.contains("1 to 5"))
    );
}

/// A chapter title with a non-ASCII letter: the scan for the next reference resumes right
/// after the title's period, which is a byte offset into the text after the prefix.
#[test]
fn a_chapter_title_with_a_non_ascii_letter_still_reads_the_next_reference() {
    let text = "See Chapter 1 of the manual: Ab\u{fc}defghijklmnopqr. Then Chapter 2 of the \
                manual: Two.";
    assert_eq!(
        chapter_references(text),
        vec![
            (1, "Ab\u{fc}defghijklmnopqr".to_owned()),
            (2, "Two".to_owned()),
        ]
    );
}

#[test]
fn every_manual_chapter_a_lesson_names_is_that_chapter() {
    let chapters = chapters();
    let catalog = GuideCatalog::new();
    let mut guides: Vec<Guide> = catalog.all().to_vec();
    guides.extend(catalog.web_guides(WebLibrary::Available));
    let mut references = 0;
    for guide in &guides {
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                let text = screen_text(step.text(field));
                for (number, title) in chapter_references(&text) {
                    references += 1;
                    let at = format!(
                        "{} / {:?} {field:?}: Chapter {number} {title:?}",
                        guide.id, step.title
                    );
                    let prefix = format!("{number:02}-");
                    let matching: Vec<&(String, String)> = chapters
                        .iter()
                        .filter(|(name, _)| name.starts_with(&prefix))
                        .collect();
                    assert_eq!(
                        matching.len(),
                        1,
                        "{at}: {} manual files start with {prefix:?}",
                        matching.len()
                    );
                    let (name, first) = matching[0];
                    let heading = format!("# {number}. {title}");
                    assert_eq!(first, &heading, "{at}: {name} opens with {first:?}");
                }
            }
        }
    }
    assert!(
        references > 0,
        "no lesson points to a manual chapter in the one form"
    );
}
