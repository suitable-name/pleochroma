//! Rust-side wiring for the Diagram view mode's own hover/click callbacks.
//!
//! `SolidPreviewModel`'s `diagram_facet_hover`/`diagram_facet_click`, raised by
//! `solid_viewport.slint` -- see that component's own doc comment for why Diagram mode
//! needs separate callbacks from the Solid rasterizer's `facet_hover`/`facet_click`.
//!
//! These callbacks need no `Design` or `FacetMap`: the worker builds the facet-id-indexed
//! hover text and tier tables ([`super::preview_state::PreviewFrame::hover_text`])
//! and hands them over, with the frame, as one shared [`DiagramShown`] value. So this module
//! needs no dependency on `gui::editor`.

use super::{
    diagram2d::DiagramFrame,
    facet_selection::{
        ClickAction, ClickHit, click_action, click_context, drawn_held_over, run_click,
        selected_facet_id, set_hovered_facet,
    },
    preview_state::{FacetOwners, SolidPreviewState},
};
use crate::{EditorModel, MainWindow, SolidPreviewModel};
use pleochroma_solid::preview::{
    panel_kind_from_index,
    view::{contain_pixel, panel_index_or_none, toggle_enlarged_panel},
};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The diagram on screen with the tables of the stone it shows.
pub struct ShownDiagram {
    /// The frame drawn: its facet pick, its index wheel's tooth pick and its panel layout.
    pub frame: DiagramFrame,
    /// Facet id -> hover tooltip text of the frame's stone.
    pub hover_text: Arc<Vec<String>>,
    /// Facet id -> owning flat and concave tier of the frame's stone.
    pub owners: Arc<FacetOwners>,
}

impl ShownDiagram {
    /// The frame pixel under the LOGICAL pointer position `logical` in a view of the logical
    /// size `viewport`, `None` off the picture.
    ///
    /// The frame is drawn at the raster size of its request and shown with `image-fit:
    /// contain`, so the pointer is mapped through the frame's own size, which after a window
    /// resize is not the viewport's size.
    fn pixel_at(&self, logical: (f32, f32), viewport: (f32, f32)) -> Option<(u32, u32)> {
        contain_pixel(
            logical.0,
            logical.1,
            viewport.0,
            viewport.1,
            self.frame.width(),
            self.frame.height(),
        )
    }

    /// What lies under the pointer: a facet, else a tooth of the index wheel, else the
    /// background (also off the picture).
    #[must_use]
    pub fn hit_at(&self, logical: (f32, f32), viewport: (f32, f32)) -> ClickHit {
        let Some((x, y)) = self.pixel_at(logical, viewport) else {
            return ClickHit::Background;
        };
        self.frame
            .pick_at(x, y)
            .map(ClickHit::Facet)
            .or_else(|| self.frame.tooth_at(x, y).map(ClickHit::Tooth))
            .unwrap_or(ClickHit::Background)
    }

    /// The label of `facet`, empty for an unknown id.
    #[must_use]
    pub fn label(&self, facet: u32) -> String {
        self.hover_text
            .get(facet as usize)
            .cloned()
            .unwrap_or_default()
    }
}

/// `None` while no diagram is on screen.
///
/// Written by `SlintSolidSink::apply` from `PreviewFrame::diagram` and the tables of the same
/// frame.
pub type DiagramShown = Arc<Mutex<Option<ShownDiagram>>>;

/// The shown diagram, locked (poison-tolerant).
fn lock_shown(shown: &DiagramShown) -> MutexGuard<'_, Option<ShownDiagram>> {
    shown.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The hovered facet and the readout's text at `at` on the shown diagram.
fn hover_of(
    diagram: &ShownDiagram,
    at: (f32, f32),
    viewport: (f32, f32),
) -> (Option<u32>, String) {
    match diagram.hit_at(at, viewport) {
        ClickHit::Facet(facet) => (Some(facet), diagram.label(facet)),
        ClickHit::Tooth(tooth) => (None, format!("Index {tooth}")),
        // The picked facet's label stays readable beside it. It is read from the shown
        // diagram's table, so an angle dragged since the click reads at its new value.
        ClickHit::Background => {
            let picked = selected_facet_id().map(|facet| diagram.label(facet));
            (None, picked.unwrap_or_default())
        }
    }
}

/// Tells the UI harness what a hover over the Diagram resolved.
#[cfg(feature = "ui-harness")]
fn record_hover(
    ui: &MainWindow,
    shown: &DiagramShown,
    (x, y): (f32, f32),
    facet_id: Option<u32>,
    text: &str,
) {
    let (pick_dimensions, label_count) =
        lock_shown(shown)
            .as_ref()
            .map_or((None, None), |diagram| {
                (
                    Some((diagram.frame.width(), diagram.frame.height())),
                    Some(diagram.hover_text.len()),
                )
            });
    crate::harness_support::record_hover_diagnostic(
        crate::harness_support::HoverViewport::Diagram,
        crate::harness_support::HoverProbe {
            logical_x: x,
            logical_y: y,
            scale: ui.window().scale_factor(),
            pick_dimensions,
            facet_id,
            label_count,
            resolved_label: Some(text.to_string()),
        },
    );
}

/// Wires `SolidPreviewModel`'s `diagram_facet_hover`/`diagram_facet_click`. Call once from
/// `gui::build_main_window`, alongside the ordinary Solid hover/click wiring.
///
/// The writes go through [`super::facet_selection`], which merges them into the overlay
/// the Solid view shares: a hover sets only the hovered facet, a click sets the clicked
/// facet as the manipulation handles' anchor, and neither clears the other's outline,
/// multi-selection or drag followers. The hover highlight clears exactly when
/// `diagram_hover_text` does.
///
/// `x`/`y` arrive from Slint in logical pixels, while the pick data is the drawn frame's
/// raster, so they are mapped through that frame's size ([`ShownDiagram::hit_at`]). Without a
/// current diagram the hover empties the readout and the click does nothing.
pub fn setup_diagram_hover_and_click_callbacks(
    ui: &MainWindow,
    shown: &DiagramShown,
    preview_state: &Arc<SolidPreviewState>,
) {
    {
        let shown = Arc::clone(shown);
        let preview_state = Arc::clone(preview_state);
        let ui_weak = ui.as_weak();
        ui.global::<SolidPreviewModel>()
            .on_diagram_facet_hover(move |x: f32, y: f32| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let model = ui.global::<SolidPreviewModel>();
                let viewport = (model.get_viewport_width(), model.get_viewport_height());
                // Read under the lock; the setters run after it.
                let (facet, text) = lock_shown(&shown)
                    .as_ref()
                    .filter(|_| !drawn_held_over())
                    .map_or_else(Default::default, |diagram| {
                        hover_of(diagram, (x, y), viewport)
                    });
                #[cfg(feature = "ui-harness")]
                record_hover(&ui, &shown, (x, y), facet, &text);
                model.set_diagram_hover_text(text.into());
                // Only the hover clears; the clicked facet stays lit.
                set_hovered_facet(&preview_state, facet);
            });
    }

    {
        let shown = Arc::clone(shown);
        let preview_state = Arc::clone(preview_state);
        let ui_weak = ui.as_weak();
        ui.global::<SolidPreviewModel>()
            .on_diagram_facet_click(move |x: f32, y: f32| {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                handle_diagram_facet_click(&ui, (x, y), &shown, &preview_state);
            });
    }
}

/// Wires `SolidPreviewModel.diagram_double_click`: enlarge the panel under the pointer.
///
/// A double-click on a panel enlarges it to fill the view, and a double-click while
/// a panel is enlarged (or on no panel) goes back to all three -- the same rule as
/// the web app, through `pleochroma_solid::preview::view::toggle_enlarged_panel`.
///
/// The panel under the pointer is read from the diagram frame on screen
/// (`DiagramFrame::panel_at`), through the drawn frame's size like the hover and click
/// callbacks. The held-over picture cannot change the layout. Only the property is written here; the
/// redraw follows from its `changed` handler, so a pill click, the Escape key and this
/// double-click share one redraw path.
pub fn setup_diagram_double_click_callback(
    ui: &MainWindow,
    shown: &DiagramShown,
) {
    let shown = Arc::clone(shown);
    let ui_weak = ui.as_weak();
    ui.global::<SolidPreviewModel>()
        .on_diagram_double_click(move |x: f32, y: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let model = ui.global::<SolidPreviewModel>();
            let viewport = (model.get_viewport_width(), model.get_viewport_height());
            // The outer `None` is no diagram, the inner one no panel under the pointer.
            let clicked = lock_shown(&shown)
                .as_ref()
                .filter(|_| !drawn_held_over())
                .map(|diagram| {
                    diagram
                        .pixel_at((x, y), viewport)
                        .and_then(|(px, py)| diagram.frame.panel_at(px, py))
                });
            let Some(clicked) = clicked else {
                return;
            };
            let next = toggle_enlarged_panel(
                panel_kind_from_index(model.get_diagram_enlarged_panel()),
                clicked,
            );
            model.set_diagram_enlarged_panel(panel_index_or_none(next));
        });
}

/// [`setup_diagram_hover_and_click_callbacks`]'s click handler body -- split
/// out purely to keep that function under clippy's function-length lint.
fn handle_diagram_facet_click(
    ui: &MainWindow,
    at: (f32, f32),
    shown: &DiagramShown,
    preview_state: &SolidPreviewState,
) {
    let model = ui.global::<SolidPreviewModel>();
    let viewport = (model.get_viewport_width(), model.get_viewport_height());
    // Cloned out of the lock: running the click calls into Slint.
    let under_pointer = lock_shown(shown).as_ref().map(|diagram| {
        (
            diagram.hit_at(at, viewport),
            Arc::clone(&diagram.owners),
            Arc::clone(&diagram.hover_text),
        )
    });
    let Some((hit, owners, labels)) = under_pointer else {
        return;
    };
    let live_cut = preview_state.live_cut_tiers();
    let context = click_context(ui, &owners, live_cut.as_deref());
    let action = click_action(&context, hit);
    run_click(ui, preview_state, action);
    match action {
        ClickAction::Clear => {
            ui.global::<EditorModel>().invoke_highlight_tooth(-1);
            // Nothing is selected any more, so the tooltip must not keep the old label.
            model.set_diagram_hover_text("".into());
        }
        ClickAction::Pick { facet, .. } => {
            // The clicked facet's own label, the same one the hover shows. The hover's miss
            // branch re-reads it for the selected facet, so it survives the pointer leaving
            // the facet.
            let label = labels.get(facet as usize).cloned().unwrap_or_default();
            model.set_diagram_hover_text(label.into());
        }
        ClickAction::Ignore | ClickAction::Tooth(_) => {}
    }
}

/// A drawn diagram for the tests of the Diagram's handlers and of the sink.
#[cfg(test)]
pub(in crate::gui) mod test_diagrams {
    use super::ShownDiagram;
    use crate::gui::solid_preview::{
        mesh_cache::MeshCache, preview_state::FacetOwners, raster::SolidRasterizer,
    };
    use pleochroma_solid::preview::{
        RedrawRequest, ViewMode, WorkerMemory, build_planned_frame, render_request,
        test_pins::pin_plan_job,
    };
    use std::sync::Arc;

    /// The Diagram of `pin_design()` at `size`, with its own labels and owners.
    pub(in crate::gui) fn shown(size: (u32, u32)) -> ShownDiagram {
        let planned = build_planned_frame(pin_plan_job(ViewMode::Diagram, size, None));
        let frame = render_request(
            &mut MeshCache::default(),
            &mut SolidRasterizer::one_pixel(),
            &mut SolidRasterizer::one_pixel(),
            &mut WorkerMemory::default(),
            RedrawRequest::Planned(Box::new(planned)),
        )
        .expect("a planned request resolves");
        let hover_text = Arc::new(frame.tables.hover_text.clone());
        let owners = Arc::new(FacetOwners {
            flat: frame.tables.facet_tier.clone(),
            concave: frame.tables.facet_concave_tier.clone(),
        });
        ShownDiagram {
            frame: frame.diagram.expect("the Diagram view draws a diagram"),
            hover_text,
            owners,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{test_diagrams::shown, *};
    use crate::{
        EditorTierItem, ManipulateModel,
        gui::solid_preview::{
            facet_selection::{
                cached_overlay, follow_selected_row, forget_document, note_drawn_held_over,
                note_drawn_numbering,
            },
            preview_state::NullSink,
        },
    };
    use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
    use pleochroma_solid::{diagram2d::PanelKind, preview::test_pins::pin_design};
    use slint::{ModelRc, VecModel};

    /// The first pixel, row by row, for which `pick` answers, with the answer.
    fn first_pixel<T>(
        diagram: &ShownDiagram,
        pick: impl Fn(u32, u32) -> Option<T>,
    ) -> (u32, u32, T) {
        let (width, height) = (diagram.frame.width(), diagram.frame.height());
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .find_map(|(x, y)| pick(x, y).map(|found| (x, y, found)))
            .expect("the diagram has such a pixel")
    }

    /// The middle of pixel `(x, y)` in a view of the frame's own size.
    fn middle(x: u32, y: u32) -> (f32, f32) {
        let coordinate =
            |value: u32| f32::from(u16::try_from(value).expect("a small frame")) + 0.5;
        (coordinate(x), coordinate(y))
    }

    /// A tooth of the index wheel beside every facet, as a position and its number.
    fn a_tooth(diagram: &ShownDiagram) -> ((f32, f32), u32) {
        let frame = &diagram.frame;
        let (x, y, tooth) = first_pixel(diagram, |x, y| {
            frame
                .pick_at(x, y)
                .is_none()
                .then(|| frame.tooth_at(x, y))
                .flatten()
        });
        (middle(x, y), tooth)
    }

    /// A position with neither a facet nor a tooth.
    fn the_background(diagram: &ShownDiagram) -> (f32, f32) {
        let frame = &diagram.frame;
        let (x, y, ()) = first_pixel(diagram, |x, y| {
            (frame.pick_at(x, y).is_none() && frame.tooth_at(x, y).is_none()).then_some(())
        });
        middle(x, y)
    }

    /// A facet of a flat tier other than `not`, as a position, its id and its tier.
    fn a_facet(diagram: &ShownDiagram, not: Option<usize>) -> ((f32, f32), u32, usize) {
        let (x, y, (facet, tier)) = first_pixel(diagram, |x, y| {
            let facet = diagram.frame.pick_at(x, y)?;
            let tier = diagram.owners.flat.get(facet as usize).copied().flatten()?;
            (Some(tier) != not).then_some((facet, tier))
        });
        (middle(x, y), facet, tier)
    }

    fn set_viewport(ui: &MainWindow, width: f32, height: f32) {
        let model = ui.global::<SolidPreviewModel>();
        model.set_viewport_width(width);
        model.set_viewport_height(height);
    }

    #[test]
    fn the_pointer_is_mapped_through_the_shown_diagrams_own_size() {
        let diagram = shown((200, 100));
        let cases = [
            ((0.0, 0.0), (400.0, 200.0), Some((0, 0))),
            ((399.9, 199.9), (400.0, 200.0), Some((199, 99))),
            ((400.0, 100.0), (400.0, 200.0), None),
            ((-0.5, 10.0), (400.0, 200.0), None),
            ((200.0, 99.0), (400.0, 400.0), None),
            ((200.0, 100.0), (400.0, 400.0), Some((100, 0))),
            ((10.0, 10.0), (0.0, 200.0), None),
        ];
        for (point, viewport, pixel) in cases {
            assert_eq!(
                diagram.pixel_at(point, viewport),
                pixel,
                "{point:?} in {viewport:?}"
            );
        }
        assert_eq!(
            diagram.hit_at((200.0, 20.0), (400.0, 400.0)),
            ClickHit::Background
        );
    }

    #[test]
    fn the_label_of_a_hit_is_the_label_of_the_same_diagram() {
        let diagram = shown((480, 240));
        let viewport = (480.0, 240.0);
        let (x, y, facet) = first_pixel(&diagram, |x, y| diagram.frame.pick_at(x, y));
        assert_eq!(
            diagram.hit_at(middle(x, y), viewport),
            ClickHit::Facet(facet)
        );
        assert_eq!(diagram.label(facet), diagram.hover_text[facet as usize]);
        assert_ne!(diagram.label(facet), "");

        let (tooth_at, tooth) = a_tooth(&diagram);
        assert_eq!(diagram.hit_at(tooth_at, viewport), ClickHit::Tooth(tooth));
        assert_eq!(
            diagram.hit_at(the_background(&diagram), viewport),
            ClickHit::Background
        );
        assert_eq!(diagram.label(u32::MAX), "");
    }

    #[test]
    fn without_a_diagram_there_is_no_readout_no_click_and_no_enlarged_panel() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = SolidPreviewState::new(Arc::new(NullSink));
            let shown = DiagramShown::default();
            setup_diagram_hover_and_click_callbacks(&ui, &shown, &state);
            setup_diagram_double_click_callback(&ui, &shown);
            let model = ui.global::<SolidPreviewModel>();
            let editor = ui.global::<EditorModel>();
            let teeth = Calls::<i32>::default();
            editor.on_highlight_tooth(teeth.sink());
            model.set_diagram_hover_text("old".into());
            set_viewport(&ui, 400.0, 200.0);
            editor.set_selected_tier_index(2);

            model.invoke_diagram_facet_hover(100.0, 50.0);
            assert_eq!(model.get_diagram_hover_text(), "");
            assert_eq!(cached_overlay().hovered, None);
            model.invoke_diagram_facet_click(100.0, 50.0);
            assert_eq!(editor.get_selected_tier_index(), 2);
            model.invoke_diagram_double_click(100.0, 50.0);
            assert_eq!(model.get_diagram_enlarged_panel(), -1);
            assert_eq!(teeth.take(), Vec::<i32>::new());
        });
    }

    #[test]
    fn a_clicked_tooth_is_highlighted_once_each_time() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = SolidPreviewState::new(Arc::new(NullSink));
            let diagram = shown((480, 240));
            let (tooth_at, tooth) = a_tooth(&diagram);
            let background = the_background(&diagram);
            let shown: DiagramShown = Arc::new(Mutex::new(Some(diagram)));
            note_drawn_numbering(1);
            setup_diagram_hover_and_click_callbacks(&ui, &shown, &state);
            let teeth = Calls::<i32>::default();
            ui.global::<EditorModel>().on_highlight_tooth(teeth.sink());
            set_viewport(&ui, 480.0, 240.0);
            let click = |(x, y): (f32, f32)| {
                ui.global::<SolidPreviewModel>()
                    .invoke_diagram_facet_click(x, y);
                pump(0);
                pump(0);
                teeth.take()
            };
            let number = tooth.cast_signed();
            assert_eq!(click(tooth_at), [number]);
            assert_eq!(click(tooth_at), [number], "the same tooth again");
            assert_eq!(click(background), [-1]);
        });
    }

    #[test]
    fn a_click_into_the_diagram_does_what_the_readout_says() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = SolidPreviewState::new(Arc::new(NullSink));
            let diagram = shown((480, 240));
            let (f_at, f, t) = a_facet(&diagram, None);
            let (_, _, other_row) = a_facet(&diagram, Some(t));
            let (tooth_at, n) = a_tooth(&diagram);
            let background = the_background(&diagram);
            let label = diagram.label(f);
            let shown: DiagramShown = Arc::new(Mutex::new(Some(diagram)));
            note_drawn_numbering(1);
            note_drawn_held_over(false);
            setup_diagram_hover_and_click_callbacks(&ui, &shown, &state);
            let model = ui.global::<SolidPreviewModel>();
            let editor = ui.global::<EditorModel>();
            let rows = vec![EditorTierItem::default(); pin_design().tiers.len()];
            editor.set_tiers(ModelRc::new(VecModel::from(rows)));
            set_viewport(&ui, 480.0, 240.0);
            let hover = |(x, y): (f32, f32)| model.invoke_diagram_facet_hover(x, y);
            let click = |(x, y): (f32, f32)| model.invoke_diagram_facet_click(x, y);
            let seen = || {
                (
                    editor.get_selected_tier_index(),
                    model.get_diagram_hover_text().to_string(),
                    selected_facet_id(),
                )
            };
            let row = |tier: usize| i32::try_from(tier).expect("a short table");
            let tooth_text = format!("Index {n}");

            hover(f_at);
            assert_eq!(seen(), (-1, label.clone(), None), "hover f");
            assert_eq!(cached_overlay().hovered, Some(f));
            click(f_at);
            assert_eq!(seen(), (row(t), label.clone(), Some(f)), "click f");
            hover(background);
            assert_eq!(seen(), (row(t), label, Some(f)), "background");
            assert_eq!(cached_overlay().hovered, None);
            hover(tooth_at);
            assert_eq!(seen(), (row(t), tooth_text, Some(f)), "tooth");

            editor.set_selected_tier_index(row(other_row));
            follow_selected_row(&ui, &state);
            hover(background);
            let unpicked = (row(other_row), String::new(), None);
            assert_eq!(seen(), unpicked, "another row");
            click(tooth_at);
            assert_eq!(seen(), unpicked, "click the tooth");
            click(background);
            assert_eq!(seen(), (-1, String::new(), None), "click the background");

            let manipulate = ui.global::<ManipulateModel>();
            for (provisional, held_over) in [(true, false), (false, true)] {
                manipulate.set_provisional_active(provisional);
                note_drawn_held_over(held_over);
                editor.set_selected_tier_index(0);
                for at in [f_at, tooth_at, background] {
                    click(at);
                    assert_eq!(
                        seen(),
                        (0, String::new(), None),
                        "provisional {provisional}, held over {held_over}, {at:?}"
                    );
                }
            }
        });
    }

    #[test]
    fn a_held_over_diagram_cannot_restore_hover_or_enlarge_a_panel() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = SolidPreviewState::new(Arc::new(NullSink));
            let diagram = shown((480, 240));
            let ((x, y), facet, _) = a_facet(&diagram, None);
            let label = diagram.label(facet);
            let shown: DiagramShown = Arc::new(Mutex::new(Some(diagram)));
            setup_diagram_hover_and_click_callbacks(&ui, &shown, &state);
            setup_diagram_double_click_callback(&ui, &shown);
            set_viewport(&ui, 480.0, 240.0);
            let model = ui.global::<SolidPreviewModel>();
            let manipulate = ui.global::<ManipulateModel>();

            note_drawn_held_over(false);
            for provisional in [false, true] {
                manipulate.set_provisional_active(provisional);
                model.set_diagram_enlarged_panel(-1);
                model.invoke_diagram_facet_hover(x, y);
                assert_eq!(model.get_diagram_hover_text().as_str(), label);
                assert_eq!(cached_overlay().hovered, Some(facet));
                model.invoke_diagram_double_click(x, y);
                assert_ne!(model.get_diagram_enlarged_panel(), -1);
            }

            // The replacement retires the old picks while its raster is still on screen.
            manipulate.set_provisional_active(false);
            model.set_diagram_enlarged_panel(-1);
            forget_document();
            model.invoke_diagram_facet_hover(x, y);
            assert!(model.get_diagram_hover_text().is_empty());
            assert_eq!(cached_overlay().hovered, None);
            model.invoke_diagram_double_click(x, y);
            assert_eq!(model.get_diagram_enlarged_panel(), -1);
            assert!(lock_shown(&shown).is_some());
        });
    }

    #[test]
    fn a_double_click_enlarges_the_panel_under_the_pointer_and_goes_back() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let diagram = shown((480, 240));
            // A view of 480 x 400 has bars of 80 above and below the frame.
            let in_panel = |wanted: PanelKind| {
                let (x, y, ()) = first_pixel(&diagram, |x, y| {
                    (diagram.frame.panel_at(x, y) == Some(wanted)).then_some(())
                });
                let (x, y) = middle(x, y);
                (x, y + 80.0)
            };
            let panels = [PanelKind::Crown, PanelKind::Pavilion, PanelKind::Profile].map(in_panel);
            let shown: DiagramShown = Arc::new(Mutex::new(Some(diagram)));
            setup_diagram_double_click_callback(&ui, &shown);
            set_viewport(&ui, 480.0, 400.0);
            note_drawn_held_over(false);
            let model = ui.global::<SolidPreviewModel>();
            let double_click = |(x, y): (f32, f32)| {
                model.invoke_diagram_double_click(x, y);
                model.get_diagram_enlarged_panel()
            };

            model.set_diagram_enlarged_panel(-1);
            for (index, at) in (0..).zip(panels) {
                assert_eq!(double_click(at), index);
                assert_eq!(double_click(at), -1, "back from {index}");
            }
            assert_eq!(double_click((240.0, 10.0)), -1, "the bar");
            assert_eq!(double_click((240.0, 10.0)), -1, "the bar again");
            model.set_diagram_enlarged_panel(1);
            assert_eq!(double_click(panels[0]), -1);
        });
    }
}
