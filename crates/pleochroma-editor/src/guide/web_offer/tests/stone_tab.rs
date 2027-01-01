//! The browser's Stone tab in the web lessons: its place words, the phrase rule and the lock
//! groups of the overlays.

use super::{
    super::{
        DESKTOP_ONLY_PHRASES, STONE_TAB_DESKTOP_PARTS, WebLibrary,
        overlay::{STONE_TAB_PLACES, all_overlays},
    },
    words,
};
use crate::guide::{
    EIGHT_FOLD_INDICES, Group, Guide, GuideCatalog, GuideCategory, GuideStep, Platform, StepField,
    build_this_design_guide, tests::tier, web_text_problems,
};
use pleochroma_cut_core::{Design, PreformSpec, ScheduleMeta};

#[test]
fn the_stone_tab_place_words_reach_every_web_lesson() {
    let catalogue = GuideCatalog::new();
    let mut texts = Vec::new();
    for guide in catalogue.all() {
        texts.push(guide.title.clone());
        texts.push(guide.summary.clone());
        for step in &guide.steps {
            for field in std::iter::once(StepField::Title).chain(step.fields()) {
                texts.push(step.text(field).to_owned());
            }
        }
    }
    let mut design = Design::new(
        PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        ScheduleMeta::standard_round_brilliant(),
        vec![tier("G1", 90.0, &EIGHT_FOLD_INDICES)],
    );
    design.material.name = Some("Béryl".to_owned());
    let build = build_this_design_guide(&design, None, "Build", "place-words")
        .expect("a local build lesson is generated");
    for step in &build.steps {
        for field in std::iter::once(StepField::Title).chain(step.fields()) {
            texts.push(step.text(field).to_owned());
        }
    }
    for &(from, _) in STONE_TAB_PLACES {
        assert!(
            texts.iter().any(|text| text.contains(from)),
            "the place rule pair {from:?} matches no catalogue text"
        );
    }
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        for guide in catalogue.web_guides(library) {
            let text = words(&guide);
            for gone in ["side panel", "Ctrl+Alt+1", "View > Stone Properties"] {
                assert!(
                    !text.contains(gone),
                    "{} still says {gone:?}: {text}",
                    guide.id
                );
            }
        }
    }
    let guide = catalogue
        .guide_for("new-design-walkthrough", Platform::Web)
        .expect("the walkthrough is offered on the web");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Pick a real material")
        .expect("the walkthrough has the material step");
    assert_eq!(
        step.actions,
        [
            "Open the Stone tab of the inspector, below the tier table.",
            "Set Material: Diamond. It applies at once."
        ]
    );
    assert_eq!(step.highlight_target, "stone_tab");
}

#[test]
fn a_stone_tab_line_is_flagged_only_when_it_names_a_part_not_drawn_yet() {
    let guide_with = |line: &str| {
        Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers)
            .step(GuideStep::new("Read", line))
    };
    assert_eq!(
        web_text_problems(
            &guide_with("In the Stone tab, set Material to Sapphire."),
            false
        ),
        [] as [String; 0]
    );
    let flagged = web_text_problems(
        &guide_with("In the Stone tab, look under Abraded Edges."),
        false,
    );
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains("names a part of the Stone tab the browser does not draw yet"),
        "{flagged:?}"
    );
    assert!(!DESKTOP_ONLY_PHRASES.contains(&"Stone tab"));
    assert!(STONE_TAB_DESKTOP_PARTS.contains(&"Abraded Edges"));
    for drawn in ["Play-of-Color", "Schiller"] {
        assert!(
            !STONE_TAB_DESKTOP_PARTS.contains(&drawn),
            "STONE_TAB_DESKTOP_PARTS still lists {drawn}, which the Stone tab draws"
        );
    }
}

#[test]
fn no_web_step_takes_the_advanced_group_away() {
    for overlay in all_overlays() {
        for step in &overlay.steps {
            assert!(
                !step.allow_remove.contains(&Group::Advanced),
                "{} / {:?} locks the Advanced group on the web",
                overlay.guide,
                step.step
            );
        }
    }
}

/// The stone-effects lesson outlines the browser's Stone tab on its effect steps and keeps the
/// desktop's lines for the effects, SIZE, Undo, Save and Reset This Tab; only its Path-Traced
/// step names Render Settings.
#[test]
fn the_stone_effects_lesson_uses_the_stone_tab_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("viewing-stone-effects", WebLibrary::Unavailable)
        .expect("the stone effects lesson is offered on the web");
    for title in [
        "What the Stone tab can change",
        "Add inclusion haze",
        "Frost the girdle",
        "Round the edges",
        "Set the girdle width",
    ] {
        let step = guide
            .steps
            .iter()
            .find(|step| step.title == title)
            .unwrap_or_else(|| panic!("the lesson has the step {title:?}"));
        assert_eq!(step.highlight_target, "stone_tab", "{title}");
    }
    let text = words(&guide);
    for wanted in ["Reset This Tab", "Saved in the design"] {
        assert!(text.contains(wanted), "the lesson lacks {wanted:?}: {text}");
    }
    let width_note = "This is the same value as the Girdle Width in the Preform tab.";
    assert!(
        guide.steps.iter().any(|step| step.why.contains(width_note)),
        "the width step still names the Preform tab's own Girdle Width field"
    );
    for step in &guide.steps {
        if step.title == "Look at the stone in Path-Traced" {
            continue;
        }
        let mut step_text = step.title.clone();
        for field in step.fields() {
            step_text.push('\n');
            step_text.push_str(step.text(field));
        }
        // The browser's Preform tab has the Girdle Width field the width step's note names.
        let checked = step_text.replace(width_note, "");
        for gone in ["Render Settings", "Preform", "side panel"] {
            assert!(
                !checked.contains(gone),
                "{:?} still says {gone:?}: {step_text}",
                step.title
            );
        }
    }
}
