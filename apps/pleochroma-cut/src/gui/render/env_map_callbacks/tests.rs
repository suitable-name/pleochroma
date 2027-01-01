//! Tests of the HDR map row: what counts as a map choice.

use super::{
    TurnedMap, apply_map, drop_map, hdr_picker_request, load_map_for_view, picked_map,
    setup_environment_map_callbacks, turn_for,
};
use crate::{
    MainWindow, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        pickers::existing_folder,
        render::{
            design_lighting::{
                Arrival, MapLine, hold_for_job_view, last_map_path, remember_map_path,
                setup_design_lighting_callbacks, show_map_line, shown_map_line,
            },
            map_choice::MapChoice,
        },
        render_jobs::view::session,
        window_release::release_window_state,
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
};

fn map() -> Arc<EnvironmentMap> {
    Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
}

/// A main window with the HDR map row wired; `folder` holds its settings file.
fn wired(folder: &Path) -> (MainWindow, Arc<Mutex<RenderContext>>, Arc<SettingsPersister>) {
    let ui = MainWindow::new().expect("the window is built");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let store = Arc::new(SettingsPersister::spawn(
        folder.join("settings.toml"),
        SettingsFile::default(),
    ));
    setup_environment_map_callbacks(&ui, &ctx, &store);
    (ui, ctx, store)
}

/// Lands `choice` and returns what its answer was told, if it ran.
fn landed(ui: &MainWindow, choice: MapChoice) -> Option<Arrival> {
    let landed = Rc::new(Cell::new(None));
    let sink = Rc::clone(&landed);
    choice.land(ui, move |_, arrival| sink.set(Some(arrival)));
    landed.get()
}

#[test]
fn a_cancelled_choose_keeps_the_map_on_its_way() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _ctx, _store) = wired(folder.path());
        let choice = MapChoice::take();

        crate::gui::pickers::set_test_pick_answer(None);
        ui.global::<ViewportModel>().invoke_env_map_choose();

        assert_eq!(landed(&ui, choice), Some(Arrival::Newest));
        assert_eq!(last_map_path(), "");
    });
}

#[test]
fn a_refused_load_keeps_the_accepted_one() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store) = wired(folder.path());
        RenderContext::lock(&ctx).set_env_map(map(), "C:/a.hdr");
        let choice = MapChoice::take();

        load_map_for_view(&ui, &ctx, &store, "C:/none.hdr");

        assert_eq!(
            ui.get_toast_message(),
            "The HDR map could not be loaded: the program is closing."
        );
        assert_eq!(ui.get_toast_type(), "warning");
        assert_eq!(landed(&ui, choice), Some(Arrival::Newest));
        assert_eq!(store.snapshot().settings.env_map_path, "");
        assert_eq!(
            RenderContext::lock(&ctx).shown_env_source(),
            Some("C:/a.hdr")
        );
    });
}

#[test]
fn a_loaded_map_brings_its_own_turn() {
    let of = |path, degrees| TurnedMap { path, degrees };
    let d = Some("d.hdr");
    let n = Some("n.hdr");
    let rows = [
        ("n.hdr", of(d, 90.0), of(n, 30.0), 30.0_f32),
        ("d.hdr", of(d, 90.0), of(n, 30.0), 90.0),
        ("x.hdr", of(d, 90.0), of(n, 30.0), 0.0),
        ("n.hdr", of(n, 90.0), of(n, 30.0), 90.0),
        ("n.hdr", of(None, 0.0), of(n, 30.0), 30.0),
        ("n.hdr", of(None, 90.0), of(None, 30.0), 0.0),
    ];
    for (row, (loaded, shown, normal, degrees)) in rows.into_iter().enumerate() {
        assert_eq!(
            turn_for(loaded, &shown, &normal).to_bits(),
            degrees.to_bits(),
            "row {row}"
        );
    }
}

/// Puts "d.hdr" on screen, turned by 90 degrees, as the rotation control leaves it.
fn show_turned_design_map(ctx: &Mutex<RenderContext>, store: &SettingsPersister) {
    {
        let mut ctx = RenderContext::lock(ctx);
        ctx.set_env_map(map(), "d.hdr");
        ctx.hdr_yaw = 90_f32.to_radians();
        ctx.follows.hdr_follows_camera = true;
    }
    store.update(|s| s.settings.env_map_yaw_deg = 90.0);
}

/// Picture, slider and settings hold `degrees`, and the settings hold `path`.
fn expect_one_turn(
    ui: &MainWindow,
    ctx: &Mutex<RenderContext>,
    store: &SettingsPersister,
    path: &str,
    degrees: f32,
) {
    let picture = RenderContext::lock(ctx).hdr_yaw.to_degrees();
    let slider = ui.global::<SettingsModel>().get_env_map_yaw_deg();
    let settings = store.snapshot().settings;
    for turn in [picture, slider, settings.env_map_yaw_deg] {
        assert!((turn - degrees).abs() < 1e-4, "{path}: {turn} not {degrees}");
    }
    assert_eq!(settings.env_map_path, path);
}

#[test]
fn picture_slider_and_settings_get_one_turn() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store) = wired(folder.path());
        setup_design_lighting_callbacks(&ui, &ctx, &store);
        store.update(|s| {
            s.settings.env_map_path = "n.hdr".into();
            s.settings.env_map_yaw_deg = 30.0;
        });
        // Remembers the settings' lighting as the normal one.
        assert!(hold_for_job_view(&ui));

        for (path, degrees) in [("n.hdr", 30.0), ("d.hdr", 90.0), ("x.hdr", 0.0)] {
            show_turned_design_map(&ctx, &store);
            apply_map(&ui, &ctx, &store, path, Ok(map()), Arrival::Newest);
            expect_one_turn(&ui, &ctx, &store, path, degrees);
            assert!(RenderContext::lock(&ctx).follows.hdr_follows_camera);
        }

        show_turned_design_map(&ctx, &store);
        apply_map(
            &ui,
            &ctx,
            &store,
            "x.hdr",
            Err("no file".into()),
            Arrival::Newest,
        );
        {
            let ctx = RenderContext::lock(&ctx);
            assert!((ctx.hdr_yaw.to_degrees() - 90.0).abs() < 1e-4);
            assert_eq!(ctx.shown_env_source(), Some("d.hdr"));
        }
        assert_eq!(
            ui.get_toast_message(),
            "Could not load the HDR map: no file"
        );

        // The remembered normal lighting goes with the window, so only the settings count now.
        release_window_state();
        for (stored, degrees) in [("n.hdr", 30.0), ("", 0.0)] {
            let folder = tempfile::tempdir().expect("a folder");
            let (ui, ctx, store) = wired(folder.path());
            store.update(|s| {
                s.settings.env_map_path = stored.into();
                s.settings.env_map_yaw_deg = 30.0;
            });
            apply_map(&ui, &ctx, &store, "n.hdr", Ok(map()), Arrival::Newest);
            expect_one_turn(&ui, &ctx, &store, "n.hdr", degrees);
        }
    });
}

#[test]
fn choose_loads_the_picked_map_at_once() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, _ctx, _store) = wired(folder.path());

        crate::gui::pickers::set_test_pick_answer(None);
        ui.global::<ViewportModel>().invoke_env_map_choose();
        assert_eq!(ui.get_toast_message(), "");
        assert_eq!(last_map_path(), "");

        // Without an event loop the loader refuses, which shows that it was asked.
        crate::gui::pickers::set_test_pick_answer(Some("C:/maps/a.hdr".into()));
        ui.global::<ViewportModel>().invoke_env_map_choose();
        assert_eq!(
            ui.get_toast_message(),
            "The HDR map could not be loaded: the program is closing."
        );
        assert_eq!(last_map_path(), "");
    });
}

#[test]
fn the_dialog_is_asked_with_the_folder_of_the_last_map() {
    on_ui_thread(|| {
        assert_eq!(last_map_path(), "");
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a.hdr");
        std::fs::write(&file, b"").expect("a file");
        let text = file.display().to_string();
        remember_map_path(&text);
        assert_eq!(last_map_path(), text);

        let request = hdr_picker_request(&last_map_path());
        assert_eq!(
            request
                .start_at
                .as_deref()
                .and_then(existing_folder)
                .as_deref(),
            Some(folder.path())
        );
        assert!(
            request
                .filters
                .iter()
                .any(|filter| filter.extensions.iter().any(|end| end == "hdr"))
        );
        assert_eq!(
            hdr_picker_request("")
                .start_at
                .as_deref()
                .and_then(existing_folder),
            None
        );
    });
}

#[test]
fn clearing_the_map_keeps_the_folder() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store) = wired(folder.path());
        RenderContext::lock(&ctx).set_env_map(map(), "C:/maps/a.hdr");
        store.update(|s| s.settings.env_map_path = "C:/maps/a.hdr".into());
        show_map_line(&ui, MapLine::loaded(&map(), "C:/maps/a.hdr"));
        // The render loop has drawn this scene, as it does every frame.
        let _ = RenderContext::lock(&ctx).scene_generation();
        RenderContext::lock(&ctx).dirty = false;

        ui.global::<ViewportModel>().invoke_env_map_clear();

        assert_eq!(RenderContext::lock(&ctx).shown_env_source(), None);
        assert!(RenderContext::lock(&ctx).dirty);
        assert_eq!(store.snapshot().settings.env_map_path, "");
        assert!(!ui.global::<SettingsModel>().get_env_map_loaded());
        assert_eq!(ui.global::<ViewportModel>().get_env_map_name(), "");
        assert_eq!(
            ui.get_toast_message(),
            "Cleared the HDR map; back to the studio rig."
        );
        assert_eq!(last_map_path(), "C:/maps/a.hdr");
    });
}

#[test]
fn clearing_the_map_empties_the_row() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store) = wired(folder.path());
        let settings = ui.global::<SettingsModel>();
        let viewport = ui.global::<ViewportModel>();

        apply_map(
            &ui,
            &ctx,
            &store,
            "C:/m/n.hdr",
            Ok(map()),
            Arrival::Newest,
        );
        assert_eq!(settings.get_env_map_status(), "Loaded: n.hdr (2\u{d7}2)");
        assert_eq!(ui.get_toast_message(), "Loaded: n.hdr (2\u{d7}2)");
        assert_eq!(viewport.get_env_map_name(), "n.hdr");
        assert!(settings.get_env_map_loaded());

        viewport.invoke_env_map_clear();
        assert_eq!(settings.get_env_map_status(), "");
        assert_eq!(viewport.get_env_map_name(), "");
        assert!(!settings.get_env_map_loaded());
        assert_eq!(store.snapshot().settings.env_map_path, "");
    });
}

#[test]
fn taking_the_map_out_voids_a_map_on_its_way() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let (ui, ctx, store) = wired(folder.path());
        let prepare = || {
            show_map_line(&ui, MapLine::Remark("The saved map did not load.".into()));
            session::next_map_choice()
        };
        let expect_gone = |asked| {
            assert!(!session::map_choice_is_current(asked));
            assert_eq!(shown_map_line(), MapLine::Studio);
            assert_eq!(RenderContext::lock(&ctx).loaded_env_source(), None);
        };

        let asked = prepare();
        assert!(!drop_map(&ui, &ctx), "no map");
        expect_gone(asked);

        RenderContext::lock(&ctx).set_env_map(map(), "C:/a.hdr");
        let asked = prepare();
        assert!(drop_map(&ui, &ctx), "a map");
        expect_gone(asked);

        RenderContext::lock(&ctx).begin_saved_env_reload("C:/a.hdr");
        let asked = prepare();
        assert!(drop_map(&ui, &ctx), "a saved map on its way");
        expect_gone(asked);

        store.update(|s| s.settings.env_map_path = "C:/a.hdr".into());
        let asked = prepare();
        ui.global::<ViewportModel>().invoke_env_map_clear();
        expect_gone(asked);
        assert_eq!(store.snapshot().settings.env_map_path, "");
        assert_eq!(
            ui.get_toast_message(),
            "Cleared the HDR map; back to the studio rig."
        );
    });
}

#[test]
fn the_two_fields_hand_over_what_was_typed() {
    for typed in ["/gone/map.hdr", ""] {
        assert_eq!(
            hdr_picker_request(typed).start_at.as_deref(),
            Some(Path::new(typed))
        );
    }
}

#[test]
fn only_the_newest_dialog_brings_a_file() {
    let dialogs = Question::default();
    let first = dialogs.ask();
    assert_eq!(
        picked_map(&first, Some("C:/maps/a.hdr".into())).as_deref(),
        Some("C:/maps/a.hdr")
    );
    assert_eq!(picked_map(&first, None), None);

    let second = dialogs.ask();
    assert_eq!(picked_map(&first, Some("C:/maps/a.hdr".into())), None);
    assert_eq!(
        picked_map(&second, Some("C:/maps/b.hdr".into())).as_deref(),
        Some("C:/maps/b.hdr")
    );
}
