//! The old names of things in what a user reads: the manual, the documents for users, and the
//! strings of the screen and of the program.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::app_source::{self, production_sources, sources};
use pleochroma_rules::{AllowFile, Breach, SourceText, is_technical, retired_in};

use super::{RETIRED_NAME, marks::without_code, screen_names::is_log_text};

/// Old names that are right where they stand.
pub const ALLOWED: &[AllowFile] = &[
    search_phrases("Live Render"),
    search_phrases("tier list"),
    search_phrases("Stone Width"),
    AllowFile {
        path: "src/settings/model/app_settings.rs",
        rule: RETIRED_NAME,
        term: "thumbnail",
        reason: "The name of a function that gives a stored setting its default, in an attribute.",
    },
    AllowFile {
        path: "docs/manual/appendix-a-glossary.md",
        rule: RETIRED_NAME,
        term: "schedule",
        reason: "The note on preferred terms names the old phrase.",
    },
    AllowFile {
        path: "README.md",
        rule: RETIRED_NAME,
        term: "schedules",
        reason: "What a graphics compiler does with its instructions.",
    },
];

const fn search_phrases(term: &'static str) -> AllowFile {
    AllowFile {
        path: "../../crates/pleochroma-editor/src/guide/web_offer.rs",
        rule: RETIRED_NAME,
        term,
        reason: "A phrase that is searched for in the lessons, not a text that a user reads.",
    }
}

/// The documents beside the manual that users read.
const PAGES: &[&str] = &[
    "docs/settings.md",
    "docs/export.md",
    "docs/remote-rendering.md",
    "README.md",
];

/// The files whose rows hold search keywords behind their category.
const PALETTE_FILES: &[&str] = &[
    "src/gui/commands/table.rs",
    "src/gui/commands/table/table_library.rs",
    "src/gui/commands/table/table_view.rs",
];

/// The strings of a source that a user can read, with their lines: not an import path, a log
/// text, an identifier of [`pleochroma_rules::TECHNICAL`] or the search keywords of a command.
pub fn read_texts(source: &SourceText) -> Vec<(usize, String)> {
    let palette = PALETTE_FILES.contains(&source.path());
    let mut after = 0;
    let mut texts = Vec::new();
    for literal in source.literals() {
        let keywords = palette
            && source
                .code_in(after..literal.span.start)
                .contains("Category::");
        after = literal.span.end;
        if !literal.import
            && !keywords
            && !is_technical(&literal.text)
            && !is_log_text(source, &literal)
        {
            texts.push((literal.line, literal.text));
        }
    }
    texts
}

/// Catalogue rows and files opened for editing are designs. Keep underscores inside a token
/// so a database identifier such as `diagram_entries` is never mistaken for a word of prose.
fn diagram_names(source: &SourceText) -> Vec<(usize, String)> {
    read_texts(source)
        .into_iter()
        .filter(|(_, text)| {
            text.split(|ch: char| !ch.is_alphanumeric() && ch != '_').any(|word| {
                word.eq_ignore_ascii_case("diagram") || word.eq_ignore_ascii_case("diagrams")
            })
        })
        .collect()
}

#[test]
fn the_library_and_loader_call_a_design_a_design() {
    let source = SourceText::new(
        "src/gui/library/detail/sample.rs",
        r#"
        show_toast("Diagram not found.");
        warn!("The diagram load failed.");
        show_toast("Could not load the design.");
        db.query("SELECT * FROM diagram_entries JOIN diagram_details ON diagram_entries.id = diagram_details.entry_id");
        check_columns("diagram_entries");
        show_toast("The diagrams could not be loaded from diagram_entries.");
        show_toast("Diagram-entry loading failed.");
        "#,
    )
    .expect("Rust source");
    assert_eq!(
        diagram_names(&source),
        [
            (2, "Diagram not found.".to_owned()),
            (7, "The diagrams could not be loaded from diagram_entries.".to_owned()),
            (8, "Diagram-entry loading failed.".to_owned()),
        ]
    );

    let mut found = Vec::new();
    for source in production_sources().iter().filter(|source| {
        let path = source.path();
        path.starts_with("src/gui/library/") || path.starts_with("src/gui/editor/loading/")
    }) {
        found.extend(diagram_names(source).into_iter().map(|(line, text)| {
            format!("{}:{line}: {text}", source.path())
        }));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The blocks of a Markdown page with their first lines, without code, link targets and HTML
/// comments.
fn read_blocks(page: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let lines: Vec<&str> = page
        .lines()
        .map(|line| {
            let fence = line.trim_start().starts_with("```");
            fenced ^= fence;
            if fence || fenced { "" } else { line }
        })
        .collect();
    let text = without_html_comments(&lines.join("\n"));
    let mut blocks = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    for (index, line) in text.lines().chain([""]).enumerate() {
        if !line.trim().is_empty() {
            block.push(line);
        } else if !block.is_empty() {
            let shown = without_targets(&without_code(&block.join("\n")));
            blocks.push((index + 1 - block.len(), shown));
            block.clear();
        }
    }
    blocks
}

/// The page without its HTML comments; the line breaks inside them stay.
fn without_html_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        let Some((inside, after)) = comment.split_once("-->") else {
            break;
        };
        out.push_str(before);
        out.extend(inside.chars().filter(|&ch| ch == '\n'));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The text with the target of every link left out.
fn without_targets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, link)) = rest.split_once("](") {
        let Some((_, after)) = link.split_once(')') else {
            break;
        };
        out.push_str(before);
        out.push(']');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// One breach for each old name in a text; the breach's text is the old name.
fn breaches_in(path: &str, line: usize, text: &str) -> Vec<Breach> {
    retired_in(text)
        .into_iter()
        .map(|retired| Breach {
            path: path.to_owned(),
            line,
            rule: RETIRED_NAME,
            text: retired.old.to_owned(),
            words: Vec::new(),
        })
        .collect()
}

/// Every old name in what a user reads.
pub fn app_breaches() -> Vec<Breach> {
    let chapters = manual::CHAPTERS.iter().map(|chapter| {
        (
            format!("docs/manual/{}.md", chapter.stem),
            chapter.source.to_owned(),
        )
    });
    let pages = PAGES
        .iter()
        .map(|&path| (path.to_owned(), app_source::read(path)));
    let mut found = Vec::new();
    for (path, page) in chapters.chain(pages) {
        for (line, block) in read_blocks(&page) {
            found.extend(breaches_in(&path, line, &block));
        }
    }
    let editor = sources("../../crates/pleochroma-editor/src", "rs")
        .into_iter()
        .filter(|source| {
            !source
                .path()
                .split('/')
                .any(|part| part.contains("test") || part.contains("harness"))
        })
        .map(|source| source.without_test_items(&["ui-harness"]));
    for source in sources("ui", "slint")
        .into_iter()
        .chain(production_sources())
        .chain(editor)
    {
        for (line, text) in read_texts(&source) {
            found.extend(breaches_in(source.path(), line, &text));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use pleochroma_cut_test_support::app_source::{read, source, sources};
    use pleochroma_rules::{SlintTree, flat};

    use super::{manual, production_sources, read_blocks, read_texts, retired_in};

    const CONTENTS: &str = "docs/manual/README.md";
    const CONTENTS_CUT: &str = "click-to-cut in the Rough Planner's 3D view";
    const CONTENTS_RESULTS: &str = "the Rough Planner's 3D view, the ranked layouts";

    fn calls_the_design_picture_a_3d_view(path: &str, text: &str) -> bool {
        if path.starts_with("ui/components/rough_planner/")
            || path.starts_with("ui/components/rough_colour/")
            || path.starts_with("ui/rough_colour_window/")
            || path.starts_with("src/gui/rough_plan/")
            || path.starts_with("src/gui/rough_colour/")
            || matches!(
                path,
                "ui/rough_planner_window.slint"
                    | "ui/rough_colour_window.slint"
                    | "docs/manual/15-planning-a-rough.md"
                    | "docs/manual/24-planning-results.md"
                    | "docs/manual/37-saved-rough-plans.md"
            )
        {
            return false;
        }
        let planner_phrases: &[&str] = match path {
            CONTENTS => &[CONTENTS_CUT, CONTENTS_RESULTS],
            "docs/manual/17-preferences-and-accessibility.md" => &["the Rough Planner's 3D view"],
            "docs/manual/22-tutorials.md" => &["the 3D view and takes a cut back"],
            "docs/manual/25-crystal-axis.md" => &[
                "face of the rough in the 3D view",
                "In the 3D view the rough's axis",
                "turn the stone by hand in the 3D view",
            ],
            _ => &[],
        };
        let mut text = flat(text);
        for &phrase in planner_phrases {
            text = text.replace(phrase, "");
        }
        text.contains("3D view")
    }

    #[test]
    fn only_the_rough_planner_calls_its_picture_the_3d_view() {
        let button_file = "ui/components/app/tab_3d_content.slint";
        assert!(
            read_texts(&source(button_file))
                .iter()
                .any(|(_, text)| text == "3D View"),
            "the named one-pane button keeps its label"
        );
        assert!(calls_the_design_picture_a_3d_view(
            button_file,
            "See the 3D\nview."
        ));
        assert!(!calls_the_design_picture_a_3d_view(
            "ui/components/rough_planner/fit_view.slint",
            "See the 3D view."
        ));

        let mut findings = Vec::new();
        for file in sources("ui", "slint").into_iter().chain(production_sources()) {
            for (line, text) in read_texts(&file) {
                if calls_the_design_picture_a_3d_view(file.path(), &text) {
                    findings.push(format!("{}:{line}: {text}", file.path()));
                }
            }
        }
        for chapter in manual::CHAPTERS {
            let path = format!("docs/manual/{}.md", chapter.stem);
            for (line, text) in read_blocks(chapter.source) {
                if calls_the_design_picture_a_3d_view(&path, &text) {
                    findings.push(format!("{path}:{line}: {text}"));
                }
            }
        }
        assert!(findings.is_empty(), "say picture:\n{}", findings.join("\n"));
    }

    #[test]
    fn both_planner_contents_entries_name_the_rough_planners_3d_view() {
        let contents = read(CONTENTS);
        for (start, phrase) in [
            ("15. [Planning a Rough](", CONTENTS_CUT),
            ("24. [Planning and Reading the Results](", CONTENTS_RESULTS),
        ] {
            let mut lines = contents.lines().skip_while(|line| !line.starts_with(start));
            let first = lines.next().expect("the Rough Planner chapter entry");
            let entry = std::iter::once(first)
                .chain(lines.take_while(|line| line.starts_with("    ")))
                .collect::<Vec<_>>()
                .join(" ");
            assert!(flat(&entry).contains(phrase), "{entry}");
            assert!(!calls_the_design_picture_a_3d_view(CONTENTS, &entry), "{entry}");
            assert!(calls_the_design_picture_a_3d_view(
                CONTENTS,
                &format!("{entry} See the 3D view.")
            ));
        }
    }

    /// Whether `text` writes a renderer name without its hyphen.
    fn names_a_renderer_apart(text: &str) -> bool {
        retired_in(text)
            .iter()
            .any(|retired| matches!(retired.old, "Path Traced" | "Ray Traced"))
    }

    #[test]
    fn retired_solve_and_baseline_button_names_are_recognized() {
        let retired: Vec<_> = retired_in("Use Cancel/Abandon, Abandon Solve or Set Baseline.")
            .into_iter()
            .map(|name| (name.old, name.say))
            .collect();
        assert_eq!(
            retired,
            [
                ("Abandon Solve", "Cancel Solve"),
                ("Cancel/Abandon", "Cancel"),
                ("Set Baseline", "Set as Baseline"),
            ]
        );
        assert!(retired_in("Use Cancel Solve or Set as Baseline.").is_empty());
    }

    /// The renderer names without their hyphen stand in no comment of the screen or the program
    /// and not on the benchmark page. The strings are counted by the known-breach list.
    #[test]
    fn retired_names_are_gone() {
        assert!(names_a_renderer_apart("the Ray\nTraced engine"));
        let commented: Vec<String> = sources("ui", "slint")
            .into_iter()
            .chain(sources("src", "rs"))
            .filter(|file| {
                let comments: Vec<String> =
                    file.comments().into_iter().map(|line| line.text).collect();
                names_a_renderer_apart(&comments.join(" "))
            })
            .map(|file| file.path().to_owned())
            .collect();
        assert!(commented.is_empty(), "{commented:?}");
        let page = "docs/live-render-benchmark.md";
        assert!(!names_a_renderer_apart(&read(page)), "{page}");

        let refusal = "Adaptive sampling is for the Path-Traced renderer: the Ray-Traced engine's \
                       taps are a fixed set, with no noise to converge.";
        let worker = source("src/bridge/export_thread/worker/core/adaptive.rs");
        assert!(
            worker
                .literals()
                .iter()
                .any(|literal| flat(&literal.text) == refusal),
            "the refusal of an adaptive Ray-Traced render"
        );
    }

    /// The tilt batch's row of this computer draws `BatchModel.lanes_text` and is not read out:
    /// the bar below it says the same.
    #[test]
    fn the_tilt_batch_row_of_this_computer_is_drawn_and_not_read_out() {
        let tree = SlintTree::new(&source("ui/components/tilt_batch_dialog.slint"));
        let wanted = "BatchModel.lanes_text(root.local_active, root.local_lane_total)";
        let rows: Vec<usize> = (0..tree.blocks().len())
            .filter(|&id| {
                tree.bindings(id)
                    .iter()
                    .any(|binding| binding.name == "text" && binding.value.contains(wanted))
            })
            .collect();
        let [row] = rows[..] else {
            panic!("one element draws the row, found {rows:?}");
        };
        assert!(tree.bindings(row).iter().any(|binding| {
            binding.name == "accessible-role" && binding.value.contains("none")
        }));
    }
}
