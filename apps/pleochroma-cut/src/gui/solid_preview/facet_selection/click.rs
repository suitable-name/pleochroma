//! What a click on the main picture does, decided and run in one place for the Solid view
//! and the Diagram. Each view only finds what lies under the pointer.

use super::{
    clear_clicked_facet, drawn_held_over, owner_is_cut_away, select_clicked_facet, tier_row_counts,
};
use crate::{
    EditorModel, MainWindow, ManipulateModel,
    gui::{
        solid_preview::preview_state::{FacetOwners, SolidPreviewState},
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_solid::live_update::CutTiers;
use slint::ComponentHandle;

/// What lies under the pointer of a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickHit {
    /// A facet of the drawn stone.
    Facet(u32),
    /// A tooth of the Diagram's index wheel.
    Tooth(u32),
    /// Neither.
    Background,
}

/// What a click is judged by.
#[derive(Debug, Clone, Copy)]
pub struct ClickContext<'a> {
    /// The Slice tool holds a facet that is not kept yet.
    pub provisional: bool,
    /// The frame on screen is held over.
    pub held_over: bool,
    /// Which tier owns each facet of the frame.
    pub owners: &'a FacetOwners,
    /// The flat and the concave rows of the tier table.
    pub rows: (usize, usize),
    /// The tiers the Cut slider's cut shows now (`None`: the finished stone).
    pub live_cut: Option<&'a CutTiers>,
}

/// What a click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    /// Nothing.
    Ignore,
    /// The tier selection and the picked facet clear.
    Clear,
    /// The facets at this index wheel tooth light up.
    Tooth(u32),
    /// This facet is picked and its tier-table `row`, if it has one, selected.
    Pick {
        /// The clicked facet.
        facet: u32,
        /// The row of the facet's tier.
        row: Option<usize>,
    },
}

/// The decision of a click.
///
/// While a slice waits, the frame's facets may name a tier the editor does not have, and a
/// held-over frame is not the design's stone: a click does nothing on either, whatever it
/// hit. A facet of a tier that is gone from the table, or that the Cut To slider has cut
/// away, is ignored too.
#[must_use]
pub fn click_action(context: &ClickContext<'_>, hit: ClickHit) -> ClickAction {
    if context.provisional || context.held_over {
        return ClickAction::Ignore;
    }
    match hit {
        ClickHit::Background => ClickAction::Clear,
        ClickHit::Tooth(tooth) => ClickAction::Tooth(tooth),
        ClickHit::Facet(facet) => {
            let id = facet as usize;
            let (flat, concave) = context.rows;
            if context.owners.owner_is_stale(id, flat, concave)
                || owner_is_cut_away(context.owners, facet, context.live_cut)
            {
                ClickAction::Ignore
            } else {
                ClickAction::Pick {
                    facet,
                    row: context.owners.table_position(id, flat, concave),
                }
            }
        }
    }
}

/// The context of a click in `ui`'s main picture as it is now.
#[must_use]
pub fn click_context<'a>(
    ui: &MainWindow,
    owners: &'a FacetOwners,
    live_cut: Option<&'a CutTiers>,
) -> ClickContext<'a> {
    ClickContext {
        provisional: ui.global::<ManipulateModel>().get_provisional_active(),
        held_over: drawn_held_over(),
        owners,
        rows: tier_row_counts(ui),
        live_cut,
    }
}

/// Does what `action` says.
pub fn run_click(ui: &MainWindow, preview_state: &SolidPreviewState, action: ClickAction) {
    match action {
        ClickAction::Ignore => {}
        ClickAction::Clear => {
            clear_clicked_facet(preview_state);
            // The `changed` handler of the row clears the inspector.
            ui.global::<EditorModel>().set_selected_tier_index(-1);
        }
        ClickAction::Tooth(tooth) => ui
            .global::<EditorModel>()
            .invoke_highlight_tooth(tooth.cast_signed()),
        ClickAction::Pick { facet, row } => {
            if let Some(row) = row {
                let Ok(index) = i32::try_from(row) else {
                    return;
                };
                // The cutter's own pick: the Tier form applies a pending change first.
                ui.global::<EditorModel>().invoke_pick_tier(index);
                // A tutorial step may wait for a facet of a tier to be picked.
                raise(ui, events::FACET_PICKED);
            }
            select_clicked_facet(preview_state, facet, row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EditorTierItem,
        gui::solid_preview::{
            facet_selection::{note_drawn_held_over, note_drawn_numbering, selected_facet_id},
            preview_state::NullSink,
        },
    };
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use slint::{ModelRc, VecModel};
    use std::sync::Arc;

    fn owners() -> FacetOwners {
        FacetOwners {
            flat: vec![Some(0), Some(1), None, None],
            concave: vec![None, None, None, Some(0)],
        }
    }

    const fn context(owners: &FacetOwners, rows: (usize, usize)) -> ClickContext<'_> {
        ClickContext {
            provisional: false,
            held_over: false,
            owners,
            rows,
            live_cut: None,
        }
    }

    #[test]
    fn a_click_does_nothing_while_a_slice_waits_or_the_frame_is_held_over() {
        let owners = owners();
        for (provisional, held_over) in [(true, false), (false, true), (true, true)] {
            let context = ClickContext {
                provisional,
                held_over,
                ..context(&owners, (3, 1))
            };
            for hit in [ClickHit::Facet(1), ClickHit::Tooth(12), ClickHit::Background] {
                assert_eq!(click_action(&context, hit), ClickAction::Ignore, "{hit:?}");
            }
        }
    }

    #[test]
    fn a_click_picks_highlights_or_clears() {
        let owners = owners();
        let context = context(&owners, (3, 1));
        let pick = |facet, row| ClickAction::Pick { facet, row };
        let cases = [
            (ClickHit::Background, ClickAction::Clear),
            (ClickHit::Tooth(12), ClickAction::Tooth(12)),
            (ClickHit::Tooth(0), ClickAction::Tooth(0)),
            (ClickHit::Facet(1), pick(1, Some(1))),
            (ClickHit::Facet(3), pick(3, Some(3))),
            (ClickHit::Facet(2), pick(2, None)),
            (ClickHit::Facet(99), pick(99, None)),
        ];
        for (hit, expected) in cases {
            assert_eq!(click_action(&context, hit), expected, "{hit:?}");
        }
    }

    #[test]
    fn a_click_on_a_facet_of_a_tier_that_is_gone_or_cut_away_does_nothing() {
        let owners = owners();
        let gone = context(&owners, (1, 1));
        assert_eq!(click_action(&gone, ClickHit::Facet(1)), ClickAction::Ignore);
        let no_groove = context(&owners, (3, 0));
        assert_eq!(
            click_action(&no_groove, ClickHit::Facet(3)),
            ClickAction::Ignore
        );

        let cut = CutTiers {
            flat: vec![true, false, true],
            concave: vec![false],
        };
        let cut_back = ClickContext {
            live_cut: Some(&cut),
            ..context(&owners, (3, 1))
        };
        assert_eq!(
            click_action(&cut_back, ClickHit::Facet(1)),
            ClickAction::Ignore
        );
        assert_eq!(
            click_action(&cut_back, ClickHit::Facet(0)),
            ClickAction::Pick {
                facet: 0,
                row: Some(0)
            }
        );
        assert_eq!(
            click_action(&cut_back, ClickHit::Facet(2)),
            ClickAction::Pick {
                facet: 2,
                row: None
            }
        );

        for (groove_cut, expected) in [
            (false, ClickAction::Ignore),
            (
                true,
                ClickAction::Pick {
                    facet: 3,
                    row: Some(3),
                },
            ),
        ] {
            let cut = CutTiers {
                flat: vec![true, true, true],
                concave: vec![groove_cut],
            };
            let context = ClickContext {
                live_cut: Some(&cut),
                ..context(&owners, (3, 1))
            };
            assert_eq!(click_action(&context, ClickHit::Facet(3)), expected);
        }
    }

    #[test]
    fn running_a_click_writes_the_selection_once() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = SolidPreviewState::new(Arc::new(NullSink));
            let editor = ui.global::<EditorModel>();
            note_drawn_numbering(1);
            editor.set_selected_tier_index(1);
            let teeth = Calls::<i32>::default();
            editor.on_highlight_tooth(teeth.sink());
            let serial = editor.get_user_pick_serial();
            let pick = |facet, row| ClickAction::Pick { facet, row };
            // (action, selected row, raises of the pick serial, picked facet, teeth)
            let cases = [
                (ClickAction::Ignore, 1, 0, None, vec![]),
                (pick(5, Some(1)), 1, 0, Some(5), vec![]),
                (pick(9, Some(2)), 2, 1, Some(9), vec![]),
                (pick(3, None), 2, 1, Some(3), vec![]),
                (pick(4, Some(usize::MAX)), 2, 1, Some(3), vec![]),
                (ClickAction::Tooth(12), 2, 1, Some(3), vec![12]),
                (ClickAction::Clear, -1, 1, None, vec![]),
            ];
            for (action, row, raised, facet, highlighted) in cases {
                run_click(&ui, &state, action);
                assert_eq!(editor.get_selected_tier_index(), row, "{action:?}");
                assert_eq!(editor.get_user_pick_serial(), serial + raised, "{action:?}");
                assert_eq!(selected_facet_id(), facet, "{action:?}");
                assert_eq!(teeth.take(), highlighted, "{action:?}");
            }
        });
    }

    #[test]
    fn a_click_on_a_facet_marks_the_pick() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let preview = SolidPreviewState::new(Arc::new(NullSink));
            let editor = ui.global::<EditorModel>();
            note_drawn_numbering(1);
            editor.set_selected_tier_index(0);
            editor.set_user_pick_serial(0);
            let pick = |facet, row| ClickAction::Pick { facet, row };
            // (action, selected row, pick serial)
            let cases = [
                (pick(3, Some(1)), 1, 1),
                (pick(3, Some(1)), 1, 1),
                (pick(9, None), 1, 1),
                (ClickAction::Clear, -1, 1),
            ];
            for (action, row, serial) in cases {
                run_click(&ui, &preview, action);
                assert_eq!(editor.get_selected_tier_index(), row, "{action:?}");
                assert_eq!(editor.get_user_pick_serial(), serial, "{action:?}");
            }
        });
    }

    #[test]
    fn the_context_of_a_click_is_read_from_the_window() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let owners = owners();
            let row = |kind| EditorTierItem {
                kind,
                ..EditorTierItem::default()
            };
            ui.global::<EditorModel>()
                .set_tiers(ModelRc::new(VecModel::from(vec![row(0), row(0), row(1)])));
            for on in [true, false] {
                ui.global::<ManipulateModel>().set_provisional_active(on);
                note_drawn_held_over(on);
                let context = click_context(&ui, &owners, None);
                assert_eq!((context.provisional, context.held_over), (on, on));
                assert_eq!(context.rows, (2, 1));
            }
        });
    }
}
