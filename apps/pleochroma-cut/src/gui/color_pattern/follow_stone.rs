//! The design the Color Pattern window draws: the one on view behind it.

use super::{
    actions, entry,
    session::{Host, HostSlot, with_session},
};
use crate::{
    ColorPatternWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{StoneOnView, library_design, open_design, stone_on_view},
        optics::draft_session::DraftSession,
        vault_desk,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::lch_color::face_up_path_mm;
use std::sync::Mutex;

/// The stone on view may be another one: the open pattern window follows it or says that its
/// stone is gone.
pub fn stone_on_view_moved(drafts: &DraftSession, render_ctx: &Mutex<RenderContext>) {
    let width_mm = entry::stone_width_mm(render_ctx);
    HostSlot::of(drafts).on_host(|host| follow(host, width_mm));
}

/// [`stone_on_view_moved`] on one host, with the stone width of now. A stone session asks its
/// port whether its stone is still there; a material session takes the new design and width.
fn follow(host: &Host, width_mm: f64) {
    let Some((stone, check)) = with_session(host, |session| {
        (session.stone_apply.is_some(), session.still_there.clone())
    }) else {
        return;
    };
    // The check runs with no borrow of the session held.
    let changed = if stone {
        match check.and_then(|check| check()) {
            None => return,
            Some(Err(sentence)) => {
                with_session(host, |session| session.target_lost = Some(sentence));
                actions::present(host);
                return;
            }
            Some(Ok(())) => with_session(host, |session| session.target_lost.take().is_some()),
        }
    } else {
        with_session(host, |session| {
            if session.stone_width_mm.to_bits() == width_mm.to_bits() {
                return false;
            }
            session.stone_width_mm = width_mm;
            session.path_mm = face_up_path_mm(Some(width_mm));
            true
        })
    };
    let taken = take_stone_on_view(host);
    if changed == Some(true) || taken {
        actions::ensure_solved(host);
        actions::refresh_all(host);
    }
}

/// Takes the design on view into the open session. `false`: nothing changed. The caller redraws.
///
/// The design of a library row is read off the window thread and lands a moment later; until
/// then the session is without a design.
pub(super) fn take_stone_on_view(host: &Host) -> bool {
    let Some(viewed) = stone_on_view(&host.deps.render_ctx) else {
        return false;
    };
    // No session, or the same design as before.
    if with_session(host, |session| session.viewed == viewed).unwrap_or(true) {
        return false;
    }
    match viewed {
        StoneOnView::Nothing | StoneOnView::Open(_) => {
            let design = matches!(viewed, StoneOnView::Open(_))
                .then(open_design)
                .flatten();
            with_session(host, |session| {
                // A library design still on its way is not wanted any more.
                session.question.withdraw();
                session.take_design(viewed, design);
            });
        }
        StoneOnView::Library(entry_id) => {
            let asked = with_session(host, |session| {
                session.take_design(viewed, None);
                (session.question.ask(), session.id)
            });
            let Some((asked, session_id)) = asked else {
                return false;
            };
            let slot = host.slot.clone();
            vault_desk::read(
                &host.window,
                asked,
                move |vault| vault.read(|db| library_design(db, entry_id)),
                move |_: &ColorPatternWindow, answer| {
                    if let Some(host) = slot.host_of(session_id) {
                        // A lost read counts as no design: the window stays in the Slice.
                        land_library_design(&host, entry_id, answer.ok().flatten());
                    }
                },
            );
        }
    }
    true
}

/// The design of library row `entry_id` arrived: taken and drawn when the open session still
/// waits for this row.
fn land_library_design(host: &Host, entry_id: i64, design: Option<Design>) {
    let taken = with_session(host, |session| {
        let viewed = StoneOnView::Library(entry_id);
        let waits = session.viewed == viewed;
        if waits {
            session.take_design(viewed, design);
        }
        waits
    });
    if taken == Some(true) {
        actions::refresh_all(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::render_thread::{PlanesOwner, RenderContext},
        gui::{
            color_pattern::test_host::{self, TestHost},
            editor::show_design_for_test,
        },
    };
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;
    use std::{cell::RefCell, rc::Rc};

    fn design() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    /// A window whose session waits for library row 7.
    fn waiting() -> TestHost {
        let t = test_host::open(test_host::solved_session());
        with_session(&t.host, |session| session.viewed = StoneOnView::Library(7));
        t
    }

    fn shows(t: &TestHost) -> (bool, i32) {
        let model = t.model();
        (model.get_design_preview_available(), model.get_view())
    }

    fn owner(t: &TestHost, owner: PlanesOwner) {
        RenderContext::lock(&t.host.deps.render_ctx).planes_owner = owner;
    }

    #[test]
    fn the_window_opens_on_the_slice_and_takes_a_late_library_design() {
        on_ui_thread(|| {
            let t = waiting();
            land_library_design(&t.host, 7, Some(design()));
            assert_eq!(shows(&t), (true, 0));

            let t = waiting();
            land_library_design(&t.host, 8, Some(design()));
            assert_eq!(shows(&t), (false, 1));

            let t = waiting();
            land_library_design(&t.host, 7, None);
            assert_eq!(shows(&t), (false, 1));

            let t = waiting();
            t.model().invoke_view_changed(2);
            land_library_design(&t.host, 7, Some(design()));
            assert_eq!(shows(&t), (true, 2));

            let t = waiting();
            let id = t.read(|session| session.id);
            assert!(t.host.slot.host_of(id + 1).is_none());
            t.model().invoke_cancel();
            land_library_design(&t.host, 7, Some(design()));
            assert!(with_session(&t.host, |_| ()).is_none());
        });
    }

    #[test]
    fn the_window_follows_the_stone_or_says_that_it_is_gone() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let answer: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
            let asked = Rc::clone(&answer);
            with_session(&t.host, |session| {
                session.stone_apply = Some(Rc::new(|_| Ok(true)));
                session.still_there = Some(Rc::new(move || asked.borrow().clone()));
            });
            let lost = "The stone or its material changed. Reopen it.".to_owned();
            let shown = || t.read(|s| s.shown.as_ref().map(|shown| shown.id));
            let before = (shown(), t.host.preview.current());

            *answer.borrow_mut() = Some(Err(lost.clone()));
            follow(&t.host, 7.0);
            assert_eq!(t.model().get_target_lost(), lost.as_str());
            assert_eq!((shown(), t.host.preview.current()), before);

            *answer.borrow_mut() = None;
            follow(&t.host, 7.0);
            assert_eq!(t.model().get_target_lost(), lost.as_str());

            *answer.borrow_mut() = Some(Ok(()));
            follow(&t.host, 7.0);
            assert_eq!(t.model().get_target_lost(), "");

            let t = test_host::open(test_host::solved_session());
            follow(&t.host, 9.0);
            assert!(t.read(|s| {
                s.stone_width_mm.to_bits() == 9.0_f64.to_bits()
                    && s.path_mm.to_bits() == face_up_path_mm(Some(9.0)).to_bits()
            }));
            let ticket = t.host.preview.current();
            follow(&t.host, 9.0);
            assert_eq!(t.host.preview.current(), ticket);

            t.model().invoke_cancel();
            follow(&t.host, 9.0);
        });
    }

    #[test]
    fn the_design_on_view_is_taken_once() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            with_session(&t.host, |session| {
                session.take_design(StoneOnView::Library(7), Some(design()));
            });
            owner(&t, PlanesOwner::Builtin);
            assert!(take_stone_on_view(&t.host));
            assert!(t.read(|s| s.shown.is_none() && s.viewed == StoneOnView::Nothing));
            assert!(!take_stone_on_view(&t.host));

            // No editor: it cannot be told, and nothing changes.
            owner(&t, PlanesOwner::Editor { generation: 1 });
            assert!(!take_stone_on_view(&t.host));
            assert!(t.read(|s| s.shown.is_none() && s.viewed == StoneOnView::Nothing));

            show_design_for_test(design());
            assert!(take_stone_on_view(&t.host));
            assert!(t.read(|s| s.shown.is_some() && s.core.view() == 0));
        });
    }
}
