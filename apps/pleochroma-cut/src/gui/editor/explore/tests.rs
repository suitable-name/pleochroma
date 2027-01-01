//! The mapping of the view types, the panel's decisions (what a run's end, a selection and an edit
//! mean), and the picture pose. Whole journeys are in
//! `tests/ui_harness/scenarios/explore_levels.rs` with staged results, and in `explore_window.rs`
//! with a real run.

use super::{
    actions::{FreshRequest, filed_key, kept_fresh_run, kept_run},
    pictures::pose_camera,
    staged::{path, result, stored_run},
    state::{Level, Origin, PendingRun, RunCache, StoredRun},
};
use pleochroma_cut_core::explore::{Path, PathId, ScoredOn};
use pleochroma_editor::explore_view::{FormValues, Switches, form_from_values};
use std::sync::Arc;

mod runs;
mod texts;
mod view_rows;

/// A form as the model's defaults hold it.
fn defaults() -> FormValues {
    FormValues {
        size: 1,
        tilt_rating: 0,
        switches: Switches::ALL_ON,
        block: 0,
        max_paths: 8,
        seeds_text: String::new(),
        refine_text: String::new(),
        steps_text: String::new(),
        seed_text: String::new(),
    }
}

/// An origin in a fresh document.
fn origin() -> Origin {
    Origin::of(&pleochroma_editor::EditorSession::fresh())
}

/// A stored run under `key`.
fn stored(key: u64) -> Arc<StoredRun> {
    Arc::new(stored_run(
        key,
        "Standard",
        result(),
        Arc::new(pleochroma_editor::EditorSession::fresh().design),
        Arc::new(pleochroma::optics::materials::GemMaterial::diamond()),
        None,
        None,
    ))
}

/// On the desktop, an Explore Further filed by the store is not
/// restored as the result of the design it starts from, while a fresh run of that design is.
/// Fails while the store files both under the fresh run's key.
#[test]
fn an_extension_is_not_restored_as_a_fresh_run_of_its_design() {
    let path = path(1, pleochroma_editor::EditorSession::fresh().design);
    let design = path.design.clone();
    let gem = pleochroma::optics::materials::GemMaterial::diamond();
    let form = form_from_values(&defaults()).expect("the defaults read");
    let pending = |further_from: Option<Box<Path>>| PendingRun {
        design: Arc::new(design.clone()),
        gem: Arc::new(gem.clone()),
        specific_gravity: None,
        config: form.config(),
        options: form.options(),
        size_label: form.size.label(),
        origin: origin(),
        from_title: String::new(),
        first_level: further_from.is_none(),
        further_from,
    };
    let request = FreshRequest {
        design: &design,
        gem: &gem,
        gravity: None,
        config: form.config(),
        options: form.options(),
    };
    let places = [ScoredOn::ThisComputer];
    let mut cache = RunCache::default();
    let file = |cache: &mut RunCache, pending: &PendingRun| {
        let key = filed_key(pending, &ScoredOn::ThisComputer);
        cache.insert(stored(key));
        key
    };

    let extension = file(&mut cache, &pending(Some(Box::new(path))));
    assert!(kept_fresh_run(&cache, &request, &places).is_none());

    let fresh = file(&mut cache, &pending(None));
    assert_ne!(fresh, extension);
    assert_eq!(
        kept_fresh_run(&cache, &request, &places).map(|run| run.key),
        Some(fresh)
    );
}

#[test]
fn the_same_request_is_answered_from_the_kept_runs() {
    let path = path(1, pleochroma_editor::EditorSession::fresh().design);
    let design = path.design.clone();
    let gem = pleochroma::optics::materials::GemMaterial::diamond();
    let form = form_from_values(&defaults()).expect("the defaults read");
    let seeded = form_from_values(&FormValues {
        seed_text: "9".to_owned(),
        ..defaults()
    })
    .expect("a typed seed reads");
    let pending = |further_from: Option<Box<Path>>| PendingRun {
        design: Arc::new(design.clone()),
        gem: Arc::new(gem.clone()),
        specific_gravity: None,
        config: form.config(),
        options: form.options(),
        size_label: form.size.label(),
        origin: origin(),
        from_title: String::new(),
        first_level: further_from.is_none(),
        further_from,
    };
    let shed = ScoredOn::Worker("shed".to_owned());
    let both = [shed.clone(), ScoredOn::ThisComputer];
    let mut cache = RunCache::default();
    let here = stored(filed_key(&pending(None), &ScoredOn::ThisComputer));
    cache.insert(Arc::clone(&here));

    let found = kept_run(&cache, &pending(None), &both);
    assert!(found.is_some_and(|run| Arc::ptr_eq(&run, &here)));
    assert!(kept_run(&cache, &pending(None), std::slice::from_ref(&shed)).is_none());
    let other_seed = PendingRun {
        config: seeded.config(),
        ..pending(None)
    };
    assert!(kept_run(&cache, &other_seed, &both).is_none());
    assert!(kept_run(&cache, &pending(Some(Box::new(path))), &both).is_none());

    let on_the_server = stored(filed_key(&pending(None), &shed));
    cache.insert(Arc::clone(&on_the_server));
    let found = kept_run(&cache, &pending(None), &both);
    assert!(found.is_some_and(|run| Arc::ptr_eq(&run, &on_the_server)));
}

/// The flag of the open page: what the panel pushes to both windows, and that it goes with the
/// result.
#[test]
fn the_flag_goes_with_the_result() {
    use super::state::PanelState;
    let mut panel = PanelState {
        levels: vec![Level::new(stored(1), "", origin())],
        detail_open: true,
        ..PanelState::default()
    };
    panel.levels[0].selected = 0;
    assert!(panel.page_shown());
    panel.levels[0].selected = -1;
    assert!(!panel.page_shown());
    panel.levels[0].selected = 0;
    panel.detail_open = false;
    assert!(!panel.page_shown());

    panel.detail_open = true;
    panel.drop_result();
    assert!(!panel.detail_open);
    assert!(!panel.page_shown());
}

// --- the detail page's parts ---

/// A page first asked at a narrow display range asks for the wide
/// profiles when the range is widened, and only for those; a part that failed is asked again.
#[test]
fn a_narrow_page_asks_for_the_wide_parts_when_widened() {
    use super::state::{Asks, DetailCache};
    let mut cache = DetailCache::default();
    let narrow = cache.plan(7, false);
    assert!(narrow.has(Asks::PATH) && narrow.has(Asks::BASE_MAPS));
    assert!(!narrow.has(Asks::PATH_WIDE) && !narrow.has(Asks::BASE_WIDE));
    let wide = cache.plan(7, true);
    assert!(
        wide.has(Asks::PATH_WIDE) && wide.has(Asks::BASE_WIDE),
        "widened"
    );
    assert!(
        !wide.has(Asks::PATH) && !wide.has(Asks::BASE_MAPS),
        "asked once already"
    );
    assert!(cache.plan(7, true).is_empty(), "nothing is asked twice");
    // The wide trace of the path failed: the next fill asks for it again, and for nothing else.
    let failed = wide.missing(Asks::BASE_WIDE);
    cache.forget(7, failed);
    let again = cache.plan(7, true);
    assert!(again.has(Asks::PATH_WIDE) && !again.has(Asks::BASE_WIDE));
}

/// A detail job that never delivered (a failed spawn or a panic) gives its marks back, so the
/// next fill asks again; a job of another run changes nothing.
#[test]
fn a_lost_detail_job_is_asked_again() {
    use super::state::{Asks, DetailCache};
    let mut cache = DetailCache::for_run(5);
    let asked = cache.plan(3, true);
    assert!(asked.has(Asks::PATH) && asked.has(Asks::PATH_WIDE) && asked.has(Asks::BASE_WIDE));
    assert!(
        !cache.lose(6, 3, asked, "why"),
        "another run's job is not this cache's"
    );
    assert!(cache.plan(3, true).is_empty(), "its marks stay");
    assert!(cache.lose(5, 3, asked, "why"));
    let again = cache.plan(3, true);
    assert!(again.has(Asks::PATH) && again.has(Asks::PATH_WIDE) && again.has(Asks::BASE_WIDE));
}

// --- the picture pose ---

#[test]
fn the_rocked_camera_looks_from_the_other_side_for_a_negative_tilt() {
    let (yaw_up, pitch_up) = pose_camera(1, 10);
    let (yaw_down, pitch_down) = pose_camera(1, -10);
    assert!((pitch_up - 80.0_f32.to_radians()).abs() < 1e-6);
    assert!((pitch_down - pitch_up).abs() < 1e-6);
    assert!((yaw_up - 45.0_f32.to_radians()).abs() < 1e-6);
    assert!((yaw_down - 225.0_f32.to_radians()).abs() < 1e-6);
    let (_, face_pitch) = pose_camera(0, 0);
    assert!((face_pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    for (axis, azimuth) in pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG
        .iter()
        .enumerate()
    {
        for tilt in [-10, 0, 10] {
            let expected = pleochroma::color::metrics::small_tilt::small_tilt_camera(
                *azimuth,
                f32::from(i16::try_from(tilt).unwrap_or(0)),
            );
            assert_eq!(
                pose_camera(u32::try_from(axis).unwrap_or(0), tilt),
                expected
            );
        }
    }
}
