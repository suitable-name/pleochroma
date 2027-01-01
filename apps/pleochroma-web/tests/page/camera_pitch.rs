//! The camera pitch in the browser, from the orbit drag to the stored session: where the
//! drag stops, what the renderer is given there and what a reload brings back.

use std::collections::BTreeMap;

use glam::Vec3;
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};
use pleochroma_web::{
    AppModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{protocol::ToWorker, scene::SceneSpec, settings::SessionPayload};
use slint::ComponentHandle;

use crate::designs::{center_points, open};

/// The key the page keeps its settings under.
const SETTINGS: &str = "pleochroma.settings.v1";
/// The `f32` nearest pi / 2, the table-up pitch.
const TABLE_UP_BITS: u32 = 0x3FC9_0FDB;
/// Its negative, the view from below.
const TABLE_DOWN_BITS: u32 = 0xBFC9_0FDB;
/// The `f32` nearest 1.48 and its negative, where the drag stopped up to settings version 1.
const STOP_BITS: u32 = 0x3FBD_70A4;
const LOWER_STOP_BITS: u32 = 0xBFBD_70A4;

/// A stored record with the pitch `pitch` and the settings version `version`.
fn record(pitch: &str, version: u32) -> String {
    format!(r#"{{"render":{{"camera_pitch":{pitch}}},"settings_version":{version}}}"#)
}

/// The stored pitch's bits and settings version.
fn stored(page: &Page) -> (u32, u32) {
    let text = page.storage().local(SETTINGS).expect("settings are stored");
    let payload = SessionPayload::from_json(&text).expect("the stored settings read back");
    (
        payload.render.camera_pitch.to_bits(),
        payload.settings_version,
    )
}

/// The newest scene waiting in a render Worker.
fn newest_spec(page: &Page) -> SceneSpec {
    let workers = page.workers();
    let _ = workers.boot();
    let scenes: BTreeMap<u64, SceneSpec> = workers
        .alive()
        .into_iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::SetScene { scene_id, spec }
            | ToWorker::SetGeometryScene { scene_id, spec, .. } => Some((scene_id, spec)),
            _ => None,
        })
        .collect();
    scenes
        .into_values()
        .next_back()
        .expect("a scene waits in a Worker")
}

/// Drags the Render picture straight down (`from < to`) or up, a quarter in from its left
/// edge; `from` and `to` are parts of its height.
fn drag_picture(page: &Page, from: f32, to: f32) {
    let (x, y, width, height) = page.rect_of_id("MainArea::render-view");
    let at = |part: f32| (width.mul_add(0.25, x), height.mul_add(part, y));
    page.drag(at(from), at(to));
}

/// The pitch on the model, in the view and in the settings is `bits`, the camera of it looks
/// along `forward`, and after the save debounce the renderer and the store have it too.
fn assert_pitch(page: &Page, bits: u32, forward: Vec3) {
    assert_eq!(page.ui().global::<AppModel>().get_pitch().to_bits(), bits);
    {
        let app = page.app();
        assert_eq!(app.view.pitch.to_bits(), bits);
        assert_eq!(app.settings.camera_pitch.to_bits(), bits);
        let view = &app.view;
        let camera = Camera::new(view.yaw, view.pitch, view.distance, DEFAULT_FOV_DEG)
            .expect("the page's camera");
        assert!(
            camera.forward.abs_diff_eq(forward, 1e-6),
            "{:?}",
            camera.forward
        );
    }
    page.wait_ms(600);
    assert_eq!(newest_spec(page).camera.pitch.to_bits(), bits);
    assert_eq!(stored(page), (bits, 2));
}

/// A person drags the picture to both stops. The limit is there before any
/// input, a drag held past a stop ends exactly table-up or table-down with the yaw unchanged,
/// and a reload keeps the view. Fails on a drag that stops at 1.48, and when the limit is not
/// pushed (it is 0 then, and the drag holds the pitch at 0).
#[test]
fn the_orbit_drag_reaches_table_up_and_table_down() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        page.click("Render");
        let model = page.ui().global::<AppModel>();
        assert_eq!(model.get_pitch_limit().to_bits(), TABLE_UP_BITS);
        let yaw = page.app().view.yaw.to_bits();
        // Each drag moves half the view's height, more than 1 rad; four are more than the
        // whole range of pi.
        for _ in 0..4 {
            drag_picture(page, 0.3, 0.8);
        }
        assert_pitch(page, TABLE_UP_BITS, Vec3::NEG_Y);
        for _ in 0..4 {
            drag_picture(page, 0.8, 0.3);
        }
        assert_pitch(page, TABLE_DOWN_BITS, Vec3::Y);
        assert_eq!(page.app().view.yaw.to_bits(), yaw);
    });
    browser.page(|page| {
        assert_eq!(page.app().view.pitch.to_bits(), TABLE_DOWN_BITS);
        let model = page.ui().global::<AppModel>();
        assert_eq!(model.get_pitch().to_bits(), TABLE_DOWN_BITS);
        assert_eq!(model.get_pitch_limit().to_bits(), TABLE_UP_BITS);
    });
}

/// Reports the camera the page holds, unmoved, so that the page saves.
fn save_unmoved(page: &Page) {
    let (yaw, pitch, distance) = {
        let app = page.app();
        (app.view.yaw, app.view.pitch, app.view.distance)
    };
    page.ui()
        .global::<AppModel>()
        .invoke_camera_changed(yaw, pitch, distance);
    page.wait_ms(600);
}

/// Settings of version 1 held at an old drag stop open table-up or table-down
/// and are saved as version 2; the same number in settings of version 2 is the person's and
/// stays. Fails when the stored pitch is not converted on load, or is converted again after
/// the save.
#[test]
fn settings_stored_at_the_old_stop_open_at_the_pole_once() {
    for (text, version, opened) in [
        ("1.48", 1, TABLE_UP_BITS),
        ("-1.48", 1, TABLE_DOWN_BITS),
        ("1.48", 2, STOP_BITS),
        ("-1.48", 2, LOWER_STOP_BITS),
    ] {
        let mut browser = Browser::new();
        browser.page(|page| page.storage().set_local(SETTINGS, &record(text, version)));
        for load in 0..2 {
            browser.page(|page| {
                let what = format!("{text} of version {version}, load {load}");
                assert_eq!(page.app().view.pitch.to_bits(), opened, "{what}");
                let model = page.ui().global::<AppModel>();
                assert_eq!(model.get_pitch().to_bits(), opened, "{what}");
                save_unmoved(page);
                assert_eq!(stored(page), (opened, 2), "{what}");
            });
        }
    }
}

/// Settings of a newer build are not migrated, and saving them keeps their version, so
/// that build does not migrate them a second time. Fails when the save writes this build's
/// version.
#[test]
fn settings_of_a_newer_version_keep_it_through_a_save() {
    let mut browser = Browser::new();
    browser.page(|page| page.storage().set_local(SETTINGS, &record("1.48", 7)));
    browser.page(|page| {
        assert_eq!(page.app().view.pitch.to_bits(), STOP_BITS);
        save_unmoved(page);
        assert_eq!(stored(page), (STOP_BITS, 7));
    });
}
