//! The card of a path: the badge "In the view" and the hint of its button follow what the
//! picture draws, the button's word follows the preview, and a refusal greys out "Apply" and
//! "Explore Further".

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, PathActionsUnit, PathCardUnit, PathsBadge, PathsCard,
    PathsChip, PathsPictures, click, exists, find, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, LogicalPosition, ModelRc, VecModel, platform::WindowEvent};

/// A card with everything a card can show.
fn full_card() -> PathsCard {
    PathsCard {
        title: "Culet facets".into(),
        steps: 2,
        addresses: "Addresses: the center".into(),
        sentence: "Adds facets.".into(),
        status_line: "Cuts to meet points.".into(),
        has_warning: true,
        badges: ModelRc::new(VecModel::from(vec![
            PathsBadge {
                text: "Meet-point".into(),
                ..PathsBadge::default()
            },
            PathsBadge {
                text: "+5 facets".into(),
                ..PathsBadge::default()
            },
        ])),
        chips: chips(),
        angles_only: true,
        rocked_tilt_deg: 10,
        ..PathsCard::default()
    }
}

fn chips() -> ModelRc<PathsChip> {
    ModelRc::new(VecModel::from(vec![
        PathsChip {
            text: "Brilliance 84".into(),
            ..PathsChip::default()
        },
        PathsChip {
            text: "Fire 12".into(),
            ..PathsChip::default()
        },
    ]))
}

/// The unit with `card` in its stacked or row form.
fn card_unit(card: PathsCard, row_form: bool) -> PathCardUnit {
    let ui = PathCardUnit::new().expect("the unit is built");
    ui.set_d(card);
    ui.set_row_form(row_form);
    ui.set_card_w(if row_form { 620.0 } else { 340.0 });
    ui.set_card_h(if row_form { 350.0 } else { 540.0 });
    pump(0);
    ui
}

/// How far below the pictures the chips stand.
fn chips_below_pictures(ui: &PathCardUnit) -> f32 {
    let pictures = ElementHandle::find_by_element_type_name(ui, "PicturePair")
        .next()
        .expect("the pictures");
    let flow = ElementHandle::find_by_element_type_name(ui, "ChipFlow")
        .next()
        .expect("the chips");
    flow.absolute_position().y - pictures.absolute_position().y - pictures.size().height
}

#[test]
fn the_menu_button_of_a_card_shows_that_its_menu_is_open() {
    const MORE: &str = "More actions for Culet facets";

    on_ui_thread(|| {
        let ui = PathCardUnit::new().expect("the unit is built");
        // The caption "Compare..." needs enough room to keep the menu button in the action row.
        ui.set_card_w(400.0);
        pump(0);
        let expanded = || find(&ui, AccessibleRole::Button, MORE).accessible_expanded();
        assert_eq!(expanded(), Some(false));
        click(&find(&ui, AccessibleRole::Button, MORE));
        pump(0);
        assert_eq!(expanded(), Some(true));
        assert!(exists(&ui, "Keep as Trial Culet facets"));
        keys(&ui, "Escape");
        pump(600);
        assert_eq!(expanded(), Some(false));
    });
}

#[test]
fn both_forms_of_a_card_say_the_same() {
    const LABELS: [&str; 17] = [
        "Culet facets",
        "2 steps",
        "Addresses: the center",
        "Adds facets.",
        "Cuts to meet points.",
        "Meet-point",
        "+5 facets",
        "Brilliance 84",
        "Fire 12",
        "Angles only",
        "Face up",
        "Rocked 10\u{b0}",
        "More about Culet facets",
        "Preview Culet facets",
        "Compare Culet facets",
        "Apply Culet facets",
        "More actions for Culet facets",
    ];

    on_ui_thread(|| {
        let counts = [false, true].map(|row_form| {
            let ui = card_unit(full_card(), row_form);
            let more = Calls::<()>::default();
            let sink = more.sink();
            ui.on_more(move || sink(()));
            let counted =
                LABELS.map(|label| ElementHandle::find_by_accessible_label(&ui, label).count());
            click(&find(
                &ui,
                AccessibleRole::Button,
                "More about Culet facets",
            ));
            assert_eq!(more.take().len(), 1, "row form {row_form}");
            counted
        });
        for (label, (stacked, row)) in LABELS.into_iter().zip(counts[0].into_iter().zip(counts[1]))
        {
            assert!(stacked >= 1, "{label}");
            assert_eq!(stacked, row, "{label}");
        }
    });
}

/// The gallery gives the card its height; the actions stand at the lower edge of it.
#[test]
fn the_actions_of_a_card_stand_at_its_lower_edge() {
    let title_only = || PathsCard {
        title: "Culet facets".into(),
        ..PathsCard::default()
    };

    on_ui_thread(move || {
        for row_form in [false, true] {
            for card_h in [540.0, 350.0] {
                for card in [full_card(), title_only()] {
                    let ui = card_unit(card, row_form);
                    ui.set_card_h(card_h);
                    pump(0);

                    let tile = find(&ui, AccessibleRole::ListItem, "Path Culet facets");
                    let height = tile.size().height;
                    assert!(
                        (height - card_h).abs() < 0.5,
                        "{row_form} {card_h}: {height}"
                    );
                    let apply = find(&ui, AccessibleRole::Button, "Apply Culet facets");
                    let lower = apply.absolute_position().y + apply.size().height;
                    let edge = tile.absolute_position().y + height;
                    assert!(
                        (edge - lower - 12.0).abs() < 0.5,
                        "{row_form} {card_h}: {lower} of {edge}"
                    );
                }
            }
        }
    });
}

#[test]
fn a_card_leaves_out_what_it_does_not_have() {
    let bare = || PathsCard {
        title: "Culet facets".into(),
        chips: chips(),
        rocked_tilt_deg: 10,
        ..PathsCard::default()
    };

    on_ui_thread(move || {
        for row_form in [false, true] {
            let ui = card_unit(
                PathsCard {
                    steps: 1,
                    ..full_card()
                },
                row_form,
            );
            ui.set_previewed(true);
            ui.set_preview_shown(true);
            pump(0);
            assert!(!exists(&ui, "1 steps"));
            assert!(exists(&ui, "In the view"));

            let ui = card_unit(bare(), row_form);
            assert!(exists(&ui, "More about Culet facets"));
            assert!(!exists(&ui, "Angles only"));

            ui.set_advanced(false);
            pump(0);
            assert!(!exists(&ui, "More about Culet facets"));
            let gap = chips_below_pictures(&ui);
            assert!((gap - 8.0).abs() < 0.5, "row form {row_form}: {gap}");

            // The base tile: nothing to act on and nothing to swap to.
            let ui = card_unit(bare(), row_form);
            ui.set_is_base(true);
            pump(0);
            let tile = find(&ui, AccessibleRole::ListItem, "Culet facets");
            assert_eq!(tile.accessible_item_selectable(), Some(false));
            assert_eq!(tile.accessible_enabled(), Some(false));
            ui.set_hover_label("Your design, rocked 10\u{b0}".into());
            ui.set_pictures(PathsPictures {
                base_rocked: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(4, 4)),
                ..PathsPictures::default()
            });
            pump(0);
            for name in [
                "Preview Culet facets",
                "Apply Culet facets",
                "More actions for Culet facets",
            ] {
                assert!(!exists(&ui, name), "{name}");
            }
            let rocked = find(&ui, AccessibleRole::Image, "Rocked 10\u{b0}");
            let (at, size) = (rocked.absolute_position(), rocked.size());
            ui.window().dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0),
            });
            pump(0);
            assert!(!exists(&ui, "Your design, rocked 10\u{b0}"));
        }
    });
}

#[test]
fn the_rocked_card_picture_swaps_on_hover_in_both_card_forms() {
    on_ui_thread(|| {
        for row_form in [false, true] {
            let ui = card_unit(full_card(), row_form);
            ui.set_hover_label("Your design, rocked 10°".into());
            ui.set_pictures(PathsPictures {
                base_rocked: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(4, 4)),
                ..PathsPictures::default()
            });
            pump(0);
            let picture = find(&ui, AccessibleRole::Image, "Rocked 10°");
            let (at, size) = (picture.absolute_position(), picture.size());
            ui.window().dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0),
            });
            pump(0);
            assert_eq!(
                picture.accessible_label().as_deref(),
                Some("Your design, rocked 10°")
            );
            ui.window().dispatch_event(WindowEvent::PointerMoved {
                position: LogicalPosition::new(1.0, 1.0),
            });
            pump(0);
            assert_eq!(picture.accessible_label().as_deref(), Some("Rocked 10°"));
        }
    });
}

#[test]
fn a_refused_action_is_grey_and_says_why() {
    const APPLY: &str =
        "Apply this path as one undoable step. Your design stays in the Trials list.";

    on_ui_thread(|| {
        for refusal in ["", "Stale."] {
            let free = refusal.is_empty();
            let ui = PathActionsUnit::new().expect("the unit is built");
            ui.set_refusal(refusal.into());
            let applied = Calls::<()>::default();
            let sink = applied.sink();
            ui.on_apply(move || sink(()));
            let further = Calls::<()>::default();
            let sink = further.sink();
            ui.on_explore_further(move || sink(()));
            pump(0);

            let apply = find(&ui, AccessibleRole::Button, "Apply Culet facets");
            assert_eq!(apply.accessible_enabled(), Some(free), "{refusal:?}");
            let said = if free { APPLY } else { refusal };
            assert_eq!(apply.accessible_description().as_deref(), Some(said));
            click(&apply);
            for name in ["Preview Culet facets", "Compare Culet facets"] {
                let button = find(&ui, AccessibleRole::Button, name);
                assert_eq!(button.accessible_enabled(), Some(true), "{name}");
            }

            pump(600);
            click(&find(
                &ui,
                AccessibleRole::Button,
                "More actions for Culet facets",
            ));
            pump(0);
            let keep = find(&ui, AccessibleRole::Button, "Keep as Trial Culet facets");
            assert_eq!(keep.accessible_enabled(), Some(true), "{refusal:?}");
            let explore = find(
                &ui,
                AccessibleRole::Button,
                "Explore Further from Culet facets",
            );
            assert_eq!(explore.accessible_enabled(), Some(free), "{refusal:?}");
            if !free {
                assert_eq!(explore.accessible_description().as_deref(), Some(refusal));
            }
            pump(600);
            click(&explore);

            let calls = usize::from(free);
            assert_eq!(applied.take().len(), calls, "{refusal:?}");
            assert_eq!(further.take().len(), calls, "{refusal:?}");
        }
    });
}

#[test]
fn the_card_menu_in_simple_offers_nothing_it_cannot_show() {
    const KEPT: &str =
        "Apply this path as one undoable step. Your design stays in the Trials list.";
    const UNDONE: &str = "Apply this path as one undoable step. One Undo brings your design back.";
    const MORE: &str = "More actions for Culet facets";
    const FURTHER: &str = "Explore Further from Culet facets";
    const DISMISS: &str = "Dismiss Culet facets";

    on_ui_thread(|| {
        // `None` leaves the default, which is the Advanced interface.
        for chosen in [Some(false), Some(true), None] {
            let ui = PathActionsUnit::new().expect("the unit is built");
            if let Some(advanced) = chosen {
                ui.set_advanced(advanced);
            }
            let advanced = chosen.unwrap_or(true);
            let further = Calls::<()>::default();
            let sink = further.sink();
            ui.on_explore_further(move || sink(()));
            let dismissed = Calls::<()>::default();
            let sink = dismissed.sink();
            ui.on_dismiss(move || sink(()));
            pump(0);

            let apply = find(&ui, AccessibleRole::Button, "Apply Culet facets");
            let hint = if advanced { KEPT } else { UNDONE };
            assert_eq!(apply.accessible_description().as_deref(), Some(hint));
            let more = find(&ui, AccessibleRole::Button, MORE);
            let offered = if advanced {
                "Save as Variant, Keep as Trial, Explore Further, Dismiss"
            } else {
                "Explore Further, Dismiss"
            };
            assert_eq!(more.accessible_description().as_deref(), Some(offered));

            click(&more);
            pump(0);
            for name in ["Save as Variant Culet facets", "Keep as Trial Culet facets"] {
                assert_eq!(exists(&ui, name), advanced, "{chosen:?} {name}");
            }
            for name in [FURTHER, DISMISS] {
                assert!(exists(&ui, name), "{chosen:?} {name}");
            }
            for name in [FURTHER, DISMISS] {
                if !exists(&ui, name) {
                    pump(600);
                    click(&more);
                    pump(0);
                }
                pump(600);
                click(&find(&ui, AccessibleRole::Button, name));
                pump(0);
                assert!(!exists(&ui, DISMISS), "{chosen:?} {name}: the menu stays");
            }
            assert_eq!(further.take().len(), 1, "{chosen:?}");
            assert_eq!(dismissed.take().len(), 1, "{chosen:?}");
        }
    });
}

#[test]
fn a_card_hands_its_interface_to_its_menu() {
    on_ui_thread(|| {
        let ui = PathCardUnit::new().expect("the unit is built");
        ui.set_advanced(false);
        // Wide enough for the menu button in the test font, as above.
        ui.set_card_w(400.0);
        pump(0);
        click(&find(
            &ui,
            AccessibleRole::Button,
            "More actions for Culet facets",
        ));
        pump(0);
        assert!(exists(&ui, "Dismiss Culet facets"), "the menu is open");
        assert!(!exists(&ui, "Keep as Trial Culet facets"));
        assert!(!exists(&ui, "More about Culet facets"));
    });
}

#[test]
fn the_badge_says_in_the_view_only_for_a_drawn_preview() {
    const DRAWN: &str = "The path is in the picture. Press to end the preview.";
    const HELD: &str = "This view shows your design. Switch to Solid or Diagram to see the path. \
                        Press to end the preview.";
    const OFF: &str = "Show this path in the picture. Nothing changes until you apply it.";

    on_ui_thread(|| {
        for row_form in [false, true] {
            for (previewed, shown, badge, word, hint) in [
                (true, true, true, "Previewing", DRAWN),
                (true, false, false, "Previewing", HELD),
                (false, false, false, "Preview", OFF),
            ] {
                let ui = PathCardUnit::new().expect("the unit is built");
                ui.set_row_form(row_form);
                ui.set_previewed(previewed);
                ui.set_preview_shown(shown);
                pump(0);
                let case = (row_form, previewed, shown);
                assert_eq!(exists(&ui, "In the view"), badge, "{case:?}");
                // The button's name for a reader is its word and the card's title.
                let button = find(&ui, AccessibleRole::Button, &format!("{word} Culet facets"));
                assert_eq!(
                    button.accessible_description().as_deref(),
                    Some(hint),
                    "{case:?}"
                );
            }
        }
    });
}
