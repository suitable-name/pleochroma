//! The controls, messages and layout of chapters 11 to 14, compared with the program.

use std::path::Path;

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec};
use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};
use pleochroma_editor::solve_policy::too_many_planes_message;
use pleochroma_rules::{SlintTree, values_after};
use pleochroma_solid::mesh_cache::{degenerate_sentence, unbounded_sentence};

use super::{COMPARE, PICTURE, SAVING, TROUBLE, app_texts};
use crate::{assert_absent, block_texts, listed_rows, literals_of};

/// The check boxes of the tilt video and the Cancel button have their drawn names.
#[test]
fn the_tilt_video_and_average_controls_are_named_as_drawn() {
    let section = "ui/components/performance_graph/tilt_video_export_section.slint";
    let options = "ui/components/performance_graph/tilt_video_frame_options.slint";
    let mut boxes = block_texts(section, &["CheckBox"], "text");
    boxes.extend(block_texts(options, &["ToggleRow"], "text"));
    let strip = source("ui/components/compare_metrics_strip.slint").literals();
    let chapter = Page::topic(COMPARE);

    for name in [
        "Include Optical Diagnostics (4 Samples/Pixel)",
        "Keep PNG Frames After Muxing",
    ] {
        assert!(boxes.iter().any(|drawn| drawn == name), "{name}: {boxes:?}");
        assert!(chapter.contains(&format!("**{name}**")), "{name}");
    }
    assert!(
        strip
            .iter()
            .any(|literal| literal.text == "Cancel Tilt Average \u{b7} ")
    );
    assert!(chapter.contains("**Cancel Tilt Average \u{b7} \u{2039}N\u{203a} %**"));
    for gone in ["and Model Caption", "With Keep PNG Frames on"] {
        assert!(!chapter.contains(gone), "{gone}");
    }
}

/// Heading, text and contents page call the two Baseline commands as the palette does.
#[test]
fn the_baseline_section_has_the_names_of_the_menu_rows() {
    let section = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#the-baseline-set-as-baseline-and-compare-to-baseline",
    );
    let titles = source("src/gui/commands/table.rs").literals();
    assert_absent(&[SAVING, COMPARE, "README"], &["Set Baseline"]);
    for title in ["Set as Baseline", "Compare to Baseline"] {
        assert!(titles.iter().any(|literal| literal.text == title), "{title}");
    }
    for said in [
        "**Set as Baseline** in the command bar's **Baseline** menu, in the Tune view or on a trial",
        "**Close** ends the comparison.",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(Page::topic("README").contains("Set as Baseline and Compare to Baseline among them"));
}

/// The chapter names every layout pill and says when two of them are missing.
#[test]
fn the_comparison_layouts_of_chapter_fourteen_are_those_of_the_window() {
    let tree = SlintTree::new(&source("ui/components/compare_view.slint"));
    let blocks = tree.blocks();
    let pills: Vec<usize> = (0..blocks.len())
        .filter(|&id| {
            blocks[id].handler
                && blocks[id].name == "clicked"
                && tree
                    .text(id)
                    .replace('-', "_")
                    .contains("CompareModel.mode_changed")
        })
        .map(|id| blocks[id].parent.expect("a handler stands in an element"))
        .collect();
    let labels: Vec<String> = pills
        .iter()
        .flat_map(|&pill| tree.bindings(pill))
        .filter(|binding| binding.name == "label")
        .flat_map(|binding| literals_of(&binding.value))
        .collect();
    let gated = pills
        .iter()
        .filter(|&&pill| {
            tree.condition(pill).is_some_and(|text| {
                text.replace('_', "-")
                    .contains("CompareModel.after-waiting")
            })
        })
        .count();
    let section =
        Page::topic("14-retarget-snapshot-compare-tilt-curves#visual-beforeafter-comparison");

    assert_eq!(labels, ["Side by Side", "Overlay", "Split Slider"]);
    assert_eq!(gated, 2);
    for label in &labels {
        assert!(section.contains(&format!("**{label}**")), "{label}");
    }
    for said in [
        "Three layouts sit at the top left.",
        "red where material was removed, green where it was added",
        "only **Side by Side** is offered",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(!section.contains("Two layouts"), "{section}");
}

/// Nothing stands behind the pointer to the next chapters.
#[test]
fn the_four_chapters_end_with_next_steps() {
    for stem in [SAVING, TROUBLE, PICTURE, COMPARE] {
        let chapter = manual::chapters()
            .iter()
            .find(|chapter| chapter.stem == stem)
            .unwrap_or_else(|| panic!("no chapter {stem}"));
        let titles: Vec<&str> = chapter
            .parsed
            .sections
            .iter()
            .filter(|section| section.level == 2)
            .map(|section| section.title.as_str())
            .collect();
        assert_eq!(titles.last(), Some(&"Next Steps"), "{stem}");
        let found = titles.iter().filter(|&&title| title == "Next Steps").count();
        assert_eq!(found, 1, "{stem}");
    }
}

/// The section on one tilt angle stands before the video section and names the controls.
#[test]
fn the_tilt_section_names_the_controls_of_the_dialog() {
    let section = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#looking-at-the-stone-at-one-tilt-angle",
    );
    let chapter = Page::topic(COMPARE);
    let dialog = source("ui/components/performance_graph_dialog.slint").literals();
    for name in [
        "Inspect This Angle",
        "Close Inspection",
        "Optical Diagnostics at Hovered Pose",
    ] {
        assert!(dialog.iter().any(|literal| literal.text == name), "{name}");
        assert!(section.contains(&format!("**{name}**")), "{name}");
    }
    for said in ["with a head shadow of 16\u{b0}", "a line marks it", "\"Updating\""] {
        assert!(section.contains(said), "{said}: {section}");
    }
    let angle = chapter.find("Looking at the Stone at One Tilt Angle");
    let video = chapter.find("Exporting a Tilt Performance Video");
    assert!(angle.is_some() && angle < video, "{angle:?} {video:?}");
    for gone in [
        "latest-request worker",
        "camera helper",
        "freeze this option",
        "360-pixel",
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }
}

/// The passage on the diagnostic layer stands in the video section.
#[test]
fn the_diagnostics_of_a_video_are_described_in_the_video_section() {
    let section = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#optical-diagnostics-in-a-video",
    );
    let video = Page::topic(
        "14-retarget-snapshot-compare-tilt-curves#exporting-a-tilt-performance-video",
    );
    for said in [
        "**Include Optical Diagnostics (4 Samples/Pixel)** is for the Path-Traced renderer.",
        "`optical.txt`",
        "all frames are drawn again into a new folder inside the video's folder",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(video.contains("Optical Diagnostics in a Video"), "{video}");
    assert_absent(
        &[COMPARE],
        &["the resume stops with a message", "removes the old `optical.txt`"],
    );
}

/// The Ray-Traced controls and the banner over an old picture are where the chapters say.
#[test]
fn the_chapters_send_nobody_to_a_settings_window() {
    assert_absent(
        &[SAVING, TROUBLE, PICTURE, COMPARE],
        &["in Settings", "Render & Output \u{2192}", "(see above), just"],
    );
    let compare =
        Page::topic("14-retarget-snapshot-compare-tilt-curves#visual-beforeafter-comparison");
    let stale = Page::topic("14-retarget-snapshot-compare-tilt-curves#stale-results");
    let render = source("ui/components/parameters_panel/render_output_tab.slint").literals();
    let banner = "This picture is from before your last edit.";

    assert!(render.iter().any(|literal| literal.text == "Ray-Traced View"));
    assert!(compare.contains("card **Ray-Traced View**"), "{compare}");
    assert!(Page::topic(PICTURE).contains("card **Ray-Traced View**"));
    assert!(app_texts().contains(banner));
    assert!(stale.contains(&format!("\"{banner}\"")), "{stale}");
    assert!(
        stale.contains(
            "Click **Recompute** to sweep the curves again for the current stone and material."
        ),
        "{stale}"
    );
    assert!(!stale.contains("the only thing that can ever refresh a trace"));
}

/// The two rows on a stone that does not close show the sentences the program builds.
#[test]
fn the_solver_messages_of_chapter_twelve_are_written_by_the_solver() {
    let table = Page::topic("12-troubleshooting-and-limitations#solving-problems");
    let degenerate = degenerate_sentence(3);
    let unbounded = unbounded_sentence(&["tier 3 (P1)".to_owned()]);
    assert_eq!(
        degenerate,
        "The planes meet in only 3 corners, so there is no solid to draw."
    );
    assert_eq!(unbounded, "Tier 3 (P1) does not close the stone.");
    for sentence in [degenerate, unbounded] {
        assert!(table.contains(&format!("\"{sentence}\"")), "{sentence}");
    }
    assert_absent(
        &[TROUBLE],
        &[
            "Unbounded:",
            "Degenerate:",
            "SOLVE column",
            "MAST/SOLVE",
            "distinct vertex",
        ],
    );
}

/// The row on a draft holds the message of the solver with its limit.
#[test]
fn chapter_twelve_quotes_the_message_on_too_many_planes() {
    let tier = |name: &str, angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint| {
        ConstraintTier {
            angle_deg,
            name: name.to_owned(),
            indices,
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    };
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 401, 4, 1.62);
    design.tiers.extend([
        tier("A", 30.0, vec![0.0], MeetConstraint::ScaleReference(0.0)),
        tier(
            "B",
            45.0,
            vec![0.0],
            MeetConstraint::MeetNamed(vec!["A".to_owned()]),
        ),
        tier(
            "G",
            90.0,
            (0..401).map(f64::from).collect(),
            MeetConstraint::ScaleReference(1.0),
        ),
    ]);
    design.ensure_tier_ids();
    let message = too_many_planes_message(&design).expect("over the limit");
    assert_eq!(values_after(&message, "supports up to "), ["400"]);
    let planes = values_after(&message, "This design has ").remove(0);
    let quote = message.replacen(&planes, "\u{2039}N\u{203a}", 1);

    let table = Page::topic("12-troubleshooting-and-limitations#solving-problems");
    assert!(table.contains(&format!("\"{quote}\"")), "{quote}: {table}");
    assert!(!table.contains("currently more than 400 total planes"));
}

/// The words of the mark of a tier and of its strategy are the program's.
#[test]
fn the_states_of_a_tier_in_chapter_twelve_are_those_of_its_row() {
    let mut texts = app_texts();
    texts.extend(
        sources("../../crates/pleochroma-editor/src", "rs")
            .iter()
            .flat_map(pleochroma_rules::SourceText::literals)
            .map(|literal| literal.text),
    );
    let table = Page::topic("12-troubleshooting-and-limitations#solving-problems");
    for start in [
        "Not solved yet",
        "Needs an anchor",
        "Least-squares est.",
        "FAILED (untrusted)",
    ] {
        assert!(texts.iter().any(|text| text.starts_with(start)), "{start}");
        assert!(table.contains(&format!("\"{start}\"")), "{start}: {table}");
    }
    for said in [
        "Chapter 8, \"When a Tier's Strategy Cannot Be Trusted\"",
        "In the Advanced interface the Tier tab gives",
    ] {
        assert!(table.contains(said), "{said}: {table}");
    }
}

/// The row on the graphics card names a switch the cutter has.
#[test]
fn chapter_twelve_names_no_way_the_program_was_built() {
    assert_absent(&[TROUBLE], &["your build", "compiled with", "Local Compute"]);
    let picker = source("ui/components/settings_dialog/local_compute_picker.slint").literals();
    for label in ["Engines", "CPU"] {
        assert!(picker.iter().any(|literal| literal.text == label), "{label}");
    }
    let chapter = Page::topic(TROUBLE);
    for said in [
        "look at **Engines** on the **Render** tab (Advanced interface): the choice **CPU** \
         switches the graphics card off",
        "With **Engines** on the **Render** tab set to **CPU**",
    ] {
        assert!(chapter.contains(said), "{said}");
    }
}

/// No list of known breaches holds a row for chapters 11 to 14.
#[test]
fn the_middle_chapters_have_no_known_breach() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pages: Vec<String> = [SAVING, TROUBLE, PICTURE, COMPARE]
        .iter()
        .map(|stem| format!("docs/manual/{stem}.md"))
        .collect();
    for chapter_file in &pages {
        assert!(root.join(chapter_file).is_file(), "{chapter_file}");
    }
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    assert_eq!(listed_rows(&pages), [] as [String; 0]);
}
