//! What the lessons say about the figures and the layers of the analysis overlay, and the
//! overlay's own legend and note.
//!
//! The expected texts are written here by hand from the wording of the figures. Every check of a
//! text reads the lesson the learner gets (the desktop catalogue and the browser's adapted
//! lesson), so a comment in a source file cannot satisfy it. The source scans only look for
//! texts that must not be there; their needles are built with `concat!`, so this file is no hit.

use pleochroma::{
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_editor::{
    guide::{Guide, GuideCatalog, GuideStep, StepField, WebLibrary, screen_text},
    optical_view::{
        export::{CompanionScene, companion_text},
        text::optical_limitations,
    },
};

/// The lesson sources that word a figure, and the browser's overlays of them.
const SOURCES: &[(&str, &str)] = &[
    (
        "solve.rs",
        include_str!("../src/guide/tutorials/solving/solve.rs"),
    ),
    (
        "optimize.rs",
        include_str!("../src/guide/tutorials/solving/optimize.rs"),
    ),
    (
        "compare.rs",
        include_str!("../src/guide/tutorials/solving/compare.rs"),
    ),
    (
        "tuning.rs",
        include_str!("../src/guide/tutorials/solving/tuning.rs"),
    ),
    (
        "paths.rs",
        include_str!("../src/guide/tutorials/solving/paths.rs"),
    ),
    (
        "optical.rs",
        include_str!("../src/guide/tutorials/viewing/optical.rs"),
    ),
    (
        "crystal_axis.rs",
        include_str!("../src/guide/tutorials/viewing/crystal_axis.rs"),
    ),
    (
        "render.rs",
        include_str!("../src/guide/tutorials/viewing/render.rs"),
    ),
    (
        "library.rs",
        include_str!("../src/guide/tutorials/viewing/library.rs"),
    ),
    ("steps.rs", include_str!("../src/guide/steps.rs")),
    (
        "step_builders.rs",
        include_str!("../src/guide/build_this_design/step_builders.rs"),
    ),
    (
        "data_tiers.rs",
        include_str!("../src/guide/web_offer/data_tiers.rs"),
    ),
    (
        "data_materials.rs",
        include_str!("../src/guide/web_offer/data_materials.rs"),
    ),
    (
        "data_solving.rs",
        include_str!("../src/guide/web_offer/data_solving.rs"),
    ),
    (
        "data_viewing.rs",
        include_str!("../src/guide/web_offer/data_viewing.rs"),
    ),
    (
        "data_improving.rs",
        include_str!("../src/guide/web_offer/data_improving.rs"),
    ),
];

/// Limits written as numbers and statements the figures make false.
const REMOVED: &[&str] = &[
    concat!("above 15", " %"),
    concat!("above 30", " %"),
    concat!("above 40", " %"),
    concat!("above 60", " %"),
    concat!("below 25", " %"),
    concat!("below 10", " %"),
    concat!("some are only ", "starting points"),
    concat!("loose ", "starting points"),
    concat!("Trust the windowing limits ", "most"),
    concat!("under the lighting chosen in the viewport ", "when you opened Compare"),
    concat!("lost ", "inside"),
    concat!("four tiers return ", "little light"),
    concat!("runs out of ", "reflections"),
    concat!("quick ", "score"),
    concat!("second and ", "a half"),
    // The status strip prints whole sentences and neither of these words.
    concat!("Degen", "erate"),
    concat!("Unbou", "nded"),
];

/// Names of a card by its title, which depends on the view and the interface.
const CARD_TITLES: &[&str] = &[concat!("FACE-UP", " card"), concat!("FACE-UP", " figures")];

/// Which lesson field a rewritten line stands in.
#[derive(Clone, Copy)]
enum Place {
    Intro,
    Action(usize),
    Check,
    Why,
}

/// One rewritten line: lesson, step, field, the desktop's text and the browser's.
struct Line {
    lesson: &'static str,
    step: &'static str,
    place: Place,
    desktop: &'static str,
    web: &'static str,
}

/// A line the browser shows as the desktop words it.
const fn same(lesson: &'static str, step: &'static str, place: Place, text: &'static str) -> Line {
    Line {
        lesson,
        step,
        place,
        desktop: text,
        web: text,
    }
}

const WALKTHROUGH: &str = "new-design-walkthrough";
const WORKING_DESIGN: &str = "You have a working design";
const WALKTHROUGH_EXTINCTION: &str =
    "The verdict measures extinction with the table up under Grading Tray lighting. \
     Extinction is the part of the face that reads dark and can include the viewer's shadow. \
     The verdict can flag it even when the solve produces a closed stone. \
     Try refining the angles or adding tiers, then solve again and compare the figures.";

const WALKTHROUGH_WEB_EXTINCTION: &str =
    "The browser verdict reports whether the stone closes and flags design warnings. \
     In Solid, the figures card measures extinction table up under Grading Tray lighting. \
     Extinction is the part of the face that reads dark and can include the viewer's shadow. \
     Try refining the angles or adding tiers, then solve again and compare the figures.";

const VERDICT: &str = "solving-verdict";
const SAPPHIRE: &str = "materials-orient-sapphire";
const OPTICAL: &str = "viewing-optical-diagnostics";
const COMPARE: &str = "solving-snapshot-compare";
const READ_COMPARE: &str = "Read the compare window";
const COMPARE_ACTIONS: [&str; 3] = [
    "Solid shows flat-shaded facets. Path-Traced traces both stones at fixed quality after you stop turning them. Ray-Traced draws both stones with a deterministic ray trace. Both tracers use each side's own material.",
    "The table under the stones gives each side's table-up brilliance, windowing, extinction, fire and scintillation under Grading Tray lighting in its own material, regardless of the pictures above. The separate Tilt Average rows combine views over the angle range shown in their heading. The table calls each change better, worse or same.",
    "Click Close to leave the visual comparison, then Close again to leave the table. The Baseline comparison only looks. Retarget and Optimize apply a change in the editor.",
];

/// The rewritten lines outside the optical lesson's layer list.
const LINES: &[Line] = &[
    Line {
        lesson: VERDICT,
        step: "Find the verdict badge",
        place: Place::Why,
        desktop: "Good means the stone closes and the checks that ran found nothing to flag. Check calls for a closer look. Problem means the stone fails to solve or close, or a measured optical figure has passed its more severe limit.",
        web: "The browser verdict checks whether the stone solves and closes, and flags things such as manufacturability warnings and pavilion facets below the critical angle.",
    },
    Line {
        lesson: VERDICT,
        step: "Look again",
        place: Place::Check,
        desktop: "the badge says Problem. The reasons include measured windowing, extinction and low brilliance, alongside the culet warning and pavilion-tier reasons.",
        web: "the badge still says Check. The culet warning remains, and Pavilion Main and Lower Girdle are below Opal's critical angle.",
    },
    Line {
        lesson: VERDICT,
        step: "Look again",
        place: Place::Why,
        desktop: "The optical reasons describe the whole stone. The separate reasons for Pavilion Main and Lower Girdle name the tiers below Opal's critical angle. Steepen is offered where a tier can be fixed.",
        web: "The browser verdict uses the solve and design checks. Use the figures card in Solid to compare measured appearance.",
    },
    Line {
        lesson: VERDICT,
        step: "Where the limits come from",
        place: Place::Intro,
        desktop: "The optical limits were calibrated using measurements from the design library.",
        web: "The browser verdict uses the solve and design checks.",
    },
    Line {
        lesson: VERDICT,
        step: "Where the limits come from",
        place: Place::Why,
        desktop: "Use the verdict to spot figures that deserve attention. To choose among good designs, compare the measured figures. Press Ctrl+Z to put the material back.",
        web: "Use the badge to find what needs attention. In Solid, use the figures card to compare measured appearance. Press Ctrl+Z to put the material back.",
    },
    same(
        "optimizing-optimize",
        "Run a short search",
        Place::Intro,
        "A small budget keeps this run short.",
    ),
    same(
        "optimizing-sweep",
        "Run a sweep and use an angle",
        Place::Why,
        "Brilliance, windowing and extinction are scored looking straight down on the table, under the grading tray. Higher brilliance is better; lower windowing and extinction are better. An angle that gives no stone has a Not valid row with the reason under Notes. Esc closes the dialog, and stops a running sweep first.",
    ),
    same(
        "optimizing-sweep",
        "The chart, the tilt option and the CSV",
        Place::Action(1),
        "Also Average the Tilt Performance (Slower) adds the tilt brilliance, windowing and extinction of the Tilt Performance graph to every angle, which takes noticeably longer for every angle.",
    ),
    same(
        "optimizing-sweep",
        "The chart, the tilt option and the CSV",
        Place::Why,
        "The rows are not saved with the design and are gone when the dialog closes. The figures are measured table up under the Grading tray; confirm a choice with the Tilt Performance graph.",
    ),
    same(
        "optimizing-tune-by-hand",
        "Nudge the pavilion",
        Place::Check,
        "the title reads 40.10 degrees, and the figures card over the picture shows what the nudge did.",
    ),
    same(
        COMPARE,
        READ_COMPARE,
        Place::Action(1),
        COMPARE_ACTIONS[0],
    ),
    same(
        COMPARE,
        READ_COMPARE,
        Place::Action(2),
        COMPARE_ACTIONS[1],
    ),
    same(
        COMPARE,
        READ_COMPARE,
        Place::Action(3),
        COMPARE_ACTIONS[2],
    ),
    same(
        "solving-snapshot-compare",
        "Read the compare window",
        Place::Why,
        "A change at or below the figure's noise threshold reads same. Two stones are never measured to the last digit.",
    ),
    Line {
        lesson: SAPPHIRE,
        step: "Read the Doubling",
        place: Place::Intro,
        desktop: "Two more numbers stand under the figures card over the picture once a stone has an axis.",
        web: "Two more figures join the metrics over the picture on the [[Render]] tab once a stone has an axis.",
    },
    Line {
        lesson: SAPPHIRE,
        step: "Read the Doubling",
        place: Place::Action(0),
        desktop: "If the figures card over the picture shows only one short line, click its arrow to open it. Axis and [[Doubling]] show only while the card is open.",
        web: "The metrics sit at the bottom left of the [[Render]] tab. In a narrow window, Axis and Doubling share the last row.",
    },
    Line {
        lesson: SAPPHIRE,
        step: "Read the Doubling",
        place: Place::Action(1),
        desktop: "Axis is the angle between the crystal axis and the table normal. It reads 0 degrees here.",
        web: "After Extinction, Axis is the angle between the crystal axis and the table normal. It reads 0\u{b0} here.",
    },
    same(
        OPTICAL,
        "Switch the diagnostics on",
        Place::Intro,
        "The Diagnostics panel draws an analysis of the light over the traced picture: where it leaves the stone, where the face stays dark and where it returns.",
    ),
    same(
        OPTICAL,
        "Turn the stone and look again",
        Place::Why,
        "Light that is not followed further is shown as Unresolved. Looking straight down on this stone, about half of the light under the table leaks through the back. That is right where a window starts, so Windowing may mark nothing there until you turn the stone.",
    ),
];

/// The three layers the lesson defines as the panel does, and the fourth it leaves alone.
const LAYERS: [&str; 4] = [
    "[[Windowing (/)]] draws cyan lines where the face is see-through: at least half of the light leaves through the pavilion.",
    "[[Extinction (X)]] draws magenta crosses where the face reads dark and is not a window.",
    "[[Brilliance (Dots)]] draws green dots where light comes back through the stone to the eye.",
    "[[Fire (Dispersion Potential)]] draws gold stipple for how far the colors could spread.",
];

fn desktop(catalogue: &GuideCatalog, id: &str) -> Guide {
    catalogue
        .get(id)
        .unwrap_or_else(|| panic!("the catalogue has the lesson {id}"))
        .clone()
}

fn web(catalogue: &GuideCatalog, id: &str) -> Guide {
    catalogue
        .web_guide(id, WebLibrary::Available)
        .unwrap_or_else(|| panic!("the browser offers the lesson {id}"))
}

fn step<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("{} has the step {title:?}", guide.id))
}

fn shown(step: &GuideStep, place: Place) -> &str {
    match place {
        Place::Intro => &step.intro,
        Place::Action(index) => step
            .actions
            .get(index)
            .unwrap_or_else(|| panic!("{:?} has action {index}", step.title)),
        Place::Check => &step.check,
        Place::Why => &step.why,
    }
}

/// Every text of `guide` with white space collapsed.
fn words(guide: &Guide) -> String {
    let mut texts = vec![guide.title.as_str(), guide.summary.as_str()];
    for step in &guide.steps {
        texts.extend(
            [
                &step.title,
                &step.intro,
                &step.check,
                &step.why,
                &step.waiting,
            ]
            .map(String::as_str),
        );
        texts.extend(step.actions.iter().map(String::as_str));
    }
    collapsed(&texts.join(" "))
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every delivered lesson, desktop and browser, and every listed source, each with a name.
fn everything() -> Vec<(String, String)> {
    let catalogue = GuideCatalog::new();
    let mut texts: Vec<(String, String)> = SOURCES
        .iter()
        .map(|(name, source)| ((*name).to_owned(), collapsed(source)))
        .collect();
    let mut browser = 0;
    for guide in catalogue.all() {
        texts.push((format!("desktop {}", guide.id), words(guide)));
        if let Some(adapted) = catalogue.web_guide(&guide.id, WebLibrary::Available) {
            browser += 1;
            texts.push((format!("browser {}", guide.id), words(&adapted)));
        }
    }
    assert!(browser > 50, "only {browser} browser lessons were read");
    texts
}

#[test]
fn no_lesson_quotes_a_limit_or_a_removed_statement() {
    for (name, text) in everything() {
        for needle in REMOVED {
            assert!(!text.contains(needle), "{name} still says {needle:?}");
        }
    }
}

#[test]
fn no_lesson_names_a_card_by_its_title() {
    for (name, text) in everything() {
        for needle in CARD_TITLES {
            assert!(!text.contains(needle), "{name} names a card {needle:?}");
        }
    }
}

#[test]
fn the_overlay_lesson_defines_the_layers_as_the_panel_does() {
    let guide = desktop(&GuideCatalog::new(), OPTICAL);
    let actions = &step(&guide, "Choose what it shows").actions;
    for (index, sentence) in LAYERS.iter().take(3).enumerate() {
        assert_eq!(
            actions.get(index).map(String::as_str),
            Some(screen_text(sentence).as_ref())
        );
    }
}

/// Both delivered optical lessons hold the four layer lines, in order, in their step order.
#[test]
fn delivered_lessons_contain_the_correct_layers() {
    let catalogue = GuideCatalog::new();
    let expected: Vec<String> = LAYERS
        .iter()
        .map(|line| screen_text(line).into_owned())
        .collect();
    for guide in [desktop(&catalogue, OPTICAL), web(&catalogue, OPTICAL)] {
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Look at it in Path-Traced",
                "Switch the diagnostics on",
                "Choose what it shows",
                "Turn the stone and look again",
                "Export with the legend",
            ]
        );
        let layers = step(&guide, "Choose what it shows");
        assert_eq!(layers.actions, expected);
        assert_eq!(
            layers.field_control_names(StepField::Action(0)),
            ["Windowing (/)"]
        );
        assert_eq!(
            layers.field_control_names(StepField::Action(2)),
            ["Brilliance (Dots)"]
        );
    }
}

#[test]
fn the_delivered_lessons_carry_the_rewritten_figure_lines() {
    let catalogue = GuideCatalog::new();
    for line in LINES {
        for (guide, text) in [
            (desktop(&catalogue, line.lesson), line.desktop),
            (web(&catalogue, line.lesson), line.web),
        ] {
            assert_eq!(
                shown(step(&guide, line.step), line.place),
                screen_text(text),
                "{} / {}",
                line.lesson,
                line.step
            );
        }
    }
}

#[test]
fn the_limits_step_distinguishes_desktop_measurement_from_browser_geometry() {
    let catalogue = GuideCatalog::new();
    let desktop = desktop(&catalogue, VERDICT);
    let web = web(&catalogue, VERDICT);
    let title = "Where the limits come from";
    assert_eq!(
        step(&desktop, title).actions,
        [
            "Windowing, the part of the face that is see-through: Check above the lower limit, Problem above the upper one.",
            "Extinction, the part of the face that reads dark: Check above the lower limit, Problem above the upper one.",
            "Brilliance, light back through the stone to the eye with the table up: Check below the upper limit, Problem below the lower one.",
            "To measure these figures, the stone must close and have a usable material. The verdict measures it table up under Grading Tray lighting.",
            "A reading exactly at a limit stays in the less severe category for that figure.",
        ]
    );
    assert_eq!(
        step(&web, title).actions,
        [
            "The solved tier angles and the material's critical angle tell you which pavilion tiers can let light through.",
        ]
    );
}

#[test]
fn the_compare_step_names_the_actual_modes_measurements_and_close_actions() {
    let catalogue = GuideCatalog::new();
    for guide in [desktop(&catalogue, COMPARE), web(&catalogue, COMPARE)] {
        let authored = step(&guide, READ_COMPARE);
        assert_eq!(
            authored.field_control_names(StepField::Action(3)),
            ["Close", "Close", "Optimize"]
        );
        let visible = authored.for_screen();
        assert_eq!(visible.actions.len(), 4);
        assert_eq!(&visible.actions[1..], COMPARE_ACTIONS.as_slice());
    }
}

#[test]
fn the_worked_example_keeps_the_complete_final_step_on_desktop_and_web() {
    let catalogue = GuideCatalog::new();
    let desktop = desktop(&catalogue, WALKTHROUGH);
    let web = web(&catalogue, WALKTHROUGH);
    for (guide, actions, why) in [
        (
            desktop,
            [
                "Click Path-Traced above the picture to see the stone rendered in Diamond.",
                WALKTHROUGH_EXTINCTION,
                "Save it with Save (Ctrl+S), or keep editing.",
                "Continue with Chapter 8 of the manual: Deep Solve, Optimize, Adopt, and Apply.",
            ],
            "Every control is unlocked again. Reopen this guide any time from Help > Guide: New Design Walkthrough.",
        ),
        (
            web,
            [
                "Switch to the Render tab to see the stone rendered in Diamond. Render Settings offers Path-Traced or the faster, deterministic Ray-Traced view.",
                WALKTHROUGH_WEB_EXTINCTION,
                "Save it with File > Save Design (.psdd) (Ctrl+S), or keep editing.",
                "Try Design > Optimize Angles... and Design > Retarget for Material..., or press ? for the keyboard shortcuts.",
            ],
            "Every control is unlocked again. Reopen this guide any time from Help > Guided Walkthrough.",
        ),
    ] {
        let final_step = step(&guide, WORKING_DESIGN).for_screen();
        assert_eq!(guide.steps.len(), 10);
        assert_eq!(guide.steps.last().map(|last| last.title.as_str()), Some(WORKING_DESIGN));
        assert_eq!(
            final_step.intro,
            "A girdle, pavilion, crown and table that solve to a closed stone: the full worked example."
        );
        assert!(final_step.check.is_empty() && final_step.waiting.is_empty());
        assert_eq!(final_step.why, why);
        let matches_actions = |step: &GuideStep| step.actions.iter().map(String::as_str).eq(actions);
        assert!(matches_actions(&final_step), "{:?}", final_step.actions);

        let mut changed = final_step;
        changed.actions[1].push_str(concat!(" Four tiers return ", "little light."));
        assert!(!matches_actions(&changed));
    }
}

/// The legend written beside an exported picture of the overlay, of a polished and of a
/// frosted stone, and the note beside the overlay.
fn overlay_texts() -> [String; 3] {
    let style = OpticalPresentation {
        layers: [true; 4],
        scintillation: true,
        ..OpticalPresentation::default()
    };
    let legend = |frosted| {
        let scene = CompanionScene {
            optical_diagnostics: Some(style),
            material_name: "Diamond",
            lighting_preset: LightingPreset::LightTent,
            has_hdr: false,
            head_shadow_deg: 16.0,
            distance: 2.4,
            frosted,
            energy_computed: true,
        };
        companion_text(&scene, None, 64, 64, style)
    };
    let note = optical_limitations(
        &GemMaterial::diamond(),
        false,
        LightingPreset::LightTent,
        false,
    );
    [legend(false), legend(true), note]
}

/// Fails when a rewritten lesson line, a layer line, the overlay's legend or its note
/// breaks a house rule, or when the legend or the note loses the sentence on where a light
/// path stops.
#[test]
fn the_changed_texts_follow_the_house_rules() {
    let overlay = overlay_texts();
    for text in &overlay {
        let stops = text.matches("Branches below one thousandth stop.").count();
        assert_eq!(stops, 1, "{text}");
    }
    for legend in &overlay[..2] {
        assert_eq!(
            legend.matches("Legend: cyan / windowing").count(),
            1,
            "{legend}"
        );
    }
    let banned = [
        concat!("colo", "ur"),
        concat!("fluores", "cen"),
        concat!("Gem", "Ray"),
        concat!("Gem Cut", " Studio"),
        concat!("Strick", "land"),
        concat!("no ", "longer"),
    ];
    let catalogue = GuideCatalog::new();
    let mut delivered = Vec::new();
    for line in LINES {
        for guide in [desktop(&catalogue, line.lesson), web(&catalogue, line.lesson)] {
            let visible = step(&guide, line.step).for_screen();
            delivered.push(shown(&visible, line.place).to_owned());
        }
    }
    for guide in [desktop(&catalogue, WALKTHROUGH), web(&catalogue, WALKTHROUGH)] {
        delivered.push(step(&guide, WORKING_DESIGN).for_screen().actions[1].clone());
    }
    for guide in [desktop(&catalogue, VERDICT), web(&catalogue, VERDICT)] {
        let badge = step(&guide, "Find the verdict badge").for_screen();
        delivered.extend(badge.actions[1..3].iter().cloned());
        delivered.push(step(&guide, "Open the reasons").for_screen().check);
        delivered.push(step(&guide, "Make the verdict worse").for_screen().why);
        delivered.extend(step(&guide, "Where the limits come from").for_screen().actions);
    }
    let changed = LINES
        .iter()
        .flat_map(|line| [line.desktop, line.web])
        .chain(LAYERS)
        .chain(overlay.iter().map(String::as_str))
        .chain(delivered.iter().map(String::as_str));
    for text in changed {
        for needle in banned {
            assert!(!text.contains(needle), "{needle:?} in {text:?}");
        }
        let telling_of_change = text.split(|c: char| !c.is_alphanumeric()).find(|word| {
            ["new", "now", "yet"]
                .iter()
                .any(|old| word.eq_ignore_ascii_case(old))
        });
        assert_eq!(telling_of_change, None, "{text:?}");
        let lamp = text
            .split(|c: char| !c.is_alphanumeric())
            .find(|word| word.eq_ignore_ascii_case(concat!("u", "v")));
        assert_eq!(lamp, None, "{text:?}");
    }
}
