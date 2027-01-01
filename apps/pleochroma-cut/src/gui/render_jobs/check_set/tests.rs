//! The check set's window-bound state and its labels.

use super::{
    BUSY, HANDLES, Handles, NO_DESIGN, SHOTS, SetEnd, SetScene, Shot, check_label,
    queue_check_set, remembered, stone_measured, told,
};
use crate::{
    EditorModel, MainWindow, RenderJobsModel, ViewportModel,
    bridge::{
        export_thread::SceneSnapshot,
        render_thread::{DesignNames, RenderContext},
    },
    gui::messages::{self, MessageKind, seams::visible_cards},
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_rules::flat;
use slint::{ComponentHandle as _, Model as _};
use std::sync::{Arc, Mutex};

#[test]
fn the_manual_gives_the_label_of_a_check_render() {
    let page = flat(include_str!(
        "../../../../docs/manual/06-materials-and-refractive-index.md"
    ));
    let example = check_label("Round", SHOTS[3], "Quartz");
    assert_eq!(example, "Round · check · tilted 10° · Daylight · Quartz");
    let any = Shot {
        tilted: false,
        preset: "Light Tent",
        light: "‹light›",
    };
    // The manual quotes a pattern with each filled-in part between angle marks.
    let pattern = check_label("‹design›", any, "‹material›").replace("table up", "‹pose›");
    assert_eq!(pattern, "‹design› · check · ‹pose› · ‹light› · ‹material›");
    assert!(page.contains(&format!("\"{pattern}\"")), "{pattern}");
    // One filled-in label is no text of the program, so it stands as code, not as a quote.
    assert!(page.contains(&format!("`{example}`")), "{example}");
    assert!(!page.contains("check · material · pose"));
}

#[test]
fn every_end_of_a_check_set_has_its_kind() {
    assert_eq!(
        told(&SetEnd::Queued(12)),
        ("12 check renders queued.".to_owned(), MessageKind::Success)
    );
    assert_eq!(
        told(&SetEnd::NotStarted("x".into())),
        ("x".to_owned(), MessageKind::Warning)
    );
    assert_eq!(
        told(&SetEnd::Failed("y".into())),
        ("y".to_owned(), MessageKind::Error)
    );
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        assert_eq!(
            queue_check_set(&ui),
            Err(SetEnd::Failed("The render queue is not available.".to_owned()))
        );
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        HANDLES.with_mut(|slot| {
            *slot = Some(Handles {
                render_ctx: Arc::new(Mutex::new(RenderContext::default())),
                settings_store: settings,
            });
        });
        ui.global::<EditorModel>().set_has_design(false);
        assert_eq!(
            queue_check_set(&ui),
            Err(SetEnd::NotStarted(NO_DESIGN.to_owned()))
        );
        ui.global::<EditorModel>().set_has_design(true);
        ui.global::<ViewportModel>().set_shows_editor_design(true);
        BUSY.set(true);
        assert_eq!(
            queue_check_set(&ui),
            Err(SetEnd::NotStarted(
                "The check set is already being queued.".to_owned()
            ))
        );
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_label_ends_with_the_material_for_every_shot() {
    let labels = SHOTS.map(|shot| check_label("Round", shot, "Quartz"));
    assert_eq!(
        labels,
        [
            "Round · check · table up · Light Tent · Quartz",
            "Round · check · table up · Daylight · Quartz",
            "Round · check · tilted 10° · Light Tent · Quartz",
            "Round · check · tilted 10° · Daylight · Quartz",
        ]
    );
}

#[test]
fn a_stone_that_was_not_measured_adds_nothing_and_frees_the_button() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let store = SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        );
        let request = remembered(&ui, &store).expect("the default export choices are valid");
        let taken = SetScene {
            base: SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
                .expect("Diamond resolves"),
            names: DesignNames::default(),
        };
        BUSY.set(true);

        let lost = "The stone could not be measured: x";
        stone_measured(&ui, &request, taken, Err(lost.to_owned()));

        assert!(!BUSY.peek(|busy| *busy));
        let cards = visible_cards();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert!(cards[0].text.contains(lost), "{cards:?}");
        assert_eq!(ui.global::<RenderJobsModel>().get_rows().row_count(), 0);
    });
}

/// Once the window's handles are released, the settings writer has no other
/// owner and its thread ends. Fails on a teardown that keeps a handle: the writer then stays.
#[test]
fn the_settings_writer_ends_after_the_window_state_is_released() {
    let context = Arc::new(Mutex::new(RenderContext::default()));
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let (ended, writer_ended) = std::sync::mpsc::channel();
    let settings = Arc::new(SettingsPersister::spawn_reporting(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
        ended,
    ));
    HANDLES.with_mut(|slot| {
        *slot = Some(Handles {
            render_ctx: context,
            settings_store: Arc::clone(&settings),
        });
    });

    crate::gui::window_local::release_all();

    let last = Arc::into_inner(settings).expect("no handle is left behind");
    assert!(writer_ended.try_recv().is_err(), "control: it still runs");
    drop(last);
    writer_ended
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the settings writer ends");
}

/// Tearing the window down releases the render context and settings the
/// check set kept and clears the busy mark of a set that was still being queued (its picker never
/// answers once the window is gone), so the next window can queue a set. Fails on a teardown that
/// leaves the thread-locals alone.
#[test]
fn releasing_the_window_state_drops_the_handles_and_the_busy_mark() {
    let context = Arc::new(Mutex::new(RenderContext::default()));
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    HANDLES.with_mut(|slot| {
        *slot = Some(Handles {
            render_ctx: Arc::clone(&context),
            settings_store: Arc::clone(&settings),
        });
    });
    BUSY.set(true);
    assert_eq!(Arc::strong_count(&context), 2);

    crate::gui::window_local::release_all();

    assert!(HANDLES.peek(Option::is_none));
    assert!(!BUSY.peek(|busy| *busy));
    assert_eq!(
        Arc::strong_count(&context),
        1,
        "the old context is released"
    );
    assert_eq!(
        Arc::strong_count(&settings),
        1,
        "the old settings are released"
    );
}
