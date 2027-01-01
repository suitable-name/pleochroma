//! What the dialog does when the job rendered further and the save would start it over.

use super::{
    super::{AfterSave, SaveAnswer, SaveOutcome, after_save, land_save, refresh},
    open,
};
use crate::{
    JobEditModel, MainWindow,
    gui::{
        render_jobs::edit::{
            seed::SESSION,
            tests_save::{db, store, video_job},
        },
        window_local,
    },
};
use pleochroma_render_jobs::state::JobState;
use pleochroma_vault::db::sqlite::{ExpectedRow, RenderJobState};
use slint::ComponentHandle as _;
use std::sync::Mutex;

const TWO_FRAMES: &str = "This job has 2 finished frames now. Save Changes again to render it \
                          from the start.";

const fn row(state: RenderJobState, frames_done: u32) -> ExpectedRow {
    ExpectedRow {
        state,
        frames_done,
        revision: 1,
    }
}

fn progressed(row: &ExpectedRow) -> SaveAnswer {
    SaveAnswer {
        outcome: SaveOutcome::Progressed(row.clone()),
        notice: None,
        taken: None,
    }
}

#[test]
fn the_dialog_says_how_far_the_job_came() {
    let cases = [
        (
            row(RenderJobState::Done, 3),
            "This job was finished while you were editing. Save Changes again to render it from \
             the start.",
        ),
        (
            row(RenderJobState::Paused, 12),
            "This job has 12 finished frames now. Save Changes again to render it from the \
             start.",
        ),
        (
            row(RenderJobState::Paused, 1),
            "This job has 1 finished frame now. Save Changes again to render it from the start.",
        ),
    ];
    for (row, text) in cases {
        assert_eq!(
            after_save(3, &progressed(&row), true),
            AfterSave::Progressed {
                row: row.clone(),
                text: text.to_owned(),
            }
        );
    }
    assert_eq!(
        after_save(3, &progressed(&row(RenderJobState::Paused, 12)), false),
        AfterSave::Tell {
            text: "Job 3 was not saved: it rendered meanwhile, and the change starts it over."
                .to_owned(),
            warn: true,
        }
    );
}

#[test]
fn a_saved_edit_after_progress_goes_through_at_the_second_press() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let library = db();
        let id = store(&library, &video_job("frames/clip"));
        let library = Mutex::new(library);
        open(&ui, &library, id);
        let model = ui.global::<JobEditModel>();
        model.set_size_preset(2);
        model.set_custom_width(640);
        // A video takes no side under 128 pixels, and the fixture is 16 high.
        model.set_custom_height(480);
        let generation = SESSION
            .with(|cell| cell.as_ref().map(|seed| seed.generation))
            .expect("a dialog is open");
        let now = row(RenderJobState::Paused, 2);

        land_save(&ui, id, generation, &progressed(&now));

        let footer = "Paused job: the size changed, so it renders from the start.";
        assert!(model.get_open());
        assert_eq!(model.get_message(), TWO_FRAMES);
        assert_eq!(model.get_footer_text(), footer);
        let seeded = SESSION.with(|cell| {
            cell.as_ref()
                .map(|seed| (seed.expected.clone(), seed.state))
        });
        assert_eq!(seeded, Some((now, JobState::Paused)));
        assert_eq!(model.get_custom_width(), 640);

        refresh(&ui);
        assert_eq!(model.get_message(), "");
        assert_eq!(model.get_footer_text(), footer);
        window_local::release_all();
    });
}
