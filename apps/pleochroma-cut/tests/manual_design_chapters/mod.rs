//! The facts of chapters 6 to 8, compared with the screen and the constants.

mod names_and_references;
mod optimize_tab;
mod other_lanes;
mod tier_form_names;

use pleochroma::{
    geometry::meet_solver::MeetConstraint,
    optics::materials::GemMaterial,
    render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM,
};
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::{
    ConstraintTier, Design, OptimizeOptions, PreformSpec, RemapRounding, ScheduleMeta,
};
use pleochroma_cut_test_support::{
    app_source::{parts, source},
    markdown::Page,
};
use pleochroma_editor::{
    help::markdown::BlockKind,
    material::{GEAR_PRESETS, gear_remap_preview},
    optimize_view::{optimize_availability, prepare_anchor_hinges},
};
use pleochroma_rules::SlintTree;

use super::{assert_absent, block_texts, literals_of, starts_a_block};

const MATERIALS: &str = "06-materials-and-refractive-index";
const RETARGETING: &str = "35-retargeting-a-design";
const WORKED_EXAMPLE: &str = "07-new-design-worked-example";
const IMPROVING: &str = "08-deep-solve-optimize-adopt";
const TROUBLE: &str = "12-troubleshooting-and-limitations";

/// The conditions over the elements of `path` that draw `text`, one list per element from the
/// element outwards, with `-` for `_`.
pub fn conditions_of(path: &str, text: &str) -> Vec<Vec<String>> {
    let tree = SlintTree::new(&source(path));
    (0..tree.blocks().len())
        .filter(|&id| {
            tree.bindings(id)
                .iter()
                .any(|binding| binding.name == "text" && literals_of(&binding.value) == [text])
        })
        .map(|id| {
            std::iter::once(id)
                .chain(tree.ancestors(id))
                .filter_map(|id| tree.condition(id))
                .map(|condition| condition.replace('_', "-"))
                .collect()
        })
        .collect()
}

/// Only the half sentences on the physics color editor went; the facts beside them stay.
#[test]
fn the_two_chapters_say_what_stays_about_the_tone_and_the_picked_color() {
    let tone = Page::topic(&format!(
        "{IMPROVING}#lightening-dark-rough-and-intensifying-pale-rough"
    ));
    let color = Page::topic(&format!("{MATERIALS}#ri-override-vs-material"));
    assert!(
        tone.contains("The tone is measured with the table up only."),
        "{tone}"
    );
    assert!(!tone.contains("recipes work the same way"), "{tone}");
    assert!(
        color.contains("in the Gem Material Editor (Save keeps the color in the material)"),
        "{color}"
    );
    assert!(!color.contains("Fantasy"), "{color}");
}

/// Chapter 6 says which way leads to the batch, chapter 35 which settings of Retarget are
/// Advanced, and leaves the button everybody has unmarked.
#[test]
fn the_retarget_settings_and_the_batch_item_are_marked() {
    const GATE: &str = "GuideModel.shows-advanced()";
    const BATCH: &str = "Compute RI Ranges...";
    for setting in ["Objective", "Range", "Effort"] {
        let lists = conditions_of(
            "ui/components/retarget_dialog/optimize_section.slint",
            setting,
        );
        assert!(!lists.is_empty(), "{setting}");
        for list in lists {
            assert!(
                list.iter().any(|condition| condition.contains(GATE)),
                "{setting}: {list:?}"
            );
        }
    }

    let tree = SlintTree::new(&source("ui/app.slint"));
    let items: Vec<String> = (0..tree.blocks().len())
        .filter(|&id| {
            tree.bindings(id)
                .iter()
                .any(|binding| binding.name == "title" && literals_of(&binding.value) == [BATCH])
        })
        .map(|id| {
            tree.condition(id)
                .unwrap_or_default()
                .replace('_', "-")
        })
        .collect();
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].contains(GATE), "{items:?}");

    let buttons = conditions_of(
        "ui/components/material_reference/designs_card.slint",
        BATCH,
    );
    assert_eq!(buttons.len(), 1, "{buttons:?}");
    assert!(
        buttons[0]
            .iter()
            .all(|condition| !condition.contains("shows-advanced")),
        "{buttons:?}"
    );

    let steps = Page::topic(&format!("{RETARGETING}#step-1-shift-then-step-2-optimize"));
    assert!(
        steps.contains("*The settings.* In the Advanced interface you can set three things."),
        "{steps}"
    );
    assert!(!steps.contains("Advanced mode"), "{steps}");
    let designs = Page::topic(&format!("{MATERIALS}#designs-that-work-here"));
    assert!(
        designs
            .contains("**Library > Compute RI Ranges...** (the menu item is in the Advanced interface)"),
        "{designs}"
    );
    assert!(!designs.contains("batch menu"), "{designs}");
}

/// The leftover sentence on the other apps is gone and the first one stays.
#[test]
fn chapter_six_names_the_other_two_apps_once() {
    const SAID: &str = "show the same facts on their material cards";
    assert_eq!(Page::topic(MATERIALS).matches(SAID).count(), 1);
    let tab = Page::topic(&format!("{MATERIALS}#gem-data-on-the-stone-tab"));
    assert!(!tab.contains(SAID), "{tab}");
}

/// A round brilliant whose eight tiers are all pinned to a scale value, as an imported design is.
fn pinned_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The labels of the segments of the control whose group label is `group`, in the order they are
/// written.
fn segment_labels(path: &str, group: &str) -> Vec<String> {
    let tree = SlintTree::new(&source(path));
    let texts = |id: usize, name: &str| {
        let binding = tree
            .bindings(id)
            .into_iter()
            .find(|binding| binding.name.replace('_', "-") == name);
        binding.map_or_default(|binding| literals_of(&binding.value))
    };
    (0..tree.blocks().len())
        .filter(|&id| texts(id, "group-label") == [group])
        .flat_map(|id| texts(id, "labels"))
        .collect()
}

/// The manual looks for the critical angle where the screen draws it: on the Stone tab only.
#[test]
fn only_the_stone_tab_shows_a_critical_angle_chip() {
    let draws = |path: &str, start: &str| {
        parts(path)
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .any(|literal| literal.text.starts_with(start))
    };
    let (stone, chip) = (
        "ui/components/parameters_panel/stone_tab.slint",
        "ui/components/material_chip.slint",
    );
    assert!(draws(stone, "RI "));
    assert!(draws(stone, "Critical "));
    assert!(draws(chip, "RI "));
    assert!(!draws(chip, "Critical"));

    let table = Page::topic(&format!(
        "{MATERIALS}#which-ri-each-part-of-the-app-actually-uses"
    ));
    assert!(
        table.contains(
            "The **RI** and **Critical** chips of the Stone tab, and the RI on the material chip of the Design sheet"
        ),
        "{table}"
    );
    assert!(!table.contains("Critical Angle chips"), "{table}");
    let by_hand = Page::topic(&format!("{RETARGETING}#doing-it-by-hand"));
    assert!(
        by_hand.contains("(the **RI** chip of the Stone tab)"),
        "{by_hand}"
    );
    assert!(
        !by_hand.contains("Design Settings panel's own readout"),
        "{by_hand}"
    );
    let step = Page::topic(&format!("{WORKED_EXAMPLE}#step-6-pick-a-real-material"));
    assert!(
        step.contains("Watch the **RI** and **Critical** chips"),
        "{step}"
    );
    assert!(!step.contains("**Critical Angle**"), "{step}");
}

/// The override field is opened by two controls of the Advanced interface, and the manual
/// names both.
#[test]
fn the_ri_override_is_described_with_its_two_openers() {
    const STONE_TAB: &str = "ui/components/parameters_panel/stone_tab/identity_card.slint";
    let menu = conditions_of(STONE_TAB, "RI Override");
    assert_ne!(menu.len(), 0);
    for list in &menu {
        assert!(
            list.iter()
                .any(|condition| condition.contains("root.advanced")),
            "{list:?}"
        );
    }

    let chips: Vec<Option<String>> = parts(STONE_TAB)
        .iter()
        .flat_map(|part| {
            let tree = SlintTree::new(part);
            (0..tree.blocks().len())
                .filter(|&id| {
                    tree.blocks()[id].kind == "StoneChipButton"
                        && tree.bindings(id).iter().any(|binding| {
                            binding.name == "text"
                                && literals_of(&binding.value)
                                    .first()
                                    .is_some_and(|start| start == "RI ")
                        })
                })
                .map(|id| tree.condition(id))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(chips, [Some("root.advanced".to_string())]);

    let section = Page::topic(&format!("{MATERIALS}#ri-override-vs-material"));
    for said in [
        "in the Advanced interface, click the **RI** chip, or choose **RI Override** in the card's **...** menu",
        "In the Advanced interface the RI chip is also the button that opens the override.",
        "The material keeps its own dispersion: its index curve is moved",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for gone in [
        "chips on the identity card -- read-only",
        "Setting an explicit RI Override",
    ] {
        assert!(!section.contains(gone), "{gone}");
    }
}

const DIALOG: &str = "ui/components/editor_gear_remap_dialog.slint";

/// The section on the gear change names the controls of the dialog as drawn, the gears on offer
/// and an example the program confirms.
#[test]
fn the_gear_section_describes_the_dialog() {
    let section = Page::topic("34-girdle-size-targets-and-relations#changing-the-gear");
    let roundings = block_texts(DIALOG, &["ComboBox", "FollowCombo"], "options");
    assert_eq!(roundings, ["Nearest", "Floor", "Ceil"]);
    for rounding in &roundings {
        assert!(section.contains(&format!("**{rounding}**")), "{rounding}");
    }
    let texts = block_texts(DIALOG, &["Text", "ActionButton"], "text");
    for name in ["Rounded", "Confirm Remap", "Cancel"] {
        assert!(texts.iter().any(|text| text == name), "{name}");
        assert!(section.contains(&format!("**{name}**")), "{name}");
    }
    assert!(section.contains("**Confirm Index Remap**"), "{section}");
    assert!(
        source(DIALOG)
            .literals()
            .iter()
            .any(|literal| literal.text == "Confirm Index Remap")
    );
    let gated = conditions_of(DIALOG, "Rounding");
    assert_ne!(gated.len(), 0);
    for list in &gated {
        assert!(
            list.iter()
                .any(|condition| condition.contains("GuideModel.shows-advanced()")),
            "{list:?}"
        );
    }
    assert!(
        section.contains("In the Advanced interface the window then also shows **Rounding**"),
        "{section}"
    );

    let mut gears = GEAR_PRESETS;
    gears.sort_unstable();
    let gears = gears.map(|gear| gear.to_string());
    let offered = format!("{} or {} teeth", gears[..5].join(", "), gears[5]);
    assert!(section.contains(&offered), "{offered}: {section}");
    assert!(section.contains("position 12 becomes 10"), "{section}");
    let rows = gear_remap_preview(&pinned_design(), 96, 80, RemapRounding::Nearest)
        .expect("a 96-tooth design");
    assert_eq!(rows[2].name, "Crown Main");
    assert!(rows[2].old_indices.starts_with("0, 12, "));
    assert!(rows[2].new_indices.starts_with("0, 10, "));
    assert!(!rows[2].non_integral);
    assert_eq!(rows[3].name, "Upper Girdle");
    assert!(rows[3].non_integral);

    let example = Page::topic(WORKED_EXAMPLE);
    assert_eq!(
        example.matches("Chapter 34, \"Changing the Gear\"").count(),
        2
    );
    for said in ["12/96 = 10/80", "5/6 of a tooth"] {
        assert!(example.contains(said), "{said}");
    }
    for gone in [
        "red-highlighted",
        "red rows",
        "gear remap does it (Chapter 6)",
    ] {
        assert!(!example.contains(gone), "{gone}");
    }
    assert!(
        Page::topic("appendix-a-glossary")
            .contains("renumbers every tier's positions (Chapter 34, \"Changing the Gear\")")
    );
}

/// The "?" of the gear dialog opens the text about the dialog.
#[test]
fn the_gear_dialog_opens_its_own_page() {
    let help_of = |path: &str| {
        let tree = SlintTree::new(&source(path));
        (0..tree.blocks().len())
            .filter(|&id| tree.blocks()[id].kind == "HelpButton")
            .map(|id| {
                let value = |name: &str| {
                    tree.bindings(id)
                        .into_iter()
                        .find(|binding| binding.name == name)
                        .map_or_default(|binding| binding.value)
                };
                (value("topic"), value("hint"))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        help_of(DIALOG),
        [(
            "HelpTopics.gear-remap".to_string(),
            "\"Open the manual page on changing the gear\"".to_string()
        )]
    );
    let panel = help_of("ui/components/editor_design_settings.slint");
    assert_eq!(panel.len(), 1);
    assert_eq!(panel[0].0, "HelpTopics.design-settings");
}

/// Chapters 8 and 12 give the reason of the disabled Optimize button in the program's words.
#[test]
fn the_manual_quotes_the_hint_of_a_fully_pinned_design() {
    let (available, hint) =
        optimize_availability(&pinned_design(), 800, &OptimizeOptions::default());
    assert!(!available);
    assert_eq!(
        hint,
        "Every available angle is pinned. Turn on \"Vary Anchored Tiers\", or adopt a meet."
    );
    for stem in [IMPROVING, TROUBLE] {
        let text = Page::topic(stem);
        assert!(text.contains(&hint), "{stem}");
        assert!(!text.contains("pinned as a scale reference"), "{stem}");
    }
    assert!(Page::topic(IMPROVING).contains(&format!("> {hint}")));
}

/// The four things chapter 8 says about the hint of the enabled button are in it.
#[test]
fn the_manual_describes_the_hint_of_the_enabled_button() {
    let mut design = pinned_design();
    design.tiers[2].constraint = MeetConstraint::MeetExisting;
    let (available, one_free) = optimize_availability(&design, 800, &OptimizeOptions::default());
    assert!(available, "{one_free}");
    for said in [
        "can vary 1 tier angle",
        "rated under the grading tray",
        "800-evaluation budget",
    ] {
        assert!(one_free.contains(said), "{said}: {one_free}");
    }

    let mut options = OptimizeOptions {
        vary_anchored: true,
        ..OptimizeOptions::default()
    };
    prepare_anchor_hinges(&pinned_design(), &mut options, None).expect("the brilliant solves");
    let (available, hinged) = optimize_availability(&pinned_design(), 800, &options);
    assert!(available, "{hinged}");
    assert!(
        hinged.contains("pinned tiers turn about their hinges near the girdle"),
        "{hinged}"
    );

    let chapter = Page::topic(IMPROVING);
    assert!(chapter.contains(
        "its hint says how many tier angles can vary, how many pinned tiers turn about a hinge, that every try is rated under the grading tray, and how many evaluations the run may use"
    ));
    for gone in ["per-evaluation cost", "UI thread", "optimize_hint"] {
        assert!(!chapter.contains(gone), "{gone}");
    }
}

/// The manual gives the width the color editor uses while the design has none.
#[test]
fn the_swatch_text_names_the_default_width() {
    let section = Page::topic(&format!("{MATERIALS}#ri-override-vs-material"));
    let width = format!("or {PHYSICS_DEFAULT_STONE_WIDTH_MM} mm while none is set");
    assert!(section.contains(&width), "{width}");
    assert!(section.contains("in stones of four sizes: 3 mm, 5 mm and 10 mm wide"));
    assert!(!section.contains("times 1.5"));
    assert!(!section.contains("5 mm while no girdle width"));
}

/// The manual names the choices of the RI range and the two boxes of the fourth as the Design
/// sheet draws them.
#[test]
fn the_ri_range_choices_are_named_as_drawn() {
    const SHEET: &str = "ui/components/editor_design_sheet.slint";
    let labels = segment_labels(SHEET, "RI Range Source");
    let texts = block_texts(SHEET, &["Text"], "text");
    let section = Page::topic(&format!("{MATERIALS}#the-ri-range-field"));
    assert_eq!(labels, ["Off", "From File", "Estimate", "Type"]);
    for label in &labels {
        assert!(section.contains(&format!("- **{label}**")), "{label}");
    }
    for field in ["Lowest RI", "Highest RI (optional)"] {
        assert!(texts.iter().any(|text| text == field), "{field}");
        assert!(section.contains(&format!("**{field}**")), "{field}");
    }
    assert!(section.contains("press **Edit...** on the Design Settings panel"));
    assert!(!section.contains("**Pleochroma estimate**"));
}

/// The table holds every built-in material in the program's order, and the text below it does
/// not count positions.
#[test]
fn the_material_table_lists_the_built_in_materials_in_their_order() {
    let chapter = &manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == MATERIALS)
        .expect("chapter 6")
        .parsed;
    let section = chapter
        .section_by_slug("the-built-in-material-list")
        .expect("the section");
    let rows: Vec<&str> = chapter
        .section_body(section)
        .iter()
        .filter(|block| block.kind == BlockKind::TableRow && !block.header)
        .map(|block| block.cells[0].as_str())
        .collect();
    let built_in: Vec<&str> = GemMaterial::built_in()
        .iter()
        .map(|gem| gem.name.as_str())
        .collect();
    assert_eq!(rows, built_in);

    let text = Page::topic(&format!("{MATERIALS}#the-built-in-material-list"));
    assert!(!text.contains("The last four"));
    assert!(!text.contains("last in the list"));
    assert!(text.contains("(Chapter 29, \"Curves for the Extraordinary Ray\")"));
    for start in [
        "Stones whose look comes from the inside.",
        "Titanite (Sphene).",
        "Nanosital.",
        "Chrysoberyl (Yellow).",
    ] {
        assert!(starts_a_block(MATERIALS, start), "{start}");
    }
}

/// The five controls of the Advanced interface are gated on screen, and the chapter says so.
#[test]
fn the_adopt_text_names_the_menu_and_the_advanced_interface() {
    struct Control {
        path: &'static str,
        text: &'static str,
        gate: &'static str,
    }
    const ROWS: &str = "ui/components/editor_tier_table/tier_row_actions.slint";
    const TOOLBAR: &str = "ui/components/editor_tier_table/tier_table_toolbar.slint";
    let controls = [
        Control {
            path: ROWS,
            text: "Adopt",
            gate: "adopt-shown",
        },
        Control {
            path: ROWS,
            text: "Pin",
            gate: "pin-shown",
        },
        Control {
            path: TOOLBAR,
            text: "Adopt All",
            gate: "root.advanced",
        },
        Control {
            path: TOOLBAR,
            text: "Adopt Sel.",
            gate: "root.advanced",
        },
        Control {
            path: "ui/components/editor_command_bar/edit_groups.slint",
            text: "Deep Solve",
            gate: "GuideModel.shows-advanced()",
        },
    ];

    let menu = source(ROWS).folded();
    assert!(menu.contains("adopt-shown: self.advanced &&"), "{menu}");
    assert!(menu.contains("pin-shown: self.advanced &&"), "{menu}");
    for control in controls {
        let lists = conditions_of(control.path, control.text);
        assert!(!lists.is_empty(), "{}", control.text);
        for list in lists {
            assert!(
                list.iter().any(|condition| condition.contains(control.gate)),
                "{}: {list:?}",
                control.text
            );
        }
    }

    assert_absent(
        &[WORKED_EXAMPLE, IMPROVING],
        &[
            "ACTIONS group",
            "Adopt button",
            "**Adopt** button",
            "**Add Anchor** button",
            "more buttons adopt",
        ],
    );

    let read = |anchor: &str| Page::topic(&format!("{IMPROVING}#{anchor}"));
    for anchor in [
        "what-you-will-do",
        "adopt",
        "one-fixed-depth-for-every-block",
        "why-a-mast-may-differ-from-the-files-after-adopting",
        "deep-solve",
    ] {
        assert!(read(anchor).contains("Advanced interface"), "{anchor}");
    }
    assert_eq!(
        read("putting-it-together")
            .matches("Advanced interface")
            .count(),
        2
    );
    let adopt = read("adopt");
    for said in [
        "**Adopt** is an item of a tier's **...** menu",
        "**Adopt All**, in the **...** menu above the tier table",
        "**Adopt Sel.**, in the bar that appears above the tier table while two or more tiers are selected",
    ] {
        assert!(adopt.contains(said), "{said}");
    }
    assert!(Page::topic(WORKED_EXAMPLE).contains(
        "**Add Anchor** in the **...** menu of one of that block's rows opens the Tier form with **Scale** already chosen."
    ));
}
