use super::*;
use crate::gui::optics::physics_state::PhysicsState;
use pleochroma::optics::chromophore::{
    ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
};
use pleochroma_cut_core::material::ColorMode;
use pleochroma_editor::material_editor::{KeptFrom, absorption_rgb_for_color_index};
use pleochroma_vault::db::sqlite::Database;

fn color(peak: f32) -> DialogColor {
    DialogColor {
        bands: Some(vec![[500.0, 40.0, peak]]),
        triple: Some([0.1, 0.2, 0.3]),
        rays: None,
    }
}

/// A state over a stored ruby, as the dialog opens it.
fn stored_ruby() -> SharedState {
    let cat = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", cat.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let json = ColorMode::physics(recipe, [0.1, 0.2, 0.3])
        .try_to_json()
        .expect("the mode serializes");
    Arc::new(Mutex::new(PhysicsState::open(
        &json,
        [0.0; 3],
        "Ruby",
        6.0,
        cat,
        0,
    )))
}

fn has_iron(state: &SharedState) -> bool {
    let state = state.lock().unwrap();
    state
        .recipe()
        .is_some_and(|r| r.entries.iter().any(|e| e.id == "Fe"))
}

#[test]
fn an_edited_recipe_is_kept_and_compared_with_the_pattern() {
    let cat = ChromophoreCatalogue::global();
    let first = DraftSession::default();
    first.open_with_color(color(0.25), None);
    let state = stored_ruby();
    assert!(state.lock().unwrap().add_item("Fe", cat));
    first.remember_physics(&state);

    let merge = first.merge_pattern_color(color(0.5));

    assert!(matches!(merge, PatternColorMerge::Kept(Some(_))));
    assert_eq!(first.color(), color(0.25));
    assert!(has_iron(&state));
    assert!(state.lock().unwrap().is_dirty());
    assert!(state.lock().unwrap().undo(cat));
    assert!(!has_iron(&state));
    assert!(state.lock().unwrap().is_dirty());
}

/// Closing the dialog ends every draft with its connections; the physics state and the Color
/// Pattern editor's handles stay.
#[test]
fn a_closed_editor_holds_no_draft() {
    use crate::gui::optics::custom_materials::tests::form;

    let directory = tempfile::tempdir().expect("temporary vault directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("file-backed vault");
    let capture = || DraftRevision::capture(&db, "Mine").expect("capture");
    let session = DraftSession::default();
    session.with_drafts(|drafts| {
        drafts.source = EditorSource::Saved(capture());
        drafts.asked = Some((Box::new(form("Mine", 0, "")), capture()));
        drafts.opening = true;
    });
    session.open_with_color(color(0.25), None);
    let state = stored_ruby();
    session.remember_physics(&state);
    session.set_pattern_handles(Rc::new(1_u32));

    session.clear();

    session.with_drafts(|drafts| {
        assert!(matches!(drafts.source, EditorSource::Blank));
        assert!(drafts.asked.is_none());
        assert!(!drafts.opening);
    });
    assert_eq!(session.color(), DialogColor::default());
    let merge = session.merge_pattern_color(color(0.5));
    assert!(matches!(merge, PatternColorMerge::Replaced(Some(_))));
    assert!(session.pattern_handles().is_some());
    drop(db);
    std::fs::remove_file(&path).expect("no connection is left open");
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Physics {
    None,
    Clean,
    Dirty,
}

#[test]
fn the_two_halves_of_a_color_are_judged_together() {
    let cat = ChromophoreCatalogue::global();
    for (changed, physics, replaced) in [
        (false, Physics::None, true),
        (false, Physics::Clean, true),
        (false, Physics::Dirty, false),
        (true, Physics::None, false),
        (true, Physics::Clean, false),
        (true, Physics::Dirty, false),
    ] {
        let row = format!("changed {changed}, physics {physics:?}");
        let session = DraftSession::default();
        session.open_with_color(color(0.25), None);
        let state = (physics != Physics::None).then(stored_ruby);
        if let Some(state) = &state {
            if physics == Physics::Dirty {
                assert!(state.lock().unwrap().add_item("Fe", cat), "{row}");
            }
            session.remember_physics(state);
        }
        if changed {
            session.hold_pick(color(0.9));
        }
        let before = session.color();

        let (kept_state, was_replaced) = match session.merge_pattern_color(color(0.5)) {
            PatternColorMerge::Replaced(state) => (state, true),
            PatternColorMerge::Kept(state) => (state, false),
        };

        assert_eq!(was_replaced, replaced, "{row}");
        assert_eq!(kept_state.is_some(), state.is_some(), "{row}");
        if replaced {
            assert_eq!(session.color(), color(0.5), "{row}");
            if let Some(state) = &state {
                assert!(state.lock().unwrap().recipe().is_none(), "{row}");
            }
        } else {
            assert_eq!(session.color(), before, "{row}");
            if let Some(state) = &state {
                let state = state.lock().unwrap();
                assert!(state.recipe().is_some() && state.is_dirty(), "{row}");
                drop(state);
            }
            assert!(
                matches!(
                    session.merge_pattern_color(color(0.5)),
                    PatternColorMerge::Kept(_)
                ),
                "{row}"
            );
        }
    }
}

#[test]
fn keep_after_a_preset_brings_the_whole_color_back() {
    let blue = absorption_rgb_for_color_index(1);
    let other = [0.4, 0.5, 0.6];
    let opened = || {
        let session = DraftSession::default();
        session.open_with_color(color(0.25), Some(KeptFrom::Saved));
        session
    };
    let preset = |session: &DraftSession| {
        session.preset_chosen(blue);
        let held = session.color();
        assert_eq!((held.bands, held.rays, held.triple), (None, None, Some(blue)));
    };
    let keeps = |session: &DraftSession, color: DialogColor, from: KeptFrom| {
        assert_eq!(session.choose_keep(), Some(color.clone()));
        assert_eq!(session.color(), color);
        assert_eq!(session.kept_from(), Some(from));
    };
    let alone = |triple: [f32; 3]| DialogColor {
        triple: Some(triple),
        ..DialogColor::default()
    };

    let session = opened();
    preset(&session);
    keeps(&session, color(0.25), KeptFrom::Saved);

    let session = opened();
    session.hold_pick(color(0.9));
    preset(&session);
    keeps(&session, color(0.9), KeptFrom::Picked);

    let session = DraftSession::default();
    session.open_with_color(DialogColor::default(), None);
    preset(&session);
    assert_eq!(session.choose_keep(), None);
    assert_eq!(session.color(), alone(blue));
    assert_eq!(session.kept_from(), None);

    // A color with a swatch and no rows leaves the kept one.
    let session = opened();
    session.hold_pick(alone(blue));
    keeps(&session, color(0.25), KeptFrom::Saved);

    let session = opened();
    let banded = DialogColor {
        bands: Some(vec![[500.0, 40.0, 0.4]]),
        ..alone(blue)
    };
    session.hold_pick(banded.clone());
    preset(&session);
    keeps(&session, banded, KeptFrom::Picked);

    let session = opened();
    keeps(&session, color(0.25), KeptFrom::Saved);

    let session = DraftSession::default();
    session.open_with_color(DialogColor::default(), None);
    session.offer_recipe(other);
    session.offer_recipe(blue);
    keeps(&session, alone(other), KeptFrom::Recipe);
    let session = opened();
    session.offer_recipe(blue);
    keeps(&session, color(0.25), KeptFrom::Saved);

    let session = opened();
    session.hold_recipe(other);
    assert_eq!(session.color(), alone(other));
    assert_eq!(session.kept_from(), Some(KeptFrom::Recipe));
}

#[test]
fn an_accepted_pattern_color_becomes_the_kept_one() {
    let blue = absorption_rgb_for_color_index(1);
    let session = DraftSession::default();
    session.open_with_color(color(0.25), Some(KeptFrom::Saved));
    assert!(matches!(
        session.merge_pattern_color(color(0.5)),
        PatternColorMerge::Replaced(_)
    ));
    session.preset_chosen(blue);
    assert_eq!(session.choose_keep(), Some(color(0.5)));
    assert_eq!(session.kept_from(), Some(KeptFrom::Saved));

    let session = DraftSession::default();
    session.open_with_color(color(0.25), Some(KeptFrom::Saved));
    session.hold_pick(color(0.9));
    assert!(matches!(
        session.merge_pattern_color(color(0.5)),
        PatternColorMerge::Kept(_)
    ));
    assert_eq!(session.choose_keep(), Some(color(0.9)));
    assert_eq!(session.kept_from(), Some(KeptFrom::Picked));
}

/// Two windows' dialogs keep separate colors.
#[test]
fn two_windows_keep_separate_dialog_colors() {
    let (first, second) = (DraftSession::default(), DraftSession::default());
    first.open_with_color(color(0.25), None);
    assert_eq!(second.color(), DialogColor::default());
    second.preset_chosen([0.4, 0.5, 0.6]);
    assert_eq!(
        first.color(),
        color(0.25),
        "a preset in one window leaves the other's color"
    );
    assert_eq!(second.color().triple, Some([0.4, 0.5, 0.6]));
}

/// An accepted pattern color replaces the color of the window it was
/// accepted in, and only when the cutter did not change the opened color.
#[test]
fn a_pattern_color_changes_only_its_own_unchanged_window() {
    let (first, second) = (DraftSession::default(), DraftSession::default());
    first.open_with_color(color(0.25), None);
    second.open_with_color(color(0.25), None);
    second.hold_pick(color(0.9));
    assert!(matches!(
        first.merge_pattern_color(color(0.5)),
        PatternColorMerge::Replaced(_)
    ));
    assert_eq!(first.color(), color(0.5));
    assert!(
        matches!(
            second.merge_pattern_color(color(0.5)),
            PatternColorMerge::Kept(None)
        ),
        "an edited color is kept"
    );
    assert_eq!(second.color(), color(0.9));
    assert_eq!(
        first.color(),
        color(0.5),
        "the second window's merge left the first alone"
    );
}

/// Each window remembers its own physics state, and drops it with the
/// state's owner.
#[test]
fn each_window_remembers_its_own_physics_state() {
    let (first, second) = (DraftSession::default(), DraftSession::default());
    first.open_with_color(color(0.25), None);
    assert!(matches!(
        first.merge_pattern_color(color(0.5)),
        PatternColorMerge::Replaced(None)
    ));
    let state: SharedState = Arc::new(Mutex::new(super::super::physics_state::PhysicsState::open(
        "",
        [0.0; 3],
        "",
        0.0,
        pleochroma::optics::chromophore::ChromophoreCatalogue::global(),
        0,
    )));
    first.remember_physics(&state);
    first.open_with_color(color(0.25), None);
    assert!(matches!(
        first.merge_pattern_color(color(0.5)),
        PatternColorMerge::Replaced(Some(_))
    ));
    second.open_with_color(color(0.25), None);
    assert!(matches!(
        second.merge_pattern_color(color(0.5)),
        PatternColorMerge::Replaced(None)
    ));
}

/// Two windows hold their own Color Pattern editor and
/// handles, which the window's callbacks and `open_stone_pattern` read through its drafts.
#[test]
fn two_windows_hold_their_own_pattern_editor_and_handles() {
    let (first, second) = (DraftSession::default(), DraftSession::default());
    assert!(first.pattern_host().is_none() && first.pattern_handles().is_none());
    assert!(first.replace_pattern_host(Some(Rc::new(1_u32))).is_none());
    assert!(second.replace_pattern_host(Some(Rc::new(2_u32))).is_none());
    first.set_pattern_handles(Rc::new("first"));
    let read = |session: &DraftSession| {
        session
            .pattern_host()
            .and_then(|host| host.downcast::<u32>().ok())
            .map(|host| *host)
    };
    assert_eq!(read(&first), Some(1));
    assert_eq!(read(&second), Some(2));
    assert!(
        second.pattern_handles().is_none(),
        "the handles of one window are not the other's"
    );
    let taken = first
        .replace_pattern_host(None)
        .and_then(|host| host.downcast::<u32>().ok());
    assert_eq!(taken.as_deref(), Some(&1));
    assert_eq!(read(&first), None);
    assert_eq!(
        read(&second),
        Some(2),
        "taking one window's editor leaves the other's"
    );
}

/// The handle the editor's own closures hold keeps neither
/// the session nor the editor stored in it alive (a strong one would be a reference cycle).
#[test]
fn a_weak_session_handle_keeps_neither_the_session_nor_its_editor_alive() {
    let session = DraftSession::default();
    let host: Rc<dyn Any> = Rc::new(7_u32);
    let _ = session.replace_pattern_host(Some(Rc::clone(&host)));
    let weak = session.downgrade();
    assert!(weak.upgrade().is_some());
    assert_eq!(Rc::strong_count(&host), 2);
    drop(session);
    assert!(weak.upgrade().is_none());
    assert_eq!(
        Rc::strong_count(&host),
        1,
        "the editor went with the session"
    );
}

/// Two windows keep separate material and destination drafts.
#[test]
fn two_windows_keep_separate_material_drafts() {
    let directory = tempfile::tempdir().expect("temporary vault directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("file-backed vault");
    let (first, second) = (DraftSession::default(), DraftSession::default());
    first.with_drafts(|drafts| {
        drafts.source =
            EditorSource::Saved(DraftRevision::capture(&db, "Alpha").expect("capture"));
    });
    assert!(second.with_drafts(|drafts| drafts.source.saved().is_none()));
    second.with_drafts(|drafts| drafts.opening = true);
    assert!(!first.with_drafts(|drafts| drafts.opening));
    assert!(first.with_drafts(|drafts| drafts.source.saved().is_some()));
}
