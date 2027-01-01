//! The facts of chapter 4, compared with the screen and the constants.

use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::{
    EditorSession,
    guide::lesson_start_spec,
    loading::{naming::unique_duplicate_name, number_expr::eval_number},
    session::ANGLE_NUDGE_COALESCE_WINDOW,
    tier_save::{TierFormInput, prepare_tier_form},
};
use pleochroma_rules::{Fact, Rel, SlintTree, check_facts, flat};

use crate::{assert_absent, block_texts, literals_of, value_of};

/// The tier form and the manual use the same caption when replacing a meet-point pick.
#[test]
fn the_meet_point_pick_uses_three_dots_in_the_form_and_the_manual() {
    let slint = source("ui/components/editor_inspector/tier_form_details.slint");
    assert!(slint.literals().iter().any(|literal| literal.text == "Pick..."));
    let chapter = Page::topic("04-editing-tiers");
    assert!(chapter.contains("**Pick...** to choose another corner"));
    assert!(!chapter.contains("**Pick\u{2026}**"));
}

/// The windows of the meet point commands call the result a preview, and the manual quotes
/// their sentences.
///
/// Fails when one of the three sentences of the program no longer ends with the preview
/// sentence, when a sentence of the program says "ghost", and when the manual quotes the
/// sentence a different number of times or the one of Add Break Facets in other words.
#[test]
fn the_tier_builder_calls_its_result_a_preview() {
    const ENDING: &str = "Shown as a preview on the stone.";
    let literals = source("src/gui/editor/callbacks/tier_actions/explore_commands/opening.rs")
        .literals();
    let sentences: Vec<&str> = literals
        .iter()
        .map(|literal| literal.text.as_str())
        .filter(|text| text.ends_with(ENDING))
        .collect();
    assert_eq!(sentences.len(), 3, "{sentences:?}");
    assert!(!literals.iter().any(|literal| literal.text.contains("ghost")));

    let section = Page::topic("34-girdle-size-targets-and-relations#facets-cut-to-a-meet-point");
    assert_eq!(section.matches(ENDING).count(), 3, "{section}");
    let girdle_break = sentences
        .iter()
        .find(|text| text.contains("girdle line"))
        .expect("the sentence of Add Break Facets");
    assert!(section.contains(girdle_break), "{girdle_break}");
}

/// Chapters 3, 4 and 5 send the reader to the menu of a tier's row, not to buttons of the row.
#[test]
fn row_actions_are_described_as_items_of_the_row_menu() {
    let items = block_texts(
        "ui/components/editor_tier_table/tier_row_actions.slint",
        &["TierMenuItem", "KitMenuItem"],
        "text",
    );
    for item in ["Delete", "Add Anchor", "Detach", "Reattach"] {
        assert!(items.iter().any(|found| found == item), "{item}: {items:?}");
    }

    for (topic, stated) in [
        (
            "04-editing-tiers#removing-a-tier",
            "**Delete** in the **...** menu",
        ),
        (
            "04-editing-tiers#per-facet-editing",
            "**Detach** in the row's **...** menu (Advanced interface)",
        ),
        (
            "04-editing-tiers#detach-and-reattach",
            "**Detach** in the **...** menu of a tier's row (Advanced interface)",
        ),
        ("04-editing-tiers#detach-and-reattach", "**Reattach**"),
        (
            "03-loading-and-tier-list#anchors-and-blocks",
            "**Add Anchor** in its **...** menu",
        ),
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(stated), "{topic}: {stated}");
    }
    let status = Page::topic("05-solving#reading-the-status-strip-after-solve");
    assert_eq!(
        status.matches("**Add Anchor** in the **...** menu").count(),
        2,
        "{status}"
    );

    assert_absent(
        &["04-editing-tiers"],
        &[
            "**\u{d7}**",
            "Detach/Reattach button",
            "**Detach** button",
            "walks the buttons of the row",
            "the buttons of the highlighted row",
        ],
    );
    assert_absent(
        &["03-loading-and-tier-list", "05-solving"],
        &["**Add Anchor** button"],
    );
}

/// A save of the tier form keeps the detached marks of the positions that stay.
#[test]
fn editing_a_detached_tier_keeps_its_marks_as_the_chapter_says() {
    let section = Page::topic("04-editing-tiers#detach-and-reattach");
    for stated in [
        "Editing a detached tier's other fields keeps the mark.",
        "A position you take out of its Indices field loses its mark",
    ] {
        assert!(section.contains(stated), "{stated}");
    }

    let mut design = EditorSession::fresh().design;
    let saved = |design: &_, index, angle, indices| {
        prepare_tier_form(
            design,
            TierFormInput {
                index,
                angle,
                constraint_kind: 2,
                constraint_text: "0.7",
                name: "Crown Main",
                indices,
            },
        )
        .expect("a valid form")
        .tier
    };
    let mut tier = saved(&design, -1, "40", "0:12:96");
    tier.detached = vec![12.0];
    design.tiers = vec![tier];
    design.ensure_tier_ids();

    let turned = saved(&design, 0, "42", "0:12:96");
    assert_eq!(turned.detached, [12.0]);
    let thinned = saved(&design, 0, "42", "0, 24, 48, 72");
    assert_eq!(thinned.detached, [] as [f64; 0]);
}

/// The chapter names the button that starts a blank form, and the form has no "New" button.
#[test]
fn the_tier_form_is_emptied_with_add_tier() {
    let section = Page::topic("04-editing-tiers#the-tier-form");
    assert!(
        section.contains("**+ Add Tier** above the tier table empties the form for a new tier."),
        "{section}"
    );
    assert!(!section.contains("**New** button"), "{section}");

    let form = pleochroma_cut_test_support::app_source::parts(
        "ui/components/editor_inspector/tier_form_tab.slint",
    );
    assert!(
        !form
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .any(|literal| literal.text == "New")
    );

    let tree = SlintTree::new(&source(
        "ui/components/editor_tier_table/tier_table_toolbar.slint",
    ));
    let handlers: Vec<&str> = (0..tree.blocks().len())
        .filter(|&id| {
            let block = &tree.blocks()[id];
            block.handler
                && block.name == "add"
                && block
                    .parent
                    .is_some_and(|parent| tree.blocks()[parent].kind == "AddTierSplit")
        })
        .map(|id| tree.text(id))
        .collect();
    let [handler] = handlers[..] else {
        panic!("one handler of the button, found {handlers:?}");
    };
    assert!(
        handler.contains("EditorModel.begin_new_tier(false)"),
        "{handler}"
    );
}

/// The three chapters that speak of frosted facets and figures say the same.
#[test]
fn the_frosting_text_says_what_the_verdict_measures() {
    let frosting = Page::topic("04-editing-tiers#frosting-a-tier");
    assert!(
        frosting.contains(
            "count a frosted facet as one that scatters light, as the picture does \
             (Chapter 5, \"What the Figures Ignore\")"
        ),
        "{frosting}"
    );
    for topic in [
        "05-solving#what-the-figures-ignore",
        "02-catalogue-and-viewing",
    ] {
        assert!(
            Page::topic(topic).contains("except the ones you frosted"),
            "{topic}"
        );
    }
    assert_absent(
        &[
            "02-catalogue-and-viewing",
            "04-editing-tiers",
            "05-solving",
        ],
        &["treat every facet as polished"],
    );
}

/// The time in the text is the one the app builds its history with.
#[test]
fn the_time_that_joins_nudges_is_the_one_of_the_history() {
    let text = Page::topic("04-editing-tiers#nudging-an-angle-with-the-keyboard-or-scroll-wheel");
    let stated = text
        .split_once("follow each other within ")
        .and_then(|(_, rest)| rest.split_once(" seconds"))
        .map(|(value, _)| value.to_owned());
    check_facts(&[Fact {
        row: "the time that joins nudges",
        file: "docs/manual/04-editing-tiers.md",
        stated: stated.into_iter().collect(),
        rel: Rel::Equal,
        code: vec![ANGLE_NUDGE_COALESCE_WINDOW.as_secs_f64().to_string()],
    }]);
    assert_absent(&["04-editing-tiers"], &["half a second"]);
}

/// The outline of a selected row, the chips and the stale values are described as drawn.
#[test]
fn the_tier_table_is_described_with_the_marks_it_draws() {
    let outline = value_of(
        "ui/components/editor_tier_table/tier_table_row.slint",
        "body",
        "border-color",
    );
    for drawn in [
        "root.item.multi_selected ? Theme.accent-amber",
        "Theme.accent-cyan",
    ] {
        assert!(outline.contains(drawn), "{outline}");
    }
    let strip = value_of(
        "ui/components/editor_inspector/tier_facets_section.slint",
        "TierFacetsSection",
        "chip-strip-h",
    );
    assert!(strip.contains("Math.min(root.chip_rows, 3)"), "{strip}");

    for (topic, stated) in [
        (
            "04-editing-tiers#selecting-several-tiers-for-a-batched-nudge",
            "amber outline and an amber tick; cyan marks the row the keyboard is on",
        ),
        (
            "04-editing-tiers#per-facet-editing",
            "The chips wrap to more rows; past three rows the strip scrolls up and down",
        ),
        (
            "05-solving#what-solve-does",
            "a tier you changed shows a dash for its mast",
        ),
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(stated), "{topic}: {stated}");
    }
    assert_absent(&["04-editing-tiers"], &["cyan outline", "scrolls sideways"]);
    assert_absent(&["05-solving"], &["MAST/SOLVE"]);
}

/// The title of the Tier form and the two parts of the Finish switch are quoted as drawn.
#[test]
fn the_form_title_and_the_finish_switch_are_quoted_as_drawn() {
    let title = block_texts(
        "ui/components/editor_inspector/tier_form_tab.slint",
        &["Text"],
        "text",
    );
    for drawn in ["New Tier", "Tier "] {
        assert!(title.iter().any(|text| text == drawn), "{drawn}: {title:?}");
    }
    let facets = "ui/components/editor_inspector/tier_facets_section.slint";
    assert_eq!(
        block_texts(facets, &["ChoiceSeg"], "labels"),
        ["Polished", "Frosted"]
    );
    assert_eq!(
        block_texts(facets, &["ChoiceSeg"], "group-label"),
        ["Finish"]
    );

    let form = Page::topic("04-editing-tiers#the-tier-form");
    for stated in ["\"New Tier\"", "\"Tier \u{2039}N\u{203a}\""] {
        assert!(form.contains(stated), "{stated}");
    }
    let undo = Page::topic("04-editing-tiers#undo-and-redo");
    assert!(undo.contains("the Tier tab shows \"New Tier\""), "{undo}");
    let nudge = Page::topic("04-editing-tiers#nudging-an-angle-with-the-keyboard-or-scroll-wheel");
    for section in [&form, &undo, &nudge] {
        assert!(!section.contains("\"Add Tier\""), "{section}");
    }
    let frosting = Page::topic("04-editing-tiers#frosting-a-tier");
    for stated in [
        "a **Finish** switch with **Polished** and **Frosted**",
        "the switch then stays on **Polished**",
        "lights neither part, and a note names its grain",
    ] {
        assert!(frosting.contains(stated), "{stated}");
    }
    assert!(!frosting.contains("tick box"), "{frosting}");
}

/// The box for the offset reads a comma as a point, and the chapter says so.
#[test]
fn the_offset_text_says_which_decimal_marks_are_read() {
    assert_eq!(eval_number("0,5", None).ok(), Some(0.5));
    assert_eq!(eval_number("0.5", None).ok(), Some(0.5));
    assert!(eval_number("0,5 + 0.2", None).is_err());
    let section =
        Page::topic("04-editing-tiers#selecting-several-tiers-for-a-batched-nudge");
    assert!(
        section.contains(
            "A decimal comma counts as a decimal point (`0,5` is `0.5`); a text with both is \
             refused."
        ),
        "{section}"
    );
    assert!(
        !section.contains("decimal point on every computer"),
        "{section}"
    );
}

/// The examples of chapters 3 and 4 are the names a duplicate gets.
#[test]
fn a_duplicate_is_named_as_the_manual_says() {
    let copy = unique_duplicate_name("P1", &["P1".to_owned()]);
    let crown = unique_duplicate_name("C1", &["C1".to_owned()]);
    assert_eq!(copy.as_deref(), Some("P1 (2)"));
    assert_eq!(crown.as_deref(), Some("C1 (2)"));

    let duplicating = Page::topic("04-editing-tiers#duplicating-a-tier");
    assert!(duplicating.contains("`P1` \u{2192} `P1 (2)`"), "{duplicating}");
    assert!(!duplicating.contains("apostrophe"), "{duplicating}");
    let toolbar = Page::topic("03-loading-and-tier-list#the-editors-toolbar");
    assert!(toolbar.contains("Redo: Add tier C1 (2)"), "{toolbar}");
    assert!(!toolbar.contains("C1'"), "{toolbar}");
}

/// A step of the angle, the delete of a group and the block headings are described as the editor
/// works.
#[test]
fn the_group_and_the_nudge_are_described_as_the_editor_works() {
    let cell = SlintTree::new(&source(
        "ui/components/editor_tier_table/tier_angle_cell.slint",
    ));
    let functions: Vec<&str> = (0..cell.blocks().len())
        .filter(|&id| {
            let block = &cell.blocks()[id];
            block.kind.is_empty() && !block.handler && block.name == "step-by"
        })
        .map(|id| cell.text(id))
        .collect();
    let [step] = functions[..] else {
        panic!("one function of a step, found {functions:?}");
    };
    let places = [
        "if root.editing",
        "TierCellEdit.text =",
        "root.nudge(root.index, delta)",
    ]
    .map(|part| step.find(part).expect(part));
    assert!(places.is_sorted(), "{step}");

    for (topic, stated) in [
        (
            "04-editing-tiers#nudging-an-angle-with-the-keyboard-or-scroll-wheel",
            "change only the text in it",
        ),
        (
            "04-editing-tiers#nudging-an-angle-with-the-keyboard-or-scroll-wheel",
            "Ctrl+scroll over an angle cell that is not open changes the design at once",
        ),
        (
            "04-editing-tiers#selecting-several-tiers-for-a-batched-nudge",
            "**Delete** on the bar removes every selected tier, as one undo step for the whole \
             group.",
        ),
        (
            "03-loading-and-tier-list",
            "**Delete** removes every selected tier as one undo step.",
        ),
        ("03-loading-and-tier-list", "\"TIERS (12)\""),
    ] {
        let section = Page::topic(topic);
        assert!(section.contains(stated), "{topic}: {stated}");
    }

    let table = SlintTree::new(&source("ui/components/editor_tier_table.slint"));
    let titles: Vec<String> = (0..table.blocks().len())
        .filter(|&id| table.blocks()[id].kind == "SectionHeader")
        .flat_map(|id| table.bindings(id))
        .filter(|binding| binding.name == "title")
        .map(|binding| binding.value)
        .collect();
    let [title] = titles.as_slice() else {
        panic!("one title of the table, found {titles:?}");
    };
    assert!(title.starts_with("\"TIERS ("), "{title}");
    assert_absent(
        &["03-loading-and-tier-list", "04-editing-tiers"],
        &[
            "Undo step per tier",
            "how many tiers the group holds",
            "Inline cell vs. the form field",
        ],
    );
}

/// Index numbers rise clockwise as seen from above the table, in the text and on the buttons.
#[test]
fn a_turn_toward_higher_index_numbers_is_clockwise() {
    let section = SlintTree::new(&source(
        "ui/components/editor_inspector/tier_facets_section.slint",
    ));
    let icon_of = |label: &str| {
        let label = format!("\"{label}\"");
        (0..section.blocks().len())
            .filter(|&id| section.blocks()[id].kind == "TipButton")
            .map(|id| section.bindings(id))
            .find(|bindings| {
                bindings
                    .iter()
                    .any(|binding| binding.name == "text" && binding.value == label)
            })
            .and_then(|bindings| bindings.into_iter().find(|binding| binding.name == "icon"))
            .map_or_default(|binding| binding.value)
    };
    let up = icon_of("Rotate Up");
    let down = icon_of("Rotate Down");
    assert!(up.contains("/rotate-cw.svg"), "{up}");
    assert!(down.contains("/rotate-ccw.svg"), "{down}");

    for (topic, stated) in [
        (
            "04-editing-tiers#per-facet-editing",
            "**Rotate Up**, with the clockwise arrow, moves them to higher index numbers",
        ),
        (
            "04-editing-tiers#cheater-offsets",
            "A positive offset turns them toward higher index numbers, which is clockwise as seen \
             from above the table.",
        ),
    ] {
        let text = Page::topic(topic);
        assert!(text.contains(stated), "{topic}: {stated}");
    }
}

/// The id that a warning is tied to moves with its tier and comes back with Undo.
#[test]
fn a_warning_stays_with_its_tier() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let ids = |session: &EditorSession| {
        (0..session.design.tiers.len())
            .map(|index| session.design.tier_id_at(index))
            .collect::<Vec<_>>()
    };
    let before = ids(&session);
    assert!(before.len() >= 3, "{before:?}");
    assert!(before.iter().all(Option::is_some), "{before:?}");

    let moved = session.move_tier(1, 1);
    assert!(matches!(moved, Ok(Some(_))), "the tier moves");
    let mut expected = before.clone();
    expected.swap(1, 2);
    assert_eq!(ids(&session), expected);

    let undone = session.undo();
    assert!(matches!(undone, Ok(Some(_))), "the move is taken back");
    assert_eq!(ids(&session), before);

    let reordering = Page::topic("04-editing-tiers#reordering-tiers");
    let stated = "it stays with the tier when you add, remove or move other tiers, or undo.";
    assert!(reordering.contains(stated), "{reordering}");
}

/// Both lists of the row menu hold every item of the menu.
#[test]
fn every_item_of_the_row_menu_is_in_chapters_3_and_4() {
    let items: Vec<String> = block_texts(
        "ui/components/editor_tier_table/tier_row_actions.slint",
        &["TierMenuItem", "KitMenuItem"],
        "text",
    )
    .into_iter()
    .take_while(|text| text != "Back")
    .collect();
    assert!(items.len() >= 15, "{items:?}");
    for id in [
        "03-loading-and-tier-list#reading-the-tier-table",
        "04-editing-tiers#the-inspector",
    ] {
        let section = Page::topic(id).replace('\u{2026}', "...");
        for item in &items {
            assert!(section.contains(&format!("**{item}**")), "{id}: {item}");
        }
        assert!(!section.contains("Detach / Reattach"), "{id}");
    }
}

/// "Frosting a Tier" names the grades of the row menu in the order of the menu.
#[test]
fn the_grades_of_the_row_menu_are_listed() {
    let code = flat(
        &source("ui/components/editor_tier_table/tier_row_actions.slint").code_and_strings(),
    );
    let (_, rest) = code.split_once("for grade[i] in [").expect("the grades");
    let (list, _) = rest.split_once(']').expect("the end of the list");
    let grades = literals_of(list);
    assert_eq!(grades.len(), 8, "{grades:?}");
    let section = Page::topic("04-editing-tiers#frosting-a-tier");
    let places: Vec<usize> = grades
        .iter()
        .map(|grade| section.find(&format!("**{grade}**")).expect(grade))
        .collect();
    assert!(places.is_sorted(), "{places:?}");
    assert!(
        section.contains("a ground surface with a roughness of 0.45"),
        "{section}"
    );
    assert!(!section.contains("is a **Ground** facet"), "{section}");
}

/// The Note field, Use Solved and the key F are on the screen and in the chapter.
#[test]
fn the_note_field_and_the_solved_value_are_explained() {
    let facets = "ui/components/editor_inspector/tier_facets_section.slint";
    let titles = block_texts(facets, &["Text"], "text");
    assert!(titles.iter().any(|text| text == "Note"), "{titles:?}");
    let buttons = block_texts(
        "ui/components/editor_inspector/tier_form_tab/meets_rows.slint",
        &["TipButton"],
        "text",
    );
    assert!(
        buttons.iter().any(|text| text == "Use Solved"),
        "{buttons:?}"
    );

    let tree = SlintTree::new(&source(facets));
    let handlers: Vec<&str> = (0..tree.blocks().len())
        .filter(|&id| {
            let block = &tree.blocks()[id];
            block.handler
                && block.name == "key-pressed"
                && block
                    .parent
                    .is_some_and(|parent| tree.blocks()[parent].name == "chip-strip")
        })
        .map(|id| tree.text(id))
        .collect();
    let [handler] = handlers[..] else {
        panic!("one key handler of the chips, found {handlers:?}");
    };
    for part in ["\"f\"", "toggle_facet_frosted"] {
        assert!(handler.contains(part), "{handler}");
    }

    let form = Page::topic("04-editing-tiers#the-tier-form");
    for stated in [
        "**Note** \u{2014} your own remark for this tier",
        "an .asc file cannot hold it",
        "**Use Solved** beside the field puts its solved mast in as the scale value",
    ] {
        assert!(form.contains(stated), "{stated}");
    }
    let strip = Page::topic("04-editing-tiers#per-facet-editing");
    assert!(
        strip.contains("**F** frosts or polishes it (Advanced only)"),
        "{strip}"
    );
}
