//! What chapters 23 to 30 leave to the developer documents, and the names and states they use.

use pleochroma_cut_test_support::{
    app_source::{self, source},
    markdown::{Page, missing},
};
use pleochroma_editor::help::markdown::{BlockKind, parse_chapter};
use pleochroma_render_jobs::{
    rows::{ResultAccess, RowFlag, RowJob, RowKind, queue_view, row_view},
    state::JobState,
};

use super::{CHAPTERS, held};
use crate::{assert_absent, starts_a_block};

const RENDER_JOBS: &str = "23-render-jobs";
const MATERIALS: &str = "29-custom-materials-and-color-patterns";
const COORDINATOR: &str = "30-the-coordinator-window";

/// The names of the Cargo features of the app that hold a hyphen.
fn hyphenated_features(manifest: &str) -> Vec<&str> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[features]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#') && line.contains(" = ["))
        .filter_map(|line| line.split_once(" = ").map(|(name, _)| name.trim()))
        .filter(|name| name.contains('-'))
        .collect()
}

/// The chapters on render jobs and custom materials name no feature and no control of a special
/// build, and keep the three options that work in every build.
#[test]
fn the_jobs_and_custom_material_chapters_describe_no_special_build() {
    let manifest = app_source::read("Cargo.toml");
    let features = hyphenated_features(&manifest);
    for feature in ["adaptive-sampling", "physical-color"] {
        assert!(features.contains(&feature), "{features:?}");
    }

    let mut gone = vec![
        "Adaptive Sampling",
        "adaptive sampling",
        "Target Noise",
        "Path Cache",
        "path cache",
        "Keep for Re-Renders",
        "Color Mode",
        "Fantasy",
        "Chromophore",
    ];
    gone.extend(features);
    for stem in [RENDER_JOBS, MATERIALS] {
        assert_eq!(held(&Page::topic(stem), &gone), [] as [&str; 0], "{stem}");
    }

    let by_hand = Page::topic("23-render-jobs#running-a-job-file-by-hand");
    for kept in [
        "| `--path-cache` |",
        "| `--persist-cache` |",
        "| `--cache-dir FOLDER` |",
    ] {
        assert!(by_hand.contains(kept), "{kept}: {by_hand}");
    }
    assert_eq!(
        held(
            &by_hand,
            &["--adaptive", "--target-noise", "--min-spp", "--noise-metric"],
        ),
        [] as [&str; 0],
        "{by_hand}"
    );
}

/// Each passage the manual left to the developer document stands under its heading.
#[test]
fn the_special_builds_document_holds_what_the_manual_lost() {
    let page = Page::open("docs/special-builds.md");

    let adaptive = page.section("Adaptive Sampling");
    assert_eq!(
        missing(
            &adaptive,
            &[
                "**Target Noise**",
                "`--adaptive`",
                "`--target-noise X`",
                "`--min-spp N`",
                "`--noise-metric relative`",
                "Adaptive sampling off: this build has no adaptive sampling.",
                "a coordinator that has adaptive sampling takes a share of the tiles",
            ],
        ),
        [] as [&str; 0],
        "{adaptive}"
    );
    let cache = page.section("Path Cache");
    assert_eq!(
        missing(
            &cache,
            &[
                "**Keep for Re-Renders**",
                "**Keep Path Cache for This Video**",
                "**estimator**",
                "Path cache off: exit collection, the default estimator, does not use it.",
            ],
        ),
        [] as [&str; 0],
        "{cache}"
    );
    let physics = page.section("Physics Color");
    assert_eq!(
        missing(
            &physics,
            &[
                "**Host Crystal.**",
                "**Growth Chemistry.**",
                "**Search Budget**",
                "**Maximum Elements**",
                "**Recipes for This Pick.**",
                "**What is saved.**",
                "This material has a physical color.",
            ],
        ),
        [] as [&str; 0],
        "{physics}"
    );
    assert_eq!(
        held(
            page.flat(),
            &[
                "older version",
                "Older Version",
                "How colors relate to the stone width",
                "Where a custom material lives",
                "this computer only",
            ],
        ),
        [] as [&str; 0]
    );
}

/// The sentence about the co-dopants belongs to Growth Chemistry, not to its last nested point.
#[test]
fn the_co_dopants_are_a_paragraph_of_their_own() {
    let chapter = parse_chapter(&app_source::read("docs/special-builds.md"));
    let starting = |start: &str| -> Vec<_> {
        chapter
            .blocks
            .iter()
            .filter(|block| block.plain_text().starts_with(start))
            .collect()
    };

    let co_dopants = starting("The co-dopants Mg, Be, Si and Ge");
    assert_eq!(co_dopants.len(), 1);
    assert_eq!(co_dopants[0].kind, BlockKind::Paragraph);
    assert_eq!(co_dopants[0].indent, 1);

    let check = starting("The crystal check");
    assert_eq!(check.len(), 1);
    assert_eq!(check[0].kind, BlockKind::ListItem);
    assert!(!check[0].plain_text().contains("co-dopants"));
}

/// The chapter quotes the note of the editor and the note of the Stone tab word for word.
#[test]
fn the_two_notes_about_a_recipe_are_quoted_as_drawn() {
    let literals = |path: &str| -> Vec<String> {
        app_source::parts(path)
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .map(|literal| literal.text)
            .collect()
    };
    let editor: Vec<String> = literals("ui/components/material_editor/color_section.slint")
        .into_iter()
        .filter(|text| text.starts_with("This material's color comes from a physics recipe"))
        .collect();
    assert_eq!(editor.len(), 1, "{editor:?}");
    let stone_tab = literals("ui/components/parameters_panel/stone_tab.slint");
    let own_color = "This material defines its own color.";
    for drawn in [own_color, "Default"] {
        assert!(stone_tab.iter().any(|text| text == drawn), "{drawn}");
    }

    let section = Page::topic("29-custom-materials-and-color-patterns#body-color");
    for said in [
        format!("\"{}\"", editor[0]),
        format!("\"{own_color}\""),
        "still wins until you choose **Default** in the color tiles".to_owned(),
    ] {
        assert!(section.contains(&said), "{said}: {section}");
    }
}

/// The bold spans of a Markdown text.
fn bold_spans(text: &str) -> Vec<&str> {
    text.split("**").skip(1).step_by(2).collect()
}

/// A menu path in bold has ">", and the body color row and the presets have the names on screen.
#[test]
fn menu_paths_and_the_body_color_row_are_written_one_way() {
    assert_eq!(bold_spans("a **b** c **d \u{2192} e**"), ["b", "d \u{2192} e"]);
    assert_eq!(bold_spans("none"), [] as [&str; 0]);
    for stem in CHAPTERS {
        let text = Page::topic(stem);
        let arrows: Vec<&str> = bold_spans(&text)
            .into_iter()
            .filter(|span| span.contains('\u{2192}'))
            .collect();
        assert_eq!(arrows, [] as [&str; 0], "{stem}");
    }

    let presets = source("ui/components/material_editor/color_presets.slint");
    let caption = presets
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("Gem Body Color"))
        .expect("the caption of the body color row");
    let caption = caption.trim_end_matches(':');
    assert_eq!(caption, "Gem Body Color & Transmission");
    assert!(
        source("ui/components/color_pattern/gallery.slint")
            .literals()
            .iter()
            .any(|literal| literal.text == "My Presets")
    );

    let materials = Page::topic(MATERIALS);
    for said in [
        format!("| {caption} |"),
        format!("**{caption}**"),
        "**My Presets.**".to_owned(),
    ] {
        assert!(materials.contains(&said), "{said}: {materials}");
    }
    assert_eq!(
        held(
            &materials,
            &[
                "(Fantasy)",
                "Gem Body Color row",
                "Body Color controls",
                "My presets",
                "a custom kept color",
            ],
        ),
        [] as [&str; 0]
    );

    let coordinator = Page::topic(COORDINATOR);
    assert!(!coordinator.contains("Settings \u{2192}"), "{coordinator}");
    assert!(
        coordinator.contains("**Settings > Network > Discovery**"),
        "{coordinator}"
    );
}

/// A still job in `state` with nothing written.
const fn job(id: i64, state: JobState) -> RowJob<'static> {
    RowJob {
        id,
        label: "Round",
        summary: "",
        kind: RowKind::Still,
        is_ray: false,
        state,
        frames_done: 0,
        frames_total: 1,
        result_name: None,
        error_text: None,
        result_access: ResultAccess::Show { written: false },
        compute_label: "",
    }
}

/// The sentence about a running job names the items its menu has, and the states are the six of
/// the program.
#[test]
fn the_jobs_chapter_lists_the_menu_and_the_states_the_rows_have() {
    let view = row_view(&job(2, JobState::Running), 1, 3, None);
    let menu = [
        (RowFlag::CanRunNext, "Run Next"),
        (RowFlag::CanMoveUp, "Move Up"),
        (RowFlag::CanMoveDown, "Move Down"),
        (RowFlag::CanDuplicate, "Duplicate"),
        (RowFlag::CanCopy, "Copy to Materials..."),
        (RowFlag::CanLoadView, "Load Job View"),
        (RowFlag::CanRestart, "Restart"),
        (RowFlag::CanDelete, "Delete"),
    ];
    let offered: Vec<&str> = menu
        .into_iter()
        .filter(|&(flag, _)| view.has(flag))
        .map(|(_, label)| label)
        .collect();
    assert_eq!(
        offered,
        ["Duplicate", "Copy to Materials...", "Load Job View"]
    );
    assert!(view.has(RowFlag::ShowCancel));

    let drawn: Vec<String> = source("ui/components/render_jobs/job_row_menu.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text.replace('\u{2026}', "..."))
        .collect();
    for (_, label) in menu {
        assert!(drawn.iter().any(|text| text == label), "{label}");
    }

    let queue = Page::topic("23-render-jobs#starting-and-pausing-the-queue");
    let sentence = format!(
        "A running job's menu holds **{}**, **{}** and **{}**.",
        offered[0], offered[1], offered[2]
    );
    assert!(queue.contains(&sentence), "{sentence}: {queue}");

    let window = Page::topic("23-render-jobs#the-render-jobs-window");
    for state in [
        JobState::Queued,
        JobState::Running,
        JobState::Paused,
        JobState::Done,
        JobState::Failed,
        JobState::Cancelled,
    ] {
        let word = format!("**{}**", state.label());
        assert!(window.contains(&word), "{word}: {window}");
    }
    let chapter = Page::topic(RENDER_JOBS);
    assert_eq!(
        held(&chapter, &["Unknown", "does not know"]),
        [] as [&str; 0]
    );
}

/// The sentence about the Jobs button names every state that shows it, and the running queue.
#[test]
fn the_jobs_button_text_names_the_states_that_show_it() {
    for (state, shown) in [
        (JobState::Queued, true),
        (JobState::Running, true),
        (JobState::Paused, true),
        (JobState::Done, false),
        (JobState::Failed, false),
        (JobState::Cancelled, false),
    ] {
        let visible = queue_view(&[job(1, state)], false, None).chip_visible;
        assert_eq!(visible, shown, "{state:?}");
    }
    assert!(queue_view(&[], true, None).chip_visible);
    assert!(!queue_view(&[], false, None).chip_visible);
    let paused = queue_view(&[job(1, JobState::Paused)], false, None).chip_text;
    assert_eq!(paused, "Jobs: 1 paused");

    let window = Page::topic("23-render-jobs#the-render-jobs-window");
    for said in [
        "It is there while a job is waiting, running or paused, and while a started queue is running."
            .to_owned(),
        format!("`{paused}`"),
    ] {
        assert!(window.contains(&said), "{said}: {window}");
    }
}

/// The words about earlier programs are gone, and the present behavior stands in their place.
#[test]
fn the_chapters_say_what_the_program_does_now() {
    assert_absent(
        &CHAPTERS,
        &[
            "every build",
            "byte for byte",
            "older reader",
            "always did",
            "always had",
            "as before",
            "the older",
            "old command line",
            "`format:",
            "reads formats",
            "older way",
        ],
    );

    let keeps = Page::topic("23-render-jobs#what-a-job-keeps");
    for said in [
        "Use the command-line tool of the same release as the program.",
        "its color zones (Chapter 29)",
    ] {
        assert!(keeps.contains(said), "{said}: {keeps}");
    }
    let opal = Page::topic("28-play-of-color-and-schiller#the-materials");
    assert!(
        opal.contains("The material **Opal** is a plain, colorless body opal with no play-of-color."),
        "{opal}"
    );
    let headless = Page::topic("30-the-coordinator-window#running-without-a-window");
    for said in ["**Always give it.**", "is deprecated; add --headless"] {
        assert!(headless.contains(said), "{said}: {headless}");
    }
}

/// The help window starts a new paragraph where a new subject starts.
#[test]
fn each_subject_of_these_chapters_is_a_paragraph_of_its_own() {
    for (stem, start) in [
        (RENDER_JOBS, "A job keeps the renderer"),
        (
            RENDER_JOBS,
            "It also keeps the stone as the picture showed it",
        ),
        (RENDER_JOBS, "A job file made with Export Script..."),
        (RENDER_JOBS, "The shadow requires a studio light"),
        (MATERIALS, "You find the typical patterns in three places:"),
    ] {
        assert!(starts_a_block(stem, start), "{stem}: {start}");
    }
}
