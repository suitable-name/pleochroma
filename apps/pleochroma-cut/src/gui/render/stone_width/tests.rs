use super::{job_width_note, library_width_note, push_shown_width};
use crate::{MainWindow, SettingsModel};
use pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM;
use slint::ComponentHandle;

fn default_sentence() -> String {
    format!(
        "{PHYSICS_DEFAULT_STONE_WIDTH_MM} mm, the default for a library design. Open the design for editing to set its width."
    )
}

fn file_sentence(width: &str) -> String {
    format!("{width} mm, from the design file. Open the design for editing to change it.")
}

const NO_JOB_WIDTH: &str = "The job does not say how wide the stone is.";

#[test]
fn the_size_line_names_the_files_width_or_the_default() {
    let named: [(f32, &str); 4] = [(9.0, "9"), (6.35, "6.35"), (6.3456, "6.35"), (6.3, "6.3")];
    for (width, text) in named {
        assert_eq!(library_width_note(width), file_sentence(text), "{width}");
    }
    for width in [0.004, 0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(library_width_note(width), default_sentence(), "{width}");
    }

    assert_eq!(job_width_note(9.0), "9 mm, from the job.");
    assert_eq!(job_width_note(12.5), "12.5 mm, from the job.");
    for width in [0.0, -1.0, f32::NAN] {
        assert_eq!(job_width_note(width), NO_JOB_WIDTH, "{width}");
    }
}

/// Both sentences follow one push.
#[test]
fn the_two_sentences_are_written_together() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let settings = ui.global::<SettingsModel>();

        push_shown_width(&ui, 9.0);
        assert_eq!(settings.get_library_width_note().as_str(), file_sentence("9"));
        assert_eq!(settings.get_job_width_note().as_str(), "9 mm, from the job.");

        push_shown_width(&ui, 0.0);
        assert_eq!(settings.get_library_width_note().as_str(), default_sentence());
        assert_eq!(settings.get_job_width_note().as_str(), NO_JOB_WIDTH);
    });
}
