//! The scope around the lifted guide card: F6, Escape and Tab between it and the dialog.

use pleochroma_cut_ui_units::{
    Calls, GuideLayerUnit, GuideModel, GuideStepData, focus_path, holds_focus, keys, on_ui_thread,
    pump,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// Where the keyboard is: a control of the card, the scope around it, or what lies below.
fn place(ui: &GuideLayerUnit) -> &'static str {
    if focus_path(ui).iter().any(|name| name.starts_with("GuidePanel")) {
        return "card";
    }
    if holds_focus(ui, "GuideOverlayLayer::aside") {
        return "aside";
    }
    ["dialog", "spare", "base"]
        .into_iter()
        .find(|name| holds_focus(ui, &format!("GuideLayerUnit::{name}")))
        .unwrap_or("nobody")
}

fn press(ui: &GuideLayerUnit, key: &str) {
    keys(ui, key);
    pump(0);
}

struct Fixture {
    ui: GuideLayerUnit,
    dismissed: Calls<()>,
    other: Calls<SharedString>,
    base: Calls<SharedString>,
}

fn fixture(parked: bool, open: bool) -> Fixture {
    let ui = GuideLayerUnit::new().expect("the unit is built");
    let dismissed = Calls::default();
    let count = dismissed.sink();
    ui.on_dismissed(move || count(()));
    let other = Calls::default();
    ui.on_other(other.sink());
    let base = Calls::default();
    ui.on_base_key(base.sink());
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData::default()])));
    guide.set_open(true);
    ui.set_parked(parked);
    ui.set_open(open);
    pump(0);
    pump(0);
    Fixture {
        ui,
        dismissed,
        other,
        base,
    }
}

/// A fixture with a dialog, the card lifted and F6 pressed.
fn aside() -> Fixture {
    let fixture = fixture(true, true);
    press(&fixture.ui, "F6");
    assert_eq!(place(&fixture.ui), "aside", "{:?}", focus_path(&fixture.ui));
    fixture
}

fn press_to(ui: &GuideLayerUnit, key: &str, expected: &str) {
    press(ui, key);
    assert_eq!(place(ui), expected, "{key}: {:?}", focus_path(ui));
}

#[test]
fn f6_walks_to_the_guide_card_and_back() {
    on_ui_thread(|| {
        press_to(&aside().ui, "F6", "dialog");

        let escaped = aside();
        press_to(&escaped.ui, "Escape", "dialog");
        assert_eq!(escaped.dismissed.take(), [] as [(); 0]);

        let typed = aside();
        press_to(&typed.ui, "x", "aside");
        assert_eq!(typed.other.take(), [] as [slint::SharedString; 0]);
        assert_eq!(typed.base.take(), [] as [slint::SharedString; 0]);

        let walked = aside();
        press_to(&walked.ui, "Tab", "card");
        for _ in 0..11 {
            if place(&walked.ui) == "card" {
                press(&walked.ui, "Tab");
            }
        }
        assert_eq!(place(&walked.ui), "dialog", "{:?}", focus_path(&walked.ui));

        let closed = fixture(true, true);
        closed.ui.global::<GuideModel>().set_open(false);
        pump(0);
        press_to(&closed.ui, "F6", "dialog");

        press_to(&aside().ui, "Shift+Tab", "dialog");

        let round = aside();
        press_to(&round.ui, "Tab", "card");
        press_to(&round.ui, "Shift+Tab", "aside");
        press_to(&round.ui, "Shift+Tab", "dialog");
    });
}

#[test]
fn a_card_that_is_not_lifted_is_no_tab_stop_of_its_own() {
    on_ui_thread(|| {
        let docked = fixture(false, false);
        let mut card_seen = false;
        for _ in 0..12 {
            press(&docked.ui, "Tab");
            let here = place(&docked.ui);
            assert_ne!(here, "aside");
            card_seen |= here == "card";
        }
        assert!(card_seen);
        for _ in 0..12 {
            if place(&docked.ui) == "card" {
                break;
            }
            press(&docked.ui, "Tab");
        }
        assert_eq!(place(&docked.ui), "card");
        drop(docked.base.take());
        press(&docked.ui, "Escape");
        assert_eq!(
            docked.base.take(),
            [SharedString::from(slint::platform::Key::Escape)]
        );
    });
}
