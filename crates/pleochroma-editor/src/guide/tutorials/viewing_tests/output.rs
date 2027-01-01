//! Walks of the lessons in `viewing/output.rs`.

use super::{Sim, act, event, guide_named, read, template_session, viewing_events as events, walk};
use crate::cut_sheet::{SheetDetails, SheetMaterials, cutting_sheet_document_with_default};
use crate::guide::{GuideCatalog, Platform};

#[test]
fn cutting_mode_waits_for_a_step_to_be_marked() {
    walk(
        "output-cutting-mode",
        vec![read(), event(events::CUTTING_STEP_MARKED), read()],
    );
}

/// The export lesson, and the browser's preform lesson, speak of cutting instructions.
#[test]
fn the_export_lesson_speaks_of_cutting_instructions() {
    let guide = guide_named("output-export-asc");
    assert_eq!(
        guide.summary,
        "Write the design as a plain .asc file to hand to another cutter or program."
    );
    let step = &guide.steps[0];
    assert_eq!(step.title, "The .asc file");
    assert_eq!(
        step.intro,
        "An .asc file holds the cutting instructions as plain text: every facet's angle, \
         index and meet instruction."
    );
    assert_eq!(
        step.why,
        "Use .asc to hand the cutting instructions to another cutter or program. Use Save to \
         keep working on the design later."
    );

    let catalog = GuideCatalog::new();
    let preform = catalog
        .get("solving-preform")
        .expect("solving-preform exists")
        .for_platform(Platform::Web);
    let line = "Crown Angle, as well as Pavilion Angle, is estimated from the cutting \
                instructions (the main facet of each block).";
    assert!(
        preform
            .steps
            .iter()
            .any(|step| step.actions.iter().any(|action| action == line)),
        "{line}"
    );
}

#[test]
fn each_export_waits_for_its_own_file() {
    walk(
        "output-export-asc",
        vec![read(), event(events::ASC_EXPORTED), read()],
    );
    walk(
        "output-export-gcs",
        vec![read(), event(events::GCS_EXPORTED), read()],
    );
    walk(
        "output-cutting-sheet",
        vec![read(), event(events::SHEET_EXPORTED), read()],
    );
    walk(
        "output-diagram-png",
        vec![read(), event(events::DIAGRAM_EXPORTED), read()],
    );
}

#[test]
fn an_export_is_not_met_by_another_kind_of_export() {
    let lessons = [
        ("output-export-asc", events::ASC_EXPORTED),
        ("output-export-gcs", events::GCS_EXPORTED),
        ("output-cutting-sheet", events::SHEET_EXPORTED),
        ("output-diagram-png", events::DIAGRAM_EXPORTED),
    ];
    for (id, own) in lessons {
        let guide = guide_named(id);
        for (_, other) in lessons.iter().filter(|(_, other)| *other != own) {
            let mut sim = Sim::start(&guide.starting_state);
            sim.fire(other);
            assert!(
                !sim.met(&guide.steps[1].goal),
                "{id} must not be finished by {other}"
            );
        }
    }
}

#[test]
fn saving_first_changes_a_tier_then_saves() {
    let sim = walk(
        "output-save",
        vec![
            act(|sim| sim.drag_angle("Crown Main", 35.0)),
            event(events::DESIGN_SAVED),
            read(),
            read(),
        ],
    );
    let crown = &sim.session.design.tiers[sim.row("Crown Main")];
    assert!(
        (crown.angle_deg - 35.0).abs() < 1e-9,
        "the lesson leaves the change in the design"
    );
}

#[test]
fn the_save_step_is_not_met_by_changing_the_tier() {
    let guide = guide_named("output-save");
    let mut sim = Sim::start(&guide.starting_state);
    sim.drag_angle("Crown Main", 35.0);
    assert!(
        !sim.met(&guide.steps[1].goal),
        "a changed tier is not a saved design"
    );
}

#[test]
fn open_saves_then_replaces_the_design() {
    walk(
        "output-open",
        vec![
            event(events::DESIGN_SAVED),
            event(events::DESIGN_REPLACED),
            read(),
        ],
    );
}

/// The Gem Cut Studio lesson doubts nothing and ends with what the file holds, on the desktop
/// and in the browser.
#[test]
fn the_gem_cut_studio_lesson_ends_with_what_is_in_the_file() {
    let catalog = GuideCatalog::new();
    for platform in [Platform::Desktop, Platform::Web] {
        let guides = catalog.guides_for(platform);
        let guide = guides
            .iter()
            .find(|guide| guide.id == "output-export-gcs")
            .expect("the .gcs lesson is offered");
        let mut texts = vec![guide.summary.clone()];
        for step in &guide.steps {
            texts.push(step.title.clone());
            texts.extend(step.fields().map(|field| step.text(field).to_owned()));
        }
        for text in &texts {
            let said = format!(".gcs {text}");
            assert_eq!(pleochroma_rules::gcs_doubt(&said), None, "{platform:?}: {text}");
        }

        assert_eq!(guide.steps.len(), 3);
        let last = &guide.steps[2];
        assert_eq!(last.title, "What is in the file");
        assert!(
            last.actions
                .iter()
                .any(|action| action.contains("A concave tier is written as footnotes only")),
            "{:?}",
            last.actions
        );
        let look_for = &guide.steps[1].check;
        if platform == Platform::Desktop {
            let asc = guide_named("output-export-asc");
            assert_eq!(*look_for, asc.steps[1].check);
        } else {
            assert_eq!(*look_for, "A message says Downloaded, followed by the file name.");
        }
    }
}

/// The cutting-sheet lesson names what the HTML sheet prints: the Comments block, the two
/// four-column tier tables and the Additional information page with its Masts table.
#[test]
fn the_sheet_step_names_what_the_html_sheet_prints() {
    let design = template_session(5).design;
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        comments: vec!["Polish on a tin lap.".to_string()],
        ..SheetDetails::default()
    };
    let html = cutting_sheet_document_with_default(
        &design,
        &solved,
        SheetMaterials::default(),
        None,
        &details,
    )
    .expect("the rich teaching design prints a cutting sheet");
    for marker in [
        "<h2 class=\"block\">Comments</h2>",
        "<h2 class=\"extra\">Additional information</h2>",
        "<h3>Masts</h3>",
    ] {
        assert!(html.contains(marker), "the HTML sheet has {marker}");
    }
    let guide = guide_named("output-cutting-sheet");
    let sheet = &guide.steps[0];
    assert_eq!(sheet.title, "A sheet to print");
    let actions = sheet.actions.join(" ");
    for named in ["Comments", "Additional information", "Masts"] {
        assert!(
            actions.contains(named),
            "the first step names {named}: {actions}"
        );
    }
    assert!(
        !actions.contains("number, code"),
        "the tier tables have no number column: {actions}"
    );
    assert!(
        !actions.contains("starts with the tier's name"),
        "the template prints the instruction without the tier's name in front: {actions}"
    );
    assert!(
        !actions.contains("the solved mast"),
        "the masts are in the Masts table, not in the tier tables: {actions}"
    );
}
