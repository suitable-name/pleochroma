//! Facts of the chapters 23 to 30.

mod builds_and_names;
mod other_lanes;

use std::collections::BTreeSet;

use pleochroma::{
    optics::{
        inclusions::bragg::{StructureSpec, spectral_profile},
        materials::GemMaterial,
    },
    renderer::buffers::{GpuZoneDecline, gpu_zoning_decline},
};
use pleochroma_cut::gui::help::{manual, topics::MATERIAL_EDITOR};
use pleochroma_cut_core::{StoneRenderEffects, StructureEffects};
use pleochroma_cut_test_support::{
    app_source::{self, source},
    markdown::Page,
};
use pleochroma_editor::structure_card::{card_shown, title_for};
use pleochroma_rules::{SlintTree, flat};

use super::{assert_absent, block_texts, listed_rows, literals_of};

/// The chapters these tests are about.
const CHAPTERS: [&str; 7] = [
    "23-render-jobs",
    "25-crystal-axis",
    "26-surface-finish",
    "27-inclusions-and-silk",
    "28-play-of-color-and-schiller",
    "29-custom-materials-and-color-patterns",
    "30-the-coordinator-window",
];

/// The embedded manual, which is also the published one, teaches no color from photos.
#[test]
fn no_public_chapter_teaches_color_from_photos() {
    let words = [
        "rough color wizard",
        "rough color...",
        "backlit",
        "from photos",
        "color of a piece of rough",
    ];
    let chapters = manual::chapters();
    assert!(chapters.len() > 30, "{}", chapters.len());
    let mut hits = Vec::new();
    for chapter in chapters {
        assert!(!chapter.stem.starts_with("24-rough"), "{}", chapter.stem);
        for text in &chapter.texts {
            for word in words {
                if text.lower.contains(word) || text.title.contains(word) {
                    hits.push((chapter.stem, word));
                }
            }
        }
    }
    assert_eq!(hits, [] as [(&str, &str); 0]);
}

/// What does not depend on photos is in the chapter on color patterns.
#[test]
fn the_zones_and_the_ametrine_are_in_the_color_pattern_chapter() {
    let ametrine = Page::topic(
        "29-custom-materials-and-color-patterns#a-built-in-zoned-material-ametrine",
    );
    for said in [
        "**Ametrine**",
        "**Crystal Axis**",
        "The boundary goes through the center",
    ] {
        assert!(ametrine.contains(said), "{said}: {ametrine}");
    }
    for gone in ["physics catalog", "Chapter 24", "Rough Color"] {
        assert!(!ametrine.contains(gone), "{gone}: {ametrine}");
    }

    let refusals: Vec<String> = source("src/bridge/remote/guard.rs")
        .without_test_items(&[])
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| text.starts_with("The coordinator does not support color zones"))
        .collect();
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    let shows = Page::topic("29-custom-materials-and-color-patterns#where-a-pattern-shows");
    for said in [
        format!("\"{}", refusals[0]),
        "so the zones do not change their figures".to_owned(),
        "With **Inclusion Haze** on, a zoned stone renders on the processor.".to_owned(),
    ] {
        assert!(shows.contains(&said), "{said}: {shows}");
    }
    assert!(!shows.contains("tilt curves score the base color"), "{shows}");

    let mut material = GemMaterial::by_name("Ametrine").expect("a built-in");
    assert_eq!(gpu_zoning_decline(&material), None);
    material.scattering_sigma_s = 0.5;
    assert_eq!(
        gpu_zoning_decline(&material),
        Some(GpuZoneDecline::Scattering)
    );
}

/// The axis chapter sends the reader to the chapter that has the Material Editor.
#[test]
fn the_axis_chapter_sends_the_reader_to_the_material_editor_chapter() {
    let (stem, _) = MATERIAL_EDITOR.split_once('#').expect("an anchor");
    let title = &manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == stem)
        .expect("the chapter of the Material Editor")
        .parsed
        .title;
    let (number, _) = title.split_once('.').expect("a numbered chapter");
    assert_eq!(number, "29");

    let axis = Page::topic("25-crystal-axis");
    for said in [
        format!("In the Material Editor (Chapter {number})"),
        format!("Color Pattern Editor (Chapter {number}, \"The Color Pattern Editor\")"),
    ] {
        assert!(axis.contains(&said), "{said}: {axis}");
    }
    for gone in [
        "Material Editor (Chapter 6)",
        "Color Pattern Editor (Chapter 6)",
    ] {
        assert!(!axis.contains(gone), "{gone}: {axis}");
    }
}

/// No list of known breaches holds a row for these chapters.
#[test]
fn the_last_chapters_have_no_known_breach() {
    let pages: Vec<String> = CHAPTERS
        .iter()
        .map(|stem| format!("docs/manual/{stem}.md"))
        .collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    assert_eq!(listed_rows(&pages), [] as [String; 0]);
}

/// The entries of `phrases` that `text` holds.
fn held<'a>(text: &str, phrases: &[&'a str]) -> Vec<&'a str> {
    phrases
        .iter()
        .copied()
        .filter(|phrase| text.contains(phrase))
        .collect()
}

/// No chapter leads into the source tree or names a type of the code.
#[test]
fn these_chapters_name_no_source_file() {
    let source_spans = |text: &str| -> Vec<String> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .filter(|span| {
                [".rs", ".slint", "README.md"]
                    .iter()
                    .any(|end| span.ends_with(end))
            })
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(source_spans("see `src/a.rs` and `b.toml`"), ["src/a.rs"]);
    assert_eq!(source_spans("no span"), [] as [String; 0]);

    for stem in CHAPTERS {
        let text = Page::topic(stem);
        let pointers = held(
            &text,
            &[
                "apps/pleochroma",
                "crates/",
                "docs/",
                "source tree",
                "CustomMaterialSnapshot",
            ],
        );
        assert_eq!(pointers, [] as [&str; 0], "{stem}");
        assert_eq!(source_spans(&text), [] as [String; 0], "{stem}");
    }

    let window = Page::topic("30-the-coordinator-window");
    assert!(
        window.contains("`pleochroma-worker --help` lists every command of the program"),
        "{window}"
    );
}

/// What every build has stands in sections of its own, between the curves and the variants.
#[test]
fn what_every_build_has_stands_in_sections_of_its_own() {
    const STEM: &str = "29-custom-materials-and-color-patterns";
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == STEM)
        .expect("chapter 29");
    let slugs: Vec<&str> = chapter
        .parsed
        .sections
        .iter()
        .map(|section| section.slug.as_str())
        .collect();
    let places = [
        "curves-for-the-extraordinary-ray",
        "body-color",
        "colors-and-the-girdle-width",
        "where-a-custom-material-lives",
        "color-variants-in-the-material-editor",
    ]
    .map(|wanted| {
        slugs
            .iter()
            .position(|&slug| slug == wanted)
            .unwrap_or_else(|| panic!("no section {wanted}"))
    });
    assert_eq!(places, std::array::from_fn(|after| places[0] + after));

    let body = Page::topic("29-custom-materials-and-color-patterns#body-color");
    for part in ["**Pick...**", "**Apply Color**", "**Keep** "] {
        assert!(body.contains(part), "{part:?}: {body}");
    }
    let width = Page::topic("29-custom-materials-and-color-patterns#colors-and-the-girdle-width");
    assert!(width.contains("with 7 mm assumed when none is set"), "{width}");
    let lives = Page::topic("29-custom-materials-and-color-patterns#where-a-custom-material-lives");
    assert!(
        lives.contains("Saving writes the material to your library."),
        "{lives}"
    );
    let whole = Page::topic(STEM);
    for gone in [
        "in a build with the feature",
        "How colors relate to the stone width",
    ] {
        assert!(!whole.contains(gone), "{gone:?}: {whole}");
    }
}

/// The Stone tab's Slint file.
const STONE_TAB: &str = "ui/components/parameters_panel/stone_tab.slint";

/// The tree of the Stone tab's file or part that uses an element of the type `kind`.
fn stone_tree_with(kind: &str) -> SlintTree {
    app_source::parts(STONE_TAB)
        .iter()
        .map(SlintTree::new)
        .find(|tree| !blocks_of(tree, kind).is_empty())
        .unwrap_or_else(|| panic!("the Stone tab holds no {kind}"))
}

/// The literals of the Stone tab and its parts.
fn stone_literals() -> Vec<String> {
    app_source::parts(STONE_TAB)
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| literal.text)
        .collect()
}

/// The blocks of `tree` whose element type is `kind`, in file order.
fn blocks_of(tree: &SlintTree, kind: &str) -> Vec<usize> {
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == kind)
        .collect()
}

/// The only block of `tree` whose element type is `kind`.
fn only_block(tree: &SlintTree, kind: &str) -> usize {
    let found = blocks_of(tree, kind);
    assert_eq!(found.len(), 1, "{kind}: {found:?}");
    found[0]
}

/// The value of the binding `name` of the block `id`, without its quotes.
fn bound(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| binding.value.trim_matches('"').to_owned())
}

/// The folding card that holds the only block of the type `kind`.
fn card_of(tree: &SlintTree, kind: &str) -> usize {
    tree.ancestors(only_block(tree, kind))
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == "KitFoldCard")
        .max()
        .unwrap_or_else(|| panic!("{kind} stands in no folding card"))
}

/// The chapter names the built-in materials for which both programs offer the card.
#[test]
fn the_play_of_color_chapter_names_the_materials_that_have_the_card() {
    let off = StoneRenderEffects::default();
    let offered: BTreeSet<String> = GemMaterial::all_materials()
        .into_iter()
        .map(|material| material.name)
        .filter(|name| card_shown(name, &off))
        .collect();
    let expected = [
        "Labradorite",
        "Precious Opal (Black)",
        "Precious Opal (White)",
    ];
    assert_eq!(offered, BTreeSet::from(expected.map(String::from)));

    let spec = StructureSpec::default_for("Labradorite").expect("a default");
    let on = StoneRenderEffects {
        structure: Some(StructureEffects::from_spec(&spec)),
        ..StoneRenderEffects::default()
    };
    assert!(card_shown("Diamond", &on));
    assert!(!card_shown("Diamond", &off));
    assert_eq!(title_for("Precious Opal (White)"), "Play-of-Color");
    assert_eq!(title_for("Precious Opal (Black)"), "Play-of-Color");
    assert_eq!(title_for("Labradorite"), "Schiller");

    let section = Page::topic("28-play-of-color-and-schiller#in-the-stone-tab");
    for name in expected {
        assert!(section.contains(&format!("**{name}**")), "{name}: {section}");
    }
    for sentence in [
        "after the **Clarity** card: **Play-of-Color** for the opals, **Schiller** for labradorite.",
        "No other built-in material has the card.",
        "A design that still has the effect on after a change of material keeps the card until you switch the effect off.",
    ] {
        assert!(section.contains(sentence), "{sentence}: {section}");
    }
    for gone in ["any other material, switch on", "under the Inclusions group"] {
        assert!(!section.contains(gone), "{gone}: {section}");
    }

    assert!(stone_literals().iter().any(|text| text == "Clarity"));
}

/// The Stone tab hands the view to the abraded edges as it does to the two other sections.
#[test]
fn the_stone_tab_hands_the_view_to_the_abraded_edges() {
    for kind in ["EdgesSection", "InclusionsSection", "StructureSection"] {
        let tree = stone_tree_with(kind);
        let id = only_block(&tree, kind);
        assert_eq!(
            bound(&tree, id, "ray-traced").as_deref(),
            Some("root.ray_traced"),
            "{kind}"
        );
    }
}

/// The chapter on the surface finish names the Finish choice of the Tier tab and no tick box
/// for frosting.
#[test]
fn the_surface_finish_chapter_names_the_finish_choice() {
    let tree = SlintTree::new(&source(
        "ui/components/editor_inspector/tier_facets_section.slint",
    ));
    let choices: Vec<usize> = blocks_of(&tree, "ChoiceSeg")
        .into_iter()
        .filter(|&id| bound(&tree, id, "group-label").as_deref() == Some("Finish"))
        .collect();
    assert_eq!(choices.len(), 1, "{choices:?}");
    let labels = tree
        .bindings(choices[0])
        .into_iter()
        .find(|binding| binding.name == "labels")
        .expect("the labels of the Finish choice");
    assert_eq!(literals_of(&labels.value), ["Polished", "Frosted"]);

    let chapter = Page::topic("26-surface-finish");
    let ground = Page::topic("26-surface-finish#frosting-is-ground");
    let next = Page::topic("26-surface-finish#next-steps");
    for part in [&ground, &next] {
        assert!(part.contains("**Finish**"), "{part}");
    }
    assert!(
        chapter.contains("one frosted with **Finish** set to **Frosted**"),
        "{chapter}"
    );
    assert_eq!(
        held(
            &chapter,
            &["**Frosted** tick box", "tick box of the Tier tab"]
        ),
        [] as [&str; 0],
        "{chapter}"
    );
    assert_eq!(chapter.matches("tick box").count(), 2, "{chapter}");
    for tick_box in [
        "the **Show Surface Finish** tick box",
        "the inspector tick box",
    ] {
        assert!(chapter.contains(tick_box), "{tick_box}: {chapter}");
    }
}

/// The chapter on the surface finish names the card, the two sliders and the note as drawn.
#[test]
fn the_abraded_edges_text_uses_the_labels_of_the_two_sliders() {
    let edges = "ui/components/parameters_panel/edges_section.slint";
    let labels = block_texts(edges, &["StoneSlider"], "label");
    assert_eq!(labels, ["Abraded Edges", "Edge Wear"]);
    let note = block_texts(edges, &["Text"], "text");
    assert_eq!(note.len(), 1, "{note:?}");

    let tree = stone_tree_with("EdgesSection");
    let card = bound(&tree, card_of(&tree, "EdgesSection"), "label");
    assert_eq!(card.as_deref(), Some("Girdle & Edges"));

    let abraded = Page::topic("26-surface-finish#abraded-edges");
    for name in ["Abraded Edges", "Edge Wear", "Girdle & Edges"] {
        assert!(abraded.contains(&format!("**{name}**")), "{name}: {abraded}");
    }
    assert_eq!(
        held(&abraded, &["**Width**", "**Wear**"]),
        [] as [&str; 0],
        "{abraded}"
    );
    let shows = Page::topic("26-surface-finish#where-the-finish-shows-and-where-it-does-not");
    assert!(
        shows.contains(&format!("the card says \"{}\"", note[0])),
        "{shows}"
    );
    assert!(
        shows.contains("**Ray-Traced** draws a ground or frosted facet frosted."),
        "{shows}"
    );
    assert!(!shows.contains("ignores Surface Finish"), "{shows}");
}

/// The inclusions are in the Clarity card, and the play-of-color has a card of its own after it.
#[test]
fn the_inclusions_and_the_play_of_color_are_where_the_chapters_say() {
    let tree = stone_tree_with("InclusionsSection");
    let clarity = card_of(&tree, "InclusionsSection");
    assert_eq!(bound(&tree, clarity, "label").as_deref(), Some("Clarity"));
    let inside = tree.descendants(clarity);
    assert!(
        blocks_of(&tree, "StoneSlider")
            .into_iter()
            .filter(|id| inside.contains(id))
            .any(|id| bound(&tree, id, "label").as_deref() == Some("Inclusion Haze"))
    );
    assert!(card_of(&tree, "StructureSection") > clarity);

    let section = Page::topic("27-inclusions-and-silk#in-the-stone-tab");
    assert!(
        section.contains("in the **Clarity** card, under **Inclusion Haze**"),
        "{section}"
    );
    let color = Page::topic("28-play-of-color-and-schiller");
    assert!(color.contains("You find it in the **Clarity** card of the Stone tab."));
    let axis = Page::topic("25-crystal-axis");
    assert!(axis.contains("the **Clarity** card of the Stone tab offers a **Silk Turn**"));
    assert_absent(
        &[
            "25-crystal-axis",
            "27-inclusions-and-silk",
            "28-play-of-color-and-schiller",
        ],
        &[
            "under **Edge Rounding**",
            "**Inclusions** group",
            "Inclusions group",
        ],
    );
}

#[test]
fn the_rough_planner_manual_describes_the_size_with_its_margin() {
    let section = Page::topic("15-planning-a-rough#inclusions");
    assert!(
        section.contains("The size in the list is the room that stays free: the inclusion and its margin."),
        "{section}"
    );
    assert!(section.contains("4.6 mm with its margin, 97.3 mm³"), "{section}");
    assert!(section.contains("including 1 inclusion (97 mm³ with its margin)"), "{section}");
}

/// The first choice of the orientation rule has the name its segment draws, for plan and design.
#[test]
fn the_orientation_rule_text_uses_the_words_on_the_segments() {
    let tree = SlintTree::new(&source(
        "ui/components/rough_planner/rule_editor.slint",
    ));
    let first = blocks_of(&tree, "KitSegment")
        .first()
        .copied()
        .expect("the segment of the first choice");
    let text = tree
        .bindings(first)
        .into_iter()
        .find(|binding| binding.name == "text")
        .expect("the text of the segment");
    assert_eq!(literals_of(&text.value), ["Default", "Follow Plan"]);

    let rule = Page::topic("25-crystal-axis#the-orientation-rule");
    assert!(rule.contains("The first choice is **Default**"), "{rule}");
    let over = Page::topic("25-crystal-axis#overriding-the-planner");
    assert!(over.contains("**Follow Plan**"), "{over}");
    assert_absent(
        &["25-crystal-axis"],
        &["**Material Default**", concat!("**Follow", " the Plan**")],
    );
}

/// The Crystal Axis step quotes the prompts of its state card and names its fields as drawn.
#[test]
fn the_axis_steps_quote_the_state_card() {
    let panel = "ui/components/rough_planner/axis_panel.slint";
    let prompts: Vec<String> = source(panel)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .filter(|text| text.starts_with("Click "))
        .collect();
    let axis = Page::topic("25-crystal-axis#the-axis-of-the-rough");
    for prompt in [
        "Click a face in the view",
        "Click the first end of an edge in the view",
        "Click the second end of the edge",
    ] {
        assert!(prompts.iter().any(|text| text == prompt), "{prompt}: {prompts:?}");
        assert!(axis.contains(&format!("\"{prompt}\"")), "{prompt}: {axis}");
    }

    let labels = block_texts(panel, &["PlanField"], "label");
    assert_eq!(labels, ["Tilt", "Turn", "Second Axis"]);
    for label in &labels {
        assert!(axis.contains(&format!("**{label}**")), "{label}: {axis}");
    }
    assert_eq!(
        held(
            &axis,
            &[
                "(deg)",
                "Click a Face...",
                concat!("Click the First", " End..."),
                "Click the Second End...",
            ],
        ),
        [] as [&str; 0],
        "{axis}"
    );
}

/// The two tooltips, the chapter and the number itself say that a small purity is the pure one.
#[test]
fn the_purity_hint_says_that_a_small_number_is_pure() {
    for path in [
        "ui/components/parameters_panel/structure_section.slint",
        "../pleochroma-web/ui/editor/stone_structure_card.slint",
    ] {
        let hints: Vec<String> = source(path)
            .literals()
            .into_iter()
            .map(|literal| flat(&literal.text))
            .filter(|text| text.starts_with("Purity:"))
            .collect();
        assert_eq!(hints.len(), 1, "{path}: {hints:?}");
        assert!(
            hints[0].starts_with(
                "Purity: how pure each flash of color is. A small number is a narrow, saturated color, a large one a broad, washed color."
            ),
            "{path}: {hints:?}"
        );
        assert!(!hints[0].contains("high is a narrow"), "{path}");
    }

    let section = Page::topic("28-play-of-color-and-schiller#in-the-stone-tab");
    assert!(
        section.contains(
            "A small number is the purer, narrower color; a large one a broad, washed color."
        ),
        "{section}"
    );
    // How much a layer that reflects 500 nm still reflects at 525 nm.
    assert!(spectral_profile(525.0, 500.0, 0.02) < 0.1);
    assert!(spectral_profile(525.0, 500.0, 0.3) > 0.9);
}

/// The chapter sends the reader to the card and the button that the Stone tab draws.
#[test]
fn the_typical_zoning_text_names_the_color_pattern_card() {
    let literals = stone_literals();
    for drawn in ["Color Pattern", "Typical Zoning for "] {
        assert!(literals.iter().any(|text| text == drawn), "{drawn}");
    }
    assert!(!literals.iter().any(|text| text == "Color Zoning"));
    let buttons: Vec<Option<String>> = app_source::parts(STONE_TAB)
        .iter()
        .flat_map(|part| {
            let tree = SlintTree::new(part);
            blocks_of(&tree, "TipButton")
                .into_iter()
                .filter(|&id| {
                    bound(&tree, id, "reader-label").as_deref() == Some("Color Pattern...")
                })
                .map(|id| bound(&tree, id, "text"))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(buttons, [Some("Edit...".to_owned())]);
    assert!(
        source("ui/components/gem_viewport/render_color_picker.slint")
            .literals()
            .iter()
            .any(|literal| literal.text == "Color Zoning")
    );

    let zoning = Page::topic("29-custom-materials-and-color-patterns#typical-zoning");
    for part in [
        "are buttons in the **Color Pattern** card, below **Edit...**",
        "**Edit...** in the **Color Pattern** card of the Stone tab opens the editor.",
        "**Color Zoning** section, **Edit Zones...** there opens it too.",
        "\"Typical Zoning for Sapphire\"",
    ] {
        assert!(zoning.contains(part), "{part}: {zoning}");
    }
    assert_eq!(
        held(&zoning, &["**Color Zoning** block", "**Color Pattern...**"]),
        [] as [&str; 0]
    );
    let editor = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    assert!(
        editor.contains("(the window opened from the Stone tab or from the **Color** popup)"),
        "{editor}"
    );
    assert!(!editor.contains("a design's Color Zoning"), "{editor}");
}
