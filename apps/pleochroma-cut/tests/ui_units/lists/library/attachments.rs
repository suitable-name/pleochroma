//! The Files & Downloads place: its file cards and the Make buttons under them.

use super::state;
use pleochroma_cut_ui_units::{
    AccessibleRole, AttachmentsUnit, Calls, CommandModel, EditorModel, ElementHandle, FileItem,
    GuideAllow, GuideModel, GuideStepData, LibraryModel, PreferencesModel, click, exists, find,
    focus_path, holds_focus, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, ModelRc, SharedString, VecModel};

/// The Make buttons of the Advanced interface in their order.
const MAKE: [&str; 6] = [
    "Picture...",
    "Tilt Video...",
    "Cutting Sheet (PDF)...",
    "Edited .asc...",
    ".gcs...",
    "Open Exports Folder",
];

/// The Make buttons of the Simple interface.
const MAKE_SIMPLE: [&str; 5] = [
    "Picture...",
    "Tilt Video...",
    "Cutting Sheet (PDF)...",
    "Edited .asc...",
    "Open Exports Folder",
];

const TILT_HINT: &str = "Open the tilt performance window, where the tilt video is set up and \
                         exported.";

/// A unit in the Advanced interface.
fn advanced() -> AttachmentsUnit {
    let ui = AttachmentsUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    pump(0);
    ui
}

/// Answers the command table: `refused` has a reason, every other command none.
fn answer_commands(ui: &AttachmentsUnit, refused: Option<&'static str>) {
    let commands = ui.global::<CommandModel>();
    commands.on_reason(move |id| {
        if refused == Some(id.as_str()) {
            SharedString::from(format!("Reason of {id}."))
        } else {
            SharedString::new()
        }
    });
    commands.set_ready(true);
    pump(0);
}

fn set_files(ui: &AttachmentsUnit, files: Vec<FileItem>) {
    ui.global::<LibraryModel>()
        .set_current_files(ModelRc::new(VecModel::from(files)));
    pump(0);
}

fn file(id: &str, url: &str) -> FileItem {
    FileItem {
        id: id.into(),
        name: "diagram.gem".into(),
        url: url.into(),
        size_str: "1.0 KB".into(),
    }
}

fn buttons(ui: &AttachmentsUnit, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .collect()
}

/// Presses the second button of `label`, then the first.
fn press_both(ui: &AttachmentsUnit, label: &str) {
    let found = buttons(ui, label);
    assert_eq!(found.len(), 2, "{label}");
    click(&found[1]);
    pump(600);
    click(&found[0]);
    pump(600);
}

/// Fails unless the buttons of `labels` stand in a grid of `per_row` cells that ends in row
/// `rows` and stays on the page of `width`.
#[track_caller]
fn assert_grid(ui: &AttachmentsUnit, labels: &[&str], width: f32, per_row: u16, rows: u16) {
    ui.set_view_w(width);
    pump(0);
    let boxes: Vec<(LogicalPosition, LogicalSize)> = labels
        .iter()
        .map(|&label| {
            let button = find(ui, AccessibleRole::Button, label);
            (button.absolute_position(), button.size())
        })
        .collect();
    let first = boxes[0].0;
    for (at, (label, &(position, size))) in (0_u16..).zip(labels.iter().zip(&boxes)) {
        let x = f32::from(at % per_row).mul_add(208.0, first.x);
        let y = f32::from(at / per_row).mul_add(40.0, first.y);
        assert!((position.x - x).abs() < 0.5, "{width} {label}: x {}", position.x);
        assert!((position.y - y).abs() < 0.5, "{width} {label}: y {}", position.y);
        assert!((size.width - 200.0).abs() < 0.5, "{width} {label}: {}", size.width);
        assert!(position.x + size.width <= width - 29.5, "{width} {label}");
    }
    let lowest = boxes.iter().map(|&(position, _)| position.y).fold(first.y, f32::max);
    let expected = f32::from(rows - 1).mul_add(40.0, first.y);
    assert!((lowest - expected).abs() < 0.5, "{width}: {lowest} {expected}");
}

#[test]
fn every_make_button_is_on_the_page() {
    on_ui_thread(|| {
        let ui = advanced();
        for (width, per_row, rows) in [
            (1240.0, 5, 2),
            (660.0, 3, 2),
            (659.0, 2, 3),
            (580.0, 2, 3),
            (300.0, 1, 6),
        ] {
            assert_grid(&ui, &MAKE, width, per_row, rows);
        }

        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert_grid(&ui, &MAKE_SIMPLE, 580.0, 2, 3);
        assert!(!exists(&ui, ".gcs..."));
    });
}

#[test]
fn the_make_buttons_are_walked_in_their_order() {
    on_ui_thread(|| {
        let ui = advanced();
        let editor = ui.global::<EditorModel>();
        editor.set_enabled(true);
        editor.set_has_design(true);
        answer_commands(&ui, None);
        ui.set_view_w(580.0);
        pump(0);

        for _ in 0..20 {
            if holds_focus(&ui, "AttachmentsView::make-picture") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(
            holds_focus(&ui, "AttachmentsView::make-picture"),
            "{:?}",
            focus_path(&ui)
        );
        for name in ["video", "sheet", "asc", "gcs", "folder"] {
            keys(&ui, "Tab");
            let id = format!("AttachmentsView::make-{name}");
            assert!(holds_focus(&ui, &id), "{id}: {:?}", focus_path(&ui));
        }
    });
}

#[test]
fn a_long_design_name_gives_way() {
    on_ui_thread(|| {
        let ui = advanced();
        let name = "A".repeat(80);
        let editor = ui.global::<EditorModel>();
        editor.set_design_label(name.as_str().into());
        editor.set_enabled(true);
        editor.set_has_design(true);
        let heading = format!("MADE FROM THE OPEN DESIGN: {name}");

        for width in [1240.0, 300.0] {
            ui.set_view_w(width);
            pump(0);
            let title = ElementHandle::find_by_accessible_label(&ui, &heading)
                .next()
                .expect("the heading names the design in full");
            let right = title.absolute_position().x + title.size().width;
            assert!(right <= width - 29.5, "{width}: {right}");
        }
        assert_grid(&ui, &MAKE, 300.0, 1, 6);
    });
}

#[test]
fn each_card_sends_its_own_file() {
    on_ui_thread(|| {
        let ui = AttachmentsUnit::new().expect("the unit is built");
        set_files(
            &ui,
            vec![
                file("11", "https://a.test/1"),
                file("12", "https://a.test/2"),
            ],
        );
        let library = ui.global::<LibraryModel>();
        let saved = Calls::<SharedString>::default();
        library.on_export_file(saved.sink());
        let opened = Calls::<SharedString>::default();
        library.on_open_file_link(opened.sink());
        let copied = Calls::<SharedString>::default();
        library.on_copy_text(copied.sink());

        press_both(&ui, "Save a Copy...");
        press_both(&ui, "Open");
        press_both(&ui, "Copy URL");

        let ids = [SharedString::from("12"), SharedString::from("11")];
        assert_eq!(saved.take(), ids);
        assert_eq!(opened.take(), ids);
        assert_eq!(
            copied.take(),
            [
                SharedString::from("https://a.test/2"),
                SharedString::from("https://a.test/1")
            ]
        );
    });
}

#[test]
fn a_file_without_a_link_has_nothing_to_open() {
    on_ui_thread(|| {
        let ui = AttachmentsUnit::new().expect("the unit is built");
        set_files(&ui, vec![file("11", "")]);
        let library = ui.global::<LibraryModel>();
        let saved = Calls::<SharedString>::default();
        library.on_export_file(saved.sink());
        let opened = Calls::<SharedString>::default();
        library.on_open_file_link(opened.sink());
        let copied = Calls::<SharedString>::default();
        library.on_copy_text(copied.sink());

        for label in ["Open", "Copy URL"] {
            let button = find(&ui, AccessibleRole::Button, label);
            assert_eq!(button.accessible_enabled(), Some(false), "{label}");
            click(&button);
            pump(600);
        }
        let save = find(&ui, AccessibleRole::Button, "Save a Copy...");
        assert_eq!(save.accessible_enabled(), Some(true));
        click(&save);

        assert_eq!(saved.take(), [SharedString::from("11")]);
        assert_eq!(opened.take(), [] as [SharedString; 0]);
        assert_eq!(copied.take(), [] as [SharedString; 0]);
    });
}

/// A command button of the place: what it is called, its command and what it says it does.
struct Command {
    label: &'static str,
    id: &'static str,
    hint: &'static str,
}

const COMMAND_BUTTONS: [Command; 4] = [
    Command {
        label: "Picture...",
        id: "tools.export_render",
        hint: "Render a picture of the design and save it.",
    },
    Command {
        label: "Cutting Sheet (PDF)...",
        id: "file.export_cutting_sheet_pdf",
        hint: "Write the one-page cutting sheet of the open design as a PDF, ready to print.",
    },
    Command {
        label: "Edited .asc...",
        id: "file.export_asc",
        hint: "Write the design as edited to an .asc file. Your library is not updated.",
    },
    Command {
        label: ".gcs...",
        id: "file.export_gcs",
        hint: "Write the open design as a Gem Cut Studio file.",
    },
];

#[test]
fn a_dimmed_make_button_gives_the_true_reason() {
    on_ui_thread(|| {
        for Command { label, id, hint } in COMMAND_BUTTONS {
            for refused in [true, false] {
                let ui = advanced();
                answer_commands(&ui, refused.then_some(id));
                let run = Calls::<SharedString>::default();
                ui.global::<CommandModel>().on_run(run.sink());

                let button = find(&ui, AccessibleRole::Button, label);
                let said = if refused {
                    format!("Reason of {id}.")
                } else {
                    hint.to_owned()
                };
                assert_eq!(state(&button), (Some(!refused), Some(said)), "{label}");
                click(&button);

                let calls = if refused {
                    Vec::new()
                } else {
                    vec![SharedString::from(id)]
                };
                assert_eq!(run.take(), calls, "{label}");
            }
        }
    });
}

/// A running lesson whose one step allows nothing.
fn set_lesson(ui: &AttachmentsUnit, running: bool) {
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData {
        allow: GuideAllow::default(),
        ..GuideStepData::default()
    }])));
    guide.set_open(running);
    pump(0);
}

#[test]
fn a_lesson_locks_the_tilt_video_with_its_own_words() {
    on_ui_thread(|| {
        let ui = advanced();
        set_lesson(&ui, true);
        let locked = ui.global::<GuideModel>().get_locked_hint().to_string();
        let button = find(&ui, AccessibleRole::Button, "Tilt Video...");
        assert_eq!(state(&button), (Some(false), Some(locked)));

        set_lesson(&ui, false);
        let button = find(&ui, AccessibleRole::Button, "Tilt Video...");
        assert_eq!(state(&button), (Some(true), Some(TILT_HINT.to_owned())));
    });
}

#[test]
fn the_heading_names_the_open_design_during_a_lesson() {
    const NAMED: &str = "MADE FROM THE OPEN DESIGN: Round";
    const UNNAMED: &str = "MADE FROM THE OPEN DESIGN";
    on_ui_thread(|| {
        let ui = advanced();
        let editor = ui.global::<EditorModel>();
        editor.set_design_label("Round".into());
        for (enabled, has_design, locked, heading) in [
            (true, true, false, NAMED),
            (true, true, true, NAMED),
            (true, false, false, UNNAMED),
            (false, true, false, UNNAMED),
        ] {
            editor.set_enabled(enabled);
            editor.set_has_design(has_design);
            set_lesson(&ui, locked);
            let shown = ElementHandle::find_by_accessible_label(&ui, heading).count();
            assert_eq!(shown, 1, "{enabled} {has_design} {locked}: {heading}");
        }
    });
}

#[test]
fn the_files_place_speaks_of_designs_and_of_no_hidden_folder() {
    on_ui_thread(|| {
        let ui = AttachmentsUnit::new().expect("the unit is built");
        pump(0);
        assert!(exists(&ui, "No files or GemCAD data attached to this design"));
    });
}
