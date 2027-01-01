//! The Ray-Traced sentence of the job editor, through the dialog's own callbacks: a material
//! chosen, cancelled and saved.

use super::super::{
    super::land_opened,
    SavePress, land_save, read_press,
};
use crate::{
    JobEditModel, MainWindow, MessageModel,
    bridge::render_thread::RenderContext,
    gui::{
        render_jobs::edit::{
            save::write_save,
            setup,
            tests_material::still_job,
            tests_save::{db, reload, store},
        },
        vault_desk::Vault,
        window_local,
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma::optics::inclusions::spec::InclusionSpec;
use pleochroma_render_jobs::{edit::Requeue, job::format_for};
use slint::ComponentHandle as _;
use std::sync::{Arc, Mutex};

const SENTENCE: &str =
    "Ray-Traced leaves out inclusions and double refraction. Path-Traced shows them.";

/// Choosing a silky Sapphire for a Ray-Traced job shows the sentence under the combo; Cancel
/// says nothing and writes nothing, Save Changes stores the material and reports the job. Fails
/// when the combo's callback no longer reaches the note, or a cancelled edit reports a save.
#[test]
fn the_chosen_material_is_explained_through_cancel_and_save() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        setup(&ui, &Arc::new(Mutex::new(RenderContext::default())), &settings);

        let mut job = still_job("Spinel", true);
        job.output = "out/a.png".to_owned();
        job.scene.effects.inclusions = Some(InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.35,
            turn_deg: None,
            sheen: None,
            color: None,
        });
        job.format = format_for(&job);
        let library = db();
        let id = store(&library, &job);
        let library = Arc::new(Mutex::new(library));
        let row = || reload(&library.lock().expect("the library"), id);
        let open = || land_opened(&ui, id, Ok(Ok(row())), |_| ());
        let model = ui.global::<JobEditModel>();
        let message = ui.global::<MessageModel>();
        let revision = row().0.revision;

        open();
        assert!(model.get_open());
        assert_eq!(model.get_material_note(), "");
        model.invoke_material_chosen("Sapphire".into());
        assert_eq!(model.get_material_note(), SENTENCE);
        model.invoke_cancel();
        assert!(!model.get_open());
        assert_eq!(message.get_text(), "");
        assert_eq!(row().0.revision, revision);

        open();
        assert_eq!(model.get_material_note(), "");
        model.invoke_material_chosen("Sapphire".into());
        let Some(SavePress::Save { order, generation }) =
            read_press(&ui, false, Requeue::NotAsked)
        else {
            panic!("Save Changes is available");
        };
        let vault = Vault::for_test(Arc::clone(&library), None);
        let answer = write_save(&vault, &order, false);
        land_save(&ui, id, generation, &answer);

        assert!(!model.get_open());
        assert_eq!(message.get_text(), format!("Job {id} saved."));
        assert_eq!(row().1.scene.material.name, "Sapphire");
        window_local::release_all();
    });
}
