use pleochroma::optics::LightingPreset;
use pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG;
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_editor::guide::{GuideCatalog, GuideStep, Platform};
use pleochroma_rules::{Fact, Rel, SlintTree, check_facts};

/// What `text` states between each `before` and the `after` that follows it.
fn stated_between(text: &str, before: &str, after: &str) -> Vec<String> {
    text.split(before)
        .skip(1)
        .filter_map(|rest| rest.split_once(after))
        .map(|(value, _)| value.to_owned())
        .collect()
}

#[test]
fn the_manual_names_the_margin_of_the_tier_windows() {
    let margin = format!("{SAFE_MARGIN_DEG}\u{b0}");
    let culet = Page::topic("34-girdle-size-targets-and-relations#add-culet-facets");
    let refuses = Page::topic("34-girdle-size-targets-and-relations#when-a-command-refuses");
    check_facts(&[
        Fact {
            row: "the margin under Add Culet Facets",
            file: "docs/manual/34-girdle-size-targets-and-relations.md",
            stated: stated_between(&culet, "the critical angle of the material plus ", "\u{b0}")
                .into_iter()
                .map(|value| format!("{value}\u{b0}"))
                .collect(),
            rel: Rel::Equal,
            code: vec![margin.clone()],
        },
        Fact {
            row: "the margin in the floor sentence",
            file: "docs/manual/34-girdle-size-targets-and-relations.md",
            stated: stated_between(&refuses, "36.3\u{b0}, ", " above the critical angle"),
            rel: Rel::Equal,
            code: vec![margin],
        },
    ]);
}

/// Chapter 2 lists the lightings as the screen does, and so do the two help windows and the
/// lesson.
#[test]
fn the_manual_lists_every_lighting_by_its_title() {
    let section = Page::topic("02-catalogue-and-viewing#the-picture-of-the-stone");
    for preset in LightingPreset::ALL {
        if preset.is_uv_lamp() {
            continue;
        }
        let title = preset.title();
        assert!(section.contains(title), "{title}");
        let label = preset.label();
        // "Window daylight" is also the name of a built-in saved lighting.
        if label != title && label != "Window daylight" {
            assert!(!section.contains(label), "{label}");
        }
    }
    let fold = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    for help in [
        fold(&app_source::read(
            "ui/components/gem_viewport/figures_help.slint"
        )),
        fold(include_str!(
            "../../../pleochroma-web/ui/components/figures_help.slint"
        )),
    ] {
        assert!(help.contains("choose the lighting Contrast View (ASET-Style)"));
    }
    let lesson = fold(include_str!(
        "../../../../crates/pleochroma-editor/src/guide/tutorials/viewing/render.rs"
    ));
    assert!(lesson.contains("Light Tent + Black Cards, Daylight Sky + Direct Sun"));
}

/// Whether `text` names the four things the library search matches.
fn names_all_four(text: &str) -> bool {
    ["title", "designer", "design ID", "notes"]
        .iter()
        .all(|thing| text.contains(thing))
}

fn literals_in(path: &str) -> Vec<String> {
    app_source::source(path)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect()
}

/// The step called `title` of the desktop's lesson `id`.
fn lesson_step(id: &str, title: &str) -> (String, GuideStep) {
    let lesson = GuideCatalog::new()
        .guide_for(id, Platform::Desktop)
        .expect("the lesson exists");
    let step = lesson
        .steps
        .iter()
        .find(|step| step.title == title)
        .expect("the step exists")
        .clone();
    (lesson.summary, step)
}

#[test]
fn the_search_box_says_what_the_search_matches() {
    let header = literals_in("ui/components/header.slint");
    let spoken: Vec<&String> = header
        .iter()
        .filter(|text| text.ends_with("Ctrl+F jumps here."))
        .collect();
    assert_eq!(spoken.len(), 2, "{spoken:?}");
    for text in spoken {
        assert!(names_all_four(text), "{text}");
    }

    let placeholder = "Search title, designer or notes... (Ctrl+F)";
    assert!(header.iter().any(|text| text == placeholder));
    let manual = Page::topic("02-catalogue-and-viewing#searching-and-filtering");
    assert!(names_all_four(&manual), "{manual}");
    assert!(manual.contains(placeholder), "{manual}");
    assert!(manual.contains(
        "A design can be listed because of a note although its title does not contain the word."
    ));
    assert!(!manual.contains("not part of the match"));

    let readme = Page::open("README.md");
    let listed = readme
        .flat()
        .split("Search and filter your library by")
        .nth(1)
        .and_then(|rest| rest.split(", and range").next())
        .expect("the README lists what the search matches");
    assert!(names_all_four(listed), "{listed}");

    let (summary, step) = lesson_step("library-search", "Type in the search box");
    assert!(names_all_four(&step.intro), "{}", step.intro);
    assert_eq!(
        summary,
        "Find a design by title, designer or note, and select it to read its details."
    );
}

#[test]
fn the_manual_names_the_reload_command() {
    let chapter = Page::topic("02-catalogue-and-viewing");
    for text in [
        "**Library > Reload Library** reads the list again",
        "your search and filters stay",
    ] {
        assert!(chapter.contains(text), "{text}");
    }
}

#[test]
fn the_sort_order_is_named_after_the_library() {
    let orders = ["Library Order", "Title", "Newest", "Recently Edited"];
    let old_name = concat!("Catalog ", "Order");
    for path in [
        "ui/components/header.slint",
        "../pleochroma-mobile-android/ui/pages/library.slint",
    ] {
        let texts = literals_in(path);
        assert!(
            texts.windows(orders.len()).any(|run| run == orders),
            "{path}"
        );
        assert!(!texts.iter().any(|text| text.contains(old_name)), "{path}");
    }
    let (_, step) = lesson_step("library-filters", "Sort the list");
    assert!(
        step.why
            .starts_with("The other orders are Library Order, Title and Recently Edited."),
        "{}",
        step.why
    );
    for file in app_source::sources("../../crates/pleochroma-editor/src/guide", "rs") {
        assert!(
            !file
                .literals()
                .iter()
                .any(|literal| literal.text.contains(old_name)),
            "{}",
            file.path()
        );
    }
}

#[test]
fn the_manual_says_what_the_list_does_after_an_import() {
    let section = Page::topic("01-getting-started#bringing-your-own-designs-in");
    for sentence in [
        "the list then holds the imported designs",
        "the import goes into your local library and the list does not change",
    ] {
        assert!(section.contains(sentence), "{sentence}");
    }
}

#[test]
fn the_manual_says_when_a_file_counts() {
    let section = Page::topic("01-getting-started#bringing-your-own-designs-in");
    assert!(
        section.contains("a progress bar as each file is done"),
        "{section}"
    );
    assert!(!section.contains("is picked up"), "{section}");
}

#[test]
fn the_manual_and_the_settings_page_describe_the_fallback() {
    let settings = Page::topic("01-getting-started#settings-and-where-they-are-stored");
    let sentence = "A single value the app cannot read falls back to its default";
    assert!(settings.contains(sentence), "{sentence}");
}

/// The manual quotes the line of a held library row whose reason has ended as the panel writes
/// it, with the open design's name in the middle.
#[test]
fn the_manual_tells_what_the_line_says_afterwards() {
    let before = "This library design is not open for editing. ";
    let after = " is still open in the editor.";
    let section = Page::topic("03-loading-and-tier-list#loading-a-design-from-the-library");
    let line = format!("{before}\u{2039}name\u{203a}{after}");
    assert!(section.contains(&line), "{section}");
    let view = app_source::read("ui/components/library_tiers_view.slint");
    for literal in [before, after] {
        assert!(view.contains(&format!("\"{literal}\"")), "{literal}");
    }
}

#[test]
fn the_manual_says_that_a_taken_name_is_asked_about() {
    let viewport = Page::topic("02-catalogue-and-viewing#the-picture-of-the-stone");
    for sentence in [
        "the program asks before it replaces the look",
        "keeps its place in the export list",
    ] {
        assert!(viewport.contains(sentence), "{sentence}");
    }
}

#[test]
fn the_order_of_the_strip_is_the_order_of_the_manual() {
    let file = app_source::source("ui/components/editor_status_strip.slint");
    let tree = SlintTree::new(&file);
    let strip = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("EditorStatusStrip"))
        .expect("the strip component");
    let value_of = |name: &str| {
        tree.bindings(strip)
            .into_iter()
            .find(|binding| binding.name == name)
            .map_or_else(|| panic!("no binding {name}"), |binding| binding.value)
    };
    let order: Vec<String> = value_of("message")
        .split("StripMessage.")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|&c| c.is_ascii_alphabetic() || c == '-')
                .collect()
        })
        .collect();
    let expected = [
        "solving",
        "problem",
        "deep-solve",
        "warnings",
        "rough-fit",
        "suggestion",
        "solved",
        "nothing",
    ];
    assert_eq!(order, expected);
    // `nothing` is the last arm of each chain.
    for name in ["strip-text", "strip-color", "strip-icon"] {
        let chain = value_of(name);
        for value in &expected[..expected.len() - 1] {
            let arm = format!("StripMessage.{value} ");
            assert!(chain.contains(&arm), "{name}: {value}");
        }
    }

    let section = Page::topic("05-solving#the-status-strips-priority-order");
    let mut rest = section
        .split_once("1. ")
        .map(|(_, rest)| rest)
        .expect("the list");
    let mut items = Vec::new();
    for number in 2..=7 {
        let (item, after) = rest
            .split_once(&format!(" {number}. "))
            .unwrap_or_else(|| panic!("no item {number}"));
        items.push(item);
        rest = after;
    }
    items.push(rest);
    let names = [
        "Solving",
        "problem",
        "Deep Solve",
        "Manufacturability",
        "rough-fit",
        "material suggestion",
        "Closed solid",
    ];
    for (item, name) in items.iter().zip(names) {
        assert!(item.contains(name), "{name}: {item}");
    }
}

/// The row "Marks" of the tier list names the reasons the state mark can give.
#[test]
fn the_manual_names_what_the_mark_can_say() {
    let section = Page::topic("03-loading-and-tier-list#reading-the-tier-table");
    for reason in [
        "the solver found no meet point and the depth is an estimate",
        "the solver could not place the tier",
    ] {
        assert!(section.contains(reason), "{reason}");
    }
}

#[test]
fn the_manual_says_where_ri_match_starts() {
    let section = Page::topic("02-catalogue-and-viewing#advanced-filters-panel");
    let sentence = "Switching it on starts at the refractive index of the material on screen, \
                    unless you moved the center yourself.";
    assert!(section.contains(sentence), "{section}");
    let model = app_source::source("ui/models/library.slint").code();
    let block = model
        .split_once("function toggle_ri_match()")
        .and_then(|(_, rest)| rest.split_once("\n    }"))
        .map(|(block, _)| block)
        .expect("the function");
    assert!(block.contains("!ri_center_chosen"), "{block}");
    assert!(
        block.contains("ri_center_for(ri_material_default)"),
        "{block}"
    );
}

#[test]
fn the_manual_says_that_each_offset_is_a_step() {
    let section = Page::topic("04-editing-tiers#selecting-several-tiers-for-a-batched-nudge");
    assert!(section.contains("Each Offset is an Undo step of its own."));
    assert!(!section.contains("Like any nudge it is one undoable edit."));
}

/// The angle field of the tier windows says aloud, and the manual says, that it takes a number
/// or a calculation.
#[test]
fn the_angle_field_of_the_tier_windows_says_what_it_takes() {
    let slint = app_source::source("ui/components/tier_builder_popover.slint");
    let literals: Vec<String> = slint
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    let said = "Degrees from the horizontal, as a number or a calculation. Up and Down change it \
                by 0.1, Shift by 1, Ctrl by 0.01.";
    assert_eq!(literals.iter().filter(|text| *text == said).count(), 1);
    let comments = slint.comments().into_iter().map(|comment| comment.text);
    for text in literals.iter().cloned().chain(comments) {
        let text = text.to_lowercase();
        for gone in [
            "a plain number in degrees",
            "a plain number only",
            "a plain number of degrees",
        ] {
            assert!(!text.contains(gone), "{gone}: {text}");
        }
    }

    let culet = Page::topic("34-girdle-size-targets-and-relations#add-culet-facets");
    for sentence in [
        "a number or a small calculation in degrees",
        "It takes no relation.",
    ] {
        assert!(culet.contains(sentence), "{sentence}");
    }
    assert!(!culet.contains("It takes no calculation"), "{culet}");
    let numbers = Page::topic("34-girdle-size-targets-and-relations#numbers-elsewhere");
    let windows =
        "So does the angle in the windows of Add Culet Facets, Add Break Facets and Split Tier.";
    assert!(numbers.contains(windows), "{numbers}");
}

/// The manual describes a pick from the rig gallery as the app does it: the rig takes the place
/// of a loaded HDR map.
#[test]
fn the_manual_says_that_a_rig_unloads_the_map() {
    let section = Page::topic("33-the-side-panel#the-lighting-tab");
    assert!(
        section.contains(
            "picking a rig unloads a loaded HDR map, and a loaded map takes the place of the rig."
        ),
        "{section}"
    );
    assert!(!section.contains("replaces the others"), "{section}");
}
