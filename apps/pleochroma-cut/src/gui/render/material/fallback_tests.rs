//! What follows from the traced material, and what a delete does to the remembered one.

use std::sync::{Arc, Mutex};

use pleochroma::{cast::f64_to_f32, render_setup::find_material};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle;

use super::{after_delete, forget_library_material, show_traced_facts, trace_named_material};
use crate::{
    EditorModel, LibraryModel, MainWindow, SettingsModel, ViewportModel,
    bridge::{preview_render::material_ri_at_sodium_d, render_thread::RenderContext},
    settings::SettingsPersister,
};

#[test]
fn deleting_the_remembered_material_resets_the_setting() {
    assert_eq!(after_delete("My Sapphire", "my sapphire"), Some("Diamond"));
    assert_eq!(after_delete("Ruby", "My Sapphire"), None);
    assert_eq!(after_delete("Diamond", "Diamond"), Some("Diamond"));
    on_ui_thread(|| {
        // No persister on this thread: nothing happens.
        forget_library_material("My Sapphire");

        let folder = tempfile::tempdir().expect("a folder");
        let persister = Arc::new(
            SettingsPersister::load(folder.path().join("settings.toml"))
                .expect("the settings load")
                .0,
        );
        let held = || persister.snapshot().settings.selected_material;
        persister.update(|file| file.settings.selected_material = "My Sapphire".to_owned());
        SettingsPersister::install_for_this_thread(&persister);
        forget_library_material("My Sapphire");
        assert_eq!(held(), "Diamond");
        persister.update(|file| file.settings.selected_material = "Ruby".to_owned());
        forget_library_material("My Sapphire");
        assert_eq!(held(), "Ruby");
    });
}

#[test]
fn the_facts_follow_the_traced_material() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let viewport = ui.global::<ViewportModel>();
        let settings = ui.global::<SettingsModel>();
        let library = ui.global::<LibraryModel>();
        let editor = ui.global::<EditorModel>();
        let index_of = |name: &str| {
            let material = find_material(&[], name).expect("a built-in material");
            f64_to_f32(material_ri_at_sodium_d(material))
        };
        let facts = || {
            (
                settings.get_c_axis_override_available(),
                library.get_ri_material_default().to_bits(),
                editor.get_gem_name().to_string(),
                editor.get_gem_card_shown(),
            )
        };
        let kept = 9.0_f32;
        // Traced name, the view shows the open design, what follows.
        for (name, design, axis, ri, gem, card) in [
            ("Sapphire", false, true, index_of("Sapphire"), "Sapphire", true),
            ("Diamond", false, false, index_of("Diamond"), "Diamond", true),
            ("Sapphire", true, true, index_of("Sapphire"), "x", true),
            ("Mystery", false, false, kept, "", false),
            ("", false, false, kept, "", false),
        ] {
            RenderContext::lock(&ctx).material_name = name.to_owned();
            viewport.set_shows_editor_design(design);
            library.set_ri_material_default(kept);
            editor.set_gem_name("x".into());
            editor.set_gem_card_shown(true);
            show_traced_facts(&ui, &ctx);
            assert_eq!(
                facts(),
                (axis, ri.to_bits(), gem.to_owned(), card),
                "{name:?}, design {design}"
            );
        }

        viewport.set_shows_editor_design(false);
        assert!(trace_named_material(&ui, &ctx, "Ruby"));
        assert_eq!(viewport.get_view_material_name().as_str(), "Ruby");
        assert_eq!(editor.get_gem_name().as_str(), "Ruby");
        assert!(!trace_named_material(&ui, &ctx, "Ruby"));
    });
}
