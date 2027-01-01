use super::*;
use crate::gui::color_pattern::test_host;
use pleochroma_cut_core::{
    ConstraintTier, PreformSpec, ScheduleMeta,
    material::pattern::{PatternAxis, PatternColor, TemplateId, ZoneColor, template},
    rough_plan::colour_fit::zones::parameter_value,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::{
    color_pattern::{
        colors::pattern_swatches, cross_section::handles_for, edit::add_zone,
        picker_draft::PickerDrafts,
        session::{VIEW_SLICE, VIEW_STONE},
        zone_rows::ShapeKind,
    },
    guide::viewing_events as events,
};
use slint::Model;
use std::sync::atomic::AtomicUsize;

/// A session on a watermelon with two more zones (three zones besides the base).
fn session() -> Session {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for _ in 0..2 {
        pattern = add_zone(&pattern, ShapeKind::Slab, 7.0).unwrap().0;
    }
    Session::blank(
        pattern,
        GemMaterial::sapphire(),
        OwnColor::single([50.0, 30.0, 100.0]),
    )
}

fn names(session: &Session) -> Vec<String> {
    session
        .core
        .pattern()
        .zones
        .iter()
        .map(|zone| zone.name.clone())
        .collect()
}

/// Rows run from the top layer (row 0) to the base: row `r` of three zones is stored `3 - r`.
#[test]
fn a_reorder_is_one_undo_step_and_undo_restores_the_order() {
    let mut session = session();
    let before = names(&session);
    // Drag the bottom layer (row 2, stored 1) to the top (row 0, stored 3).
    let outcome = session.apply(PatternAction::ReorderRow(2, 0), 0.0);
    assert!(outcome.changed);
    let moved = names(&session);
    assert_ne!(moved, before);
    assert_eq!(session.core.selected(), 3);
    session.apply(PatternAction::Undo, 10.0);
    assert_eq!(names(&session), before);
    assert!(!session.core.can_undo(), "it was the only step");
    session.apply(PatternAction::Redo, 20.0);
    assert_eq!(names(&session), moved);
}

#[test]
fn hiding_a_zone_removes_it_from_the_pictures_but_never_from_the_pattern() {
    let mut session = session();
    let stored = session.core.pattern().clone();
    // Row 1 is stored zone 2.
    session.apply(PatternAction::ToggleHidden(1), 0.0);
    let (visible, kept) = session.core.visible();
    assert_eq!(visible.zones.len(), 2);
    assert_eq!(kept, [0, 1, 3]);
    assert_eq!(*session.core.pattern(), stored);
    assert!(!session.core.dirty());
}

/// A hidden layer keeps its identity through a reorder, Undo and
/// Redo. Fails when the hidden mark stays on its old index.
#[test]
fn hidden_layers_follow_their_identity_through_undo_and_redo() {
    let mut session = session();
    session.apply(PatternAction::ToggleHidden(1), 0.0);
    let hidden_name = session.core.pattern().zones[1].name.clone();
    session.apply(PatternAction::ReorderRow(2, 0), 0.0);
    assert_eq!(session.core.pattern().zones[0].name, hidden_name);
    let hidden = |session: &Session, at: usize| session.core.is_hidden(at);
    assert!(hidden(&session, 1) && !hidden(&session, 2));

    session.apply(PatternAction::Undo, 10.0);
    assert_eq!(session.core.pattern().zones[1].name, hidden_name);
    assert!(hidden(&session, 2) && !hidden(&session, 1));

    session.apply(PatternAction::Redo, 20.0);
    assert_eq!(session.core.pattern().zones[0].name, hidden_name);
    assert!(hidden(&session, 1) && !hidden(&session, 2));
}

#[test]
fn a_hidden_layer_restored_by_undo_is_still_hidden() {
    let mut session = session();
    session.apply(PatternAction::ToggleHidden(1), 0.0);
    session.apply(PatternAction::DeleteRow(1), 0.0);
    let hidden = |session: &Session, at: usize| session.core.is_hidden(at);
    assert!(!hidden(&session, 2) && !hidden(&session, 3));

    session.apply(PatternAction::Undo, 10.0);
    assert_eq!(session.core.pattern().zones.len(), 3);
    assert!(hidden(&session, 2), "the restored layer is hidden again");
    assert!(!hidden(&session, 1) && !hidden(&session, 3));

    session.apply(PatternAction::Redo, 20.0);
    assert_eq!(session.core.pattern().zones.len(), 2);
    assert!(!hidden(&session, 2));
    session.apply(PatternAction::Undo, 30.0);
    assert!(hidden(&session, 2), "the mark survives a second round trip");
}

/// Two changes of one slider 100 ms apart are one undo step and 2000 ms
/// apart two, on the desktop's own path. Fails when the desktop keeps a clock of its own.
#[test]
fn a_run_of_one_slider_joins_by_the_hosts_clock() {
    for (gap, joined) in [(100.0, true), (2000.0, false)] {
        let mut session = session();
        let start = session.core.pattern().softness;
        assert!(
            session
                .apply(PatternAction::SoftnessChanged(0.83), 0.0)
                .changed
        );
        let first = session.core.pattern().softness;
        assert!(
            session
                .apply(PatternAction::SoftnessChanged(0.37), gap)
                .changed
        );
        assert_ne!(first, session.core.pattern().softness);
        session.apply(PatternAction::Undo, gap + 1.0);
        let expected = if joined { start } else { first };
        assert_eq!(session.core.pattern().softness, expected, "{gap} ms");
        assert_eq!(session.core.can_undo(), !joined, "{gap} ms");
    }
}

/// The swatches the desktop draws follow the band rows: a base
/// absorbing red shows bluish, one absorbing blue reddish. Fails when the swatches are not
/// the stored rows'.
#[test]
fn the_swatches_show_what_the_band_rows_absorb() {
    let swatch = |centre: f32| {
        let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
        pattern.base.color = PatternColor::Single(ZoneColor::solved(
            [50.0, 30.0, 100.0],
            vec![[centre, 60.0, 1.0]],
        ));
        let session = Session::blank(
            pattern,
            GemMaterial::diamond(),
            OwnColor::single([50.0, 30.0, 100.0]),
        );
        pattern_swatches(session.core.pattern(), &session.swatch_stone())[0].blend
    };
    let [red, _, blue] = swatch(650.0);
    assert!(blue > red, "red absorbed: {red} {blue}");
    let [red, _, blue] = swatch(450.0);
    assert!(red > blue, "blue absorbed: {red} {blue}");
}

/// A template pick on the desktop raises the lesson's event, asks
/// for its colors and is one undo step; Cancel with edits asks before discarding.
#[test]
fn a_template_pick_and_a_cancel_go_through_the_shared_session() {
    let mut session = Session::blank(
        template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL),
        GemMaterial::diamond(),
        OwnColor::single([50.0, 30.0, 100.0]),
    );
    let at = TemplateId::ALL
        .iter()
        .position(|id| *id == TemplateId::Watermelon)
        .expect("a template");
    let outcome = session.apply(PatternAction::TemplatePicked(at), 0.0);
    assert_eq!(outcome.event, Some(events::PATTERN_TEMPLATE_PICKED));
    assert_ne!(outcome.needs_colors.len(), 0);
    assert_eq!(session.core.selected(), 1, "the top layer");
    assert!(session.core.can_undo());
    let cancel = session.apply(PatternAction::Cancel, 1.0);
    assert_eq!(cancel.close, None);
    assert!(session.core.confirm_discard());
    session.apply(PatternAction::Undo, 2.0);
    assert_eq!(session.core.pattern().zones.len(), 0);
    assert!(!session.core.can_undo());
}

/// The inbox runs deliveries oldest first and each once, and wakes the UI thread once
/// per burst (a post that finds work queued already is taken by the drain that is coming).
#[test]
fn the_inbox_drains_in_order_once_and_wakes_once_per_burst() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    let inbox = Inbox::<RefCell<Vec<u32>>>::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let seen = RefCell::new(Vec::new());

    // Nothing queued: a drain runs nothing and wakes nothing.
    inbox.run_on(&seen);
    assert!(seen.borrow().is_empty());
    assert_eq!(wakes.load(Ordering::SeqCst), 0);

    // A burst from a worker thread: one wake, delivered in order.
    let worker = inbox.clone();
    std::thread::spawn(move || {
        for n in 1..=3 {
            worker.post(move |seen: &RefCell<Vec<u32>>| seen.borrow_mut().push(n));
        }
    })
    .join()
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    inbox.run_on(&seen);
    assert_eq!(*seen.borrow(), [1, 2, 3]);

    // Each delivery ran once: a second drain finds nothing.
    inbox.run_on(&seen);
    assert_eq!(*seen.borrow(), [1, 2, 3]);

    // The next burst wakes again.
    inbox.post(|seen: &RefCell<Vec<u32>>| seen.borrow_mut().push(4));
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    inbox.run_on(&seen);
    assert_eq!(*seen.borrow(), [1, 2, 3, 4]);
}

/// A failed solve releases the busy state, and a good one fills the pattern. The
/// delivery (`actions::solve_ended`) calls the same shared method on the open session.
#[test]
fn a_failed_solve_releases_the_busy_state() {
    let mut session = session();
    let missing = session.with_core(PatternSession::ensure_solved);
    assert!(!missing.is_empty() && session.core.solving());
    assert!(!session.with_core(|core, ctx| core.take_solved(Vec::new(), true, ctx)));
    assert!(
        !session.core.solving(),
        "the window must not wait for a solve that failed"
    );

    let lch = missing[0];
    let filled = session
        .with_core(|core, ctx| core.take_solved(vec![(lch, vec![[500.0, 40.0, 0.2]])], false, ctx));
    assert!(filled);
}

/// The first handle of the top layer of [`session`], and a move of it that changes the layer.
fn top_drag(session: &Session) -> (Drag, PatternAction) {
    let zone = session.core.pattern().zone(3).expect("the top layer");
    let handle = handles_for(3, zone, true, 7.0)[0];
    let stored = parameter_value(&zone.shape, handle.parameter).expect("a value");
    let drag = Drag {
        layer: session.core.layer_at(3).expect("a layer"),
        handle,
    };
    let moved = PatternAction::DragHandle {
        zone: 3,
        parameter: handle.parameter,
        value: stored * 0.9,
    };
    (drag, moved)
}

#[test]
fn an_edit_during_a_handle_drag_ends_the_drag() {
    for action in [
        PatternAction::Undo,
        PatternAction::SliceChanged(0.3),
        PatternAction::ToggleHidden(1),
        PatternAction::ViewChanged(2),
    ] {
        let mut session = session();
        session.apply(PatternAction::ReorderRow(2, 0), 0.0);
        let (drag, moved) = top_drag(&session);
        session.drag = Some(drag);
        session.apply(moved, 10.0);
        session.undrawn_drag = true;
        assert!(session.drag.is_some(), "a handle move keeps the drag");
        let said = format!("{action:?}");
        session.apply(action, 20.0);
        assert!(session.drag.is_none(), "{said}");
        assert!(session.undrawn_drag, "{said}: the picture still has to catch up");
    }
}

/// A picker and a hover as if the window had both.
fn picking(session: &mut Session) {
    session.picker = Some(PickerState {
        zone: 3,
        which: 0,
        lch: [41.0, 33.0, 77.0],
        from_variant: false,
        failed: false,
        last: None,
        drafts: PickerDrafts::default(),
    });
    session.hover = Some(0);
}

#[test]
fn the_window_never_shows_a_picker_the_session_does_not_have() {
    let mut start = session();
    start.apply(PatternAction::SelectRow(0), 0.0);
    let (_, moved) = top_drag(&start);
    for (action, picker, hover) in [
        (PatternAction::SliceChanged(0.3), true, None),
        (PatternAction::SelectRow(1), false, None),
        (moved, true, Some(0)),
        (PatternAction::RenameRow(0, String::new()), true, Some(0)),
    ] {
        let mut session = session();
        session.apply(PatternAction::SelectRow(0), 0.0);
        picking(&mut session);
        let said = format!("{action:?}");
        session.apply(action, 10.0);
        assert_eq!(session.picker.is_some(), picker, "{said}");
        assert_eq!(session.hover, hover, "{said}");
    }
}

#[test]
fn a_taken_design_starts_every_picture_anew() {
    let design = || {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    };
    let mut session = session();
    let take = |session: &mut Session| {
        session.design_image = Some(SharedPixelBuffer::new(1, 1));
        session.messages.failed("The design does not solve.".to_owned());
        session.take_design(StoneOnView::Library(7), Some(design()));
        assert!(session.design_image.is_none() && session.outline.is_none());
        assert!(session.outline_pending.is_none());
        assert_eq!(session.render_hint(), text::PREVIEW_NOTE);
        assert_eq!(session.core.view(), VIEW_STONE);
        session.shown.as_ref().expect("a design").id
    };
    let first = take(&mut session);
    let second = take(&mut session);
    assert_ne!(first, second, "nothing solved for the first is used again");

    session.take_design(StoneOnView::Nothing, None);
    assert!(session.shown.is_none() && session.viewed == StoneOnView::Nothing);
    assert_eq!(session.core.view(), VIEW_SLICE);
}

/// The first handle of the window's Slice, as picture fractions.
fn first_handle(t: &test_host::TestHost) -> (f32, f32) {
    let handle = t.model().get_handle_points().row_data(0).expect("a handle");
    (handle.x, handle.y)
}

#[test]
fn undo_with_the_button_held_reshapes_no_other_layer() {
    on_ui_thread(|| {
        let pattern = |t: &test_host::TestHost| t.read(|s| s.core.pattern().clone());
        let send = |t: &test_host::TestHost, x: f32, y: f32, kind: i32| {
            t.model().invoke_viewport_pointer(x, y, kind);
        };

        // Undo while the button is held: the move after it edits nothing.
        let t = test_host::open(test_host::solved_session());
        t.model().invoke_select_layer(t.layer_id(0));
        let before = pattern(&t);
        let (x, y) = first_handle(&t);
        send(&t, x, y, 0);
        send(&t, x + 0.05, y + 0.05, 1);
        t.model().invoke_undo();
        send(&t, x + 0.1, y + 0.1, 1);
        send(&t, x + 0.1, y + 0.1, 2);
        assert_eq!(pattern(&t), before);
        assert!(!t.read(|s| s.core.can_undo()));

        // Deleting the dragged layer: no other layer takes over the drag.
        let t = test_host::open(test_host::solved_session());
        t.model().invoke_select_layer(t.layer_id(1));
        let mut expected = pattern(&t);
        expected.zones.remove(1);
        let (x, y) = first_handle(&t);
        send(&t, x, y, 0);
        t.model().invoke_delete_layer(t.layer_id(1));
        send(&t, x + 0.1, y + 0.1, 1);
        send(&t, x + 0.1, y + 0.1, 2);
        assert_eq!(pattern(&t).zones, expected.zones);

        // An undisturbed drag is one undo step and leaves nothing behind.
        let t = test_host::open(test_host::solved_session());
        t.model().invoke_select_layer(t.layer_id(0));
        let (x, y) = first_handle(&t);
        send(&t, x, y, 0);
        send(&t, x + 0.05, y + 0.05, 1);
        send(&t, x + 0.05, y + 0.05, 2);
        assert!(t.read(|s| s.core.can_undo() && s.drag.is_none() && !s.undrawn_drag));
    });
}

#[test]
fn the_render_hint_is_about_the_picture() {
    let mut session = session();
    session.note = Some("N".to_owned());
    assert_eq!(session.render_hint(), text::PREVIEW_NOTE);
    session
        .messages
        .failed("The open design does not solve.".to_owned());
    assert_eq!(
        session.render_hint(),
        format!("The open design does not solve. {}", text::PREVIEW_NOTE)
    );
}
