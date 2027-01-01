//! What a picked template does to the color zones of a new material.

use super::*;
use crate::{
    Zoning,
    gui::{
        color_pattern::{StoredSection, read_section},
        optics::custom_materials::{
            setup_custom_material_callbacks, transaction::source_after_template,
        },
        rough_colour::material_zones::push_zone_section,
    },
};
use pleochroma_cut_core::material::pattern::{
    PatternAxis, PatternColor, TemplateId, ZoneColor, encode_pattern, template,
};
use slint::Model;

/// A picked template replaces what the zones of a new material come from; "Custom" and a
/// stored material keep it.
#[test]
fn a_template_replaces_the_source_of_the_zones() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
    let built_in = |name: &str| EditorSource::BuiltIn(name.to_owned());
    let saved = || EditorSource::Saved(capture(&db, "Mine"));
    let mut snapshot =
        CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    let mut uniform = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    // A file carries saved patterns only, so every color has its band rows.
    uniform.base.color = PatternColor::Single(ZoneColor::solved(
        [60.0, 30.0, 110.0],
        vec![[515.0, 42.0, 0.2]],
    ));
    snapshot.pattern = encode_pattern(&uniform).ok();
    let carried = carried_material("Beryl", &snapshot, 7.0).expect("copies");
    for (source, name, replaced) in [
        (EditorSource::Blank, "Ruby", true),
        (built_in("Ametrine"), "Ruby", true),
        (built_in("Ametrine"), "Custom", false),
        (saved(), "Ruby", false),
        (saved(), "Custom", false),
        (EditorSource::Carried(Box::new(carried)), "Ruby", true),
    ] {
        let after = source_after_template(&source, name);
        assert_eq!(after.is_some(), replaced, "{name}");
        assert!(
            after.is_none_or(|after| matches!(&after, EditorSource::BuiltIn(of) if of == name)),
            "{name}"
        );
    }

    let mut source = source_after_template(&built_in("Ametrine"), "Ruby").expect("replaced");
    let destination = capture(&db, "New Ruby");
    commit_material(
        &db.lock().unwrap(),
        templated("Ruby", "New Ruby"),
        &mut source,
        Some(destination),
        7.0,
    )
    .expect("saves");
    let zones = db.lock().unwrap().load_material_zoning("New Ruby").unwrap();
    assert!(zones.is_none());
}

/// The section shows the zones of the picked template at once, without asking the library.
#[test]
fn a_picked_template_shows_its_own_zones() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let (_directory, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
        store_zones(&db.lock().unwrap(), "Mine", &watermelon());
        let drafts = DraftSession::default();
        setup_custom_material_callbacks(&ui, &ctx, &db, &drafts);
        let saved = capture(&db, "Mine");
        let section = read_section(&db.lock().unwrap(), "Mine");
        let zoning = ui.global::<Zoning>();
        let swatches = || zoning.get_pattern_swatches().row_count();
        let built_in = |name: &str| {
            drafts.with_drafts(
                |held| matches!(&held.source, EditorSource::BuiltIn(of) if of == name),
            )
        };
        drafts.with_drafts(|held| held.source = EditorSource::BuiltIn("Ametrine".to_owned()));
        push_zone_section(&ui, "Ametrine", &StoredSection::default(), 0.0);
        assert_eq!(swatches(), 2);

        let library = db.lock().unwrap();
        zoning.invoke_template_chosen("Ruby".into());
        assert_eq!(swatches(), 0);
        assert!(built_in("Ruby"));
        zoning.invoke_template_chosen("Custom".into());
        assert_eq!(swatches(), 0);
        assert!(built_in("Ruby"));

        drafts.with_drafts(|held| held.source = EditorSource::Saved(saved));
        push_zone_section(&ui, "Mine", &section, 0.0);
        zoning.invoke_template_chosen("Ruby".into());
        assert_eq!(swatches(), 2);
        assert!(drafts.with_drafts(|held| held.source.saved().is_some()));
        drop(library);
    });
}
