//! Tests of the look-up of a design's row: the mark of a waiting one, and what its landing does.

use super::{
    super::{
        LightingValues, begin_generation, current_generation, generation_is_current,
        hold_for_job_view, job_view_held, let_go_of_own_lighting, override_active,
        release_job_view, release_window_state, setup_design_lighting_callbacks,
        tests::{remember_normal, tent},
    },
    Lookup, LookupUse, SESSION, ask_lookup, handles, lookup_landed, lookup_lands, void_lookups,
};
use crate::{
    DesignLightingModel, MainWindow,
    bridge::render_thread::RenderContext,
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const Y: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

/// Opens `design` as far as the session knows it and returns the number of the opening.
fn opened(design: &str) -> u64 {
    let generation = begin_generation();
    SESSION.with_mut(|session| session.design = Some(design.to_owned()));
    generation
}

/// What the waiting look-up was asked for.
fn waiting() -> Option<LookupUse> {
    SESSION.with(|session| session.lookup_waiting)
}

/// A window with the design lighting set up; the folder holds its settings file.
fn wired() -> (TempDir, MainWindow, Arc<Mutex<RenderContext>>) {
    let folder = tempfile::tempdir().expect("a folder");
    let ui = MainWindow::new().expect("the window is built");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let store = Arc::new(SettingsPersister::spawn(
        folder.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    setup_design_lighting_callbacks(&ui, &ctx, &store);
    (folder, ui, ctx)
}

#[test]
fn voiding_says_whether_a_lookup_was_waiting() {
    begin_generation();
    let asked = ask_lookup(LookupUse::Open);
    assert_eq!(waiting(), Some(LookupUse::Open));
    assert_eq!(void_lookups(), Some(LookupUse::Open));
    assert!(!asked.still_wanted());
    assert_eq!(void_lookups(), None);

    ask_lookup(LookupUse::Describe);
    begin_generation();
    assert_eq!(void_lookups(), None);

    ask_lookup(LookupUse::Open);
    release_window_state();
    assert_eq!(void_lookups(), None);
}

#[test]
fn only_the_wanted_lookup_takes_the_mark_away() {
    let first_opening = begin_generation();
    let first = ask_lookup(LookupUse::Open);
    let opening = begin_generation();
    let second = ask_lookup(LookupUse::Open);

    assert!(!lookup_lands(&first, first_opening));
    assert_eq!(waiting(), Some(LookupUse::Open));
    assert!(!lookup_lands(&second, first_opening));
    assert_eq!(waiting(), Some(LookupUse::Open));
    assert!(lookup_lands(&second, opening));
    assert_eq!(waiting(), None);
}

#[test]
fn a_lighting_chosen_during_a_lookup_asks_only_for_the_description() {
    remember_normal(None);
    opened(Y);
    let asked = ask_lookup(LookupUse::Open);
    let (cut_off, environment) = let_go_of_own_lighting();
    assert!(environment.is_some());
    drop(environment);
    assert_eq!(cut_off, Some((Y.to_owned(), current_generation())));
    assert!(!asked.still_wanted());
    assert!(!override_active());
    assert_eq!(waiting(), None);

    opened(Y);
    assert_eq!(let_go_of_own_lighting().0, None);
    assert_eq!(waiting(), None);

    opened(Y);
    ask_lookup(LookupUse::Describe);
    let (cut_off, environment) = let_go_of_own_lighting();
    assert!(environment.is_none());
    assert_eq!(cut_off, Some((Y.to_owned(), current_generation())));
    assert_eq!(waiting(), None);

    SESSION.with_mut(|session| session.design = None);
    ask_lookup(LookupUse::Open);
    assert_eq!(let_go_of_own_lighting().0, None);
    assert_eq!(waiting(), None);
}

#[test]
fn a_described_row_changes_the_tab_and_not_the_picture() {
    on_ui_thread(|| {
        let (_folder, ui, ctx) = wired();
        let row = Lookup::Row(LightingValues {
            exposure: 1.5,
            env_map_path: None,
            ..tent()
        });
        let unreadable = Lookup::Unreadable("no".into());
        let model = ui.global::<DesignLightingModel>();
        let land = |lookup: &Lookup, what| {
            model.set_has_saved(false);
            model.set_summary("old".into());
            RenderContext::lock(&ctx).exposure = 2.0;
            let generation = opened(Y);
            lookup_landed(
                &ui,
                &handles().expect("just set"),
                Y,
                lookup,
                generation,
                what,
            );
        };
        let exposure = || RenderContext::lock(&ctx).exposure;

        for lookup in [&row, &Lookup::NoRow, &unreadable] {
            land(lookup, LookupUse::Describe);
            assert_eq!(model.get_has_saved(), lookup.has_row());
            assert_eq!(
                model.get_summary(),
                SharedString::from(lookup.summary_text())
            );
            assert!((exposure() - 2.0).abs() < f32::EPSILON);
            assert!(!override_active());
            assert!(!ui.get_toast_visible());
        }

        land(&row, LookupUse::Open);
        assert!((exposure() - 1.5).abs() < f32::EPSILON);
        assert!(override_active());
    });
}

#[test]
fn a_job_view_loaded_during_a_lookup_asks_only_for_the_description() {
    on_ui_thread(|| {
        let (_folder, ui, _ctx) = wired();
        let first = opened(Y);
        let asked = ask_lookup(LookupUse::Open);
        assert!(hold_for_job_view(&ui));
        assert!(!asked.still_wanted());
        assert!(!generation_is_current(first));
        assert_eq!(waiting(), Some(LookupUse::Describe));

        release_job_view(&ui);
        assert_eq!(waiting(), Some(LookupUse::Describe));
        assert!(!job_view_held());
    });
    on_ui_thread(|| {
        let (_folder, ui, _ctx) = wired();
        opened(Y);
        assert!(hold_for_job_view(&ui));
        assert_eq!(waiting(), None);
        release_job_view(&ui);
        assert_eq!(waiting(), None);
    });
}
