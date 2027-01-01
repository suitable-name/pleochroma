//! The landings of Save and Delete for each answer, on a window that is not wired.

use super::{
    super::{
        save::{SaveStep, commit_job, delete_job},
        setup_material_name_probe, setup_save_callback,
        tests::{form, setup},
        transaction::{DraftRevision, EditorSource},
    },
    Drafts, land_delete, land_save, setup as setup_closing,
};
use crate::{
    EditorModel, MainWindow, MessageModel, SettingsModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost, messages::dismiss_test_window, optics::draft_session::DraftSession,
        optics::physics_state::PhysicsState,
    },
};
use pleochroma::optics::{chromophore::ChromophoreCatalogue, materials::GemMaterial};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::deleted_toast;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::sync::{Arc, Mutex};

const NAME: &str = "Mine";

/// Drafts of [`NAME`] held by an editor, then taken as a job takes them.
fn taken(db: &Arc<Mutex<Database>>, drafts: &DraftSession) -> Drafts {
    let material = DraftRevision::capture(&db.lock().unwrap(), NAME).unwrap();
    drafts.with_drafts(|held| held.source = EditorSource::Saved(material));
    drafts.with_drafts(std::mem::take)
}

/// Whether the editor holds a saved source.
fn held(drafts: &DraftSession) -> bool {
    drafts.with_drafts(|held| held.source.saved().is_some())
}

/// An open editor with a save on its way, and no message.
fn asking(ui: &MainWindow) {
    let model = ui.global::<ViewportModel>();
    model.set_material_editor_open(true);
    model.set_material_saving(true);
    model.set_material_editor_done(4);
    model.set_material_draft_error("".into());
    dismiss_test_window(ui);
}

fn message(ui: &MainWindow) -> String {
    ui.global::<MessageModel>().get_text().to_string()
}

/// The busy state and the number the editor closes on.
fn state(ui: &MainWindow) -> (bool, i32) {
    let model = ui.global::<ViewportModel>();
    (model.get_material_saving(), model.get_material_editor_done())
}

fn lists(ctx: &Arc<Mutex<RenderContext>>, name: &str) -> bool {
    let ctx = ctx.lock().unwrap();
    ctx.custom_materials.iter().any(|m| m.name == name)
}

/// Pins: a stored save is published and closes the editor; a refused one gives the drafts
/// back and stays open.
fn a_save_that_answers(ui: &MainWindow) {
    let (_dir, db, ctx) = setup();
    let drafts = DraftSession::default();

    let job = taken(&db, &drafts);
    asking(ui);
    let answer = commit_job(&db.lock().unwrap(), form(NAME, 0, ""), job, None, 7.0);
    land_save(ui, &ctx, &drafts, Ok(answer));
    assert_eq!(state(ui), (false, 5));
    assert!(held(&drafts));
    assert!(lists(&ctx, NAME));
    assert!(db.lock().unwrap().get_custom_material(NAME).unwrap().is_some());

    let job = taken(&db, &drafts);
    asking(ui);
    land_save(ui, &ctx, &drafts, Ok((job, Err("Could not save".to_owned()))));
    assert_eq!(state(ui), (false, 4));
    assert!(held(&drafts));
    assert_eq!(message(ui), "Could not save");
}

/// Pins: a lost save takes the drafts with it and blocks the editor; a draft made while the
/// job ran is not overwritten by the returning one.
fn a_save_that_is_lost_or_overtaken(ui: &MainWindow) {
    let (_dir, db, ctx) = setup();
    let drafts = DraftSession::default();

    drop(taken(&db, &drafts));
    asking(ui);
    land_save(ui, &ctx, &drafts, Err(Lost::Panicked));
    let sentence = "The material could not be saved: the work stopped because of an internal error.";
    assert_eq!(state(ui), (false, 4));
    assert!(!held(&drafts));
    assert_eq!(message(ui), sentence);
    let model = ui.global::<ViewportModel>();
    assert_eq!(model.get_material_draft_error(), sentence);

    let job = taken(&db, &drafts);
    let newer = DraftRevision::capture(&db.lock().unwrap(), "Newer").unwrap();
    drafts.with_drafts(|held| held.source = EditorSource::Saved(newer));
    asking(ui);
    land_save(ui, &ctx, &drafts, Ok((job, Err("Could not save".to_owned()))));
    assert_eq!(
        drafts.with_drafts(|held| held.source.saved().map(|draft| draft.name.clone())),
        Some("Newer".to_owned())
    );
}

/// Pins: a delete of a stored material closes the editor, of a missing one it does not; a
/// lost delete says so.
fn a_delete(ui: &MainWindow) {
    let (_dir, db, ctx) = setup();
    let drafts = DraftSession::default();
    let job = taken(&db, &drafts);
    drop(commit_job(&db.lock().unwrap(), form(NAME, 0, ""), job, None, 7.0));

    let job = taken(&db, &drafts);
    asking(ui);
    let answer = delete_job(&db.lock().unwrap(), NAME, job);
    land_delete(ui, &ctx, &drafts, NAME, Ok(answer));
    assert_eq!(state(ui), (false, 5));
    assert!(held(&drafts));
    assert_eq!(message(ui), deleted_toast(NAME));

    let job = taken(&db, &drafts);
    asking(ui);
    let answer = delete_job(&db.lock().unwrap(), NAME, job);
    land_delete(ui, &ctx, &drafts, NAME, Ok(answer));
    assert_eq!(state(ui), (false, 4));
    assert_eq!(message(ui), "'Mine' is no longer a saved material.");

    asking(ui);
    land_delete(ui, &ctx, &drafts, NAME, Err(Lost::Closed));
    assert_eq!(state(ui), (false, 4));
    assert_eq!(
        message(ui),
        "The material could not be deleted: the work was stopped before it ended."
    );
}

/// Pins: the jobs of a closed editor, which holds no drafts, write nothing and hand none back.
fn jobs_without_drafts() {
    let (_dir, db, _ctx) = setup();
    let (back, committed) = commit_job(
        &db.lock().unwrap(),
        form("(none)", 0, ""),
        Drafts::default(),
        None,
        7.0,
    );
    assert_eq!(
        committed.map(drop),
        Err("'(none)' is a reserved name. Pick another name.".to_owned())
    );
    assert!(back.source.saved().is_none());

    let (back, deleted) = delete_job(&db.lock().unwrap(), NAME, Drafts::default());
    assert_eq!(deleted, Err("This material is not saved yet.".to_owned()));
    assert!(back.source.saved().is_none());
    assert!(
        db.lock()
            .unwrap()
            .get_custom_material(NAME)
            .unwrap()
            .is_none()
    );
}

/// Pins: a second press while a save runs takes no drafts and writes nothing.
fn a_second_press(ui: &MainWindow) {
    let (_dir, db, ctx) = setup();
    let drafts = DraftSession::default();
    drop(taken(&db, &drafts));
    let source = DraftRevision::capture(&db.lock().unwrap(), NAME).unwrap();
    drafts.with_drafts(|held| held.source = EditorSource::Saved(source));
    let physics = Arc::new(Mutex::new(PhysicsState::open(
        "",
        [0.0; 3],
        NAME,
        0.0,
        ChromophoreCatalogue::global(),
        0,
    )));
    setup_save_callback(ui, &ctx, physics, &drafts);
    let before = db.lock().unwrap().materials_revision().unwrap();
    asking(ui);
    ui.global::<ViewportModel>().invoke_save_custom_material(
        NAME.into(),
        1.768,
        0.018,
        -0.008,
        0,
        3,
        2,
        0.0,
        3.5,
        false,
    );
    assert!(held(&drafts), "no drafts are taken");
    assert_eq!(state(ui), (true, 4));
    assert_eq!(db.lock().unwrap().materials_revision().unwrap(), before);
}

/// The answer of a save that found the name `Y` taken.
fn asks(db: &Arc<Mutex<Database>>) -> (Drafts, Result<SaveStep, String>) {
    let destination = DraftRevision::capture(&db.lock().unwrap(), "Y").unwrap();
    let step = SaveStep::AsksOverwrite {
        form: Box::new(form("Y", 0, "")),
        destination,
    };
    (Drafts::default(), Ok(step))
}

const UNSAVED: &str = "This material is not saved yet.";

fn type_name_during_work(ui: &MainWindow, name: &str) {
    asking(ui);
    let model = ui.global::<ViewportModel>();
    model.invoke_material_name_edited(name.into());
    assert_eq!(model.get_material_delete_blocked(), UNSAVED);
}

#[test]
fn a_failed_save_or_delete_gives_delete_back() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        crate::gui::messages::install(&ui);
        let (_dir, db, ctx) = setup();
        let drafts = DraftSession::default();
        setup_material_name_probe(&ui, &drafts);
        let model = ui.global::<ViewportModel>();

        let source = taken(&db, &drafts);
        let (_, seeded) = commit_job(&db.lock().unwrap(), form(NAME, 0, ""), source, None, 7.0);
        assert!(matches!(seeded, Ok(SaveStep::Stored(_))));
        assert!(db.lock().unwrap().get_custom_material(NAME).unwrap().is_some());

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, NAME);
        land_save(&ui, &ctx, &drafts, Ok((job, Err("Could not save".into()))));
        assert_eq!(model.get_material_delete_blocked(), "", "refused save");
        assert_eq!(state(&ui), (false, 4));

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, NAME);
        let (_, answer) = asks(&db);
        land_save(&ui, &ctx, &drafts, Ok((job, answer)));
        assert_eq!(model.get_material_delete_blocked(), "", "overwrite question");
        assert_eq!(model.get_material_overwrite_asked(), "Y");

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, NAME);
        land_delete(
            &ui,
            &ctx,
            &drafts,
            NAME,
            Ok((job, Err("Could not delete".into()))),
        );
        assert_eq!(model.get_material_delete_blocked(), "", "refused delete");

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, NAME);
        land_delete(&ui, &ctx, &drafts, NAME, Ok((job, Ok(false))));
        assert_eq!(model.get_material_delete_blocked(), "", "missing row");
        assert_eq!(message(&ui), "'Mine' is no longer a saved material.");

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, "Mine 2");
        land_save(&ui, &ctx, &drafts, Ok((job, Err("Could not save".into()))));
        assert_eq!(
            model.get_material_delete_blocked(),
            "Delete removes the saved material this editor was opened on. Put its name back first."
        );

        drafts.clear();
        assert_eq!(drafts.last_typed_name(), None);
        type_name_during_work(&ui, "New");
        land_save(
            &ui,
            &ctx,
            &drafts,
            Ok((Drafts::default(), Err("Could not save".into()))),
        );
        assert_eq!(model.get_material_delete_blocked(), UNSAVED);

        let job = taken(&db, &drafts);
        type_name_during_work(&ui, NAME);
        land_save(&ui, &ctx, &drafts, Ok((job, Err("Could not save".into()))));
        assert_eq!(model.get_material_delete_blocked(), "");
        drop(taken(&db, &drafts));
        asking(&ui);
        land_save(&ui, &ctx, &drafts, Err(Lost::Panicked));
        assert!(!held(&drafts));
        assert_eq!(model.get_material_delete_blocked(), UNSAVED);
        assert!(model.get_material_draft_error().contains("stopped"));
    });
}

/// The entry of the material list at the view's place, `""` when the place is -1.
fn listed_at_place(ui: &MainWindow) -> String {
    let model = ui.global::<ViewportModel>();
    usize::try_from(model.get_selected_material_index())
        .ok()
        .and_then(|row| model.get_material_options().row_data(row))
        .unwrap_or_default()
        .to_string()
}

fn listed(ui: &MainWindow, name: &str) -> bool {
    ui.global::<ViewportModel>()
        .get_material_options()
        .iter()
        .any(|option| option.as_str() == name)
}

#[test]
fn deleting_the_shown_material_shows_what_is_traced_instead() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        crate::gui::messages::install(&ui);
        let customs = vec![
            GemMaterial::new_custom("My Sapphire", 1.77, 0.018, -0.008, [0.0; 3]),
            GemMaterial::new_custom("Zz Glass", 1.5, 0.01, 0.0, [0.0; 3]),
        ];
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(customs.clone()),
            material_name: "My Sapphire".to_owned(),
            ..RenderContext::default()
        }));
        let drafts = DraftSession::default();
        let model = ui.global::<ViewportModel>();
        let settings = ui.global::<SettingsModel>();
        model.set_shows_editor_design(false);
        crate::gui::refresh_material_options(&ui, &customs);
        crate::gui::startup_settings::show_traced_material(&ui, "My Sapphire");
        settings.set_c_axis_override_available(true);
        let traced = || RenderContext::lock(&ctx).material_name.clone();
        let delete = |name: &str, existed: bool| {
            let answer = Ok((Drafts::default(), Ok(existed)));
            land_delete(&ui, &ctx, &drafts, name, answer);
        };

        let done = model.get_material_editor_done();
        let editor = ui.global::<EditorModel>();
        editor.set_gem_name("My Sapphire".into());
        editor.set_gem_card_shown(true);
        delete("My Sapphire", true);
        let shown = traced();
        assert_eq!(model.get_traced_material_name().as_str(), shown);
        assert_eq!(listed_at_place(&ui), shown);
        assert!(!listed(&ui, "My Sapphire"));
        assert!(!settings.get_c_axis_override_available());
        assert_eq!(editor.get_gem_name().as_str(), shown);
        assert_eq!(editor.get_gem_card_shown(), !shown.is_empty());
        assert_eq!(model.get_material_editor_done(), done + 1);

        let place = model.get_selected_material_index();
        delete("My Sapphire", false);
        assert_eq!(message(&ui), "'My Sapphire' is no longer a saved material.");
        assert_eq!(model.get_view_material_name().as_str(), shown);
        assert_eq!(model.get_selected_material_index(), place);
        assert_eq!(model.get_material_editor_done(), done + 1);

        delete("Zz Glass", true);
        assert_eq!(model.get_view_material_name().as_str(), shown);
        assert_eq!(listed_at_place(&ui), shown);
        assert!(!listed(&ui, "Zz Glass"));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_question_shows_the_name_and_a_refusal_keeps_the_edits() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        crate::gui::messages::install(&ui);
        let (_dir, db, ctx) = setup();
        let drafts = DraftSession::default();
        setup_closing(&ui, &ctx, &drafts);
        let model = ui.global::<ViewportModel>();
        let waiting = |drafts: &DraftSession| drafts.with_drafts(|held| held.asked.is_some());

        asking(&ui);
        land_save(&ui, &ctx, &drafts, Ok(asks(&db)));
        assert!(!model.get_material_saving());
        assert_eq!(model.get_material_overwrite_asked(), "Y");
        assert!(waiting(&drafts));

        model.invoke_overwrite_declined();
        assert_eq!(model.get_material_overwrite_asked(), "");
        assert!(!waiting(&drafts));
        assert!(model.get_material_editor_open());
        model.invoke_overwrite_confirmed();
        assert!(!model.get_material_saving(), "nothing was asked");

        asking(&ui);
        land_save(&ui, &ctx, &drafts, Ok(asks(&db)));
        assert!(!model.get_material_saving());
        model.invoke_material_editor_closed();
        assert_eq!(model.get_material_overwrite_asked(), "");
        assert!(!waiting(&drafts));

        asking(&ui);
        let sentence = "Could not save 'Y': disk";
        let answer = (Drafts::default(), Err(sentence.to_owned()));
        land_save(&ui, &ctx, &drafts, Ok(answer));
        assert!(!model.get_material_saving());
        assert_eq!(message(&ui), sentence);
        assert!(model.get_material_editor_open());
        assert!(!waiting(&drafts));
    });
}

#[test]
fn a_failed_save_gives_the_drafts_back() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        a_save_that_answers(&ui);
        a_save_that_is_lost_or_overtaken(&ui);
        a_delete(&ui);
        jobs_without_drafts();
        a_second_press(&ui);
    });
}
