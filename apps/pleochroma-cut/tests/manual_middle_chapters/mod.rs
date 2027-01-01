//! The facts of chapters 11 to 14, compared with the screen, the messages and the constants of
//! the program.

mod one_name;
mod other_lanes;
mod screen_facts;

use std::collections::BTreeSet;

use pleochroma::geometry::meet_solver::{Block, MeetConstraint};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, MissingAnchor, PreformSpec, ScheduleMeta, TierTarget,
    design::{Expr, TierRelation},
};
use pleochroma_cut_test_support::{
    app_source::{self, production_sources, sources},
    markdown::Page,
};
use pleochroma_formats::native::design::DesignFileError;
use pleochroma_rules::{Fact, Rel, SlintTree, check_facts, flat, values_after};
use pleochroma_solid::cut_position::{CutPosition, cut_label};

use super::{assert_absent, block_texts};

const SAVING: &str = "11-saving-and-file-formats";
const TROUBLE: &str = "12-troubleshooting-and-limitations";
const PICTURE: &str = "13-solid-inspection-view";
const COMPARE: &str = "14-retarget-snapshot-compare-tilt-curves";

/// Every chapter that names the editor's `.asc` export uses the menu's name, and chapter 11
/// tells the two exports apart.
#[test]
fn the_manual_calls_the_two_asc_exports_as_the_screen_does() {
    for stem in [
        SAVING,
        TROUBLE,
        "03-loading-and-tier-list",
        "16-concave-tiers",
        "19-command-palette-and-keyboard",
        "22-tutorials",
    ] {
        let text = Page::topic(stem);
        assert!(!text.contains("**Export Edited .asc**"), "{stem}");
        assert!(text.contains("Export Edited .asc..."), "{stem}");
    }
    let saving = Page::topic(SAVING);
    for said in [
        "**Export Edited .asc...** in the File menus writes the open design with your edits; \
         the disk button in the header of a library design (announced as Export .asc) writes \
         the file as it was imported.",
        "choose **File > Export Edited .asc...**",
    ] {
        assert!(saving.contains(said), "{said}");
    }
    assert!(!saving.contains("distinct labels"));
    let loading = Page::topic("03-loading-and-tier-list");
    assert!(!loading.contains("use Export .asc"));
    assert!(!loading.contains("Save, Export .asc..."));
}

/// The row about a running solve names what the button draws, and states no tier limit.
#[test]
fn the_row_about_a_running_solve_uses_the_words_of_the_button() {
    let button =
        app_source::source("ui/components/editor_command_bar/edit_groups.slint").literals();
    for drawn in ["Solving...", "Cancel", "Cancel Solve"] {
        assert!(button.iter().any(|literal| literal.text == drawn), "{drawn}");
    }
    let page = app_source::read("docs/manual/12-troubleshooting-and-limitations.md");
    let rows: Vec<&str> = page
        .lines()
        .filter(|line| line.starts_with("| The Solve button reads"))
        .collect();
    let [row] = rows.as_slice() else {
        panic!("one row is about the running Solve button: {rows:?}")
    };
    for said in [
        "\"Solving...\"",
        "**Cancel** inside the button",
        "**Cancel Solve** in the menu",
    ] {
        assert!(row.contains(said), "{said}: {row}");
    }
    assert!(!row.contains("16 tiers"), "{row}");
    assert_absent(&[TROUBLE], &["Abandon", "relabeled"]);
}

/// The two chapters show the refusal and the success message of the export word for word.
#[test]
fn the_export_messages_are_quoted_as_the_program_writes_them() {
    let texts = app_source::source("src/gui/editor/native_io/export.rs").literals();
    let starting = |start: &str| {
        texts
            .iter()
            .map(|literal| literal.text.as_str())
            .find(|text| text.starts_with(start))
            .unwrap_or_else(|| panic!("a message starts with {start:?}"))
    };
    let refused = starting("Cannot export (").replace("{error}", "\u{2039}reason\u{203a}");
    assert_eq!(refused, "Cannot export (\u{2039}reason\u{203a}).");
    let (lead, _) = starting("Exported the edited design to ")
        .split_once('{')
        .expect("the message holds the path");
    let saving = Page::topic(SAVING);
    for quote in [
        format!("\"{refused}\""),
        format!("\"{lead}\u{2039}path\u{203a}.\""),
    ] {
        assert!(saving.contains(&quote), "{quote}");
    }
    let trouble = Page::topic(TROUBLE);
    let row = format!("\"{refused}\" after **Export Edited .asc...**");
    assert!(trouble.contains(&row), "{row}");
    for text in [&saving, &trouble] {
        assert!(!text.contains("Cannot export:"));
    }
    // The lessons quote the same message, with words in the place of the path.
    let lessons = pleochroma_editor::guide::static_guides();
    for id in ["library-import", "output-export-asc"] {
        let guide = lessons
            .iter()
            .find(|guide| guide.id == id)
            .unwrap_or_else(|| panic!("no lesson {id}"));
        let said: Vec<&str> = guide
            .steps
            .iter()
            .map(|step| step.check.as_str())
            .filter(|check| check.starts_with("A toast says Exported"))
            .collect();
        assert_eq!(
            said,
            [format!("A toast says {lead}the path you chose.")],
            "{id}"
        );
    }
}

/// The refusal of a file of a newer program is real, and the chapter invents no quote for it.
#[test]
fn chapter_eleven_tells_what_happens_to_a_file_of_a_newer_program() {
    let refusal = DesignFileError::UnsupportedVersion {
        found: 99,
        supported: 6,
    }
    .to_string();
    assert!(refusal.contains("made by a newer Pleochroma"), "{refusal}");
    let chapter = Page::topic("11-saving-and-file-formats#opening-a-design");
    let said = "A file saved by a newer Pleochroma is refused with a message; export an `.asc` \
                there to hand the design on.";
    assert!(chapter.contains(said), "{chapter}");
    assert!(!chapter.contains("saved by a newer version of"));
    assert!(!chapter.contains("Update Pleochroma to open it"));
}

/// The three widths at which the toolbar of the picture changes its form.
#[test]
fn the_toolbar_widths_of_chapter_thirteen_are_those_of_the_toolbar() {
    let tree = SlintTree::new(&app_source::source(
        "ui/components/solid_viewport/toolbar.slint",
    ));
    let width = |name: &str| -> String {
        let bindings = (0..tree.blocks().len()).flat_map(|id| tree.bindings(id));
        let limit = bindings
            .filter(|binding| binding.name == name)
            .find_map(|binding| values_after(&binding.value, "root.width < ").pop());
        limit
            .expect("the toolbar states the limit")
            .trim_end_matches("px")
            .to_owned()
    };
    let chapter = Page::topic(PICTURE);
    check_facts(&[
        Fact {
            row: "the View menu and the three rows",
            file: "13-solid-inspection-view.md",
            stated: values_after(&chapter, "On a picture narrower than about "),
            rel: Rel::Equal,
            code: vec![width("narrow"), width("stacked")],
        },
        Fact {
            row: "the Show menu",
            file: "13-solid-inspection-view.md",
            stated: values_after(&chapter, "Below about "),
            rel: Rel::Equal,
            code: vec![width("compact")],
        },
    ]);
}

/// Every string of the shipped app: its Slint files and its Rust sources.
fn app_texts() -> BTreeSet<String> {
    sources("ui", "slint")
        .iter()
        .chain(&production_sources())
        .flat_map(pleochroma_rules::SourceText::literals)
        .map(|literal| literal.text.replace('\u{2026}', "..."))
        .collect()
}

/// The chapter tells what the picture does after an edit, in the program's own words.
#[test]
fn chapter_thirteen_describes_the_picture_after_an_edit_as_the_program_draws_it() {
    let chapter = Page::topic(PICTURE).to_lowercase();
    for gone in [
        "showing the last solved solid",
        "pending",
        "catching up",
        "budget",
        "one edit behind",
        "explicit solve",
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }
    let after = Page::topic("13-solid-inspection-view#after-an-edit-what-the-picture-shows");
    let failed = Page::topic("13-solid-inspection-view#when-the-design-does-not-solve");
    let texts = app_texts();
    let not_solved = "Not solved -- click Solve to compute masts and validate this design.";
    let outdated = "This picture is from before your last edit.";
    for said in [not_solved, outdated, "Undo Last Change"] {
        assert!(texts.contains(said), "{said}");
    }
    for said in [
        format!("\"{not_solved}\""),
        format!("\"{outdated}\""),
        "**Auto-Solve** set to **Off**".to_owned(),
        "**Recompute**".to_owned(),
    ] {
        assert!(after.contains(&said), "{said}: {after}");
    }
    let status = app_source::source("../../crates/pleochroma-solid/src/live_update.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("Preview cannot be solved: "))
        .expect("the planner words the failed preview");
    let (lead, _) = status.split_once('{').expect("the message holds the reason");
    for said in [
        "**Undo Last Change**".to_owned(),
        "dimmed".to_owned(),
        format!("\"{lead}\u{2039}reason\u{203a}.\""),
    ] {
        assert!(failed.contains(&said), "{said}: {failed}");
    }
}

/// The section on the slider shows the labels the control writes and the place where it is.
#[test]
fn the_cut_to_slider_is_described_with_its_own_labels() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let count = design.preview_step_count();
    let label = |steps| cut_label(&design, CutPosition::from_steps(steps, count));
    let section = Page::topic("13-solid-inspection-view#the-cut-to-slider");
    assert_eq!(label(1), "After G1 (Girdle) (1 of 8)");
    for text in [label(0), label(1), label(count), "CUT TO".to_owned()] {
        let said = format!("\"{text}\"");
        assert!(section.contains(&said), "{said}: {section}");
    }
    for said in [
        "along the bottom edge of the picture",
        "the first of eight steps",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("in the toolbar"), "{section}");
    let control =
        app_source::source("ui/components/solid_viewport/cut_scrubber.slint").literals();
    assert!(control.iter().any(|literal| literal.text == "CUT TO"));
}

/// The chapters that mention the control call it the Cut To slider and nothing else.
#[test]
fn the_slider_has_one_name_in_the_chapters() {
    assert_absent(
        &[SAVING, TROUBLE, PICTURE, COMPARE],
        &["Cut slider", "Cut position", concat!("Cut ", "Step")],
    );
    let picture = Page::topic(PICTURE);
    assert!(picture.matches("Cut To slider").count() >= 5, "{picture}");
}

/// A click on a facet is said to select in the tier table, where the row lights up.
#[test]
fn a_click_on_a_facet_is_said_to_select_in_the_tier_table() {
    let clicking = Page::topic("13-solid-inspection-view#hovering-and-clicking-a-facet");
    let diagram = Page::topic("13-solid-inspection-view#diagram-view");
    assert!(
        clicking.contains("in the tier table (the **Tiers** tab of the side panel)"),
        "{clicking}"
    );
    assert!(
        diagram.contains("its tier is selected in the tier table"),
        "{diagram}"
    );
    for section in [&clicking, &diagram] {
        assert!(!section.contains("Cutting Instructions list"), "{section}");
    }
    let raw = app_source::read("docs/manual/13-solid-inspection-view.md");
    let caption = raw
        .lines()
        .find(|line| line.contains("diagram_view.png"))
        .expect("the picture of the Diagram view");
    assert!(
        caption.contains("beside the tier table and the inspector"),
        "{caption}"
    );
    let chapter = Page::topic(PICTURE);
    for gone in ["tier list", "Tiers tab's list"] {
        assert!(!chapter.contains(gone), "{gone}");
    }
    let tabs = app_source::source("ui/components/design_panel.slint").literals();
    assert!(tabs.iter().any(|literal| literal.text == "Tiers"));
}

/// The empty picture names its next step, so no chapter calls it a limitation.
#[test]
fn the_manual_does_not_call_the_empty_picture_a_limitation() {
    let limits = Page::topic("12-troubleshooting-and-limitations#known-limitations");
    for gone in ["Select a design to preview", "Solve to preview", "generic placeholder"] {
        assert!(!limits.contains(gone), "{gone}");
    }
    let contents = Page::topic("README");
    assert!(contents.contains("what the picture shows when a design does not solve"));
    assert!(!contents.contains("pending-edit"));
    assert!(!contents.contains("\"Not solved\" banner"));
}

/// The placeholder is written in the form the help window shows, and the two names are those
/// of the line above the tier table.
#[test]
fn the_view_only_paragraph_names_the_two_buttons_of_the_screen() {
    let views = Page::topic("13-solid-inspection-view#one-picture-several-views");
    assert!(
        views.contains("**Back to \u{2039}name\u{203a}** and **Edit This Design**"),
        "{views}"
    );
    assert!(!views.contains("<name>"));
    let line = app_source::source("ui/components/library_tiers_view.slint").literals();
    for text in ["Back to ", "Edit This Design"] {
        assert!(line.iter().any(|literal| literal.text == text), "{text}");
    }
    for stem in [SAVING, TROUBLE, PICTURE, COMPARE] {
        let chapter = Page::topic(stem);
        assert!(!chapter.contains("&lt;"), "{stem}");
        assert!(!chapter.contains("&gt;"), "{stem}");
    }
}

/// The limits of a `.gcs` file stand where the export is described, and the behavior behind
/// them is true.
#[test]
fn the_manual_says_what_a_gcs_file_cannot_hold() {
    let saving = Page::topic(SAVING);
    for said in [
        "a concave tier is written as footnotes only (Chapter 16), and an angle that follows \
         another tier is written as a plain angle.",
        "Gem Cut Studio publishes for its version 1.1",
    ] {
        assert!(saving.contains(said), "{said}");
    }
    let concave = Page::topic("16-concave-tiers");
    assert!(concave.contains("The same footnotes, in the file's footer fields; no tier record. |"));
    let export = Page::open("docs/export.md");
    assert!(export.flat().contains("**Export Gem Cut Studio File**"));

    let mut design = Design::concave_fixture();
    design.concave_tiers.truncate(1);
    let driver = design.tier_id_at(3).expect("the first crown tier");
    let relation = TierRelation::new(Expr::Add(
        Box::new(Expr::Ref(driver)),
        Box::new(Expr::Number(8.0)),
    ));
    design
        .apply_edit(Edit::SetTierRelation {
            index: 4,
            relation: Some(relation),
        })
        .expect("the second crown tier can follow the first");
    let solved = design.solve().expect("the fixture solves");
    let schedule = design.to_asc_schedule_for_export_with(&solved, &[]);
    let text = pleochroma_formats::gcs::to_gcs_string_with_frosting(&schedule, &[])
        .expect("the .gcs writer accepts the design");
    let file = pleochroma_formats::gcs::parse_gcs(&text).expect("the file reads back");
    assert_eq!(file.tiers.len(), design.tiers.len());
    let info = file.info.expect("the file has an info element");
    let footers = [info.footer1, info.footer2, info.footer3, info.footer4];
    assert!(
        footers.iter().flatten().any(|line| line.contains("Groove")),
        "{footers:?}"
    );
    let followed = file.tiers[4].angle_deg.abs();
    assert!(
        (followed - design.tiers[4].angle_deg.abs()).abs() < 1e-6,
        "{followed}"
    );
}

/// The drawn text of the library header's `.gcs` entry, and whether only Advanced draws it.
fn library_gcs_item() -> (String, bool) {
    let file = app_source::source("ui/components/detail_header_actions.slint");
    let code = flat(&file.code_and_strings());
    let (before, _) = code
        .split_once("root.export_gcs();")
        .expect("the actions run the .gcs export");
    let choice = before
        .rsplit_once("choice == ")
        .and_then(|(_, rest)| rest.split_once(' '))
        .expect("the .gcs export stands under a choice")
        .0;
    let pick = format!("root.picked = {choice};");
    let tree = SlintTree::new(&file);
    let blocks = tree.blocks();
    let handler = (0..blocks.len())
        .find(|&id| {
            blocks[id].handler && blocks[id].name == "activated" && tree.text(id).contains(&pick)
        })
        .expect("an entry that exports a .gcs");
    let item = blocks[handler].parent.expect("a handler stands in an element");
    let text = tree
        .bindings(item)
        .into_iter()
        .find(|binding| binding.name == "text")
        .expect("the entry has a text");
    let drawn = crate::literals_of(&text.value)
        .into_iter()
        .next()
        .expect("the text is a string");
    let gated = std::iter::once(item).chain(tree.ancestors(item)).any(|id| {
        tree.condition(id).is_some_and(|condition| {
            condition
                .replace('_', "-")
                .contains("GuideModel.shows-advanced()")
        })
    });
    (drawn, gated)
}

/// Chapter 11 sends the reader to the entry the header has, and says it is Advanced.
#[test]
fn the_gcs_export_of_a_library_design_is_described_where_it_is() {
    let (item, gated) = library_gcs_item();
    assert_eq!(item, "Export Gem Cut Studio File");
    assert!(gated, "the entry is drawn in the Advanced interface only");
    let chapter = Page::topic("11-saving-and-file-formats");
    let route = format!(
        "the **...** button in its header opens a menu; in the Advanced interface it holds \
         **{item}**."
    );
    assert!(chapter.contains(&route), "{route}");
    assert!(chapter.contains("builds one from the attached `.asc` or `.gem` file"));
    assert!(!chapter.contains("**gcs** button"));
}

/// The list of what Simple hides names the same entry of the same menu.
#[test]
fn the_list_of_what_simple_hides_names_the_gcs_export_as_a_menu_item() {
    let (item, _) = library_gcs_item();
    let chapter = Page::topic("17-preferences-and-accessibility");
    let listed = format!("and **More Actions > {item}** in a library design's header.");
    assert!(chapter.contains(&listed), "{listed}");
    assert!(!chapter.contains("Export .gcs button"));
}

/// Chapters 5, 7 and 12 quote the message about a girdle without an anchor as the solver
/// writes it.
#[test]
fn the_chapters_quote_the_message_about_the_girdle() {
    let quote = format!("`{}`", MissingAnchor::block_sentence(Block::Girdle));
    let stems = ["05-solving", "07-new-design-worked-example", TROUBLE];
    for stem in stems {
        let text = Page::topic(stem);
        assert!(text.contains(&quote), "{stem}: {quote}");
    }
    assert_absent(&stems, &["add a tier with an exact scale value"]);
}

/// Both rows of chapter 12 about a missing anchor name the entry of the row's menu.
#[test]
fn add_anchor_is_described_as_an_item_of_the_row_menu() {
    let items = block_texts(
        "ui/components/editor_tier_table/tier_row_actions.slint",
        &["TierMenuItem", "KitMenuItem"],
        "text",
    );
    assert!(items.iter().any(|item| item == "Add Anchor"), "{items:?}");
    let table = Page::topic("12-troubleshooting-and-limitations#solving-problems");
    assert_eq!(
        table.matches("**Add Anchor** in the **...** menu").count(),
        2,
        "{table}"
    );
    for gone in [
        "**Add Anchor** button",
        "Exact Scale Value** tier to the girdle",
    ] {
        assert!(!table.contains(gone), "{gone}: {table}");
    }
    assert!(table.contains("with **Scale** selected"), "{table}");
}

/// The cause and the first remedy of the girdle row of chapter 12 are what the solver does.
#[test]
fn a_girdle_thickness_anchors_the_girdle_as_chapter_twelve_says() {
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
    // As the tier form writes a tier with a target.
    design.tiers[4].constraint = MeetConstraint::ScaleReference(0.0);
    let girdle = design.tier_id_at(4).expect("the tier exists");
    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessMm(0.3));
    assert!(design.solve().is_ok(), "a girdle thickness anchors the girdle");

    let table = Page::topic("12-troubleshooting-and-limitations#solving-problems");
    for said in [
        "No girdle tier has an exact scale value or a girdle thickness.",
        "Set **Meets** of a girdle tier to **Girdle** and type the thickness.",
    ] {
        assert!(table.contains(said), "{said}: {table}");
    }
}

/// Fails when one of the controls chapters 11, 13 and 14 name has another gate than they say.
fn assert_the_gates_of_the_named_controls() {
    for (path, drawn, advanced) in [
        ("ui/app.slint", "Edit as Text...", true),
        ("ui/app.slint", "Export as Gem Cut Studio (.gcs)...", true),
        (
            "ui/components/editor_command_bar/file_menu.slint",
            "Export as Gem Cut Studio (.gcs)...",
            true,
        ),
        (
            "ui/components/gem_viewport/view_menus.slint",
            "Tilt Video...",
            false,
        ),
        (
            "ui/components/gem_viewport/toolbar_actions.slint",
            "Tilt Chart",
            true,
        ),
        (
            "ui/components/editor_command_bar/analysis_groups.slint",
            "Tilt Chart",
            true,
        ),
        ("ui/components/attachments_view.slint", "Tilt Video...", false),
    ] {
        assert_eq!(advanced_gates(path, drawn), [advanced], "{path}: {drawn}");
    }
}

/// The passages about three Advanced controls say so and name a route for the Simple interface.
#[test]
fn the_manual_marks_each_advanced_route_and_names_one_for_simple() {
    assert_the_gates_of_the_named_controls();
    let read = |id: &str| Page::topic(id).replace('\u{2026}', "...");
    let saving = read("11-saving-and-file-formats");
    let view = read("13-solid-inspection-view");
    let tilt = read("14-retarget-snapshot-compare-tilt-curves");
    for (chapter, said) in [
        (
            &saving,
            "In the Advanced interface choose **Edit > Edit as Text...** to see the open \
             design's cutting instructions",
        ),
        (
            &saving,
            "The Simple interface leaves the menu item out; the command palette (Ctrl+K) opens \
             the dialog in both interfaces.",
        ),
        (
            &saving,
            "In the Advanced interface it stands in the command bar's **File** menu and in the \
             File menu at the top of the window; the command palette (Ctrl+K) offers it in both \
             interfaces.",
        ),
        (
            &saving,
            "**Export as Gem Cut Studio (.gcs)...** (Advanced interface, or the command palette)",
        ),
        (&view, "**Tilt Video...**, **Cutting Sheet (PDF)...**"),
        (
            &view,
            "In both interfaces **Tilt Video...** in the **Export** menu and in the **Files & \
             Downloads** place opens the same dialog, and so does **Tilt Chart** in the command \
             palette (Ctrl+K).",
        ),
        (
            &tilt,
            "**Tilt Video...** in the picture's **Export** menu or in the **Files & Downloads** \
             place opens the dialog, and so does **Tilt Chart** in the command palette (Ctrl+K).",
        ),
        (
            &tilt,
            "In the Advanced interface **Tilt Chart** on the picture's toolbar and on the \
             command bar opens it too.",
        ),
    ] {
        assert!(chapter.contains(said), "{said}");
    }
    for (chapter, gone) in [
        (&saving, "In the editor it sits in the command bar's"),
        (&saving, "(in the command palette:"),
        (&view, "**Tilt Curve**"),
        (&tilt, "**Tilt Curve**"),
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }
}

/// Whether only the Advanced interface draws each element of `path` that shows `text`.
///
/// An element shows it as its text, title or label, with "..." for the one-character ellipsis.
/// The gate is an `if` or a `visible` of the element or of one around it.
pub fn advanced_gates(path: &str, text: &str) -> Vec<bool> {
    let tree = SlintTree::new(&app_source::source(path));
    let gate = |value: &str| {
        value
            .replace('_', "-")
            .contains("GuideModel.shows-advanced()")
    };
    let gates: Vec<bool> = (0..tree.blocks().len())
        .filter(|&id| {
            tree.bindings(id).iter().any(|binding| {
                matches!(binding.name.as_str(), "text" | "title" | "label")
                    && crate::literals_of(&binding.value)
                        .iter()
                        .any(|literal| literal == text)
            })
        })
        .map(|id| {
            std::iter::once(id)
                .chain(tree.ancestors(id))
                .any(|block| {
                    tree.condition(block).is_some_and(|test| gate(&test))
                        || tree
                            .bindings(block)
                            .iter()
                            .any(|binding| binding.name == "visible" && gate(&binding.value))
                })
        })
        .collect();
    assert!(!gates.is_empty(), "{path}: no element with the text {text:?}");
    gates
}
