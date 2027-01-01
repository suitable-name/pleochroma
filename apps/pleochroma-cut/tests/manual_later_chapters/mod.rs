//! The facts of chapters 15 to 22, compared with the screen, the constants and the program's
//! own lists.

mod concave_names;
mod cutting_mode;
mod history_views;
mod other_lanes;
mod planner;
mod preferences;

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::rough_plan::saved::{dto::ROUGH_PLAN_FORMAT, format::check_header};
use pleochroma_cut_test_support::{
    app_source::{self, source},
    markdown::Page,
};
use pleochroma_editor::{
    guide::{GuideCatalog, GuideCategory, StepField, WebLibrary, welcome_tour_guide},
    help::markdown::BlockKind,
};
use pleochroma_rules::{SlintTree, SourceText, flat};

use super::{block_texts, literals_of};

/// The paragraph of the chapter `stem` that starts with `start`, as one line.
fn block(stem: &str, start: &str) -> String {
    let chapter = app_source::read(&format!("docs/manual/{stem}.md")).replace("\r\n", "\n");
    chapter
        .split("\n\n")
        .map(flat)
        .find(|paragraph| paragraph.starts_with(start))
        .unwrap_or_else(|| panic!("{stem}: no paragraph starts with {start:?}"))
}

/// The texts in the bindings `names` of every element of `path` that stands, itself or an
/// ancestor, under one of the conditions `gates` (written with `-`).
fn gated_texts(path: &str, names: &[&str], gates: &[&str]) -> Vec<String> {
    let tree = SlintTree::new(&source(path));
    (0..tree.blocks().len())
        .filter(|&id| {
            std::iter::once(id)
                .chain(tree.ancestors(id))
                .filter_map(|id| tree.condition(id))
                .any(|condition| gates.contains(&condition.replace('_', "-").as_str()))
        })
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| names.contains(&binding.name.as_str()))
        .flat_map(|binding| literals_of(&binding.value))
        .collect()
}

/// The chapters of the planner and the lessons, and the two that were divided from chapter 15.
const LATER_CHAPTERS: &[&str] = &[
    "15-planning-a-rough",
    "24-planning-results",
    "37-saved-rough-plans",
    "16-concave-tiers",
    "17-preferences-and-accessibility",
    "18-history-and-variants",
    "19-command-palette-and-keyboard",
    "20-cutting-mode",
    "21-angle-sweeps",
    "22-tutorials",
];

/// Fails when a chapter of the planner or the lessons names a tool that works from photos.
#[test]
fn no_chapter_of_the_planner_or_the_lessons_names_a_photo_tool() {
    for stem in LATER_CHAPTERS {
        let chapter = Page::topic(stem).to_lowercase();
        for words in [
            "from photos",
            "photograph",
            "rig photo",
            "camera rig",
            "rough color",
            "adopted color",
            "use color",
            "best color",
            "from color zones",
        ] {
            assert!(!chapter.contains(words), "{stem} names {words:?}");
        }
    }
}

/// Fails when the how-to of the locate window is incomplete or names a control that is not
/// drawn.
#[test]
fn the_alpha_document_names_only_controls_of_the_locate_window() {
    let page = Page::open("docs/alpha/locating-inclusions-from-photos.md");
    let drawn = source("ui/components/rough_planner/rough_form.slint").literals();

    for said in [
        "This tool is alpha.",
        "**Locate from Photos...**",
        "**Add Inclusion...**",
    ] {
        assert!(page.flat().contains(said), "{said}");
    }
    assert!(!page.flat().contains("+ Mesh File"));
    for heading in [
        "The Rig",
        "Calibrating the Rig with a Beam-Splitter Cube",
        "How to Photograph the Rough",
        "Aligning the Mesh to the Rig",
        "Marking",
        "Reading the Result",
        "Adding It",
        "What This Is Not",
    ] {
        assert!(!page.section(heading).is_empty(), "{heading}");
    }
    for control in ["Add Inclusion...", "Locate from Photos..."] {
        assert!(
            drawn.iter().any(|literal| literal.text == control),
            "{control}"
        );
    }
    assert!(
        manual::chapters()
            .iter()
            .all(|chapter| chapter.stem != "locating-inclusions-from-photos")
    );
}

/// Fails when chapter 15 loses its warning about what a convex hull fills.
#[test]
fn the_hull_fallback_text_says_what_a_hull_fills() {
    let section = Page::topic("15-planning-a-rough#non-convex-roughs");
    assert!(
        section.contains("A convex hull fills every void of the rough"),
        "{section}"
    );
}

/// Fails when a chapter states a format number of a file or what the program did before.
#[test]
fn these_chapters_state_no_format_number_and_no_history() {
    for stem in LATER_CHAPTERS {
        let chapter = Page::topic(stem);
        for words in [
            "plan file version",
            "saved as version",
            "exactly as before",
            "as it did before",
            "always did",
            "has always shown",
            "older build",
            "older plans",
            "older file",
            "older Pleochroma",
            "before this setting existed",
            "forgotten the rough file's coordinates",
        ] {
            assert!(!chapter.contains(words), "{stem} says {words:?}");
        }
    }
}

/// Fails when the chapter quotes the refusal of a newer plan otherwise than the program words
/// it.
#[test]
fn the_plan_import_text_quotes_the_newer_program_message() {
    let refusal = check_header(&format!(
        "format = \"{ROUGH_PLAN_FORMAT}\"\nversion = 9999\n"
    ))
    .expect_err("a newer plan");
    let (head, rest) = refusal
        .split_once(" (")
        .expect("the numbers stand in brackets");
    let (_, tail) = rest.split_once("). ").expect("a sentence after them");
    let section = Page::topic("37-saved-rough-plans#export-and-import");

    assert_eq!(head, "This plan was made by a newer Pleochroma");
    assert_eq!(tail, "Update Pleochroma to open it.");
    assert!(section.contains(&format!("{head} ... {tail}")), "{section}");
    assert!(
        section.contains("refused with the name of the field that is wrong"),
        "{section}"
    );
}

/// Fails when the mark of a design that is left out has other words than the card, or the way
/// back is not the menu entry that is shown then.
#[test]
fn the_planner_chapter_names_the_exclusion_as_the_card_does() {
    let drawn: Vec<String> = source("ui/components/rough_planner/result_card.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    for text in [
        "Left out of future plans",
        "Exclude from Planner",
        "Include in Planner",
    ] {
        assert!(drawn.iter().any(|literal| literal == text), "{text}");
    }

    let planning = Page::topic("24-planning-results#planning");
    let card = Page::topic("24-planning-results#the-design-card");
    let opening = Page::topic("37-saved-rough-plans#opening-a-saved-plan");
    for section in [&planning, &card, &opening] {
        assert!(
            section.contains("\"Left out of future plans\""),
            "{section}"
        );
    }
    for section in [&planning, &card] {
        assert!(section.contains("**Include in Planner**"), "{section}");
    }
    for stem in ["15-planning-a-rough", "24-planning-results"] {
        let chapter = Page::topic(stem);
        assert!(!chapter.contains("**Excluded**"), "{stem}");
        assert!(!chapter.contains("choosing the entry again"), "{stem}");
    }
}

/// Fails when the chapter places the sentence about a remote library elsewhere than the tooltip
/// of the Layouts header, or words it otherwise.
#[test]
fn the_remote_library_sentence_is_in_the_tooltip_of_the_layouts_header() {
    let texts = block_texts(
        "ui/components/rough_planner/results_panel.slint",
        &["VerticalLayout"],
        "info-text",
    );
    let sentence = "Switch to the local library to open designs from these layouts.";
    assert!(
        texts.iter().any(|text| text.trim() == sentence),
        "{texts:?}"
    );

    let section = Page::topic("24-planning-results#library-links");
    assert!(section.contains(sentence), "{section}");
    assert!(
        section.contains("The tooltip of the (i) icon in the header of the Layouts tab says why"),
        "{section}"
    );
    assert!(!section.contains("the Layouts tab shows"), "{section}");
}

/// The name the inspector's first tab draws: its `text`, or its `label` without one.
fn first_inspector_tab() -> String {
    let tree = SlintTree::new(&source(
        "ui/components/editor_inspector/tab_pills.slint",
    ));
    let bindings = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "InspectorTabPill")
        .map(|id| tree.bindings(id))
        .find(|bindings| {
            bindings.iter().any(|binding| {
                binding.name == "active" && flat(&binding.value) == "EditorModel.inspector_tab == 0"
            })
        })
        .expect("the pill of the first tab");
    let drawn = ["text", "label"]
        .iter()
        .find_map(|name| bindings.iter().find(|binding| binding.name == *name))
        .expect("the pill has a name");
    literals_of(&drawn.value).remove(0)
}

/// Fails when the two tabs of the Design place share a name, or a chapter leaves out whose tab
/// it means.
#[test]
fn the_two_tabs_have_two_names_on_screen_and_in_the_manual() {
    assert_eq!(first_inspector_tab(), "Tier");
    let side = block_texts(
        "ui/components/design_panel.slint",
        &["KitFillSegments"],
        "labels",
    );
    assert_eq!(side.first().map(String::as_str), Some("Tiers"));

    let tour = welcome_tour_guide();
    let inspector = tour
        .steps
        .iter()
        .find(|step| step.title == "The inspector")
        .expect("the tour has an inspector step");
    let names: Vec<&str> = (0..inspector.actions.len())
        .flat_map(|at| inspector.field_control_names(StepField::Action(at)))
        .collect();
    assert!(names.contains(&"Tier"), "{names:?}");
    assert!(!names.contains(&"Tiers"), "{names:?}");

    let owners = [
        (
            "Tier tab",
            &["inspector's ", "The inspector opens on its "][..],
            5,
        ),
        ("Tiers tab", &["side panel's "][..], 3),
    ];
    for (tab, ends, at_least) in owners {
        let mut places = 0;
        for stem in LATER_CHAPTERS {
            let chapter = Page::topic(stem);
            for (at, _) in chapter.match_indices(tab) {
                let before = &chapter[..at];
                let after = chapter[at + tab.len()..].chars().next();
                if before.ends_with(char::is_alphanumeric) || after.is_some_and(char::is_alphanumeric)
                {
                    continue;
                }
                places += 1;
                let tail: String = before.chars().skip(before.chars().count().saturating_sub(40)).collect();
                assert!(
                    ends.iter().any(|end| before.ends_with(end)),
                    "{stem}: whose {tab}? {tail:?}"
                );
            }
        }
        assert!(places >= at_least, "{tab}: read only {places} places");
    }
}

/// The number of pixels written behind `mark` in `code`.
fn px_after(code: &str, mark: &str) -> Option<u32> {
    let (_, after) = code.split_once(mark)?;
    let (digits, _) = after.split_once("px")?;
    digits.parse().ok()
}

/// Fails when chapter 22 names another window width than the one from which a dialog leaves the
/// guide panel visible.
#[test]
fn the_guide_panel_stays_beside_a_dialog_from_the_width_the_manual_names() {
    assert_eq!(px_after("a: 284px;", "a: "), Some(284));
    assert_eq!(px_after("a: b;", "a: "), None);
    assert_eq!(px_after("", "a: "), None);

    let code = flat(&source("ui/components/app/window_state.slint").code());
    let gutter = px_after(&code, "guide_gutter: ").expect("the gutter");
    let dialog = px_after(&code, "2 * root.guide_gutter >= ").expect("the least width of a dialog");
    let least = dialog + 2 * gutter;
    assert_eq!(least, 1208);

    let chapter = Page::topic("22-tutorials");
    let rounded = (least + 50) / 100 * 100;
    let said = format!(
        "narrower than about {},{:03} pixels",
        rounded / 1000,
        rounded % 1000
    );
    assert!(chapter.contains(&said), "{said}");
    assert!(!chapter.contains("420 pixels"));
}

/// Fails when chapter 22 says that a dialog the program lifts the guide panel over covers it.
#[test]
fn only_cutting_mode_is_said_to_cover_the_guide_panel() {
    let chapter = Page::topic("22-tutorials");
    for said in [
        "Cutting Mode covers the whole window, so its tutorials cannot show their panel while it is open.",
        "The Rough Planner opens in a window of its own, and the panel stays in the main window.",
    ] {
        assert!(chapter.contains(said), "{said}");
    }
    assert!(!chapter.contains("Tutorials about a dialog"));

    let tree = SlintTree::new(&source("ui/components/app/window_state.slint"));
    let window = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("WindowState"))
        .expect("the state of the main window");
    let bindings = tree.bindings(window);
    let value = |name: &str| {
        bindings
            .iter()
            .find(|binding| binding.name == name)
            .unwrap_or_else(|| panic!("no binding {name}"))
            .value
            .as_str()
    };
    assert!(value("guide-lifted").contains("!CuttingModeModel.open"));
    for lifted_over in [
        "PreferencesModel.dialog_open",
        "ViewportModel.material_editor_open",
        "HelpModel.glossary_open",
    ] {
        assert!(value("open-dialog").contains(lifted_over), "{lifted_over}");
    }
}

#[test]
fn the_variants_chapter_names_the_menu_of_a_row() {
    let row_of = |tree: &SlintTree| {
        (0..tree.blocks().len())
            .find(|&id| tree.blocks()[id].component.as_deref() == Some("VariantRowView"))
    };
    let tree = pleochroma_cut_test_support::app_source::parts(
        "ui/components/editor_inspector/variants_section.slint",
    )
    .iter()
    .map(SlintTree::new)
    .find(|tree| row_of(tree).is_some())
    .expect("the row of a variant");
    let row = row_of(&tree).expect("the row of a variant");
    let inside = tree.descendants(row);
    let texts_of = |kind: &str| -> Vec<String> {
        inside
            .iter()
            .copied()
            .filter(|&id| tree.blocks()[id].kind == kind)
            .flat_map(|id| tree.bindings(id))
            .filter(|binding| binding.name == "text")
            .flat_map(|binding| literals_of(&binding.value))
            .collect()
    };
    assert_eq!(texts_of("KitMenuItem"), ["Rename", "Note", "Delete"]);
    assert_eq!(texts_of("R3Button"), ["Open"]);
    let keys_scope = inside
        .iter()
        .copied()
        .find(|&id| tree.blocks()[id].name.replace('_', "-") == "row-keys")
        .expect("the row's keys");
    for key in ["Key.Return", "Key.F2", "Key.Delete", "Key.Space"] {
        assert!(tree.text(keys_scope).contains(key), "{key}");
    }

    let actions = block("18-history-and-variants", "At the right end of a row");
    assert!(actions.contains("**Open**"), "{actions}");
    let (_, menu) = actions
        .split_once("The dots open a menu with")
        .expect("the sentence on the menu");
    let sentence = menu.split('.').next().unwrap_or_default();
    let bold: Vec<&str> = sentence.split("**").skip(1).step_by(2).collect();
    assert_eq!(bold, texts_of("KitMenuItem"));

    let keys = block(
        "18-history-and-variants",
        "With the keyboard, Tab goes to a row",
    );
    for phrase in [
        "Enter opens the variant",
        "F2 renames it",
        "Delete deletes it after a question",
        "Space opens the menu",
    ] {
        assert!(keys.contains(phrase), "{phrase}");
    }
    let section = Page::topic("18-history-and-variants#reading-the-variants-list");
    assert!(!section.contains("four buttons"));
}

#[test]
fn the_chapters_agree_on_the_history_pictures() {
    let history = Page::topic("18-history-and-variants");
    assert!(!history.contains("flat facets"));
    assert!(!history.contains("unlike the Steps pictures"));
    let saving = Page::topic("18-history-and-variants#saving-a-variant");
    assert!(saving.contains("with the cuts of its concave tiers"));
    assert!(saving.contains("It is made when you save and does not change afterwards."));
    let concave = Page::topic("16-concave-tiers#limitations");
    assert!(concave.contains("the pictures of the History tab"));
}

#[test]
fn the_trials_picture_stands_at_the_table_it_shows() {
    for (stem, name, title) in [
        (
            "18-history-and-variants",
            "history_trials",
            "Reading the Table",
        ),
        (
            "21-angle-sweeps",
            "angle_sweep_two_tiers",
            "Two Tiers: Crown Against Pavilion",
        ),
    ] {
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == stem)
            .expect("a chapter of the manual");
        let file = format!("{name}.png");
        let figure = chapter
            .parsed
            .blocks
            .iter()
            .find(|block| block.kind == BlockKind::Figure && block.marker.ends_with(&file))
            .unwrap_or_else(|| panic!("{stem}: no picture {file}"));
        assert_eq!(chapter.parsed.sections[figure.section].title, title);
        assert!(!figure.text.is_empty(), "{file} has no caption");
    }
}

/// Fails when the chapter names a settings key or links out of the manual.
#[test]
fn chapter_seventeen_names_no_settings_key() {
    let chapter = Page::topic("17-preferences-and-accessibility");
    assert!(!chapter.contains("settings.md"));
    assert!(!chapter.contains("](../settings"));
    for span in chapter.split('`').skip(1).step_by(2) {
        assert!(
            !(span.contains('_') && span.chars().any(char::is_lowercase)),
            "{span}"
        );
    }
    assert!(chapter.contains("a missing or unknown value in the file counts as \u{b1}90\u{b0}."));
    assert!(chapter.contains(
        "All of these go into the same settings file as your render and remote settings (Chapter 1 shows where it lives)."
    ));
}

/// The drawn text of the menu entry that adds a concave tier, and the condition it is drawn under.
fn concave_entry() -> (String, Option<String>) {
    let tree = SlintTree::new(&source(
        "ui/components/editor_tier_table/tier_table_toolbar.slint",
    ));
    let blocks = tree.blocks();
    let handler = (0..blocks.len())
        .find(|&id| {
            blocks[id].handler
                && blocks[id].name == "activated"
                && tree.text(id).replace('-', "_").contains("add_concave")
        })
        .expect("an entry that adds a concave tier");
    let item = blocks[handler]
        .parent
        .expect("a handler stands in an element");
    let text = tree
        .bindings(item)
        .into_iter()
        .find(|binding| binding.name == "text")
        .expect("the entry has a text");
    let drawn = SourceText::new("value.slint", &text.value)
        .expect("a Slint text")
        .literals()
        .remove(0)
        .text;
    (drawn, tree.condition(item))
}

/// Every field, tool tile and choice of the concave form stands in the chapter's list under the
/// name that is drawn.
#[test]
fn the_concave_chapter_names_every_field_of_the_form() {
    let form = "ui/components/editor_inspector/concave_form_tab.slint";
    let mut names = block_texts(form, &["FormRow"], "label");
    names.extend(block_texts(form, &["ToolTile", "KitSegment"], "text"));
    assert!(block_texts(form, &["Text"], "text").contains(&"Stroke".to_owned()));
    names.push("Stroke".to_owned());
    names.sort_unstable();
    let section = Page::topic("16-concave-tiers#adding-a-concave-tier");

    assert_eq!(
        names,
        [
            "Angle",
            "Back and Forth",
            "Circle",
            "Cone",
            "Cylinder",
            "D/W",
            "Disc",
            "Indices",
            "Name",
            "Note",
            "One Way",
            "Position",
            "Sphere",
            "Stroke",
            "Tool Angle",
            "Turn",
        ]
    );
    for name in &names {
        assert!(section.contains(&format!("**{name}**")), "{name}");
    }
    for old in [
        "**Theta",
        "**Reciprocating",
        "ticked",
        "**Instructions",
        "90\u{b0} to 90\u{b0}",
    ] {
        assert!(!section.contains(old), "{old}");
    }
    assert!(section.contains("more than 0\u{b0} and less than 90\u{b0} from the girdle plane"));
    assert!(
        section.contains("starts with the field's name, for example \"Turn\" or \"D/W\"")
    );
}

#[test]
fn the_concave_chapter_starts_with_the_menu_that_is_there() {
    let (entry, _) = concave_entry();
    let section = Page::topic("16-concave-tiers#adding-a-concave-tier");

    assert_eq!(entry, "Concave Tier");
    assert!(section.contains("Open the menu of **+ Add Tier** in the toolbar of the tier table"));
    assert!(section.contains(&format!("and choose **{entry}**.")));
    assert!(!section.contains("**+ Add Concave Tier**"));
    assert!(section.contains("Press **Add Concave Tier**"));
}

/// The browser offers every lesson of the section, and the chapter does not say otherwise.
#[test]
fn the_tutorial_chapter_denies_no_lesson_that_the_browser_has() {
    let catalog = GuideCatalog::new();
    let ids: Vec<&str> = catalog
        .all()
        .iter()
        .filter(|guide| guide.category == GuideCategory::Optimizing)
        .map(|guide| guide.id.as_str())
        .collect();
    for expected in ["optimizing-explore-paths", "optimizing-optimize"] {
        assert!(ids.contains(&expected), "{expected}: {ids:?}");
    }
    for id in ids {
        assert!(catalog.is_offered_on_web(id, WebLibrary::Available), "{id}");
    }

    let section = Page::topic("22-tutorials#solving-checking-and-improving");
    assert!(
        section.contains("then applies it and undoes it (Chapter 31)."),
        "{section}"
    );
    assert!(!section.contains("The browser version"), "{section}");
}

#[test]
fn the_list_of_what_simple_keeps_names_the_concave_entry_in_its_menu() {
    let (entry, condition) = concave_entry();
    let section = Page::topic("17-preferences-and-accessibility#simple-and-advanced");

    assert_eq!(condition, None);
    assert!(section.contains(&format!(
        "**{entry}** in the menu of **+ Add Tier**, and **Offset** for several selected tiers, \
         stay visible."
    )));
    assert!(!section.contains("The Tier tab's"));
}
