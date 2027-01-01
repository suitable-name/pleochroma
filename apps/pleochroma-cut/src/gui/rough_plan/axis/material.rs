//! The material the plan is for, as a `GemMaterial`: the crystal axis panel hides for an
//! isotropic one, a color-named rule needs the material's presets, and a custom (catalogue)
//! material has its own default rule.
//!
//! A built-in material is known at once. A catalogue material is read from the library on a
//! thread of its own (the database lock may be held by a long search) and kept for the session;
//! until it arrives the panel treats the material as unknown.

use crate::{
    RoughPlanModel,
    gui::{
        background::{Lost, run_in_background},
        messages::MessageKind,
        rough_colour::preview::resolve_host,
        rough_plan::host::{Host, answer, on_owner},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::rough_planner::inputs::listed_built_in;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// The name of the material the form has picked.
pub(in crate::gui::rough_plan) fn picked_name(host: &Host) -> Option<String> {
    let index =
        usize::try_from(host.window.global::<RoughPlanModel>().get_material_index()).ok()?;
    host.session
        .borrow()
        .choices
        .get(index)
        .map(|choice| choice.name.clone())
}

/// The material called `name` when it is known now: a built-in one, or a catalogue one already
/// looked up. For a catalogue material not looked up yet the lookup is started (the window syncs
/// when it arrives) and the answer is `None`.
pub(in crate::gui::rough_plan) fn known_material(
    host: &Rc<Host>,
    name: &str,
) -> Option<GemMaterial> {
    if let Some(material) = listed_built_in(name) {
        return Some(material);
    }
    let (cached, asked) = {
        let session = host.session.borrow();
        (
            session.axis.materials.get(name).cloned(),
            session.axis.asked.contains(name),
        )
    };
    if cached.is_some() {
        return cached;
    }
    if !asked {
        host.session
            .borrow_mut()
            .axis
            .asked
            .insert(name.to_string());
        spawn_lookup(host, name.to_string());
    }
    None
}

/// The material the list shows as `name`, built-in or from the library (for a worker thread:
/// it waits for the database lock).
///
/// A catalogue material that was deleted gives `None`: no built-in whose name its own only
/// contains stands in for it.
pub(in crate::gui::rough_plan) fn resolve(db: &Mutex<Database>, name: &str) -> Option<GemMaterial> {
    listed_built_in(name).or_else(|| {
        let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
        resolve_host(&guard, name)
            .inspect_err(|error| tracing::warn!("{error:#}"))
            .ok()
            .flatten()
            .map(|owned| owned.material())
    })
}

/// Reads catalogue material `name` on a thread of its own and syncs the window when it is in.
fn spawn_lookup(host: &Rc<Host>, name: String) {
    let db = Arc::clone(&host.db);
    let owner = host.owner.clone();
    let wanted = name.clone();
    run_in_background(
        "rough-axis-material",
        &host.window,
        move || resolve(&db, &wanted),
        move |_window, found| on_owner(&owner, |host| land_lookup(host, name, found)),
    );
}

/// The lookup of `name` ended. A lookup that never started is forgotten, so that the next sync
/// asks again; one that panicked stays asked, because it would panic again at every sync.
fn land_lookup(host: &Rc<Host>, name: String, found: Result<Option<GemMaterial>, Lost>) {
    match found {
        Ok(Some(material)) => {
            {
                let mut session = host.session.borrow_mut();
                let keep = session.run.shown.material_name.clone();
                session.axis.remember_material(name, material, &keep);
            }
            super::sync(host);
        }
        Ok(None) => {}
        Err(lost) => {
            if matches!(lost, Lost::NotStarted(_)) {
                host.session.borrow_mut().axis.forget_lookup(&name);
            }
            // No sync here: it would ask again at once and could go round for ever.
            let text = lost.sentence("The material could not be read from the library");
            answer(host, &text, MessageKind::Error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MessageModel,
        gui::{
            rough_colour::test_store::{LibraryFile, save_custom},
            rough_plan::{
                editor_link::tests::memory_db,
                host::{close_planner_window, host_for_test},
            },
        },
    };
    use pleochroma_editor::rough_planner::inputs::MaterialChoice;

    #[test]
    fn every_end_of_a_material_lookup_is_handled() {
        let sapphire = || GemMaterial::by_name("Sapphire").expect("built in");
        let lost = "The material could not be read from the library";
        let cases = [
            (Ok(Some(sapphire())), true, true, ""),
            (Ok(None), true, false, ""),
            (
                Err(Lost::NotStarted("refused".into())),
                false,
                false,
                lost,
            ),
            (Err(Lost::Panicked), true, false, lost),
        ];
        for (found, asked, known, message) in cases {
            pleochroma_cut_ui_units::on_ui_thread(move || {
                let (main, host) = host_for_test(&memory_db());
                slint::ComponentHandle::show(&host.window).expect("the planner shows");
                {
                    let mut session = host.session.borrow_mut();
                    session.choices = vec![MaterialChoice {
                        name: "Mine".into(),
                        specific_gravity: 4.0,
                    }];
                    session.axis.asked.insert("Mine".to_string());
                }
                let model = host.window.global::<RoughPlanModel>();
                model.set_material_index(0);
                land_lookup(&host, "Mine".to_string(), found);
                {
                    let session = host.session.borrow();
                    assert_eq!(session.axis.asked.contains("Mine"), asked);
                    assert_eq!(session.axis.materials.contains_key("Mine"), known);
                }
                assert_eq!(model.get_axis_available(), known);
                let planner = host.window.global::<MessageModel>();
                let text = planner.get_text();
                assert_eq!(text.is_empty(), message.is_empty(), "{text}");
                assert!(text.starts_with(message), "{text}");
                if !message.is_empty() {
                    assert_eq!(planner.get_kind().as_str(), "error");
                }
                assert_eq!(main.get_toast_message().as_str(), "");
                close_planner_window();
            });
        }
    }

    /// A catalogue material that is gone has no stand-in; fails when a
    /// name that only contains "Sapphire" resolves to the built-in Sapphire.
    #[test]
    fn a_missing_catalogue_material_is_not_replaced_by_a_built_in() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("an in-memory vault"));
        assert_eq!(
            resolve(&db, "Sapphire").map(|material| material.name),
            Some("Sapphire".to_string())
        );
        assert!(resolve(&db, "Nebula Sapphire").is_none());
        assert!(resolve(&db, "Sapphire (catalog)").is_none());
    }

    #[test]
    fn the_axis_material_of_an_unreadable_library_is_unknown() {
        let library = LibraryFile::new();
        let db = library.window();
        save_custom(&db.lock().expect("vault"), "My Garnet");
        assert!(resolve(&db, "My Garnet").is_some());

        rusqlite::Connection::open(&library.path)
            .expect("a second handle")
            .execute_batch("DROP TABLE custom_gem_materials")
            .expect("dropped");
        assert!(resolve(&db, "My Garnet").is_none());
        // A listed built-in needs no library.
        assert!(resolve(&db, "Sapphire").is_some());
    }
}
