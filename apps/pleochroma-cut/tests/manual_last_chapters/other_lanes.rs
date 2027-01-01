//! Sentences of the chapters on render jobs, custom materials and surface finish, each compared
//! with the program it describes.

use std::collections::BTreeSet;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_test_support::{
    app_source::{parts, source},
    markdown::Page,
};
use pleochroma_editor::color_pattern::{
    model::{default_shape, size_spec},
    zone_rows::ShapeKind,
};
use pleochroma_editor::guide::GuideCatalog;
use pleochroma_editor::material_editor::{
    birefringence_label,
    dispersion::{AxisRay, ModelKind, axis_copy_options},
};
use pleochroma_render_jobs::{
    LocalEngines,
    script::{
        RemoteArgs, ScriptCommand, ScriptFlavor, ScriptJob, ScriptSettings, script_text,
    },
};
use pleochroma_rules::{SlintTree, flat};

/// The built-in materials `row` names; a longer name is taken first, so that a shorter one is
/// not seen inside it.
fn materials_named(row: &str) -> BTreeSet<String> {
    let mut names: Vec<&str> = GemMaterial::built_in()
        .iter()
        .map(|material| material.name.as_str())
        .collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut rest = row.to_owned();
    let mut found = BTreeSet::new();
    for name in names {
        if rest.contains(name) {
            rest = rest.replace(name, " ");
            found.insert(name.to_owned());
        }
    }
    found
}

/// The materials the Copy From lists of `ray` offer, over every model.
fn materials_offered(ray: AxisRay) -> BTreeSet<String> {
    ModelKind::ALL
        .into_iter()
        .flat_map(|kind| axis_copy_options(ray, kind).into_iter().skip(1))
        .collect()
}

/// Chapter 29's table of the curves names exactly the materials whose curves can be copied.
#[test]
fn the_chapter_names_only_curves_that_can_be_copied() {
    let section =
        Page::topic("29-custom-materials-and-color-patterns#curves-for-the-extraordinary-ray");
    let row = |from: &str, to: &str| {
        let (_, rest) = section.split_once(from).expect("the row starts");
        let (row, _) = rest.split_once(to).expect("the row ends");
        row.to_owned()
    };
    let extraordinary = materials_named(&row("| Extraordinary ray", "| Alpha and gamma rays"));
    let biaxial = materials_named(&row("| Alpha and gamma rays", "| One constant offset"));

    assert_eq!(extraordinary, materials_offered(AxisRay::Extraordinary));
    assert_eq!(biaxial, materials_offered(AxisRay::Alpha));
    assert_eq!(biaxial, materials_offered(AxisRay::Gamma));
    assert_eq!((extraordinary.len(), biaxial.len()), (9, 3));
    assert!(section.contains("with **Copy From**"), "{section}");
}

/// Chapter 23 says that no later stop turns a cancelled job into a paused one.
#[test]
fn the_manual_says_that_cancel_is_final() {
    let section = Page::topic("23-render-jobs#starting-and-pausing-the-queue");
    assert!(
        section.contains(
            "Cancel is final: Pause Queue or closing the program afterwards does not turn the \
             job into a paused one."
        ),
        "{section}"
    );
}

/// Chapter 23 says at Delete and at Clear Finished that an empty video folder goes with its job.
#[test]
fn the_manual_says_that_an_empty_folder_goes_with_its_job() {
    let section = flat(&Page::topic(
        "23-render-jobs#starting-and-pausing-the-queue",
    ));
    let sentence = "An empty folder that was made for a video that never rendered goes with its job.";
    assert_eq!(section.matches(sentence).count(), 2, "{section}");
    assert!(
        section.contains("never delete pictures, videos or frames"),
        "{section}"
    );
}

/// Chapter 23 says that the Solid view leaves a job's renderer as it is.
#[test]
fn the_manual_says_what_the_solid_view_keeps() {
    let section = Page::topic("23-render-jobs#load-job-view");
    assert!(
        section.contains("In the **Solid** view the job keeps its renderer."),
        "{section}"
    );
}

/// Chapter 23 says that an update takes the view's bounces and keeps the job's size.
#[test]
fn the_manual_says_what_an_update_keeps() {
    let section = Page::topic("23-render-jobs#load-job-view");
    assert!(
        section.contains("at the job's size, with the bounces of the view"),
        "{section}"
    );
    assert!(!section.contains("bounce limit"), "{section}");
}

/// Chapter 23 lists what an update takes from the view, and names the way to change the material.
#[test]
fn an_update_names_what_it_takes_from_the_view() {
    let text = flat(&Page::topic("23-render-jobs#load-job-view"));
    assert!(
        text.contains(
            "the stone, camera, lighting, color, material effects and renderer become what you \
             see now"
        ),
        "{text}"
    );
    assert!(
        text.contains("The material itself is changed with **Edit...** (see \"Changing the Material\")."),
        "{text}"
    );
    assert!(!text.contains("lighting, material and renderer"), "{text}");
}

/// Chapter 29's field table names the two pairs of indices the birefringence lies between.
#[test]
fn the_field_table_names_both_differences() {
    let chapter = Page::topic("29-custom-materials-and-color-patterns");
    let inner = |character: i32| {
        birefringence_label(character)
            .split_once('(')
            .and_then(|(_, rest)| rest.split_once(')'))
            .map(|(inner, _)| inner)
            .expect("the label states a difference")
    };
    let row = format!(
        "Birefringence ({}; {} for a two-axis material)",
        inner(1),
        inner(3)
    );
    assert!(chapter.contains(&row), "{row:?}: {chapter}");
}

/// The Render Jobs chapter sends the reader to the menu that sets a coordinator up.
#[test]
fn the_jobs_chapter_names_the_menu_of_the_coordinator() {
    let section = Page::topic("23-render-jobs#compute-for-many-jobs-at-once");
    assert!(
        section.contains(
            "are dimmed while no coordinator is set up (**File > Remote Rendering...**)"
        ),
        "{section}"
    );
    assert!(!section.contains("in Settings"), "{section}");
}

#[test]
fn the_jobs_chapter_agrees_with_itself_about_remote_only() {
    let limitations = Page::topic("23-render-jobs#limitations");
    assert!(limitations.contains("a **Remote Only** job fails with a message"));
    assert!(!limitations.contains("If it is gone, the job renders on this computer"));

    let keeps = Page::topic("23-render-jobs#what-a-job-keeps");
    assert!(keeps.contains("The job does not freeze the coordinator"));
    assert!(!keeps.contains("read from Settings"));

    let change = Page::topic("23-render-jobs#what-you-can-change");
    assert!(change.contains("a line says what the job's choice means"));
    assert!(!change.contains("The remote is not reachable now"));
}

/// A stopped copy run leaves the dialog with what is left to do, and the chapter says so.
#[test]
fn the_manual_says_what_a_stopped_copy_leaves() {
    let section = Page::topic("23-render-jobs#copy-to-materials");
    assert!(
        section.contains(
            "the copies before it stay in the queue and lose their tick; the dialog keeps the others ticked and says why."
        ),
        "{section}"
    );
}

/// The chapter names the choices of "Render On" as the section draws them.
#[test]
fn the_manual_names_the_script_choices() {
    let section = source("ui/components/render_jobs/script_export_section.slint");
    let tree = SlintTree::new(&section);
    let labels: Vec<String> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.kind == "SegmentPill")
        .filter(|(id, _)| {
            tree.descendants(*id).into_iter().any(|child| {
                tree.blocks()[child].handler && tree.text(child).contains("script_target_index")
            })
        })
        .filter_map(|(id, _)| {
            tree.bindings(id)
                .into_iter()
                .find(|binding| binding.name == "text")
        })
        .map(|binding| binding.value.trim_matches('"').to_owned())
        .collect();
    assert_eq!(labels.len(), 3, "{labels:?}");

    let page = Page::topic("23-render-jobs#exporting-a-script");
    for label in &labels {
        assert!(page.contains(&format!("**{label}**")), "{label}");
    }
    assert!(page.contains("a line under the choices shows the coordinator's address"));
}

/// The words a script can pass behind `--compute`: without a coordinator, with one, and with
/// the coordinator only.
fn compute_words() -> [String; 3] {
    let jobs = [ScriptJob {
        command: ScriptCommand::Render,
        job_file: "jobs/01-stone.job.json".to_owned(),
        label: "Stone".to_owned(),
    }];
    let text_for = |remote: Option<bool>| {
        let settings = ScriptSettings {
            engines: LocalEngines::Cpu,
            remote: remote.map(|remote_only| RemoteArgs {
                address: "render-box.local:7878".to_owned(),
                cert_dir: "certs".to_owned(),
                remote_only,
            }),
            header_note: String::new(),
        };
        script_text(ScriptFlavor::Sh, &jobs, &settings).expect("the script writes")
    };
    let local = text_for(None)
        .lines()
        .filter(|line| !line.contains("--remote"))
        .find_map(|line| line.split_once("--compute ").map(|(_, word)| word.to_owned()))
        .expect("the branch without a coordinator names a target");
    let variable = |remote_only| {
        text_for(Some(remote_only))
            .lines()
            .find_map(|line| line.strip_prefix("COMPUTE='")?.strip_suffix('\''))
            .expect("the settings name a target")
            .to_owned()
    };
    [local, variable(false), variable(true)]
}

/// The row "Render On" names each word that a script can pass.
#[test]
fn the_script_table_names_the_compute_words_of_the_script() {
    let page = Page::topic("23-render-jobs#exporting-a-script");
    for word in compute_words() {
        assert!(page.contains(&format!("`--compute {word}`")), "{word}: {page}");
    }
    assert!(page.contains("whatever each job chose"), "{page}");
}

/// The chapter and the lesson say what Restart does, and the table of "What Saving Does" says
/// when the earlier frames of a video go.
#[test]
fn the_texts_about_restart_are_true() {
    let throws = "throws the finished frames of a video away";
    let keeps = Page::topic("23-render-jobs#what-pausing-keeps");
    assert!(keeps.contains(throws), "{keeps}");
    let catalog = GuideCatalog::new();
    let step = catalog
        .all()
        .iter()
        .find(|guide| guide.id == "output-render-jobs-queue")
        .and_then(|guide| guide.steps.iter().find(|step| step.title == "What pausing keeps"))
        .expect("the lesson's step");
    assert!(flat(&step.why).contains(throws), "{}", step.why);

    let saving = Page::topic("23-render-jobs#what-saving-does");
    for sentence in [
        "its earlier frames are deleted when it does",
        "the earlier PNG frames of a video are deleted when it renders",
    ] {
        assert!(saving.contains(sentence), "{sentence:?}: {saving}");
    }
}

/// The chapter quotes only what the renderer row of Edit Render Job draws.
#[test]
fn the_manual_describes_the_renderer_row() {
    let change = Page::topic("23-render-jobs#what-you-can-change");
    assert!(change.contains("The **Renderer** row names it"), "{change}");
    assert!(change.contains("\"fixed for this job\""), "{change}");
    assert!(!change.contains("Renderer Path-Traced"), "{change}");
}

#[test]
fn the_manual_says_a_job_keeps_its_number() {
    let window = Page::topic("23-render-jobs#the-render-jobs-window");
    for sentence in [
        "A job gets its number when it is added and keeps it; a number is not given again after its job is deleted.",
        "The jobs render in the order of the list, not of their numbers.",
    ] {
        assert!(window.contains(sentence), "{sentence}");
    }
}

/// The chapter and the card agree on which layer Alt+Up and Alt+Down move.
#[test]
fn the_manual_says_which_layer_the_keys_move() {
    let page = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    assert!(
        page.contains("press Alt+Up or Alt+Down on a focused card"),
        "{page}"
    );
    let file = source("ui/components/color_pattern/zone_list.slint");
    let tree = SlintTree::new(&file);
    let card = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("PatternLayerCard"))
        .expect("the card component");
    let text = tree.text(card);
    for needle in [
        "Key.UpArrow",
        "Key.DownArrow",
        "Alt+Up and Alt+Down move the layer.",
        "Drag to move this layer up or down the list. Alt+Up and Alt+Down on the card do the same.",
        "Alt+Up on the card does the same.",
        "Alt+Down on the card does the same.",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
}

/// The picker's section quotes the sentence the row shows while a solve runs.
#[test]
fn the_manual_quotes_the_sentence_of_the_picker() {
    let page = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    let sentence = "Working out the color in the stone.";
    let picker = source("src/gui/color_pattern/picker.rs");
    assert!(
        picker
            .literals()
            .iter()
            .any(|literal| literal.text.starts_with(sentence)),
        "the picker no longer says it"
    );
    assert!(page.contains(&format!("says \"{sentence}\"")), "{page}");
    assert!(!page.contains("says \"Solving...\""), "{page}");
}

#[test]
fn the_manual_says_when_tilt_and_turn_show() {
    let page = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    assert!(
        page.contains(
            "**Custom** shows two sliders, **Tilt** and **Turn**, for a direction of your own. The Advanced interface always shows both numbers."
        ),
        "{page}"
    );
    assert!(!page.contains("small readouts"), "{page}");
}

/// The slider of a layer is named after its shape, so the lesson names none by a fixed word.
#[test]
fn the_pattern_lesson_names_no_size_slider() {
    let lesson = source("../../crates/pleochroma-editor/src/guide/tutorials/viewing/render.rs");
    let literals = lesson.literals();
    assert!(
        literals
            .iter()
            .any(|literal| literal.text.contains("move the slider under its colors")),
        "the lesson no longer moves the slider of the core"
    );
    assert!(
        literals
            .iter()
            .all(|literal| !literal.text.contains("Size slider")),
        "the lesson names a Size slider"
    );
}

/// The chapter uses the names the shared rule gives the Simple slider and the handles.
#[test]
fn the_manual_names_the_measures_of_the_simple_slider() {
    let page = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    for kind in ShapeKind::ALL {
        let label = size_spec(&default_shape(kind), true, 7.0)
            .expect("every shape of the menu has a slider")
            .label;
        assert!(page.contains(&format!("**{label}**")), "{label}");
    }
    for sentence in [
        "In the Simple interface one slider sets the main measure of the shape: **Radius**, **Thickness**, **Position** or **Angle**.",
        "(\"Radius 22 %\", \"Offset X 3 %\", \"Start Angle 15\u{b0}\"",
    ] {
        assert!(page.contains(sentence), "{sentence:?}: {page}");
    }
    for old in ["Size 22 %", "Width 2.4 mm"] {
        assert!(!page.contains(old), "{old}: {page}");
    }
}

#[test]
fn the_manual_says_that_a_preset_is_deleted_after_a_question() {
    let section = Page::topic("29-custom-materials-and-color-patterns#the-color-pattern-editor");
    assert!(
        section.contains(
            "Hover a preset to show a small cross that deletes it from the list, after a question."
        ),
        "{section}"
    );
}

/// The section of the variants says what each button of a saved row does.
#[test]
fn the_variant_buttons_are_described_as_they_work() {
    let section = Page::topic(
        "29-custom-materials-and-color-patterns#color-variants-in-the-material-editor",
    );
    for sentence in [
        "turns the row into a name field",
        "asks in the row before it deletes: **Delete** or **Keep**",
    ] {
        assert!(section.contains(sentence), "{sentence:?}: {section}");
    }
    assert!(!section.contains("asks twice"), "{section}");

    let literals = source("ui/components/material_editor/color_variants_section.slint").literals();
    for label in [
        "Delete",
        "Keep",
        "Rename",
        "Save",
        "Cancel",
        "Delete this variant for good?",
    ] {
        assert!(literals.iter().any(|literal| literal.text == label), "{label}");
    }
}

/// Chapter 29 and the two tooltips say what the model list of the coefficients does.
#[test]
fn the_chapter_says_that_a_model_keeps_its_numbers() {
    let chapter = Page::topic("29-custom-materials-and-color-patterns");
    assert!(
        chapter.contains("Go back to a model, and the numbers you typed there are back."),
        "{chapter}"
    );
    assert!(!chapter.contains("starts its fields empty"), "{chapter}");
    for path in [
        "ui/components/material_editor/dispersion_coefficients.slint",
        "ui/components/material_editor/axis_curves.slint",
    ] {
        let code = flat(&source(path).code_and_strings());
        assert!(code.contains("Each model keeps its own numbers."), "{path}");
        assert!(!code.contains("clears the"), "{path}");
    }
}

/// Chapter 23 says that only an edit of the job refuses a save, not a start or a stop of it.
#[test]
fn the_manual_says_when_a_save_is_refused() {
    let buttons = flat(&Page::topic("23-render-jobs#the-buttons"));
    for sentence in [
        "If the job was edited elsewhere while the dialog was open, nothing is saved",
        "A job that only started or stopped meanwhile can be saved",
    ] {
        assert!(buttons.contains(sentence), "{sentence:?}: {buttons}");
    }
    assert!(
        !buttons.contains("it started, or it was edited elsewhere"),
        "{buttons}"
    );

    let saving = flat(&Page::topic("23-render-jobs#what-saving-does"));
    assert!(saving.contains("Job when you save"), "{saving}");
    assert!(!saving.contains("Job when opened"), "{saving}");
    assert!(
        !saving.contains("it started, or it was edited elsewhere"),
        "{saving}"
    );
}

/// Chapter 23 names the line of the place a job writes to by the caption the dialog draws.
#[test]
fn the_manual_says_what_the_saves_to_line_shows() {
    let literals: Vec<_> = parts("ui/components/render_jobs/job_edit_dialog.slint")
        .iter()
        .flat_map(pleochroma_rules::SourceText::literals)
        .collect();
    assert!(
        literals
            .iter()
            .any(|literal| literal.text.starts_with("Saves to: "))
    );
    let section = Page::topic("23-render-jobs#the-buttons");
    for sentence in [
        "The line **Saves to** names the file or folder the job will write.",
        "the message says so",
    ] {
        assert!(section.contains(sentence), "{sentence:?}: {section}");
    }
}

/// Chapter 23 states when the tilt curves of an edited video are measured.
#[test]
fn the_manual_says_when_curves_are_measured() {
    let section = Page::topic("23-render-jobs#what-you-can-change");
    for sentence in [
        "When the overlay is on and the material or the axes change, the dialog measures the tilt curves",
        "a job whose curves are out of date measures them when it renders.",
    ] {
        assert!(section.contains(sentence), "{sentence:?}: {section}");
    }
}

/// Chapter 23 states when an update from the view measures the curves again.
#[test]
fn the_manual_says_when_an_update_measures_the_curves() {
    let section = Page::topic("23-render-jobs#load-job-view");
    let sentence = "It measures the curves of the overlay again when the stone or its material changed.";
    assert!(section.contains(sentence), "{section}");
    assert!(
        !section.contains("measures the curves again when the overlay is on"),
        "{section}"
    );
}

/// Chapter 29 says when coefficients typed earlier are shown again.
#[test]
fn the_chapter_says_when_old_coefficients_come_back() {
    let chapter = Page::topic("29-custom-materials-and-color-patterns");
    for sentence in [
        "Coefficients you typed before come back while the sliders still stand where you left them.",
        "Curves you typed before come back while those numbers are unchanged.",
    ] {
        assert!(chapter.contains(sentence), "{sentence:?}: {chapter}");
    }
    assert!(!chapter.contains("the first time starts from"), "{chapter}");
}

/// Chapter 29 says when the "Keep" swatch is there.
#[test]
fn the_chapter_says_when_keep_appears() {
    let section = Page::topic("29-custom-materials-and-color-patterns#body-color");
    assert!(
        section.contains(
            "**Keep** appears when the material has a color that matches none of them: the color \
             it was saved with, or the one you picked last."
        ),
        "{section}"
    );
}

/// Chapter 25 opens the rule of one design from its card's menu and closes it with Done.
#[test]
fn the_axis_chapter_opens_the_design_rule_from_the_menu() {
    let section = Page::topic("25-crystal-axis#overriding-the-planner");
    for sentence in ["**Orientation Rule...**", "**Done** closes it"] {
        assert!(section.contains(sentence), "{sentence:?}: {section}");
    }
    assert!(
        !section.contains("Its rule appears under the stone rows"),
        "{section}"
    );
    for (path, shown) in [
        (
            "ui/components/rough_planner/result_card.slint",
            "Orientation Rule...",
        ),
        ("ui/components/rough_planner/stone_rows.slint", "Done"),
    ] {
        let literals = source(path).literals();
        assert!(
            literals.iter().any(|literal| literal.text == shown),
            "{path}: {shown}"
        );
    }
}

/// Chapter 26 states the rule that keeps the machine and its sweep on the lap.
#[test]
fn the_manual_says_that_the_machine_stays_on_its_lap() {
    let page = Page::topic("26-surface-finish#the-settings");
    let (mast, radii) = pleochroma_editor::surface_finish::within_lap(50.0, 150.0, [40.0, 80.0]);
    assert_eq!(mast.to_bits(), 50.0_f32.to_bits());
    assert_eq!(
        radii.map(f32::to_bits),
        [40.0_f32, 50.0].map(f32::to_bits)
    );
    for sentence in [
        "but never beyond the lap radius",
        "Both radii end at the lap radius: on a smaller lap a custom sweep shrinks with it.",
    ] {
        assert!(page.contains(sentence), "{sentence:?} is missing: {page}");
    }
}
