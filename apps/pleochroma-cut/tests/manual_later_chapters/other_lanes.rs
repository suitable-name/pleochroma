//! Facts of the chapters 15 to 22 that the Angle Sweep, the planner and the variants chapters
//! state.

use pleochroma_cut_core::History;
use pleochroma_cut_test_support::{
    app_source::{production_sources, source as app_file},
    markdown::Page,
};
use pleochroma_rules::{Fact, Rel, SlintTree, SourceText, check_facts, values_after};
use pleochroma_editor::cutting_mode::{
    dial::{MAX_LABELLED_MARKS, MAX_MINOR_TICKS},
    display::{changed_line, progress_line_of},
    progress::StepCounts,
};
use pleochroma_editor::variants::{landing::after_save, origin::Standing, rows::SavedVariant};
use pleochroma_editor::guide::lesson_start_spec;

/// Chapter 19 marks the four commands of the palette that only the Advanced interface has.
#[test]
fn the_shortcut_and_the_manual_name_the_interface() {
    let section = Page::topic("19-command-palette-and-keyboard#what-the-palette-offers");
    for said in [
        "**Save as Variant...** (Advanced interface, Chapter 18)",
        "**Keep as Trial** (Ctrl+Shift+K, Advanced interface, Chapter 18)",
        "**Inspector: Variants** (Advanced interface, Chapter 18)",
        "**Filter Tiers** (Advanced interface)",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
}

/// Chapter 20 speaks of the progress line, the only place the screen counts the steps.
#[test]
fn the_cutting_chapter_names_the_progress_line() {
    let chapter = Page::topic("20-cutting-mode");
    assert!(!chapter.contains("progress bar"), "{chapter}");
    let section = Page::topic("20-cutting-mode#when-the-design-changes");
    assert!(section.contains("The progress line adds"), "{section}");
    let line = progress_line_of(
        StepCounts {
            done: 0,
            changed: 1,
        },
        2,
    );
    let (_, ending) = line.split_once("  ·  ").expect("the line has an ending");
    assert!(section.contains(&format!("\"{ending}\"")), "{section}");
}

/// Chapter 20 quotes the line about changed steps as the program words it.
#[test]
fn the_chapter_quotes_the_changed_line() {
    let section = Page::topic("20-cutting-mode#when-the-design-changes");
    let line = changed_line(StepCounts {
        done: 0,
        changed: 1,
    });
    assert!(section.contains(&format!("\"{line}\"")), "{section}");
}

/// Chapter 20 says from how many marks on the wheel drops their numbers and from how many
/// teeth on it skips ticks.
#[test]
fn the_chapter_states_the_limits_of_the_wheel() {
    let section = Page::topic("20-cutting-mode#reading-a-step");
    let fact = |row: &'static str, said: String| Fact {
        row,
        file: "docs/manual/20-cutting-mode.md",
        stated: section.matches(&said).map(str::to_owned).collect(),
        rel: Rel::Equal,
        code: vec![said],
    };
    check_facts(&[
        fact(
            "numbered marks",
            format!("with more than {MAX_LABELLED_MARKS} marked"),
        ),
        fact(
            "ticks of a fine gear",
            format!("more than {MAX_MINOR_TICKS} teeth"),
        ),
    ]);
    assert!(!section.contains("always numbered"), "{section}");
}

/// Chapter 20 has a point for the depth and one for the mast, under the labels of the card.
#[test]
fn the_chapter_has_a_point_for_depth_and_one_for_mast() {
    let screen = app_file("ui/components/cutting_mode/cutting_mode_screen.slint");
    let tree = SlintTree::new(&screen);
    let label_of = |value: &str| {
        (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == "CmFact")
            .map(|id| tree.bindings(id))
            .find(|bindings| {
                bindings
                    .iter()
                    .any(|binding| binding.name == "value" && binding.value.ends_with(value))
            })
            .and_then(|bindings| bindings.into_iter().find(|binding| binding.name == "label"))
            .map(|binding| binding.value.trim_matches('"').to_owned())
            .expect("a fact shows the value")
    };
    assert_eq!(label_of("depth_text"), "Depth");
    assert_eq!(label_of("mast_text"), "Mast");
    let section = Page::topic("20-cutting-mode#reading-a-step");
    for said in [
        "**Depth** is the depth to cut to",
        "**Mast** is the mast reading",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("and the mast reading, or the mast reading alone"));
}

/// The screen, the shortcut table and chapter 20 name the keys that scroll the page.
#[test]
fn the_key_line_names_the_scroll_keys() {
    let table = Page::open("docs/manual/20-cutting-mode.md").table("Moving Between Steps");
    assert!(
        table
            .iter()
            .any(|row| row.first().is_some_and(|cell| cell == "Scroll the page")),
        "{table:?}"
    );
    let screen = app_file("ui/components/cutting_mode/cutting_mode_screen.slint");
    assert!(
        screen
            .literals()
            .iter()
            .any(|literal| literal.text.contains("Up and Down: scroll"))
    );
}

/// Chapter 22 says that the Design place is never locked, and the stage check asks no lock.
#[test]
fn the_tutorial_chapter_says_the_design_place_is_never_locked() {
    let page = Page::topic("22-tutorials#finding-the-tutorials");
    assert!(
        page.contains(
            "The Design place is never locked: **Show Me Where** also brings you back to it \
             from the Cutting Instructions and the Files & Downloads place."
        ),
        "{page}"
    );
    assert!(!page.contains("is never moved to another place"), "{page}");
    let code = app_file("src/gui/editor/guide/stage_nav.rs")
        .without_test_items(&[])
        .code();
    assert!(!code.contains("allows_view_tabs("), "the check asks for no lock");
}

/// Chapter 22 names the ways a tutorial starts: on whatever is open, on a design that must be
/// open, and on a new design.
#[test]
fn the_tutorial_chapter_names_the_ways_a_tutorial_starts() {
    let section = Page::topic("22-tutorials#starting-a-tutorial");
    let openings: Vec<String> = section
        .split("**It ")
        .skip(1)
        .filter_map(|rest| rest.split_once("**"))
        .map(|(opening, _)| format!("It {opening}"))
        .collect();
    assert_eq!(
        openings,
        [
            "It works on whatever is open, even nothing.",
            "It needs a design to be open.",
            "It starts from a new design.",
        ]
    );
    assert!(
        openings.iter().all(|line| !line.contains("library design")),
        "{openings:?}"
    );
    let spec = lesson_start_spec(0);
    for said in [
        format!("{} teeth", spec.gear_teeth),
        format!("{}-fold", spec.symmetry_order),
        "or one of the templates".to_owned(),
    ] {
        assert!(section.contains(&said), "{said}: {section}");
    }
    let finding = Page::topic("22-tutorials#finding-the-tutorials");
    assert!(
        finding.contains("also when the tutorial first makes its own design"),
        "{finding}"
    );
    assert!(!finding.contains("makes or loads"), "{finding}");
}

/// Chapter 22 says that a lesson that is ready late leaves the running tutorial alone.
#[test]
fn the_manual_says_that_a_ready_lesson_waits() {
    let building = Page::topic("22-tutorials#building-a-tutorial-from-a-library-design");
    assert!(
        building.contains(
            "If you have started or gone on with another tutorial meanwhile, that one stays, \
             and a message says that the lesson waits in the tutorial browser."
        ),
        "{building}"
    );
    let starting = Page::topic("22-tutorials#starting-a-tutorial");
    assert!(
        starting.contains("Only one tutorial runs at a time."),
        "{starting}"
    );
}

/// Chapter 18 says which save moves the "Working From" mark, as the page's decision does.
#[test]
fn the_manual_says_which_save_moves_the_mark() {
    let list = Page::topic("18-history-and-variants#reading-the-variants-list");
    assert!(
        list.contains(
            "Saving an older step does not move the mark: the open design did not come from it."
        ),
        "{list}"
    );
    let older = Ok(SavedVariant {
        id: 1,
        name: "Old".into(),
    });
    assert_eq!(after_save(Standing::Same, false, older).branch, None);
    let branches = Page::topic("18-history-and-variants#branches-where-a-variant-came-from");
    assert!(
        branches.contains(
            "When you open a variant, or save the design as it is now as one, the program remembers"
        ),
        "{branches}"
    );
}

/// Chapter 18 states how many changes the history keeps, and what "Start" is past that.
#[test]
fn chapter_18_states_the_length_of_the_history() {
    let section = Page::topic("18-history-and-variants#reading-the-list");
    check_facts(&[Fact {
        row: "changes the history keeps",
        file: "docs/manual/18-history-and-variants.md",
        stated: values_after(&section, "The history keeps the last "),
        rel: Rel::Equal,
        code: vec![History::MAX_UNDO_STEPS.to_string()],
    }]);
    assert!(
        section.contains("Start** is the oldest design it still keeps"),
        "{section}"
    );
    let pictures = Page::topic("18-history-and-variants#the-pictures");
    assert!(!pictures.contains("when the step's words"), "{pictures}");
}

/// Chapter 18 states the height of a row's picture, as the model file has it.
#[test]
fn chapter_18_states_the_shown_height_of_a_picture() {
    let section = Page::topic("18-history-and-variants#the-pictures");
    let model = app_file("ui/models/history.slint");
    let tree = SlintTree::new(&model);
    let height = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == "picture-height")
        .expect("the model states the height");
    check_facts(&[Fact {
        row: "height of a history picture",
        file: "docs/manual/18-history-and-variants.md",
        stated: values_after(&section, "Each picture is "),
        rel: Rel::Equal,
        code: vec![height.value.trim_end_matches("px").to_owned()],
    }]);
}

/// Chapter 21 says when a click beside the Angle Sweep closes it, as the dialog's binding does.
#[test]
fn chapter_21_says_when_a_click_closes_the_dialog() {
    let section = Page::topic("21-angle-sweeps#opening-the-dialog");
    assert!(
        section.contains("A click beside the dialog closes it only while it shows no results."),
        "{section}"
    );
    let source = SourceText::new(
        "ui/components/sweep_dialog.slint",
        include_str!("../../ui/components/sweep_dialog.slint"),
    )
    .expect("a Slint source");
    let tree = SlintTree::new(&source);
    let binding = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.as_deref() == Some("SweepDialog"))
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name == "closes-outside")
        .expect("the dialog says when a click beside it closes it");
    for name in ["SweepModel.has_results", "SweepModel.has_results_2d"] {
        assert!(binding.value.contains(name), "{}", binding.value);
    }
}

/// Chapter 21 describes the Two Tiers map as it is drawn: empty until the sweep has ended, the
/// tiers' names under it and at its left, the color scale at its right.
#[test]
fn chapter_21_describes_the_two_tier_map_as_it_is_drawn() {
    let two = Page::topic("21-angle-sweeps#two-tiers-crown-against-pavilion");
    for said in [
        "When the sweep has ended, the map shows one colored cell per angle pair",
        "the names of the two tiers stand under the map and at its left",
        "sweeps a finer grid around the selected pair at once",
        "The color scale at the right of the map gives the real values",
    ] {
        assert!(two.contains(said), "{said}: {two}");
    }
    for gone in [
        "fills with",
        "ready to run",
        "Above the map",
        "The legend under the map",
    ] {
        assert!(!two.contains(gone), "{gone}: {two}");
    }
    let chart = Page::topic("21-angle-sweeps#reading-the-chart");
    assert!(
        chart.contains("the button of Contrast shows two dashes"),
        "{chart}"
    );
    assert!(!chart.contains("legend chip"), "{chart}");
    the_two_tier_map_is_laid_out_as_described();
}

/// The down tier's name left of the map, the across tier's below it, the color scale in the
/// column beside both.
fn the_two_tier_map_is_laid_out_as_described() {
    let source = SourceText::new(
        "ui/components/sweep_dialog/sweep_two_tier.slint",
        include_str!("../../ui/components/sweep_dialog/sweep_two_tier.slint"),
    )
    .expect("a Slint source");
    let tree = SlintTree::new(&source);
    let bound = |name: &str, value: &str| {
        (0..tree.blocks().len())
            .find(|&id| {
                tree.bindings(id)
                    .iter()
                    .any(|binding| binding.name == name && binding.value.contains(value))
            })
            .unwrap_or_else(|| panic!("no element shows {value}"))
    };
    let map = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].kind == "SweepHeatmap")
        .expect("the heat map");
    let down = bound("text", "SweepModel.down_label");
    let across = bound("text", "SweepModel.across_label");
    let scale = bound("source", "SweepModel.legend_image");
    let line = |id: usize| tree.blocks()[id].line;
    assert!(line(down) < line(map), "the down tier's name is left of the map");
    assert!(line(map) < line(across), "the across tier's name is under it");
    assert!(line(across) < line(scale), "the color scale comes after both");
    assert_eq!(shared_parent(&tree, map, across), "VerticalLayout");
    assert_eq!(shared_parent(&tree, map, scale), "HorizontalLayout");
}

/// The kind of the innermost element that holds both `first` and `second`.
fn shared_parent(tree: &SlintTree, first: usize, second: usize) -> &str {
    let outwards = |id: usize| {
        let mut chain = Vec::new();
        let mut next = tree.blocks()[id].parent;
        while let Some(at) = next {
            chain.push(at);
            next = tree.blocks()[at].parent;
        }
        chain
    };
    let others = outwards(second);
    let at = outwards(first)
        .into_iter()
        .find(|at| others.contains(at))
        .expect("a common layout");
    &tree.blocks()[at].kind
}

/// Chapter 20 says what the picture of the stone is and promises nothing back to the editor.
#[test]
fn the_cutting_chapter_describes_a_picture_of_its_own() {
    let chapter = Page::topic("20-cutting-mode");
    for said in [
        "turned the way you last looked at the stone in the editor",
        "The stone is drawn at the size it is shown",
    ] {
        assert!(chapter.contains(said), "{said}: {chapter}");
    }
    for gone in [
        "gets its own size back",
        "is the viewport's own",
        "the viewport is in the Solid view",
    ] {
        assert!(!chapter.contains(gone), "{gone}: {chapter}");
    }
    let waiting = "The picture of the stone is still being drawn...";
    assert!(chapter.contains(waiting), "{chapter}");
    let screen = SourceText::new(
        "ui/components/cutting_mode/cutting_mode_screen.slint",
        include_str!("../../ui/components/cutting_mode/cutting_mode_screen.slint"),
    )
    .expect("a Slint source");
    assert!(screen.code_and_strings().contains(waiting));
}

/// Chapter 20 names no side effect on the editor: cutting mode changes nothing in it.
#[test]
fn the_cutting_chapter_does_not_speak_of_a_borrowed_viewport() {
    let chapter = Page::topic("20-cutting-mode");
    for gone in [
        "put back when you leave it",
        "even if you had the Diagram view on",
        "The selection in the tier list and the Cut slider are moved",
    ] {
        assert!(!chapter.contains(gone), "{gone}: {chapter}");
    }
}

/// A module that follows the Tilt Average Range, and the words that name its place.
struct RangeFollower {
    folder: &'static str,
    on_screen: &'static str,
    in_manual: &'static str,
}

const RANGE_FOLLOWERS: [RangeFollower; 3] = [
    RangeFollower {
        folder: "src/gui/editor/compare/",
        on_screen: "Compare",
        in_manual: "Compare window",
    },
    RangeFollower {
        folder: "src/gui/editor/baseline/",
        on_screen: "Baseline",
        in_manual: "figures card",
    },
    RangeFollower {
        folder: "src/gui/editor/explore/",
        on_screen: "Design Path",
        in_manual: "Design Path",
    },
];

/// The text of the Preferences literal that starts with `start`.
fn preferences_text(start: &str) -> String {
    app_file("ui/components/preferences_dialog.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with(start))
        .unwrap_or_else(|| panic!("no text starts with {start}"))
}

/// Screen and chapter 17 name each place whose tilt rows follow the Tilt Average Range.
#[test]
fn the_tilt_average_range_names_every_place_it_changes() {
    let followers: Vec<String> = production_sources()
        .into_iter()
        .filter(|file| {
            file.path().starts_with("src/gui/")
                && file.path() != "src/gui/preferences.rs"
                && file.code().contains("register_tilt_range_sink(")
        })
        .map(|file| file.path().to_owned())
        .collect();
    for path in &followers {
        assert!(
            RANGE_FOLLOWERS
                .iter()
                .any(|row| path.starts_with(row.folder)),
            "{path} follows the range and no text is known to name it"
        );
    }
    let hint = preferences_text("How far from table up");
    let line = preferences_text("Applies to Compare");
    let section = Page::topic("17-preferences-and-accessibility#tilt-average-range");
    for row in &RANGE_FOLLOWERS {
        assert!(
            followers.iter().any(|path| path.starts_with(row.folder)),
            "nothing in {} follows the range",
            row.folder
        );
        assert!(hint.contains(row.on_screen), "{}: {hint}", row.on_screen);
        assert!(line.contains(row.on_screen), "{}: {line}", row.on_screen);
        assert!(
            section.contains(row.in_manual),
            "{}: {section}",
            row.in_manual
        );
    }
}

/// Neither the hint nor chapter 17 promises that a wider range measures nothing.
#[test]
fn no_text_promises_that_nothing_is_measured() {
    let hint = preferences_text("How far from table up");
    let chapter = Page::topic("17-preferences-and-accessibility");
    for text in [&hint, &chapter] {
        for gone in ["nothing is measured again", "Nothing is measured again:"] {
            assert!(!text.contains(gone), "{gone}: {text}");
        }
    }
    assert!(
        hint.contains(
            "Compare and Baseline measure nothing again; the detail page may measure once when \
             the range gets wider."
        ),
        "{hint}"
    );
    assert!(
        chapter.contains("measures once when the new range is wider than the one the run rated"),
        "{chapter}"
    );
}

/// The developer document says when a typed path cache disk limit counts.
#[test]
fn the_manual_says_when_the_limit_counts() {
    let page = Page::open("docs/special-builds.md");
    let text = page.flat();
    assert!(
        text.contains(
            "The number counts when you press Enter, leave the field or close the dialog; \
             lowering it then deletes the extra caches at once."
        ),
        "{text}"
    );
    assert!(!text.contains("right away"), "{text}");
}

/// Chapter 17 and the README say what a restart from inside the program opens.
#[test]
fn the_restart_is_described_as_it_works() {
    let manual = Page::topic("17-preferences-and-accessibility#graphics-driver");
    assert!(
        manual.contains("asking first about unsaved changes, and opens your design file again."),
        "{manual}"
    );
    let readme = Page::open("README.md");
    let text = readme.flat();
    assert!(
        text.contains(
            "passes the same flags plus `--restarted-from=<pid>` and opens the design file that \
             was open"
        ),
        "{text}"
    );
    assert!(!text.contains("passes the same arguments"), "{text}");
}

/// Chapter 21 says when the results of a sweep can be used, and what closes the dialog.
#[test]
fn the_manual_says_when_a_result_can_be_used() {
    let using = Page::topic("21-angle-sweeps#using-an-angle");
    assert!(using.contains("a line above the results says so"), "{using}");
    assert!(
        using.contains("opening another design closes the dialog"),
        "{using}"
    );
    assert!(
        !using.contains("refused when the design has changed"),
        "{using}"
    );
}
