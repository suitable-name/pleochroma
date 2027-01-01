//! A cache that does not fit into its memory keeps the part that does, and the render says so
//! when it is done.

use super::*;
use pleochroma::renderer::path_cache::CacheMeta;

const PART_KEPT: &str =
    "Path cache: the part that fits into the free memory was kept for re-renders.";

/// The metadata of the one cache folder in `scratch`.
fn stored(scratch: &Scratch) -> CacheMeta {
    let MetaRead::Ok(meta) = read_meta_checked(&scratch.key_folder()) else {
        panic!("the meta is readable");
    };
    meta
}

fn capped(scratch: &Scratch) -> RenderTaps {
    RenderTaps {
        cache_memory_cap_bytes: Some(1),
        ..kept_in(scratch)
    }
}

/// How many notes are a sentence about what became of the cache.
fn closing(notes: &[String]) -> usize {
    notes
        .iter()
        .filter(|note| {
            note.contains("was kept for re-renders") || note.contains("not kept for re-renders")
        })
        .count()
}

#[test]
fn a_cache_that_stops_at_its_limit_keeps_the_part_that_fits() {
    let scratch = Scratch::new("part-kept");
    let scene = sapphire();

    let (first, notes) = render(&scene, 32, 16, capped(&scratch));
    let meta = stored(&scratch);
    assert!(meta.complete, "{meta:?}");
    assert_eq!(meta.tile_count, 4);
    assert!(
        meta.stored_tiles > 0 && meta.stored_tiles < 4,
        "{meta:?}"
    );
    assert_eq!(closing(&notes), 1, "{notes:?}");
    assert_eq!(notes.last().map(String::as_str), Some(PART_KEPT), "{notes:?}");

    let (second, notes) = render(&scene, 32, 16, capped(&scratch));
    assert!(
        notes
            .iter()
            .any(|note| note.ends_with("loaded from disk in part.")),
        "{notes:?}"
    );
    assert_eq!(closing(&notes), 0, "{notes:?}");
    assert_eq!(first.accum, second.accum, "byte for byte");
    assert_eq!(stored(&scratch).stored_tiles, meta.stored_tiles);

    let (_, notes) = render(&scene, 32, 16, kept_in(&scratch));
    assert!(
        notes
            .iter()
            .any(|note| note.contains("loaded from disk in part.")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .all(|note| !note.contains(super::super::cache_run::LIMIT_NOTE)),
        "{notes:?}"
    );
    assert_eq!(closing(&notes), 0, "{notes:?}");
    assert_eq!(stored(&scratch).stored_tiles, 4, "the part has grown");

    let (fourth, notes) = render(&scene, 32, 16, kept_in(&scratch));
    assert!(
        notes
            .iter()
            .any(|note| note.ends_with("loaded from disk.")),
        "{notes:?}"
    );
    // The grown cache shades as one written whole does. The first picture is no reference: it
    // traced the tiles its cache did not hold.
    let other = Scratch::new("part-whole");
    let (whole, _) = render(&scene, 32, 16, kept_in(&other));
    assert_eq!(whole.accum, fourth.accum, "byte for byte");
    assert_eq!(stored(&scratch).stored_tiles, 4);
}

#[test]
fn a_cancelled_render_says_nothing_about_its_cache() {
    let scratch = Scratch::new("part-cancelled");
    let scene = sapphire();
    let cancel = AtomicBool::new(false);
    let mut notes: Vec<String> = Vec::new();
    let outcome = render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: params(&scene, 32, 64),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut AccumulationCarry::with_taps(capped(&scratch)),
        &cancel,
        // The first report with a note is the render's opening one.
        |progress: ExportProgress| {
            if let Some(note) = progress.into_note() {
                notes.push(note);
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        },
    );
    assert!(matches!(outcome, AccumulationOutcome::Cancelled));
    let about: Vec<&String> = notes
        .iter()
        .filter(|note| note.contains("re-renders"))
        .collect();
    assert_eq!(about.len(), 1, "{notes:?}");
    assert!(
        about[0].ends_with("It is being kept for re-renders."),
        "{notes:?}"
    );
}
