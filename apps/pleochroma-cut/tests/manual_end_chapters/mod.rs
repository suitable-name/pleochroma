//! Facts of chapter 31, the appendices, the glossary and the contents page.

mod appendix_b;
mod contents_page;
mod other_lanes;

use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta, TierTarget};
use pleochroma_cut_test_support::{
    app_source::{parts, read, source, sources},
    markdown::{Page, glossary_entry},
};
use pleochroma_editor::{
    color_pattern::text::PREVIEW_NOTE,
    figure_change::SAME_TOOLTIP,
    guide::{GuideCatalog, Platform},
    help::markdown::Block,
};
use pleochroma_rules::{SlintTree, SourceText};

/// The pages that speak to the cutter and name no source file.
const FOR_THE_CUTTER: [&str; 5] = [
    "31-design-paths",
    "README",
    "appendix-a-glossary",
    "appendix-b-keyboard-shortcuts",
    "appendix-c-render-materials",
];

/// Whether `text` speaks to the person who edits the program or the manual.
fn names_the_source(text: &str) -> bool {
    ["crates/", "src/", ".rs", "::", "doc comment", "hand-edit"]
        .iter()
        .any(|mark| text.contains(mark))
}

/// The plain text of the one block of the chapter `stem` that starts with `start`.
fn block_starting(stem: &str, start: &str) -> String {
    let found: Vec<String> = manual::chapters()
        .iter()
        .filter(|chapter| chapter.stem == stem)
        .flat_map(|chapter| &chapter.parsed.blocks)
        .map(Block::plain_text)
        .filter(|text| text.starts_with(start))
        .collect();
    assert_eq!(found.len(), 1, "{stem}: {start:?} in {found:?}");
    found.concat()
}

/// The names of the built-in materials with a curve of their own for the other rays, and of
/// the birefringent ones without.
fn curved_and_constant() -> (Vec<&'static str>, Vec<&'static str>) {
    let (mut curved, mut constant) = (Vec::new(), Vec::new());
    for gem in GemMaterial::built_in() {
        if gem.uniaxial_extraordinary_dispersion.is_some()
            || gem.biaxial_principal_dispersion.is_some()
        {
            curved.push(gem.name.as_str());
        } else if gem.birefringence_delta != 0.0 {
            constant.push(gem.name.as_str());
        }
    }
    (curved, constant)
}

#[test]
fn the_appendices_and_the_contents_page_show_no_source_path() {
    assert!(names_the_source("see `src/a.rs`"));
    assert!(names_the_source("`gui::editor`"));
    assert!(!names_the_source("https://russianjeweller.ru/2"));
    assert!(!names_the_source(""));

    let mut found_stems = Vec::new();
    let mut named = Vec::new();
    for chapter in manual::chapters() {
        if !FOR_THE_CUTTER.contains(&chapter.stem) {
            continue;
        }
        found_stems.push(chapter.stem);
        for block in &chapter.parsed.blocks {
            for text in std::iter::once(&block.text).chain(&block.cells) {
                if names_the_source(text) {
                    let start: String = text.chars().take(60).collect();
                    named.push((chapter.stem, start));
                }
            }
        }
    }
    found_stems.sort_unstable();
    assert_eq!(found_stems, FOR_THE_CUTTER);
    assert_eq!(named, [] as [(&str, String); 0]);
}

#[test]
fn the_authoring_page_says_where_the_generated_tables_come_from() {
    let section = Page::open("docs/manual-authoring.md").section("Generated Tables");
    for claim in [
        "render_markdown_section",
        "appendix_b_generated_blocks_match_the_shortcut_table",
        "--markdown optics",
        "gem-data",
    ] {
        assert!(section.contains(claim), "{claim}: {section}");
    }
    let table = source("src/gui/editor/shortcuts.rs").code();
    assert!(table.contains("fn render_markdown_section("));
    let tests = source("src/gui/editor/shortcuts/tests.rs").code();
    assert!(tests.contains("fn appendix_b_generated_blocks_match_the_shortcut_table("));
    let appendix = Page::topic("appendix-b-keyboard-shortcuts");
    assert!(
        appendix.contains("The same lists are in the program: **Help > Keyboard Shortcuts**"),
        "{appendix}"
    );
}

#[test]
fn appendix_c_names_the_source_of_the_rutile_curve() {
    let optics = Page::topic("appendix-c-render-materials#optics-and-color");
    assert!(
        optics.contains(
            "Rutile the published index curves of DeVore (Journal of the Optical Society of America, 1951)"
        ),
        "{optics}"
    );
    assert!(!optics.contains("Fresnel"), "{optics}");
}

#[test]
fn appendix_c_names_every_material_with_a_curve_for_each_ray() {
    let (curved, constant) = curved_and_constant();
    assert_eq!(curved.len(), 12, "{curved:?}");
    assert!(curved.contains(&"Titanite (Sphene)"), "{curved:?}");
    for name in ["Zircon", "Topaz", "Peridot"] {
        assert!(constant.contains(&name), "{name}: {constant:?}");
    }
    let note = block_starting("appendix-c-render-materials", "Quartz (and, sharing its optics");
    for name in curved {
        assert!(note.contains(name), "{name} is missing: {note}");
    }
    for name in constant {
        assert!(!note.contains(name), "{name} has a constant offset: {note}");
    }
    assert!(
        note.contains("Every other birefringent built-in uses a constant offset."),
        "{note}"
    );
}

#[test]
fn the_limitations_keep_no_copy_of_the_list_of_curves() {
    let point = block_starting(
        "12-troubleshooting-and-limitations",
        "The two render paths agree",
    );
    assert!(point.contains("(the list is in Appendix C)"), "{point}");
    let (curved, _) = curved_and_constant();
    for name in curved.into_iter().filter(|&name| name != "Quartz") {
        assert!(!point.contains(name), "{name}: {point}");
    }
}

/// The glossary's entry of `term`.
fn entry(term: &str) -> String {
    glossary_entry(&read("docs/manual/appendix-a-glossary.md"), term)
        .unwrap_or_else(|| panic!("no glossary entry {term:?}"))
}

/// The names with a hyphen of the Cargo features that `manifest` declares.
fn hyphenated_features(manifest: &str) -> Vec<&str> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[features]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" = [").map(|(name, _)| name))
        .filter(|name| name.contains('-'))
        .collect()
}

#[test]
fn the_glossary_names_no_build_feature() {
    let manifest = read("Cargo.toml");
    let features = hyphenated_features(&manifest);
    for name in ["physical-color", "adaptive-sampling"] {
        assert!(features.contains(&name), "{name}: {features:?}");
    }

    let text = Page::topic("appendix-a-glossary");
    for name in features.into_iter().chain(["physics color", "builds with"]) {
        assert!(!text.contains(name), "the glossary says {name:?}");
    }
}

#[test]
fn the_chromophore_entry_points_at_the_color_column() {
    let text = entry("Chromophore");
    for claim in [
        "Cr³⁺ in ruby",
        "Fe²⁺ in aquamarine",
        "Appendix C names it in the Color column",
    ] {
        assert!(text.contains(claim), "{claim}: {text}");
    }
    assert!(!text.contains("Chapter 6"), "{text}");

    let tables = Page::topic("appendix-c-render-materials");
    for (start, ion) in [("| Ruby* |", "Cr³⁺"), ("| Aquamarine |", "Fe²⁺")] {
        let (_, rest) = tables
            .split_once(start)
            .unwrap_or_else(|| panic!("no row {start:?}"));
        let row = rest.split_once("| |").map_or(rest, |(row, _)| row);
        assert!(row.contains(ion), "{start} {ion}: {row}");
    }
}

/// The value of the binding `name` of a block without its outer quotes, empty without one.
fn bound(tree: &SlintTree, id: usize, name: &str) -> String {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map_or_default(|binding| binding.value.trim_matches('"').to_owned())
}

#[test]
fn the_head_shadow_entry_names_the_card_that_holds_the_setting() {
    let tree = SlintTree::new(&source(
        "ui/components/parameters_panel/lighting_tab.slint",
    ));
    let sliders: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| !tree.blocks()[id].kind.is_empty() && bound(&tree, id, "label") == "Head Shadow")
        .collect();
    let [slider] = sliders[..] else {
        panic!("one element is labelled Head Shadow, found {sliders:?}");
    };
    let card = tree
        .ancestors(slider)
        .into_iter()
        .find(|&id| tree.blocks()[id].kind == "KitFoldCard")
        .unwrap_or_else(|| panic!("the setting stands in a card"));
    let card_label = bound(&tree, card, "label");
    assert_eq!(card_label, "Viewer");
    assert_eq!(
        tree.condition(card).as_deref(),
        Some("GuideModel.shows_advanced()")
    );
    let number = |name: &str| {
        bound(&tree, slider, name)
            .parse::<f64>()
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    let (lowest, highest) = (number("minimum"), number("maximum"));
    assert_eq!((lowest, highest), (0.0, 30.0));
    let label = bound(&tree, slider, "label");

    let text = entry("Head shadow");
    let place = format!(
        "**{label}** setting, {lowest} to {highest}\u{b0}, in the **{card_label}** card of the \
         Lighting tab (Advanced interface)"
    );
    assert!(text.contains(&place), "{text}");
    assert!(
        text.contains("the default of 16\u{b0} is a head about 30 cm away"),
        "{text}"
    );
    assert!(
        !text.contains("Observer") && !text.contains("Lighting & Environment"),
        "{text}"
    );
}

#[test]
fn the_glossary_names_the_tabs_and_segments_as_drawn() {
    let panel = SlintTree::new(&source("ui/components/design_panel.slint"));
    let tabs: Vec<String> = (0..panel.blocks().len())
        .filter(|&id| panel.blocks()[id].kind == "KitFillSegments")
        .flat_map(|id| panel.bindings(id))
        .filter(|binding| binding.name == "labels")
        .flat_map(|binding| super::literals_of(&binding.value))
        .collect();
    assert_eq!(tabs, ["Tiers", "Stone", "Lighting", "Render"]);

    let modes: Vec<String> = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .flat_map(|part| {
            let optimize = SlintTree::new(part);
            (0..optimize.blocks().len())
                .filter(|&id| {
                    optimize.blocks()[id].kind == "KitSegment"
                        && optimize
                            .ancestors(id)
                            .into_iter()
                            .any(|above| optimize.blocks()[above].name == "mode-row")
                })
                .map(|id| bound(&optimize, id, "text"))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(modes, ["Search", "Tune", "Paths"]);

    let rig = entry("Lighting rig");
    assert!(rig.contains(&format!("in the {} tab", tabs[2])), "{rig}");
    let output = entry("Output defaults");
    assert!(output.contains(&format!("in the {} tab", tabs[3])), "{output}");
    let tune = entry("Tune");
    for claim in [
        format!("**{}**", modes.join(" | ")),
        "Advanced interface".to_owned(),
    ] {
        assert!(tune.contains(&claim), "{claim}: {tune}");
    }

    let glossary = Page::topic("appendix-a-glossary");
    for gone in [
        "Lighting & Environment",
        "Render & Output",
        "Design Settings panel",
    ] {
        assert!(!glossary.contains(gone), "the glossary says {gone:?}");
    }
    assert_eq!(
        glossary_entry(&read("docs/manual/appendix-a-glossary.md"), "Stone width"),
        None
    );
    let width = entry("Girdle width");
    assert!(width.contains("(Chapters 16 and 29)"), "{width}");
}

#[test]
fn the_glossary_names_the_meets_choices_and_the_girdle_anchor_as_the_program_does() {
    let choices: Vec<String> = parts("ui/components/editor_inspector/tier_form_tab.slint")
        .iter()
        .flat_map(|part| {
            let form = SlintTree::new(part);
            (0..form.blocks().len())
                .filter(|&id| {
                    form.blocks()[id].kind == "ChoiceSeg"
                        && bound(&form, id, "group-label") == "Meets"
                })
                .flat_map(|id| form.bindings(id))
                .filter(|binding| binding.name == "labels")
                .flat_map(|binding| super::literals_of(&binding.value))
                .collect::<Vec<_>>()
        })
        .take(7)
        .collect();
    assert_eq!(
        choices,
        [
            "Vertex", "Facets", "Center", "Scale", "Depth", "Girdle", "Table"
        ]
    );

    let anchor = entry("Anchor");
    for claim in [
        "**Center**",
        "**Scale**",
        "**Depth**",
        "**Girdle**",
        "**Table**",
        "The girdle's anchor is a typed **Scale** value or a **Girdle** thickness on the girdle \
         tier.",
    ] {
        assert!(anchor.contains(claim), "{claim}: {anchor}");
    }
    let free = entry("Free tier");
    assert!(free.contains("**Vertex** or **Facets**"), "{free}");
    for term in ["Pin", "Pinned tier"] {
        let text = entry(term);
        assert!(text.contains("**Scale**"), "{term}: {text}");
    }
    let glossary = Page::topic("appendix-a-glossary");
    for gone in [
        "Exact Scale Value",
        "Named Facet(s)",
        "Unspecified Vertex",
        "Specific Gravity Override",
    ] {
        assert!(!glossary.contains(gone), "the glossary says {gone:?}");
    }
    let carats = entry("Yield");
    assert!(
        carats.contains("the Preform tab's **SG** field (Advanced interface)"),
        "{carats}"
    );

    assert_the_solver_accepts_the_girdle_anchor_of_the_entry();
}

/// A girdle tier that only meets is refused, and one with a thickness target solves.
fn assert_the_solver_accepts_the_girdle_anchor_of_the_entry() {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    // The girdle tier.
    design.tiers[4].constraint = MeetConstraint::MeetExisting;
    let refusal = design
        .solve()
        .expect_err("the girdle has no anchor")
        .to_string();
    assert!(refusal.starts_with("Girdle has no anchor"), "{refusal}");
    // As the form writes a tier with a target.
    design.tiers[4].constraint = MeetConstraint::ScaleReference(0.0);
    let girdle = design.tier_id_at(4).expect("the tier exists");
    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessMm(0.3));
    let anchored = design.solve();
    assert!(anchored.is_ok(), "{:?}", anchored.err());
}

#[test]
fn the_abraded_edges_entry_names_the_two_sliders_and_their_card() {
    let sliders = super::block_texts(
        "ui/components/parameters_panel/edges_section.slint",
        &["StoneSlider"],
        "label",
    );
    assert_eq!(sliders, ["Abraded Edges", "Edge Wear"]);

    let holds_edges = |tree: &SlintTree| {
        (0..tree.blocks().len()).find(|&id| tree.blocks()[id].kind == "EdgesSection")
    };
    let tab = parts("ui/components/parameters_panel/stone_tab.slint")
        .iter()
        .map(SlintTree::new)
        .find(|tree| holds_edges(tree).is_some())
        .unwrap_or_else(|| panic!("the Stone tab holds the edges section"));
    let section = holds_edges(&tab).unwrap_or_else(|| panic!("the edges section"));
    let card = tab
        .ancestors(section)
        .into_iter()
        .find(|&id| tab.blocks()[id].kind == "KitFoldCard")
        .unwrap_or_else(|| panic!("the sliders stand in a card"));
    let card = bound(&tab, card, "label");
    assert_eq!(card, "Girdle & Edges");

    let text = entry("Abraded edges");
    let place = format!(
        "Set with **{}** and **{}** in the **{card}** card of the Stone tab (Chapter 26).",
        sliders[0], sliders[1]
    );
    assert!(text.contains(&place), "{text}");
    assert!(!text.contains("Width and Wear"), "{text}");
}

#[test]
fn the_design_paths_chapter_names_the_section_of_its_lesson() {
    let lesson = GuideCatalog::new()
        .guide_for("optimizing-explore-paths", Platform::Desktop)
        .unwrap_or_else(|| panic!("the lesson exists"));
    let text = Page::topic("31-design-paths#next-steps");
    let sentence = format!(
        "the lesson **{}** in the section **{}** of the tutorials (Chapter 22)",
        lesson.title,
        lesson.category.label()
    );
    assert!(text.contains(&sentence), "{sentence}: {text}");
}

#[test]
fn the_design_paths_chapter_names_the_apps_that_have_paths() {
    let has_paths = |dir: &str| {
        sources(dir, "slint").iter().any(|file| {
            file.literals()
                .iter()
                .any(|literal| literal.text == "Explore Paths")
        })
    };
    assert!(has_paths("ui"), "the desktop program");
    assert!(has_paths("../pleochroma-web/ui"), "the web app");
    assert!(!has_paths("../pleochroma-mobile-android/ui"), "the Android app");

    let text = Page::topic("31-design-paths#what-paths-does-not-do");
    assert!(
        text.contains(
            "**It does not run in the Android app.** The desktop program and the web app have it."
        ),
        "{text}"
    );
    assert!(!text.contains("web app or the Android app"), "{text}");
}

#[test]
fn the_manual_lists_what_ends_a_preview() {
    let text = Page::topic("31-design-paths#preview-compare-apply-and-undo");
    let (_, rest) = text
        .split_once("The preview ends when")
        .unwrap_or_else(|| panic!("no sentence on what ends a preview: {text}"));
    let (tail, _) = rest
        .split_once('.')
        .unwrap_or_else(|| panic!("the sentence has no end: {rest}"));
    let sentence = format!("The preview ends when{tail}");
    assert_eq!(
        sentence,
        "The preview ends when you press **Previewing** or **Close**, preview something else, \
         change or undo the design, start a slice, or show a library design or a render job"
    );
    let words: Vec<&str> = sentence.split(|ch: char| !ch.is_alphanumeric()).collect();
    for word in ["view", "tab"] {
        assert!(!words.contains(&word), "{word}: {sentence}");
    }
    assert!(
        text.contains(
            "Starting a new run, returning to the first result from the breadcrumb, or \
             dismissing the previewed card ends it too."
        ),
        "{text}"
    );
}

#[test]
fn the_manual_shows_the_smallest_facet_as_the_badge_does() {
    let badge = source("../../crates/pleochroma-editor/src/explore_view/cards.rs");
    assert!(
        badge
            .literals()
            .iter()
            .any(|literal| literal.text == concat!("Smallest facet {", "millimetres:.2} mm")),
        "the badge writes two decimals"
    );
    let card = Page::topic("31-design-paths#a-card");
    for claim in [
        format!("\"Smallest facet {:.2} mm\"", 0.41),
        "**Smallest facet \u{2039}size\u{203a} mm**".to_owned(),
    ] {
        assert!(card.contains(&claim), "{claim}: {card}");
    }
    assert!(!card.contains("0.4 mm"), "{card}");
}

#[test]
fn the_design_paths_chapter_gives_the_yield_in_points() {
    let text = Page::topic("31-design-paths#the-detail-page");
    assert!(
        text.contains("Percentages, the yield included, change in points. Facets change in counts."),
        "{text}"
    );
    assert!(
        text.contains(&format!("(tooltip: \"{SAME_TOOLTIP}\")")),
        "{text}"
    );
    assert!(
        !text.contains("relative percent") && !text.contains("noise band"),
        "{text}"
    );
}

/// The comments in the three lines above the `tag` field of `PathsPictures`.
fn tag_note(model: &SourceText) -> String {
    let lines: Vec<&str> = model.text().lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains("struct PathsPictures"))
        .unwrap_or_else(|| panic!("{}: no PathsPictures", model.path()));
    let tag_at = lines[start..]
        .iter()
        .position(|line| line.trim() == "tag: string,")
        .map_or_else(
            || panic!("{}: no tag field", model.path()),
            |offset| start + offset,
        );
    // Comment lines count from 1, so the field itself stands in line `tag_at + 1`.
    let notes: Vec<String> = model
        .comments()
        .into_iter()
        .filter(|comment| (tag_at - 2..=tag_at).contains(&comment.line))
        .map(|comment| comment.text)
        .collect();
    notes.join(" ")
}

#[test]
fn no_source_names_a_server_tag_for_a_picture() {
    let texts = source("../../crates/pleochroma-editor/src/explore_view/text.rs");
    assert!(
        !texts
            .literals()
            .iter()
            .any(|literal| literal.text == "Render Server")
    );
    for path in [
        "ui/models/paths.slint",
        "../pleochroma-web/ui/editor/paths_model.slint",
    ] {
        let note = tag_note(&source(path));
        assert!(note.contains("Picture unavailable"), "{path}: {note}");
        assert!(!note.contains("Render Server"), "{path}: {note}");
    }
}

/// Every date of this century written as year, month and day.
fn iso_dates(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let digit_at = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    chars
        .windows(10)
        .enumerate()
        .filter(|&(at, run)| {
            let shaped = run.iter().zip("20dd-dd-dd".chars()).all(|(&found, wanted)| {
                if wanted == 'd' {
                    found.is_ascii_digit()
                } else {
                    found == wanted
                }
            });
            shaped && !at.checked_sub(1).is_some_and(digit_at) && !digit_at(at + 10)
        })
        .map(|(_, run)| run.iter().collect())
        .collect()
}

#[test]
fn appendix_c_carries_no_date_of_a_change() {
    assert_eq!(
        iso_dates(concat!("at 2026-", "10-27 x")),
        [concat!("2026-", "10-27")]
    );
    for text in [
        "13 July 2016",
        "",
        concat!("120261-", "10-27"),
        concat!("12026-", "10-27"),
        concat!("2026-", "10-271"),
    ] {
        assert_eq!(iso_dates(text), [] as [String; 0], "{text}");
    }

    let appendix = Page::topic("appendix-c-render-materials");
    assert_eq!(iso_dates(&appendix), [] as [String; 0]);
    assert!(
        appendix.contains(
            "Tourmaline has the color of the measured green crystal at about a third of its \
             strength, and Citrine follows a published absorption curve at about half its \
             strength."
        ),
        "{appendix}"
    );
}

#[test]
fn the_glossary_cites_the_chapter_that_explains_the_pattern_editor() {
    let pattern = entry("Color Pattern");
    let zone = entry("Zone (pattern zone)");
    let section = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    assert_ne!(section.len(), 0);

    let views = PREVIEW_NOTE
        .strip_prefix("Patterns show in the ")
        .and_then(|rest| rest.strip_suffix('.'))
        .unwrap_or_else(|| panic!("{PREVIEW_NOTE}"));
    assert_eq!(views, "Path-Traced and Ray-Traced views");
    for claim in [views, "Color Pattern Editor", "(Chapter 29)"] {
        assert!(pattern.contains(claim), "{claim}: {pattern}");
    }
    assert!(!pattern.contains("Chapter 6"), "{pattern}");
    assert!(zone.contains("(Chapter 29)"), "{zone}");
}

#[test]
fn the_haze_entry_gives_no_count_of_the_effects() {
    let haze = entry("Inclusion haze");
    assert!(
        haze.contains(
            "One of the material effects of the Stone tab, saved with the design (Chapter 33)."
        ),
        "{haze}"
    );
    let words: Vec<String> = haze
        .split(|ch: char| !ch.is_alphabetic())
        .map(str::to_lowercase)
        .collect();
    for count in ["three", "four", "five", "six", "seven", "eight", "nine"] {
        assert!(!words.iter().any(|word| word == count), "{count}: {haze}");
    }
    let effects = entry("Material effects");
    assert!(effects.contains("Inclusion Haze"), "{effects}");
}

/// The name, bound to `label`, of each block of kind `kind` in `path` that runs the copy
/// command.
fn copy_command_names(path: &str, kind: &str, label: &str) -> Vec<String> {
    let tree = SlintTree::new(&source(path));
    (0..tree.blocks().len())
        .filter(|&id| {
            tree.blocks()[id].kind == kind
                && tree
                    .text(id)
                    .contains(r#"CommandModel.run("file.copy_instructions")"#)
        })
        .map(|id| bound(&tree, id, label))
        .collect()
}

#[test]
fn both_file_menus_name_the_copy_command_alike() {
    let name = "Copy Cutting Instructions";
    assert_eq!(
        copy_command_names("ui/app.slint", "MenuItem", "title"),
        [name]
    );
    assert_eq!(
        copy_command_names(
            "ui/components/editor_command_bar/file_menu.slint",
            "KitMenuItem",
            "text"
        ),
        [name]
    );

    let chapter = Page::topic("03-loading-and-tier-list");
    assert!(chapter.contains(&format!("**{name}**")), "{name}");
    assert!(!chapter.contains(concat!("Cutting ", "Schedule")));
    let glossary = Page::topic("appendix-a-glossary");
    for claim in [
        "This manual and the app say",
        "The library's database file is called",
    ] {
        assert!(glossary.contains(claim), "{claim}");
    }
    assert!(!glossary.contains("The catalog database file"));
}

#[test]
fn the_contents_page_speaks_of_cutting_instructions() {
    let contents = Page::topic("README#contents");
    assert!(
        contents
            .contains("how they print on the cutting sheet and in the cutting instructions"),
        "{contents}"
    );
    assert!(
        !contents.contains(concat!("in the ", "schedule")),
        "{contents}"
    );
}
