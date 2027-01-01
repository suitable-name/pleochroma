//! Solid and Diagram read a picked facet from the frame now on screen.

use pleochroma_web::{
    AppModel, ConfirmModel, SolidModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, platform::WindowEvent};

use crate::designs::{PAVILION_ROW, center_points, open};

#[derive(Clone, Copy)]
enum View {
    Solid,
    Diagram,
}

impl View {
    fn open(self, page: &Page) {
        page.click(match self {
            Self::Solid => "Solid",
            Self::Diagram => "Diagram",
        });
        page.settle();
    }

    const fn area(self) -> &'static str {
        match self {
            Self::Solid => "SolidView::touch",
            Self::Diagram => "DiagramView::touch",
        }
    }

    fn readout(self, page: &Page) -> String {
        let model = page.ui().global::<SolidModel>();
        match self {
            Self::Solid => model.get_hover_text().into(),
            Self::Diagram => model.get_diagram_hover_text().into(),
        }
    }
}

fn readouts(page: &Page) -> [String; 2] {
    [View::Solid, View::Diagram].map(|view| view.readout(page))
}

fn leave_window(page: &Page) {
    page.ui().window().dispatch_event(WindowEvent::PointerExited);
    page.settle();
}

fn crown_angle(text: &str, degrees: f64) -> bool {
    text.contains("C1") && text.split(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .any(|token| token.parse::<f64>().is_ok_and(|angle| (angle - degrees).abs() < 0.001))
}

fn find_hit(page: &Page, view: View, accepts: impl Fn(&str) -> bool) -> (f32, f32) {
    let (left, top, width, height) = page.rect_of_id(view.area());
    for across in 1_u8..20 {
        for down in 1_u8..20 {
            let at = (
                width.mul_add(f32::from(across) / 20.0, left),
                height.mul_add(f32::from(down) / 20.0, top),
            );
            page.pointer_move(at.0, at.1);
            if accepts(&view.readout(page)) {
                return at;
            }
        }
    }
    panic!("no matching live hit in {}", view.area());
}

#[test]
fn the_picked_facets_angle_follows_the_frame_without_another_click() {
    for view in [View::Solid, View::Diagram] {
        Browser::new().page(|page| {
            open(page, &center_points(41.0));
            view.open(page);
            let empty = find_hit(page, view, str::is_empty);
            let facet = find_hit(page, view, |text| crown_angle(text, 34.5));
            let original = view.readout(page);

            page.click_at(facet);
            page.pointer_move(empty.0, empty.1);
            assert_eq!(view.readout(page), original, "the real click holds its facet");

            page.double_click_nth_id("TierTableRow::angle-cell", 3);
            page.type_text("35.5");
            page.press("Return");
            page.wait_ms(300);
            page.workers().finish_solves();
            page.settle();
            let edited = view.readout(page);
            assert!(crown_angle(&edited, 35.5), "{}: {edited}", view.area());
            assert_ne!(edited, original);

            let other = find_hit(page, view, |text| {
                !text.is_empty() && !text.starts_with("Index ") && text != edited
            });
            assert_ne!(other, empty);
            page.pointer_move(empty.0, empty.1);
            assert_eq!(view.readout(page), edited, "hovering another facet keeps the click");

            leave_window(page);
            assert_eq!(view.readout(page), edited, "leaving the window preserves a real pick");
            let previous_design = page.app().design_epoch;
            page.open_design(&center_points(43.0));
            page.wait_ms(300);
            let confirm = page.ui().global::<ConfirmModel>();
            assert!(confirm.get_open(), "{}: {:?}", view.area(), page.toasts());
            assert_eq!(confirm.get_heading(), "Unsaved Changes");
            page.click_control("Discard");
            page.wait_ms(300);
            page.workers().finish_solves();
            page.settle();
            assert!(!confirm.get_open(), "{}: {:?}", view.area(), page.toasts());

            {
                let app = page.app();
                assert_ne!(
                    app.design_epoch,
                    previous_design,
                    "{} did not replace the design",
                    view.area()
                );
                let design = app.design.as_ref().expect("the replacement design opened");
                let pavilion = &design.session.design.tiers[PAVILION_ROW];
                assert_eq!((pavilion.name.as_str(), pavilion.angle_deg), ("P1", -43.0));
                assert!(
                    app.drawn_solved().is_some(),
                    "{} has no current solved design",
                    view.area()
                );
            }
            // The Discard button can leave the pointer over a facet of the new stone.
            let after_discard = readouts(page);
            leave_window(page);
            assert_eq!(
                readouts(page),
                ["", ""],
                "{}: replacement after PointerExited (after Discard: {after_discard:?})",
                view.area()
            );

            find_hit(page, view, |text| crown_angle(text, 34.5));
            leave_window(page);
            assert_eq!(readouts(page), ["", ""], "{}: a fresh hover is not a pick", view.area());
        });
    }
}

/// The same facet is still under a stationary cursor on the second document. Only a new
/// pointer event should expose its label after the document is replaced.
#[test]
fn a_new_document_forgets_the_stationary_hover_and_old_pick() {
    for view in [View::Solid, View::Diagram] {
        Browser::new().page(|page| {
            let design = center_points(41.0);
            open(page, &design);
            view.open(page);

            let picked = find_hit(page, view, |text| {
                !text.is_empty() && !text.starts_with("Index ") && !crown_angle(text, 34.5)
            });
            let picked_label = view.readout(page);
            page.click_at(picked);
            leave_window(page);
            assert_eq!(view.readout(page), picked_label, "{}: the pick is held", view.area());

            let hovered = find_hit(page, view, |text| crown_angle(text, 34.5));
            let hover_label = view.readout(page);
            assert_ne!(hover_label, picked_label);
            let epoch = page.app().design_epoch;
            page.wait_ms(150);
            assert_eq!(page.app().design_epoch, epoch);
            assert_eq!(view.readout(page), hover_label, "{}: same-epoch hover", view.area());
            leave_window(page);
            assert_eq!(view.readout(page), picked_label, "{}: same-epoch pick", view.area());
            page.pointer_move(hovered.0, hovered.1);
            assert_eq!(view.readout(page), hover_label);

            // A differently named file with the same geometry keeps the hit under the pointer.
            // Ctrl+O goes through the real file picker without moving the pointer.
            page.pick_file("replacement.psdd", design.into_bytes());
            page.press("Ctrl+O");
            page.wait_ms(300);
            assert_ne!(page.app().design_epoch, epoch, "{}: replacement opened", view.area());
            assert_eq!(readouts(page), ["", ""], "{}: replacement awaiting solve", view.area());
            page.workers().finish_solves();
            assert!(page.app().drawn_solved().is_some(), "{}: replacement was solved", view.area());
            assert_eq!(readouts(page), ["", ""], "{}: previous pointer was forgotten", view.area());

            leave_window(page);
            page.pointer_move(hovered.0, hovered.1);
            assert_eq!(view.readout(page), hover_label, "{}: the same point is a real hit", view.area());
            leave_window(page);
            assert_eq!(readouts(page), ["", ""], "{}: no old pick behind the hover", view.area());
        });
    }
}

#[test]
fn replacement_clears_the_hidden_readouts_before_its_solve_finishes() {
    for view in [View::Solid, View::Diagram] {
        Browser::new().page(|page| {
            open(page, &center_points(41.0));
            view.open(page);
            let point = find_hit(page, view, |text| crown_angle(text, 34.5));
            let original = view.readout(page);
            page.click_at(point);
            leave_window(page);
            assert_eq!(view.readout(page), original, "{}: the pick is held", view.area());

            page.click("Render");
            page.settle();
            let render_tab = || page.ui().global::<AppModel>().get_view_tab();
            assert_eq!(render_tab(), 0, "the facet views are hidden");
            assert_eq!(view.readout(page), original, "{}: the pick is held while hidden", view.area());

            let previous_design = page.app().design_epoch;
            page.open_design(&center_points(43.0));
            // Center-point targets solve on a worker. Let the view react before that worker runs.
            page.wait_ms(300);
            assert_eq!(render_tab(), 0, "the replacement stays on Render");
            {
                let app = page.app();
                assert_ne!(app.design_epoch, previous_design, "the replacement must be installed");
                assert!(app.drawn_solved().is_none(), "the replacement is still awaiting its solve");
            }
            assert_eq!(readouts(page), ["", ""], "{}: hidden after replacement", view.area());

            page.workers().finish_solves();
            view.open(page);
            assert_eq!(readouts(page), ["", ""], "{}: remounted after replacement", view.area());
        });
    }
}
