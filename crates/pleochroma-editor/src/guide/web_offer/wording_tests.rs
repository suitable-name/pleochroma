//! Wording tests of the web offer: the lessons the browser shows name the browser's own
//! controls, dialog and menu entries, and the offer table keeps the User Guide, glossary,
//! Interface Scale, Larger Handles and Optical Diagnostics lessons.
//!
//! The relation lessons are worded from the tier table's `= relation` note and the Tier
//! form's buttons.

use super::{
    DESKTOP_ONLY_PHRASES, WEB_LESSONS, WebClass, WebLibrary, is_offered_on_web, tests::words,
    web_lesson,
};
use crate::{
    EditorSession,
    guide::{
        Goal, Group, GuideCatalog, Platform, StepField, TierEntry, lesson_start_spec, resolve_tier,
        tests::plan_recipe,
        tier_position,
        viewing_events::{GLOSSARY_SEARCHED, HELP_OPENED},
    },
    session::LadderForm,
};

/// The web view of lesson `id`.
fn web(catalogue: &GuideCatalog, id: &str) -> crate::guide::Guide {
    catalogue
        .guide_for(id, Platform::Web)
        .unwrap_or_else(|| panic!("{id} is offered on the web"))
}

/// The browser's Stone tab holds the material, so the material step outlines the Stone tab and
/// leaves the same controls usable as the desktop step: the material controls among them, which
/// both front ends lock by `DesignSettings`.
///
/// Fails when the step asks for the Material list and leaves it locked.
#[test]
fn the_material_step_of_the_render_lesson_outlines_the_stone_tab() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("viewing-live-render")
        .expect("the lesson exists");
    let desktop_step = desktop
        .steps
        .iter()
        .find(|step| step.title == "The stone's material")
        .expect("the desktop lesson has the material step");
    let guide = web(&catalogue, "viewing-live-render");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "The stone's material")
        .expect("the lesson has the material step");
    assert_eq!(step.highlight_target, "stone_tab");
    assert_eq!(step.allow, desktop_step.allow);
    assert_eq!(
        step.allow,
        [Group::DesignSettings, Group::Advanced, Group::History]
    );
}

/// The Render tab has no pose buttons and shows no toast: the lesson names the Solid tab's
/// toolbar and the Lighting list.
#[test]
fn the_render_lesson_names_only_controls_the_render_tab_has() {
    let catalogue = GuideCatalog::new();
    let guide = web(&catalogue, "viewing-live-render");
    let turn = guide
        .steps
        .iter()
        .find(|step| step.title == "Turn the stone and move the light")
        .expect("the lesson turns the stone");
    let poses = "Front, Top and Reset in the Solid tab's toolbar snap the camera to the standard poses and back; the Render tab shows the same pose.";
    assert!(
        turn.actions.iter().any(|action| action == poses),
        "{:?}",
        turn.actions
    );
    assert!(
        !turn
            .actions
            .iter()
            .any(|action| action.contains("reset button next to them")),
        "{:?}",
        turn.actions
    );
    let rig = guide
        .steps
        .iter()
        .find(|step| step.title == "Choose a lighting rig")
        .expect("the lesson picks a lighting rig");
    assert_eq!(
        rig.check,
        "The Lighting list reads the rig you chose, and the picture starts again under the new light."
    );
}

/// The two Retarget lessons describe the browser's dialog: progress line and notes above the
/// table, Close and Apply, the three crown controls, and the Optimize tab's look option.
#[test]
fn the_retarget_lessons_describe_the_browser_dialog() {
    let catalogue = GuideCatalog::new();
    let mut text = String::new();
    for id in ["optimizing-retarget-shift", "optimizing-retarget-optimize"] {
        text.push_str(&words(&web(&catalogue, id)));
        text.push('\n');
    }
    for wanted in [
        "above the table",
        "Close closes the dialog",
        "Crown Follows the Pavilion",
        "Scale Crown by Ratio",
        "Crown follows the pavilion shift",
        "Keep the Design's Look in the Optimize tab",
    ] {
        assert!(
            text.contains(wanted),
            "the Retarget lessons lack {wanted:?}"
        );
    }
    for gone in [
        "under the table",
        "notes at the end",
        "Cancel closes",
        "inline comparison",
        "Crown Handling",
    ] {
        assert!(
            !text.contains(gone),
            "the Retarget lessons still say {gone:?}"
        );
    }
}

/// The class A tier lessons name the browser's status words and tier table columns.
#[test]
fn the_class_a_tier_lessons_name_the_browser_status_words() {
    let catalogue = GuideCatalog::new();
    let add = words(&web(&catalogue, "tiers-add-a-tier"));
    let index = words(&web(&catalogue, "tiers-index-shorthands"));
    let edit = words(&web(&catalogue, "tiers-edit-a-tier"));
    assert!(add.contains("Cannot be solved"), "{add}");
    assert!(index.contains("Cannot be solved"), "{index}");
    assert!(
        edit.contains("the row's NAME column no longer says Pavilion Main."),
        "{edit}"
    );
    for text in [&add, &index, &edit] {
        for gone in ["Does not solve", "Failed pill", "detail line"] {
            assert!(!text.contains(gone), "a tier lesson still says {gone:?}");
        }
    }
}

/// The web lines spell the web UI's own labels: menu paths, the tour, the tier table's
/// columns and the material chips.
#[test]
fn the_web_lines_spell_the_web_labels() {
    let catalogue = GuideCatalog::new();
    let walkthrough = words(&web(&catalogue, "new-design-walkthrough"));
    for label in [
        "File > Save Design (.psdd) (Ctrl+S)",
        "Design > Optimize Angles...",
        "Design > Retarget for Material...",
        "Help > Guided Walkthrough",
    ] {
        assert!(
            walkthrough.contains(label),
            "the walkthrough lacks {label:?}"
        );
    }
    let tour = web(&catalogue, "welcome-tour");
    assert_eq!(tour.steps[0].title, "Welcome to Pleochroma Web");
    let tour_words = words(&tour);
    for label in [
        "command bar above the tier table",
        "inspector below the tier table",
    ] {
        assert!(tour_words.contains(label), "the tour lacks {label:?}");
    }
    let pin = words(&web(&catalogue, "tiers-pin-to-mast"));
    assert!(
        pin.contains("Click the Pin button at the end of the Upper Girdle row."),
        "{pin}"
    );
    assert!(!pin.contains("PIN column"), "{pin}");
    for lesson in WEB_LESSONS {
        let text = words(&web(&catalogue, lesson.id));
        for gone in ["Meets column", "Indices column"] {
            assert!(!text.contains(gone), "{} still says {gone:?}", lesson.id);
        }
    }
}

/// Fails when the browser's overlay of the tour does not follow the desktop's words for the
/// picture, the command bar and its File menu.
#[test]
fn the_browser_tour_follows_the_renamed_step() {
    let tour = web(&GuideCatalog::new(), "welcome-tour");
    let text = words(&tour);
    assert!(tour.steps.iter().any(|step| step.title == "The picture"));
    assert!(!tour.summary.contains("viewport"), "{}", tour.summary);
    assert!(!text.contains("viewport"), "{text}");
    for wanted in [
        "The command bar above the tier table holds the actions you use most.",
        "The File menu at the top of the window holds New Design..., Open..., Save Design (.psdd) and the exports.",
        "Press Alt+1, Alt+2 or Alt+3 to switch to the Render, Solid or Diagram tab.",
    ] {
        assert!(text.contains(wanted), "the tour lacks {wanted:?}: {text}");
    }
    assert!(!text.contains("Load Selected"), "{text}");
}

/// No action of a lesson that the browser offers holds `old`.
fn no_offered_action_says(catalogue: &GuideCatalog, old: &str) {
    for guide in catalogue.web_guides(WebLibrary::Available) {
        for step in &guide.steps {
            assert!(
                !step.actions.iter().any(|action| action.contains(old)),
                "{}: {:?} says {old:?}",
                guide.id,
                step.actions
            );
        }
    }
}

/// No lesson of the browser calls the library by another name.
#[test]
fn the_web_lessons_open_the_library_by_its_name() {
    no_offered_action_says(&GuideCatalog::new(), "Design Library");
}

/// The web tour names the Cutting Instructions tab, which the browser's inspector has.
#[test]
fn the_web_tour_names_the_cutting_instructions_tab() {
    let catalogue = GuideCatalog::new();
    let tour = web(&catalogue, "welcome-tour");
    let inspector = tour
        .steps
        .iter()
        .find(|step| step.title == "The inspector")
        .expect("the tour has an inspector step");
    assert!(
        inspector
            .actions
            .iter()
            .any(|action| action.contains("Cutting Instructions tab")),
        "{:?}",
        inspector.actions
    );
    no_offered_action_says(&catalogue, "Schedule");
}

/// The browser offers the User Guide lesson: three steps in the page's own dialog.
#[test]
fn the_user_guide_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("app-help-viewer").expect("the help lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("app-help-viewer", WebLibrary::Unavailable)
        .expect("the User Guide lesson is offered without the library");
    let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "The guide is in the page",
            "Open the User Guide",
            "Read and close the guide"
        ]
    );
    assert!(
        matches!(&guide.steps[1].goal, Goal::Event(name) if name == HELP_OPENED),
        "{:?}",
        guide.steps[1].goal
    );
    let text = words(&guide);
    for gone in ["F1", "manual", "Manual", "chapter"] {
        assert!(
            !text.contains(gone),
            "the User Guide lesson still says {gone:?}"
        );
    }
}

/// The browser has the command palette (Edit > Command Palette..., Ctrl+K), so the words going
/// with it are no longer desktop-only; the desktop's second shortcut stays desktop-only.
#[test]
fn the_command_palette_words_are_no_longer_desktop_only() {
    for phrase in ["Ctrl+K", "palette"] {
        assert!(
            !DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the browser has the command palette, so {phrase:?} is not desktop-only"
        );
    }
    assert!(
        DESKTOP_ONLY_PHRASES.contains(&"Ctrl+Shift+P"),
        "the phrase list lacks the desktop-only \"Ctrl+Shift+P\""
    );
}

/// The desktop's Interface Scale takes effect after a restart and reads `SLINT_SCALE_FACTOR`;
/// the browser applies its scale at once and has no such environment variable.
///
/// A lesson line that says either word names a desktop-only place.
#[test]
fn the_restart_only_interface_scale_words_are_desktop_only() {
    for phrase in ["after a restart", "SLINT_SCALE_FACTOR"] {
        assert!(
            DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the phrase list lacks the desktop-only {phrase:?}"
        );
    }
}

/// The browser has the command palette (Edit > Command Palette..., Ctrl+K): the palette lesson
/// is offered on every browser and names the browser's own keys, tabs and labels.
#[test]
fn the_palette_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("app-command-palette").expect("the palette lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let guide = catalogue
            .web_guide("app-command-palette", library)
            .expect("the palette lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "A search box for the page's actions",
                "Run a command",
                "Dim rows explain themselves"
            ]
        );
        let text = words(&guide);
        for gone in ["Ctrl+Shift+P", "Diagram view", "press 1"] {
            assert!(
                !text.contains(gone),
                "the palette lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "Press Ctrl+K (or choose Edit, then Command Palette...) to open it. The cursor is already in its search box.",
            "Type a few letters of the action's name. The letters only have to appear in order, so sv finds the Save commands and dsolve finds Deep Solve.",
            "While the palette is open this panel stays visible over it, so you can keep reading it.",
            "Check that the highlighted row reads Diagram Tab, then press Enter.",
            "The Diagram tab shows three flat panels, and the palette has closed.",
            "Open the palette and type slice. While the Diagram tab shows, Toggle Slice Mode is dim and says Open the Solid tab first.",
            "Close the palette with Esc, and press Alt+2 to go back to the Solid tab.",
            "The Diagram tab chosen from the palette",
        ] {
            assert!(
                text.contains(wanted),
                "the palette lesson lacks {wanted:?}: {text}"
            );
        }
    }
}

/// The browser has the Glossary dialog (Help > Glossary, Search the Terms), so the glossary
/// lesson is offered on every browser and says nothing about hover notes or a manual.
#[test]
fn the_glossary_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("app-glossary").expect("the glossary lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let guide = catalogue
            .web_guide("app-glossary", library)
            .expect("the glossary lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(titles, ["Words of the craft", "Open the glossary", "Done"]);
        assert_eq!(
            guide.summary,
            "Look up the words of cutting and optics that the program uses."
        );
        let text = words(&guide);
        for gone in ["hover notes", "manual", "Manual"] {
            assert!(
                !text.contains(gone),
                "the glossary lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "The glossary explains the words the program uses for cutting and for optics.",
            "Choose Help, then Glossary in the menu bar.",
            "Click Search the Terms and type a word, for example mast.",
            "Press Esc, or use the close button, to come back to this panel.",
            "Open it again from the Help menu whenever a word is new to you.",
        ] {
            assert!(
                text.contains(wanted),
                "the glossary lesson lacks {wanted:?}: {text}"
            );
        }
        assert!(
            matches!(&guide.steps[1].goal, Goal::Event(name) if name == GLOSSARY_SEARCHED),
            "{:?}",
            guide.steps[1].goal
        );
        assert!(
            guide.steps[1].perform.is_none(),
            "no Do It For Me on the glossary search"
        );
    }
}

/// The browser applies Interface Scale at once and Automatic follows its zoom, so the scale
/// lesson is offered on every browser and says nothing about a restart or `SLINT_SCALE_FACTOR`.
#[test]
fn the_scale_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("prefs-interface-scale").expect("the scale lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let guide = catalogue
            .web_guide("prefs-interface-scale", library)
            .expect("the scale lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(titles, ["How the scale works", "Choose a scale", "Done"]);
        let text = words(&guide);
        for gone in [
            "after a restart",
            "SLINT_SCALE_FACTOR",
            "viewport",
            "the program starts",
        ] {
            assert!(
                !text.contains(gone),
                "the scale lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "The choices are Automatic, which follows your browser's zoom and your system's display scaling, and 75, 90, 100, 110, 125, 150, 175 and 200 percent.",
            "The page redraws at the new scale at once.",
            "Picking and dragging in the picture use the same scale, so a scaled page still hits what it shows.",
            "The zoom of your browser still applies on top of the choice.",
            "Choose Automatic again if you prefer the size your browser gives, then click Done.",
            "The page redraws at the new size.",
            "The choice is saved in this browser and comes back the next time you open the page.",
        ] {
            assert!(
                text.contains(wanted),
                "the scale lesson lacks {wanted:?}: {text}"
            );
        }
    }
}

/// The browser has the Larger Handles switch (Edit > Preferences..., Direct Manipulation) and
/// the Solid tab draws the bigger handles and their hint line, so the handles lesson is
/// offered on every browser and names neither the desktop's Solid view nor starting the
/// program.
#[test]
fn the_handles_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("prefs-larger-handles").expect("the handles lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        let guide = catalogue
            .web_guide("prefs-larger-handles", library)
            .expect("the handles lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Handles for fingers",
                "Switch it on",
                "Select a facet",
                "Done"
            ]
        );
        let text = words(&guide);
        for gone in ["Solid view", "start the program"] {
            assert!(
                !text.contains(gone),
                "the handles lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "Choose Edit, then Preferences... (Ctrl+,).",
            "In Direct Manipulation, switch Larger Handles on (leave it on if it already is), then click Done.",
            "Open the Solid tab above the picture and click a facet of the stone.",
            "The choice is saved in this browser and comes back the next time you open the page.",
            "A touch screen has no hover, so with larger handles on, the line under the toolbar explains the three handles as soon as you select a facet.",
            "The handles A, D and I show at the larger size, and the line under the toolbar names what each one does.",
            "Switch Larger Handles off in the same place if you prefer the small ones. Snap Angle and Depth When Dragging is in the same section; it is the Snap toggle of the picture.",
        ] {
            assert!(
                text.contains(wanted),
                "the handles lesson lacks {wanted:?}: {text}"
            );
        }
        let pick = guide
            .steps
            .iter()
            .find(|step| step.title == "Select a facet")
            .expect("the handles lesson selects a facet");
        assert_eq!(pick.highlight_target, "solid_viewport");
        assert!(pick.allow.contains(&Group::ViewTabs), "{:?}", pick.allow);
    }
}

/// The browser has the Diagnostics pill on the Render tab's picture and its panel, so the
/// Optical Diagnostics lesson is offered on every browser, with or without the library.
#[test]
fn the_optical_lesson_is_offered_on_the_web() {
    let lesson = web_lesson("viewing-optical-diagnostics")
        .expect("the optical diagnostics lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("viewing-optical-diagnostics", library),
            "the optical lesson is offered with {library:?}"
        );
        assert!(
            catalogue
                .web_guide("viewing-optical-diagnostics", library)
                .is_some(),
            "the catalogue hands out the optical lesson with {library:?}"
        );
    }
}

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a crate::guide::Guide, title: &str) -> &'a crate::guide::GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// The optical diagnostics lesson names the browser's Diagnostics pill at the top right of the
/// Render tab's picture, the panel's switch, and the File menu's Export PNG dialog with its
/// Export button, never the desktop's Export > Picture menu or Start Export.
#[test]
fn the_optical_lesson_names_the_render_toolbar_and_export_png() {
    let catalogue = GuideCatalog::new();
    let guide = web(&catalogue, "viewing-optical-diagnostics");
    let switch_on = step_titled(&guide, "Switch the diagnostics on");
    assert_eq!(
        switch_on.actions,
        [
            "Click Diagnostics at the top right of the Render tab's picture, then tick Enable Optical Diagnostics and wait for the map."
        ]
    );
    assert_eq!(
        switch_on.field_control_names(StepField::Action(0)),
        ["Diagnostics", "Enable Optical Diagnostics"]
    );
    let export = step_titled(&guide, "Export with the legend");
    assert_eq!(
        export.actions,
        [
            "Choose Export PNG... in the File menu, tick Include Optical Diagnostics (4 Samples/Pixel), then click Export: the picture downloads with its legend and a text file beside it."
        ]
    );
    assert_eq!(
        export.field_control_names(StepField::Action(0)),
        [
            "Export PNG...",
            "Include Optical Diagnostics (4 Samples/Pixel)",
            "Export"
        ]
    );
    let text = words(&guide);
    for gone in ["Start Export", "Picture...", "picture's toolbar"] {
        assert!(
            !text.contains(gone),
            "the optical lesson still says {gone:?}: {text}"
        );
    }
}

/// The Keep Linked and Tier Relations lessons are offered on every browser.
///
/// They are worded for the browser: the tier table shows a relation as an "= relation" note
/// beside the angle rather than a link icon, and the tab is the Tier tab.
#[test]
fn the_relation_lessons_are_offered_on_every_browser() {
    let catalogue = GuideCatalog::new();
    for id in ["tiers-linked-series", "tiers-relations"] {
        let lesson = web_lesson(id).expect("the relation lesson is in the offer table");
        assert_eq!(lesson.class, WebClass::D, "{id}");
        for library in [WebLibrary::Unavailable, WebLibrary::Available] {
            assert!(is_offered_on_web(id, library), "{id} with {library:?}");
            let guide = catalogue
                .web_guide(id, library)
                .unwrap_or_else(|| panic!("{id} is offered with {library:?}"));
            let text = words(&guide);
            for gone in ["link icon", "Tiers tab"] {
                assert!(!text.contains(gone), "{id} still says {gone:?}: {text}");
            }
        }
    }
    let linked = web(&catalogue, "tiers-linked-series");
    assert_eq!(
        step_titled(&linked, "Free a rung").actions,
        [
            "Click the Step3 row.",
            "In the Tier tab, click Remove Relation."
        ]
    );
    let relations = web(&catalogue, "tiers-relations");
    assert_eq!(
        step_titled(&relations, "Stop following").actions,
        [
            "Click the Pavilion Main row.",
            "In the Tier tab, click Remove Relation."
        ]
    );
}

/// Generate Steps is class `A`: the browser runs the desktop lesson as written, Keep Linked
/// included.
#[test]
fn the_step_ladder_runs_as_written() {
    let lesson = web_lesson("tiers-step-series").expect("the step ladder is in the offer table");
    assert_eq!(lesson.class, WebClass::A);
    assert!(is_offered_on_web(
        "tiers-step-series",
        WebLibrary::Unavailable
    ));
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .guide_for("tiers-step-series", Platform::Desktop)
        .expect("the step ladder lesson exists");
    let shown = web(&catalogue, "tiers-step-series");
    assert_eq!(shown.steps.len(), desktop.steps.len());
    for (shown_step, desktop_step) in shown.steps.iter().zip(&desktop.steps) {
        assert_eq!(shown_step.title, desktop_step.title);
        assert_eq!(shown_step.intro, desktop_step.intro);
        assert_eq!(shown_step.actions, desktop_step.actions);
        assert_eq!(shown_step.check, desktop_step.check);
        assert_eq!(shown_step.why, desktop_step.why);
        assert_eq!(shown_step.waiting, desktop_step.waiting);
    }
    let generate = step_titled(&shown, "Generate a crown ladder");
    assert!(
        generate
            .actions
            .iter()
            .any(|action| action == "Leave Keep Linked unticked."),
        "{:?}",
        generate.actions
    );
}

/// The session lesson card `card` starts from, built from the same start spec the page uses.
fn lesson_session(card: usize) -> EditorSession {
    let template_index = i32::try_from(card).expect("a gallery card index");
    EditorSession::from_template(lesson_start_spec(template_index), template_index)
}

/// The Tier form's Save Tier on the tier called `name` with `angle` in its Angle field.
///
/// The form fields are worked out from the row, parsed with the relation stand-in angle,
/// planned and applied, the way the browser saves it.
fn plan_form_save(session: &mut EditorSession, name: &str, angle: &str) -> Result<usize, String> {
    let design = &session.design;
    let save = resolve_tier(design, &TierEntry::of(name).angle(angle))?;
    let (at, edit) = plan_recipe(design, &save)?;
    session.try_apply(edit).map_err(|error| error.to_string())?;
    Ok(at)
}

/// The relation lines of the web lessons quote the tier table's angle cell.
///
/// The browser draws a driven tier's relation beside its angle as
/// `format!("= {}", design.relation_text(..))`.
#[test]
fn the_web_lines_quote_the_angle_cell() {
    let catalogue = GuideCatalog::new();
    let mut session = lesson_session(4);
    session
        .generate_ladder(&LadderForm {
            name_prefix: "Step",
            start_angle: "30",
            angle_step: "4",
            count: "3",
            indices: "0:12:96",
            anchor: "",
            linked: true,
        })
        .expect("the linked ladder generates");
    let step2 = tier_position(&session.design, "Step2").expect("the ladder has Step2");
    let step3 = tier_position(&session.design, "Step3").expect("the ladder has Step3");
    let second = session
        .design
        .relation_text(step2)
        .expect("Step2 follows Step1");
    let third = session
        .design
        .relation_text(step3)
        .expect("Step3 follows Step1");
    assert_eq!(second, "Step1 + 4");
    assert_eq!(third, "Step1 + 8");
    let linked = web(&catalogue, "tiers-linked-series");
    let check = &step_titled(&linked, "Generate a linked ladder").check;
    assert!(check.contains(&format!("= {second}")), "{check:?}");
    assert!(check.contains(&format!("= {third}")), "{check:?}");

    let mut session = lesson_session(5);
    let pavilion = plan_form_save(&mut session, "Pavilion Main", "=[Crown Main]+6.5")
        .expect("the Tier form saves the relation");
    let relation = session
        .design
        .relation_text(pavilion)
        .expect("Pavilion Main follows Crown Main");
    assert_eq!(relation, "[Crown Main] + 6.5");
    let relations = web(&catalogue, "tiers-relations");
    let save = &relations.steps[1];
    assert_eq!(save.title, "Make Pavilion Main follow Crown Main");
    assert!(
        save.check.contains(&format!("= {relation}")),
        "{:?}",
        save.check
    );
}

/// The browser has the Edit as Text dialog (Edit > Edit as Text...), so "Edit as Text" is no
/// longer a desktop-only phrase.
#[test]
fn edit_as_text_is_a_browser_word() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Edit as Text"),
        "the browser has the Edit as Text dialog, so \"Edit as Text\" is not desktop-only"
    );
}
