//! Mutate one contract at a time, independently of the real catalog's wording.

use super::{
    audit::{Audit, inspect},
    reference::approved,
};
use pleochroma_editor::guide::{
    Goal, Group, Guide, GuideCategory, GuideStep, GuideText, Perform, Platform,
    Platform::{Desktop, Web},
    StartingState, TierEntry,
};

fn sample(step: GuideStep) -> Guide {
    Guide::new("sample", "Sample", "One step.", GuideCategory::Tiers).step(step)
}

fn review(step: GuideStep, platform: Platform) -> Audit {
    inspect(&[sample(step)], platform, &approved(platform), &[])
}

fn action(line: impl Into<GuideText>) -> GuideStep {
    GuideStep::new("Read", "Look here.").actions([line])
}

fn accepted(step: GuideStep, platform: Platform) {
    let findings = review(step, platform);
    assert!(findings.names.is_empty(), "{:?}", findings.names);
    assert!(findings.actions.is_empty(), "{:?}", findings.actions);
    assert!(findings.advanced.is_empty(), "{:?}", findings.advanced);
}

fn rejected(line: &str, name: &str, platform: Platform) {
    let issues = review(action(line), platform).names;
    assert!(
        issues.iter().any(|issue| {
            ["sample", "Read", "Action(0)", name]
                .iter()
                .all(|&word| issue.contains(word))
        }),
        "{line:?}: {issues:?}"
    );
}

#[test]
fn an_empty_reference_empty_coverage_or_stale_exception_fails() {
    let guides = [sample(action("Click [[Tiers]]."))];
    let names = approved(Desktop);
    let empty = inspect(&guides, Desktop, &[], &[]);
    assert!(
        empty
            .names
            .iter()
            .any(|issue| issue.contains("empty reference"))
    );
    let unmarked = [sample(action("Click a row to select it."))];
    for input in [&guides[..0], &unmarked[..]] {
        let missing = inspect(input, Desktop, &names, &[]);
        assert!(
            missing
                .names
                .iter()
                .any(|issue| issue.contains("no marked controls"))
        );
    }
    let stale = inspect(&guides, Desktop, &names, &["obsolete"]);
    assert_eq!(stale.names, ["Desktop: stale exception obsolete"]);
}

#[test]
fn repeating_the_same_typo_never_approves_it_in_any_field() {
    let line = "Read [[Tires]].";
    let step = GuideStep::new("Read", line)
        .actions(["Click [[Tiers]].", line])
        .check(line)
        .why(line)
        .goal(Goal::ViewMode(1), line);
    let issues = review(step, Desktop).names;
    assert_eq!(issues.len(), 5);
    for field in ["Intro", "Action(1)", "Check", "Why", "Waiting"] {
        assert!(
            issues.iter().any(|issue| {
                ["sample", "Read", field, "Tires"]
                    .iter()
                    .all(|&word| issue.contains(word))
            }),
            "{field}: {issues:#?}"
        );
    }
}

#[test]
fn captions_are_case_punctuation_and_platform_specific() {
    accepted(
        action("Click [[Tiers]], then click [[Add This Tier]]."),
        Desktop,
    );
    // "Tier" is a drawn desktop caption (the form tab), so it is no typo example.
    for bad in ["Tire", "tiers", "Add This tier", "Add This Tier.", "Tiers "] {
        rejected(&format!("Click [[{bad}]]."), bad, Desktop);
    }
    accepted(
        action("On the inferred material badge, click [[Set Material]].").highlight("stone_tab"),
        Web,
    );
    accepted(action("Click [[Add Tier]], then click [[Save Tier]]."), Web);
    for label in [
        "Apply Material",
        "Save Tier",
        "Cutting Sheet (HTML)",
        "Open Design",
    ] {
        rejected(&format!("Click [[{label}]]."), label, Desktop);
    }
    // "Stone" is the browser's Stone tab caption, so it is no unapproved web example.
    for label in [
        "Add This Tier",
        "Apply Material",
        "View",
        "Tiers",
        "Load Selected",
    ] {
        rejected(&format!("Click [[{label}]]."), label, Web);
    }
}

// Exercise the real EmptyInput match arm in raw_text::problem_from. The
// existence of that string in the editor cannot make it a button caption.
#[test]
fn a_parser_sentence_is_never_a_button() {
    use pleochroma_editor::raw_text::parse_text;

    let empty = parse_text("").expect_err("missing text").message;
    assert_eq!(empty, "The text is empty.");
    let other = parse_text("g 96 0.0")
        .expect_err("incomplete design")
        .message;
    assert_ne!(other, empty);
    for platform in [Desktop, Web] {
        rejected("Click [[The text is empty.]]", &empty, platform);
        rejected(&format!("Click [[{other}]]."), &other, platform);
        accepted(
            action(GuideText::from("Click [[File]]. Read ").then(GuideText::literal(&empty))),
            platform,
        );
    }
}

#[test]
fn reviewed_labels_belong_to_their_own_panel() {
    for (platform, panel, other, label) in [
        (Desktop, "inspector_tier", "stone_tab", "Add This Tier"),
        (Web, "inspector_tier", "stone_tab", "Save Tier"),
        (Web, "stone_tab", "inspector_tier", "Set Material"),
        (Desktop, "stone_tab", "preform_tab", "New/Edit Material..."),
        (Desktop, "optimize_tab", "history_tab", "Explore Paths"),
    ] {
        let step = action(format!("Click [[{label}]]."));
        accepted(step.clone().highlight(panel), platform);
        let wrong = review(step.highlight(other), platform);
        assert_eq!(wrong.names.len(), 1, "{label}: {:?}", wrong.names);
        assert!(wrong.names[0].contains(label));
        let typo = action(format!("Click [[{label}x]].")).highlight(panel);
        assert_eq!(review(typo, platform).names.len(), 1);
    }
    let mismatch = action("Click [[Save Tier]].").allow(&[Group::DesignSettings]);
    assert_eq!(review(mismatch, Web).names.len(), 1);
}

#[test]
fn navigation_changes_the_panel_but_literal_design_data_does_not() {
    let step = GuideStep::new("Visit both panels", "Use the inspector.")
        .highlight("inspector_tier")
        .actions([
            "Open [[Stone]]. Click [[Material Menu]].",
            "Choose [[New/Edit Material...]].",
            "Open [[Tiers]], then click [[Add This Tier]].",
        ]);
    accepted(step, Desktop);
    rejected(
        "Open [[Stone]]. Click [[Add This Tier]].",
        "Add This Tier",
        Desktop,
    );
    rejected(
        "Choose [[File]] > [[Stone Properties...]].",
        "Stone Properties...",
        Desktop,
    );
    rejected(
        "Choose [[View]] > [[New Design...]].",
        "New Design...",
        Desktop,
    );
    let literal = GuideText::literal("Étoile [[Tiers]] > [[Add This Tier]]");
    let line = GuideText::from("Open [[Stone]]. Read ").then(literal);
    accepted(
        action(line.clone().then(". Click [[Material Menu]].")),
        Desktop,
    );
    let wrong = review(action(line.then(". Click [[Add This Tier]].")), Desktop);
    assert_eq!(wrong.names.len(), 1);
    assert!(wrong.names[0].contains("Add This Tier"));
    let wrong = GuideStep::new("Visit", "Use the inspector.")
        .actions(["Open [[Stone]].", "Click [[Add This Tier]]."]);
    assert_eq!(review(wrong, Desktop).names.len(), 1);
}

#[test]
fn an_overview_can_describe_multiple_panels_without_opening_them() {
    accepted(
        action(
            "The [[Preform]] tab, the [[Explore Paths]] button of the [[Optimize]] tab \
             and the tier form's [[Add Tier]] button serve different purposes.",
        ),
        Web,
    );
}

#[test]
fn a_compare_menu_can_follow_its_command_but_cannot_come_from_a_literal() {
    accepted(
        action("Click [[Compare...]] to compare with the original. It is the [[Baseline]]."),
        Desktop,
    );
    let line = GuideText::from("Click [[Compare...]] to compare with the original. It is ")
        .then(GuideText::literal("Baseline"));
    assert_eq!(review(action(line), Desktop).names.len(), 1);
    let step = GuideStep::new("Visit", "Select the menu.")
        .actions(["Open [[Optimize]].", "Click [[Compare...]]."]);
    accepted(step, Desktop);
}

#[test]
fn only_a_concrete_count_can_name_a_counted_button() {
    accepted(action("Click [[Save 12 Starred...]] to save the layouts."), Desktop);
    for label in ["Save {} Starred...", "Save many Starred...", "Save 1 Starred…"] {
        rejected(&format!("Click [[{label}]]."), label, Desktop);
    }
}

/// An arrow between before and after is prose, not a menu path to an unmarked caption.
#[test]
fn an_arrow_between_before_and_after_marks_no_control() {
    accepted(
        action("Click [[Material]], then read the value before -> after."),
        Web,
    );
}

#[test]
fn only_a_documented_shortcut_can_accompany_its_own_name() {
    for line in [
        "Choose [[View]] > [[Stone Properties... (Ctrl+Alt+1)]].",
        "Choose [[View]] > [[Stone Properties...]].",
        "Click [[Stone Properties...]] (Ctrl+Alt+1).",
        "Click [[View]] (the menu above the picture).",
    ] {
        accepted(action(line), Desktop);
    }
    for bad in [
        "Stone Properties…",
        "Stone Properties... (Ctrl+Alt+2)",
        "Stone Properties... (Alt+Ctrl+1)",
        "Stone Properties... (Ctrl+Alt+1) extra",
        "Stone Properties... (optional)",
        "View (F5)",
        "View (Ctrl+Alt+1)",
    ] {
        rejected(&format!("Click [[{bad}]]."), bad, Desktop);
    }
    for suffix in ["(ctrl+Alt+1)", "(Ctrl+Alt+3)", "(F5)", "(Ctrl+Alt+1) (F5)"] {
        rejected(
            &format!("Click [[Stone Properties...]] {suffix}."),
            suffix,
            Desktop,
        );
    }
    rejected("Click [[View]] (F5).", "View", Desktop);
    rejected(
        "Click [[Stone Properties... (Ctrl+Alt+1)]] (Ctrl+Alt+1).",
        "Ctrl+Alt+1",
        Desktop,
    );
    accepted(action("Click [[Library...]] (Alt+L)."), Web);
    rejected("Click [[Library...]] (Alt+N).", "Alt+N", Web);
}

#[test]
fn each_compare_command_uses_the_same_caption_with_its_own_context() {
    accepted(
        action("Open [[Baseline]] > [[Compare...]], then [[Optimize]] > [[Compare...]] for its result."),
        Desktop,
    );
    rejected("Click [[Compare...]] here.", "Compare...", Desktop);
    rejected(
        "From [[Baseline]] or [[Optimize]] click [[Compare...]] here.",
        "Compare...",
        Desktop,
    );
    for panel in ["Baseline", "Optimize"] {
        rejected(&format!("Open [[{panel}]] > [[Compare…]]."), "Compare…", Desktop);
    }
    for target in ["compare_button", "optimize_tab"] {
        accepted(action("Click [[Compare...]] here.").highlight(target), Desktop);
    }

    for source in [
        include_str!("../../../../apps/pleochroma-cut/ui/components/editor_command_bar/analysis_groups.slint"),
        include_str!("../../../../apps/pleochroma-cut/ui/components/editor_inspector/optimize_tab/results.slint"),
        include_str!("../../../../apps/pleochroma-web/ui/editor/tier_table_commands.slint"),
        include_str!("../../../../apps/pleochroma-web/ui/editor/optimize_tab.slint"),
    ] {
        assert!(source.contains("text: \"Compare...\";"));
    }
}

#[test]
fn an_earlier_mark_or_a_literal_does_not_cover_a_later_action() {
    let literal = GuideText::literal("Étoile [[Click Bogus]] and click Complete Orbit [[");
    let line = GuideText::from("Click [[View]], then click ")
        .then(literal)
        .then(".");
    accepted(action(line.clone()), Desktop);
    accepted(
        GuideStep::new("Look", "Read [[Tiers]].").actions([
            "Click a row to select it.",
            "Click the Table row.",
            "Press Enter.",
        ]),
        Desktop,
    );
    for bad in [
        "Click Add This Tier.",
        "Click [[View]], then click Prfeorm.",
        "Click [[File]] > Nwe Design...",
        "Click [[View]] and Tiers.",
        "Click [[File]]>Nwe Design...",
        "Click [[View]] and Prfeorm.",
        "Open the Tiers tab, then click [[View]].",
        "Choose [[File]] > New Design...",
        "Click a row and press Solve.",
        "Click [[View]], then click solve.",
    ] {
        let issues = review(action(bad), Desktop).actions;
        assert_eq!(issues.len(), 1, "{bad}");
        for wanted in ["sample", "Read", "Action(0)", "unmarked"] {
            assert!(issues[0].contains(wanted), "{issues:?}");
        }
    }
    let bad = action(line.then(" Now click Solve."));
    assert_eq!(review(bad, Desktop).actions.len(), 1);
}

#[test]
fn advanced_permission_and_explanation_are_independently_required() {
    for (name, panel) in [
        ("Complete Orbit", "tier_table"),
        ("Specific Gravity Override", "preform_tab"),
        ("Specific Gravity Used", "preform_tab"),
        ("Eff. RI", "preform_tab"),
        ("Exact Scale Value", "inspector_tier"),
        ("Scale", "inspector_tier"),
        ("Adopt All", "tier_table"),
        ("Generate", "tier_table"),
        ("Surface Glare", "lighting_tab"),
        ("Head Shadow", "lighting_tab"),
        ("Spin", "lighting_tab"),
        ("Budget", "optimize_tab"),
        ("Candidates", "optimize_tab"),
        ("MIN", "optimize_tab"),
        ("MAX", "optimize_tab"),
        ("Reset Ranges", "optimize_tab"),
        ("RI Override", "stone_tab"),
    ] {
        let step = action(format!("Click [[{name}]]."))
            .highlight(panel)
            .allow(&[Group::Advanced])
            .why("[[Advanced]] shows this control because Simple hides it.");
        accepted(step.clone(), Desktop);
        let locked = review(step.clone().allow(&[Group::TierForm]), Desktop);
        assert_eq!(locked.advanced.len(), 1);
        assert!(locked.advanced[0].contains("Group::Advanced"));
        assert!(locked.advanced[0].contains(name));
        for why in [
            GuideText::from(""),
            GuideText::from("Advanced."),
            GuideText::from("Advanced users."),
            GuideText::from("The name is ").then(GuideText::literal("Advanced shows this.")),
        ] {
            let unexplained = review(step.clone().why(why), Desktop);
            assert_eq!(unexplained.advanced.len(), 1);
            assert!(unexplained.advanced[0].contains("why"));
            assert!(unexplained.advanced[0].contains(name));
        }
    }
    let waiting = action("Click [[Tiers]].").goal(Goal::ViewMode(1), "[[Complete Orbit]]");
    let unexplained = review(waiting, Desktop);
    assert!(unexplained.advanced[0].contains("Waiting"));
    accepted(action("Choose [[Exact Scale Value]].").allow(&[]), Web);
    // The preview batch button shares the caption of the Steps / Mirror command.
    accepted(action("Click [[Generate]].").allow(&[]), Desktop);
}

#[test]
fn only_a_final_reading_list_can_mention_scale_as_an_optional_alternative() {
    let list = "Choices in Meets: [[Vertex]], [[Facets]], or [[Scale]] in the Advanced interface.";
    accepted(action(list), Desktop);
    for line in [
        "Click [[Scale]] in the Advanced interface.",
        "In Meets: [[Vertex]], [[Facets]], or click [[Scale]] in the Advanced interface.",
        "In Meets: [[Vertex]], [[Facets]], or [[Scale]] in the Advanced interface. Use it.",
    ] {
        assert_eq!(review(action(line), Desktop).advanced.len(), 1, "{line}");
    }
    let restricted = action(list).allow(&[Group::TierForm]);
    assert_eq!(review(restricted, Desktop).advanced.len(), 2);
    let earlier = action(list).actions([list, "Click [[Scale]]."]);
    assert_eq!(review(earlier, Desktop).advanced.len(), 2);
    let literal = GuideText::from("In Meets: [[Vertex]], [[Facets]], or [[Scale]] ")
        .then(GuideText::literal("in the Advanced interface."));
    assert_eq!(review(action(literal), Desktop).advanced.len(), 1);
}

#[test]
fn the_generated_scale_choice_needs_both_access_and_an_explanation() {
    let entry = TierEntry::add("90", 2, "1", "G", "0:12:96");
    let line =
        GuideText::from("[[Meets]]: [[Scale]] — [[Scale Value]]: ").then(GuideText::literal("1"));
    let step = action(line)
        .perform(Perform::Tier(entry))
        .highlight("inspector_tier")
        .allow(&[Group::TierForm]);
    let missing = review(step.clone(), Desktop);
    assert_eq!(missing.advanced_count, 1);
    assert_eq!(missing.advanced.len(), 2);
    accepted(
        step.allow(&[Group::TierForm, Group::Advanced])
            .why("The Advanced interface shows Scale."),
        Desktop,
    );
}

#[test]
fn the_preset_can_supply_a_depth_but_cannot_unlock_a_control() {
    let preset = "Click [[Girdle Facet Preset]].";
    let step = action(preset)
        .allow(&[Group::TierForm])
        .why("The preset sets [[Meets]] to [[Exact Scale Value]] 1.");
    accepted(step.clone(), Desktop);
    for other in [
        "Choose [[Exact Scale Value]].",
        "Choose [[Scale]].",
        "Click [[Complete Orbit]].",
    ] {
        let manual = step.clone().actions([preset, other]);
        assert_eq!(review(manual, Desktop).advanced.len(), 2);
    }
    let manual = step
        .clone()
        .why("After the preset, choose [[Exact Scale Value]].");
    assert_eq!(review(manual, Desktop).advanced.len(), 2);
    let repeated = step
        .clone()
        .why("The preset sets [[Meets]] to [[Scale]]. Now click [[Scale]].");
    assert_eq!(review(repeated, Desktop).advanced.len(), 2);
    let mention = step.actions(["Read about [[Girdle Facet Preset]]."]);
    assert_eq!(review(mention, Desktop).advanced.len(), 2);
}

#[test]
fn editing_the_teaching_tables_existing_depth_only_covers_that_entry() {
    let step = GuideStep::new("Calculate a scale value", "Read [[Exact Scale Value]].")
        .allow(&[Group::TierForm])
        .perform(Perform::Tier(TierEntry::of("Table").meets(2, "0.5-0.15")));
    let mut guide = Guide::new(
        "tiers-arithmetic",
        "Arithmetic",
        "Edit.",
        GuideCategory::Tiers,
    )
    .starting(StartingState::Template(5))
    .step(step.clone());
    let check = |guide: &Guide| {
        inspect(
            std::slice::from_ref(guide),
            Desktop,
            &approved(Desktop),
            &[],
        )
    };
    assert_eq!(check(&guide).advanced, [] as [String; 0]);
    guide.steps[0] = step.clone().actions(["Click [[Complete Orbit]]."]);
    assert_eq!(check(&guide).advanced.len(), 2);
    guide.steps[0] = step;
    guide.starting_state = StartingState::NewEmpty;
    assert_eq!(check(&guide).advanced.len(), 2);
}
