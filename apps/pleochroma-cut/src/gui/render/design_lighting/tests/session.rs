//! The session of the design lighting: where the HDR map comes from, answers that arrive late
//! and the cutter's own map against a decode on its way.

use super::{super::stored::env_source, *};

#[test]
fn choosing_a_named_preset_lets_go_of_the_remembered_normal_lighting() {
    assert!(
        !override_active(),
        "a fresh session shows no design lighting"
    );
    remember_normal(None);
    assert!(override_active());
    drop(let_go_of_own_lighting());
    assert!(
        !override_active(),
        "the preset is the normal lighting now; nothing is restored over it later"
    );
}

#[test]
fn a_fresh_session_has_no_open_design_and_no_handles() {
    assert_eq!(open_design(), None);
    assert!(handles().is_none(), "the hook does nothing before setup");
}

// --- where the HDR map comes from ---

#[test]
fn a_map_that_is_loaded_already_is_not_decoded_again() {
    assert_eq!(
        env_source(Some("C:/hdr/studio.hdr"), Some("C:/hdr/studio.hdr")),
        EnvSource::AlreadyLoaded
    );
    // A stored path may carry blanks at the ends.
    assert_eq!(
        env_source(Some(" C:/hdr/studio.hdr"), Some("C:/hdr/studio.hdr  ")),
        EnvSource::AlreadyLoaded
    );
}

#[test]
fn another_map_or_none_loaded_is_decoded_and_no_map_is_the_studio_rig() {
    assert_eq!(
        env_source(Some("C:/hdr/other.hdr"), Some("C:/hdr/studio.hdr")),
        EnvSource::Decode("C:/hdr/other.hdr".to_string())
    );
    assert_eq!(
        env_source(Some(" C:/hdr/studio.hdr "), None),
        EnvSource::Decode("C:/hdr/studio.hdr".to_string()),
        "nothing loaded yet; the path is read as typed, without the blanks"
    );
    assert_eq!(env_source(None, None), EnvSource::Studio);
    assert_eq!(
        env_source(None, Some("C:/hdr/studio.hdr")),
        EnvSource::Studio,
        "the design uses no map, so the loaded one goes"
    );
}

#[test]
fn a_map_typed_but_never_loaded_is_not_taken_for_the_loaded_one() {
    // `loaded_env_path` hands `env_path_for_capture`'s answer to `env_source`.
    let loaded = env_path_for_capture(false, "C:/hdr/studio.hdr");
    assert_eq!(
        env_source(Some("C:/hdr/studio.hdr"), loaded.as_deref()),
        EnvSource::Decode("C:/hdr/studio.hdr".to_string())
    );
}

// --- answers that arrive late ---

#[test]
fn an_answer_for_an_earlier_opening_is_dropped() {
    let first = begin_generation();
    assert!(generation_is_current(first));
    let second = begin_generation();
    assert!(!generation_is_current(first), "another design opened");
    assert!(generation_is_current(second));
    assert!(answer_is_current(3, 3));
    assert!(!answer_is_current(3, 4));
}

#[test]
fn choosing_a_named_preset_voids_what_is_on_its_way() {
    let asked = begin_generation();
    remember_normal(None);
    drop(let_go_of_own_lighting());
    assert!(
        !generation_is_current(asked),
        "a map decoded for the design must not land over the preset"
    );
    assert!(!override_active());
}

// --- saving the lighting while a map is still being decoded ---

#[test]
fn the_map_being_decoded_is_stored_instead_of_the_one_still_on_screen() {
    let studio = Some("C:/hdr/studio.hdr".to_string());
    let big = Some("C:/hdr/big.hdr".to_string());
    // The dialog still shows studio.hdr while big.hdr, the one the lighting names, decodes.
    assert_eq!(
        env_path_to_store(Some(" C:/hdr/big.hdr "), true, "C:/hdr/studio.hdr"),
        big
    );
    assert_eq!(
        env_path_to_store(Some("C:/hdr/big.hdr"), false, ""),
        big,
        "no map was loaded before; the one on its way still counts"
    );
    // Nothing on its way: the map in use, exactly as before.
    assert_eq!(env_path_to_store(None, true, " C:/hdr/studio.hdr "), studio);
    assert_eq!(env_path_to_store(None, false, "C:/hdr/typed.hdr"), None);
    assert_eq!(env_path_to_store(None, true, "  "), None);
    // A blank pending path is no path.
    assert_eq!(
        env_path_to_store(Some("  "), true, "C:/hdr/studio.hdr"),
        studio
    );
}

#[test]
fn a_decode_on_its_way_is_remembered_until_something_newer_begins() {
    assert_eq!(pending_env_path(), None, "a fresh session decodes nothing");
    set_pending_env_path(Some("C:/hdr/big.hdr".to_string()));
    assert_eq!(pending_env_path().as_deref(), Some("C:/hdr/big.hdr"));

    // Another design opening voids it: its map is not the one the lighting names any more.
    begin_generation();
    assert_eq!(pending_env_path(), None);

    // So does choosing a named lighting preset.
    set_pending_env_path(Some("C:/hdr/big.hdr".to_string()));
    remember_normal(None);
    drop(let_go_of_own_lighting());
    assert_eq!(pending_env_path(), None);

    // And the decode's own answer clears it.
    set_pending_env_path(Some("C:/hdr/big.hdr".to_string()));
    set_pending_env_path(None);
    assert_eq!(pending_env_path(), None);
}

// --- the cutter's own map beats a decode on its way ---

#[test]
fn a_map_the_cutter_loads_while_a_decode_is_on_its_way_is_the_one_that_is_stored() {
    let opening = begin_generation();
    let decode = begin_env_decode("C:/hdr/big.hdr");
    assert_eq!(pending_env_path().as_deref(), Some("C:/hdr/big.hdr"));
    assert!(env_decode_is_current(decode));
    // Before the cutter acts, the decode's path wins over the map the dialog still shows.
    assert_eq!(
        env_path_to_store(pending_env_path().as_deref(), true, "C:/hdr/small.hdr"),
        Some("C:/hdr/big.hdr".to_string())
    );

    // The cutter loads small.hdr through the dialog: the newest choice.
    env_map_chosen();
    assert!(
        !env_decode_is_current(decode),
        "big.hdr must not land over the map the cutter just loaded"
    );
    assert_eq!(pending_env_path(), None);
    assert_eq!(
        env_path_to_store(pending_env_path().as_deref(), true, "C:/hdr/small.hdr"),
        Some("C:/hdr/small.hdr".to_string()),
        "the stored map is the one the dialog shows"
    );
    assert!(
        generation_is_current(opening),
        "the rest of the design's lighting, and a lookup still waiting, are not voided"
    );
}

#[test]
fn clearing_the_map_by_hand_voids_a_decode_on_its_way_too() {
    let decode = begin_env_decode("C:/hdr/big.hdr");
    env_map_chosen();
    assert!(!env_decode_is_current(decode));
    assert_eq!(pending_env_path(), None);
}

// --- the cutter's own map beats the saved lighting's before its decode starts ---

#[test]
fn a_map_chosen_by_hand_while_the_lookup_waits_is_not_replaced_by_the_saved_map() {
    // The design opens and the library is busy: the lookup moves to a thread.
    let opening = begin_generation();
    assert!(
        !map_chosen_since_open(),
        "nothing chosen yet: the saved lighting's map may be used"
    );

    // The cutter loads small.hdr through the Lighting tab meanwhile.
    env_map_chosen();
    assert!(map_chosen_since_open());
    assert!(
        generation_is_current(opening),
        "the lookup itself still counts: the rest of the saved lighting is applied"
    );

    // The lookup lands, naming big.hdr: no decode starts, and nothing clears the cutter's map.
    for wanted in [Some("C:/hdr/big.hdr"), Some("C:/hdr/small.hdr"), None] {
        assert_eq!(
            env_source_for_opening(map_chosen_since_open(), wanted, Some("C:/hdr/small.hdr")),
            EnvSource::ChosenByHand,
            "saved map {wanted:?}"
        );
    }
    // Nor is a decode of the saved map ever started, so there is nothing to land over it.
    assert_eq!(pending_env_path(), None);
}

#[test]
fn clearing_the_map_by_hand_while_the_lookup_waits_is_kept_too() {
    begin_generation();
    env_map_chosen();
    assert_eq!(
        env_source_for_opening(map_chosen_since_open(), Some("C:/hdr/big.hdr"), None),
        EnvSource::ChosenByHand,
        "the cutter cleared the map; the saved one does not come back"
    );
}

#[test]
fn the_saved_map_is_used_when_the_cutter_chose_none_since_the_opening_began() {
    begin_generation();
    assert_eq!(
        env_source_for_opening(
            map_chosen_since_open(),
            Some("C:/hdr/big.hdr"),
            Some("C:/hdr/small.hdr")
        ),
        EnvSource::Decode("C:/hdr/big.hdr".to_string())
    );
    assert_eq!(
        env_source_for_opening(map_chosen_since_open(), None, Some("C:/hdr/small.hdr")),
        EnvSource::Studio
    );
}

#[test]
fn a_map_chosen_before_the_opening_began_is_not_a_choice_since() {
    env_map_chosen();
    begin_generation();
    assert!(
        !map_chosen_since_open(),
        "the earlier choice is what the lighting is applied over"
    );
}

#[test]
fn the_openings_own_decode_is_not_a_choice_of_the_cutters() {
    begin_generation();
    begin_env_decode("C:/hdr/big.hdr");
    assert!(!map_chosen_since_open());
    env_map_chosen();
    assert!(map_chosen_since_open());
}

#[test]
fn a_newer_decode_outlives_the_answer_of_an_older_one() {
    let first = begin_env_decode("C:/hdr/first.hdr");
    let second = begin_env_decode("C:/hdr/second.hdr");
    assert!(!env_decode_is_current(first), "an older decode is stale");
    assert!(env_decode_is_current(second));
    assert_eq!(
        pending_env_path().as_deref(),
        Some("C:/hdr/second.hdr"),
        "the older answer leaves the newer decode's path alone"
    );
    // A map chosen after the newer decode began voids that one as well.
    env_map_chosen();
    assert!(!env_decode_is_current(second));
}

#[test]
fn request_numbers_move_on_and_never_start_again() {
    let old = begin_generation();
    let decode = begin_env_decode("a.hdr");
    let mark = deferred::opening_mark();

    release_window_state();
    crate::gui::window_local::release_all();

    assert!(!generation_is_current(old));
    assert!(!env_decode_is_current(decode));
    assert!(begin_generation() > old);
    assert!(begin_env_decode("a.hdr") > decode);
    assert!(deferred::opening_mark() > mark);
    crate::gui::window_local::release_all();
}
