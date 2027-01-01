//! "Lighting This Design Opens With": what a design opens with, what stays the normal
//! lighting, and what is stored, when the library answers late or refuses.
//!
//! The maps are one-texel `.hdr` files that differ in their brightness, so the bytes on screen
//! say which map is in use.

use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_editor::guide::viewing_events::DESIGN_LIGHTING_FORGOTTEN;
use pleochroma_web::{
    DesignLightingModel,
    harness::{
        Browser, Page,
        database::{self, Fault, Hold, Key, Value},
    },
};
use pleochroma_web_core::{settings::SessionPayload, storage_keys::sha256_hex};
use slint::ComponentHandle;

use crate::designs::center_points;

/// The toast of a design opening with its saved lighting.
const USING_SAVED: &str = "Using this design's saved lighting.";
/// The toast of a forget that landed.
const FORGOTTEN: &str = "This design now uses your normal lighting.";

/// A one-texel Radiance image of brightness `level`.
pub fn map(level: u8) -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n".to_vec();
    // A first texel of 1,1,1 or 2,2,2 is a run-length marker of the format, not a colour.
    let mantissa = level + 2;
    bytes.extend_from_slice(&[mantissa, mantissa, mantissa, 129]);
    bytes
}

/// The database key of the map `map(level)`.
fn map_key(level: u8) -> String {
    format!("lighting-hdr/{}", sha256_hex(&map(level)))
}

/// The stored name of the `n`th entry of the Lighting list.
pub fn rig(n: usize) -> String {
    LightingPreset::ALL[n].label().to_string()
}

/// The shown name of the `n`th entry of the Lighting list.
fn title(n: usize) -> String {
    LightingPreset::ALL[n].title().to_string()
}

/// Drops the design file `name` on the window and lets it open and solve.
pub fn open_file(page: &Page, name: &str, text: &str) {
    page.drop_file(name, text.as_bytes().to_vec());
    page.wait_ms(600);
    page.workers().finish_solves();
}

/// Opens the Render Settings, on an open design (the Render view shows only with one), and
/// scrolls to the design's lighting.
pub fn show_panel(page: &Page) {
    // A window tall enough for the whole panel: its last rows are not scrolled away.
    page.resize(1600, 2400);
    page.click("Settings");
    page.scroll_into_view("Lighting This Design Opens With");
    assert!(page.has("Lighting This Design Opens With"));
}

/// Picks `label` in the header's Lighting list with the arrow keys.
fn choose_rig(page: &Page, label: &str) {
    let at = |wanted: &str| {
        usize::try_from(LightingPreset::from_label(wanted).index()).expect("a small index")
    };
    let current = at(&page.app().settings.lighting);
    let wanted = at(label);
    assert_ne!(current, wanted, "picking the shown rig is no choice");
    page.click_id("LightingCombo::list");
    let key = if wanted > current { "Down" } else { "Up" };
    for _ in 0..wanted.abs_diff(current) {
        page.press(key);
    }
    page.press("Escape");
    assert_eq!(page.app().settings.lighting, label);
}

/// Drops the environment map of brightness `level` on the window.
fn load_map(page: &Page, level: u8) {
    page.drop_file("map.hdr", map(level));
}

pub fn press_button(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click(label);
}

/// Presses "Forget for This Design", which the panel offers while something is saved.
fn forget_for_design(page: &Page) {
    assert!(has_saved(page), "the button is offered");
    // The panel is 560px high at most and the button is its last row: call what it calls.
    page.ui()
        .global::<DesignLightingModel>()
        .invoke_forget_for_design();
    page.settle();
}

fn use_for_design(page: &Page) {
    press_button(page, "Use This Lighting for This Design");
}

/// The rig and the map's bytes on screen; no map while the rig alone lights the stone.
fn shown(page: &Page) -> (String, Option<Vec<u8>>) {
    let app = page.app();
    let bytes = app
        .hdr
        .as_ref()
        .filter(|_| app.settings.light.use_hdr)
        .map(|upload| upload.bytes.clone());
    (app.settings.lighting.clone(), bytes)
}

fn lit_by(n: usize, level: u8) -> (String, Option<Vec<u8>>) {
    (rig(n), Some(map(level)))
}

/// The rig of the normal lighting as the settings store keeps it.
fn stored_rig(page: &Page) -> String {
    page.wait_ms(600);
    let text = page
        .storage()
        .local("pleochroma.settings.v1")
        .expect("the settings are stored");
    SessionPayload::from_json(&text)
        .expect("the stored settings read back")
        .render
        .lighting
}

pub fn design_id(page: &Page) -> String {
    let app = page.app();
    let design = app.design.as_ref().expect("a design is open");
    design.metadata.id.clone()
}

/// Whether the library holds a lighting row for design `id`.
fn has_row(page: &Page, id: &str) -> bool {
    let key = Key::Text(format!("{id}/lighting"));
    page.storage()
        .records("side")
        .iter()
        .any(|(found, _)| *found == key)
}

fn summary(page: &Page) -> String {
    let model = page.ui().global::<DesignLightingModel>();
    model.get_summary().to_string()
}

fn has_saved(page: &Page) -> bool {
    page.ui().global::<DesignLightingModel>().get_has_saved()
}

fn told(page: &Page, text: &str) -> usize {
    page.toasts()
        .iter()
        .filter(|toast| toast.message.contains(text))
        .count()
}

/// Whether the open lesson heard that a lighting was forgotten.
fn forgot(page: &Page) -> bool {
    page.lesson_events()
        .iter()
        .any(|event| event == DESIGN_LIGHTING_FORGOTTEN)
}

/// Saves `rig(n)` with `map(level)` for the open design.
pub fn save_own(page: &Page, n: usize, level: u8) {
    choose_rig(page, &rig(n));
    load_map(page, level);
    use_for_design(page);
    assert!(has_saved(page), "{:?}", page.toasts());
}

/// Makes `rig(n)` with `map(level)` the normal lighting, on the design without a row.
fn set_normal(page: &Page, name: &str, text: &str, n: usize, level: u8) {
    open_file(page, name, text);
    choose_rig(page, &rig(n));
    load_map(page, level);
    assert_eq!(shown(page), lit_by(n, level));
}

/// A normal map fetched late for a forget or an opening that was overtaken
/// changes nothing. Fails when the settings or the normal lighting change before the fetch, or
/// when the forget's fetch is applied to the design opened since.
#[test]
fn a_late_normal_map_never_lands_on_another_design() {
    let (a, b, c) = (
        center_points(41.0),
        center_points(43.0),
        center_points(39.0),
    );
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        save_own(page, 1, 1);
        open_file(page, "b.psdd", &b);
        save_own(page, 2, 2);
        set_normal(page, "c.psdd", &c, 3, 3);
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), lit_by(1, 1));

        page.enter_lesson_step("viewing-design-lighting", "Forget it again");
        page.storage().hold(Hold::Read(map_key(3)));
        forget_for_design(page);
        assert_eq!(
            shown(page),
            lit_by(1, 1),
            "the old state stays while waiting"
        );
        open_file(page, "b.psdd", &b);
        assert_eq!(shown(page), lit_by(2, 2));
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(2, 2));
        assert!(has_saved(page));
        assert!(summary(page).contains(&title(2)), "{}", summary(page));
        assert_eq!(told(page, FORGOTTEN), 0);
        assert!(!forgot(page), "{:?}", page.lesson_events());
        assert_eq!(stored_rig(page), rig(3));

        // The same with an ordinary restore, on a design without a row.
        page.storage().hold(Hold::Read(map_key(3)));
        open_file(page, "c.psdd", &c);
        assert_eq!(
            shown(page),
            lit_by(2, 2),
            "the old state stays while waiting"
        );
        assert_eq!(stored_rig(page), rig(3));
        open_file(page, "b.psdd", &b);
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(2, 2));

        // Uninterrupted, the normal lighting comes back whole.
        open_file(page, "c.psdd", &c);
        assert_eq!(shown(page), lit_by(3, 3));
        assert!(!has_saved(page));

        // A forget that lands says so, once the normal lighting is back.
        open_file(page, "b.psdd", &b);
        forget_for_design(page);
        assert_eq!(shown(page), lit_by(3, 3));
        assert_eq!(told(page, FORGOTTEN), 1, "{:?}", page.toasts());
        assert!(forgot(page), "{:?}", page.lesson_events());
    });
}

/// Saves of one design land in the order they were asked for. Fails when the
/// save with the map, held back, writes its row after the plain save made later.
#[test]
fn a_later_plain_save_wins_over_a_held_save_with_a_map() {
    let (a, b, c) = (
        center_points(41.0),
        center_points(43.0),
        center_points(39.0),
    );
    let mut browser = Browser::new();
    browser.page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        let id_a = design_id(page);
        choose_rig(page, &rig(1));
        load_map(page, 1);
        page.storage().hold(Hold::Commits("side".to_owned()));
        use_for_design(page);
        press_button(page, "Use HDR: map.hdr");
        choose_rig(page, &rig(2));
        use_for_design(page);
        assert!(!has_row(page, &id_a), "both saves are held");
        // Another design saves beside them.
        open_file(page, "b.psdd", &b);
        let id_b = design_id(page);
        choose_rig(page, &rig(3));
        use_for_design(page);
        page.storage().release_all();
        assert!(has_row(page, &id_a) && has_row(page, &id_b));
    });
    browser.close_tab();
    browser.page(|page| {
        open_file(page, "c.psdd", &c);
        show_panel(page);
        choose_rig(page, &rig(4));
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), (rig(2), None));
        assert!(!page.app().settings.light.use_hdr);
        assert!(summary(page).contains(&title(2)), "{}", summary(page));
        assert!(!summary(page).contains("HDR"), "{}", summary(page));

        // A refused write leaves the row as it was, and the next save goes through.
        choose_rig(page, &rig(4));
        page.storage().fail_next(
            Fault::Write("side".to_owned()),
            "QuotaExceededError: the storage is full",
        );
        use_for_design(page);
        assert_eq!(told(page, "Could not save the lighting"), 1);
        assert!(summary(page).contains(&title(2)), "{}", summary(page));
        use_for_design(page);
        assert!(summary(page).contains(&title(4)), "{}", summary(page));
        open_file(page, "b.psdd", &b);
        assert_eq!(page.app().settings.lighting, rig(3));
    });
}

/// A forget asked for after a save that is still being written removes the
/// row for good. Fails when the save's row is written after the forget.
#[test]
fn a_forget_after_a_held_save_leaves_no_row() {
    let a = center_points(41.0);
    let mut browser = Browser::new();
    browser.page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        choose_rig(page, &rig(1));
        use_for_design(page);
        assert!(has_row(page, &design_id(page)), "there is a row to forget");
        load_map(page, 1);
        page.storage().hold(Hold::Commits("side".to_owned()));
        use_for_design(page);
        forget_for_design(page);
        page.storage().release_all();
        assert!(!has_row(page, &design_id(page)), "{:?}", page.toasts());
        assert!(!has_saved(page));
    });
    browser.close_tab();
    browser.page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        assert!(!has_row(page, &design_id(page)));
        assert!(!has_saved(page));
        assert_eq!(summary(page), "");
    });
}

/// A rig or map chosen while a design's lighting is being read or fetched
/// stays. Fails when the old lookup is applied over the choice.
#[test]
fn a_choice_made_during_the_lookup_or_the_fetch_stays() {
    let (a, c) = (center_points(41.0), center_points(39.0));
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        let id_a = design_id(page);
        save_own(page, 1, 1);
        set_normal(page, "c.psdd", &c, 0, 3);

        // While the row is read.
        let applied = told(page, USING_SAVED);
        page.storage().hold(Hold::Read(format!("{id_a}/lighting")));
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), lit_by(0, 3));
        choose_rig(page, &rig(2));
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(2, 3));
        assert!(has_saved(page), "the row is still there and said so");
        assert!(summary(page).contains(&title(1)), "{}", summary(page));
        assert_eq!(told(page, USING_SAVED), applied);
        assert_eq!(stored_rig(page), rig(2));

        // While the map is fetched.
        open_file(page, "c.psdd", &c);
        page.storage().hold(Hold::Read(map_key(1)));
        open_file(page, "a.psdd", &a);
        choose_rig(page, &rig(4));
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(4, 3));
        assert_eq!(stored_rig(page), rig(4));

        // A map loaded meanwhile stays; the rest of the saved lighting applies.
        open_file(page, "c.psdd", &c);
        page.storage().hold(Hold::Read(map_key(1)));
        open_file(page, "a.psdd", &a);
        load_map(page, 5);
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(1, 5));

        // Without a choice the saved lighting applies.
        open_file(page, "c.psdd", &c);
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), lit_by(1, 1));
    });
}

/// A rig chosen while the normal lighting is on its way back replaces its
/// rig, and the rest of it still comes back. Fails when the design's own lighting becomes the
/// normal one instead.
#[test]
fn a_rig_chosen_during_a_restore_joins_the_normal_lighting() {
    let (a, c) = (center_points(41.0), center_points(39.0));
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        save_own(page, 1, 1);
        set_normal(page, "c.psdd", &c, 0, 3);
        open_file(page, "a.psdd", &a);
        page.storage().hold(Hold::Read(map_key(3)));
        open_file(page, "c.psdd", &c);
        choose_rig(page, &rig(2));
        assert_eq!(stored_rig(page), rig(2));
        page.storage().release_all();
        assert_eq!(shown(page), lit_by(2, 3));
        assert_eq!(stored_rig(page), rig(2));
    });
}

/// Stored bytes that are another map's are not loaded, when a design opens
/// and when the normal lighting comes back. Fails when any readable image under the key lights
/// the stone.
#[test]
fn a_stored_map_of_other_bytes_is_not_loaded() {
    let (a, c) = (center_points(41.0), center_points(39.0));
    Browser::new().page(|page| {
        let put = |key: String, level: u8| {
            database::seed("side", &Key::Text(key), Value::Bytes(map(level)))
                .expect("a text is a key");
        };
        open_file(page, "a.psdd", &a);
        show_panel(page);
        save_own(page, 1, 1);
        set_normal(page, "c.psdd", &c, 0, 3);

        put(map_key(1), 2);
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), (rig(1), None));
        assert!(page.app().hdr.is_none(), "no map is left to upload");
        assert_eq!(told(page, "is a different one"), 1, "{:?}", page.toasts());

        // The genuine bytes load again.
        put(map_key(1), 1);
        open_file(page, "c.psdd", &c);
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), lit_by(1, 1));

        // The normal lighting's map is checked the same way.
        put(map_key(3), 2);
        forget_for_design(page);
        assert_eq!(shown(page), (rig(0), None));
        assert!(page.app().hdr.is_none());
        assert_eq!(told(page, "is a different one"), 2, "{:?}", page.toasts());
    });
}

/// Controls: the loaded map is not fetched again, and a
/// missing one leaves the rig alone with a warning.
#[test]
fn a_loaded_map_is_not_fetched_and_a_missing_one_is_named() {
    let (a, c) = (center_points(41.0), center_points(39.0));
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &a);
        show_panel(page);
        save_own(page, 1, 1);
        set_normal(page, "c.psdd", &c, 0, 1);
        // A read of the map would now hang.
        page.storage().hold(Hold::Read(map_key(1)));
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), lit_by(1, 1));
        page.storage().release_all();

        set_normal(page, "c.psdd", &c, 2, 3);
        database::remove("side", &Key::Text(map_key(1))).expect("a text is a key");
        open_file(page, "a.psdd", &a);
        assert_eq!(shown(page), (rig(1), None));
        assert_eq!(told(page, "is missing from this browser"), 1);
    });
}
