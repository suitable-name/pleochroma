//! Saves, forgets and the map in use.

use super::{
    lookup::ask_lookup,
    writes::{Waited, land_write, opening_to_finish},
    *,
};
use crate::gui::background::Lost;
use pleochroma_cut_ui_units::on_ui_thread;
use std::{cell::Cell, rc::Rc};

const Y: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";
const Z: &str = "1c9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";

/// Opens `design` as far as the session knows it and returns the number of the opening.
fn opened(design: &str) -> u64 {
    let generation = begin_generation();
    SESSION.with_mut(|session| session.design = Some(design.to_owned()));
    generation
}

fn waited(generation: u64, what: LookupUse) -> Waited {
    Waited {
        uuid: Y.to_owned(),
        generation,
        what,
    }
}

/// The number and the purpose of what `opening_to_finish` asks for.
fn asked_again(failed: bool, waited: Option<Waited>) -> Option<(u64, LookupUse)> {
    opening_to_finish(failed, waited).map(|waited| (waited.generation, waited.what))
}

#[test]
fn a_failed_write_finishes_only_the_opening_it_interrupted() {
    let now = opened(Y);
    assert_eq!(
        asked_again(true, Some(waited(now, LookupUse::Open))),
        Some((now, LookupUse::Open))
    );
    assert_eq!(
        asked_again(true, Some(waited(now, LookupUse::Describe))),
        Some((now, LookupUse::Describe))
    );
    assert_eq!(asked_again(false, Some(waited(now, LookupUse::Open))), None);
    assert_eq!(asked_again(true, None), None);

    drop(let_go_of_own_lighting());
    assert_eq!(
        asked_again(true, Some(waited(now, LookupUse::Open))),
        Some((current_generation(), LookupUse::Describe))
    );

    let now = opened(Y);
    opened(Z);
    assert_eq!(asked_again(true, Some(waited(now, LookupUse::Open))), None);

    let now = opened(Y);
    SESSION.with_mut(|session| session.design = None);
    assert_eq!(asked_again(true, Some(waited(now, LookupUse::Open))), None);
}

#[test]
fn a_failed_write_asks_for_the_row_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let answers = [
            (Ok(Err("disk full".to_owned())), true, false, true),
            (Err(Lost::Closed), true, false, true),
            (Ok(Ok(())), true, true, false),
            (Ok(Err("disk full".to_owned())), false, false, false),
        ];
        for (answer, asks, succeeded, asked_after) in answers {
            let now = opened(Y);
            if asks {
                ask_lookup(LookupUse::Open);
            }
            assert!(begin_write());
            let waited = void_lookups().map(|what| Waited {
                uuid: Y.to_owned(),
                generation: current_generation(),
                what,
            });
            let done = Rc::new(Cell::new(None));
            let sink = Rc::clone(&done);
            land_write(&ui, answer, waited, move |_, answer| {
                sink.set(Some(answer.is_ok_and(|result| result.is_ok())));
            });
            assert_eq!(done.get(), Some(succeeded));
            assert_eq!(
                SESSION.with(|session| session.lookup_waiting.is_some()),
                asked_after
            );
            assert!(begin_write(), "the lane is free again");
            end_write();
            assert_eq!(current_generation(), now);
        }
    });
}

/// A look-up that waited for a busy library while the row was saved or forgotten is older than
/// the row and is dropped when it lands. The HDR decode of the same opening is kept.
#[test]
fn a_lookup_waiting_across_a_save_is_dropped_and_the_openings_map_decode_is_kept() {
    let opening = begin_generation();
    let decode = begin_env_decode("C:/hdr/big.hdr");
    let asked = ask_lookup(LookupUse::Open);
    assert!(asked.still_wanted());

    void_lookups();

    assert!(!asked.still_wanted(), "the saved row is newer than the lookup");
    assert!(
        generation_is_current(opening),
        "the opening itself still counts"
    );
    assert!(
        env_decode_is_current(decode),
        "the matching map work is preserved"
    );
    assert_eq!(pending_env_path().as_deref(), Some("C:/hdr/big.hdr"));

    // A newer opening voids a lookup.
    let asked = ask_lookup(LookupUse::Open);
    begin_generation();
    assert!(!asked.still_wanted());
}

/// One library write is in flight at a time, so two quick saves, or a save and a forget,
/// reach the library in the order they were pressed.
#[test]
fn only_one_library_write_is_in_flight_at_a_time() {
    assert!(begin_write(), "the first write takes the lane");
    assert!(!begin_write(), "a second one waits for it");
    end_write();
    assert!(
        begin_write(),
        "the lane is free again once the first is written"
    );
}

/// While the saved map is still being decoded at the start, a lighting saved by the cutter
/// records that map and not "no map". It stops counting when the reload has ended or a map is
/// shown.
#[test]
fn a_save_during_the_startup_reload_records_the_saved_map() {
    let mut ctx = RenderContext::default();
    ctx.begin_saved_env_reload("C:/hdr/saved.hdr");
    assert_eq!(ctx.loaded_env_source(), Some("C:/hdr/saved.hdr"));
    assert_eq!(ctx.shown_env_source(), None, "nothing is shown yet");
    let stored = env_path_to_store(
        None,
        ctx.loaded_env_source().is_some(),
        ctx.loaded_env_source().unwrap_or_default(),
    );
    assert_eq!(stored.as_deref(), Some("C:/hdr/saved.hdr"));

    ctx.end_saved_env_reload();
    assert_eq!(
        ctx.loaded_env_source(),
        None,
        "a failed reload names no map"
    );

    ctx.begin_saved_env_reload("C:/hdr/saved.hdr");
    ctx.set_env_map(
        Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0])),
        "C:/hdr/other.hdr",
    );
    assert_eq!(ctx.loaded_env_source(), Some("C:/hdr/other.hdr"));
    assert_eq!(ctx.env_map_pending, None, "a shown map ends the wait");
}

/// What a design's lighting or a preset stores is the file of the map actually in
/// use, never the path of the last choice alone, and it goes with the map when a lighting ends.
#[test]
fn the_stored_map_is_the_file_of_the_map_in_use() {
    let mut ctx = RenderContext::default();
    assert_eq!(
        ctx.loaded_env_source(),
        None,
        "the studio rig names no file"
    );

    let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]));
    ctx.set_env_map(Arc::clone(&map), "C:/hdr/shown.hdr");
    assert_eq!(ctx.loaded_env_source(), Some("C:/hdr/shown.hdr"));
    let stored = env_path_to_store(
        None,
        ctx.loaded_env_source().is_some(),
        ctx.loaded_env_source().unwrap_or_default(),
    );
    assert_eq!(
        from_live(&ctx, stored).env_map_path.as_deref(),
        Some("C:/hdr/shown.hdr"),
        "the path of the last choice alone is no map in use"
    );

    // A lighting that ends puts the remembered map and its file back together.
    let (kept_map, kept_source) = (ctx.env_map.clone(), ctx.env_map_source.clone());
    ctx.clear_env_map();
    assert_eq!(
        (ctx.env_map.is_none(), ctx.loaded_env_source()),
        (true, None)
    );
    ctx.restore_env_map(kept_map, kept_source);
    assert_eq!(ctx.loaded_env_source(), Some("C:/hdr/shown.hdr"));
}
