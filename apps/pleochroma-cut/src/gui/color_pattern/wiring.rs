//! The Color Pattern window: creating it, registering its callbacks and opening a session.
//!
//! The window is created on the first open and kept (like the Rough Color wizard's), so the second
//! open is instant. Its background workers post to the host's inbox and wake the UI thread with
//! `upgrade_in_event_loop`, which runs the window's `drain_inbox` callback on the host.

use crate::gui::messages::MessageKind;
use super::{
    actions,
    colors::{SolveFor, SolveWorker, Solved},
    entry::MaterialPatternApply,
    follow_stone, picker,
    pictures::{self, Picture},
    preview::{self, OutlineKey, PreviewWorker, Rendered},
    rename, save,
    stage_painter::{PaintKey, Painted},
    session::{Deps, Host, HostSlot, Inbox, Session, Stone, WeakHostSlot, on_host_cb},
    store,
    variants::saved_zone_variants,
};
use crate::{
    ColorPatternModel, ColorPatternWindow, MainWindow, PatternUi, Zoning,
    gui::{
        optics::draft_session::DraftSession, show_toast, tutorial_events::raise,
        window_close::Risk, window_front,
    },
};
use pleochroma::optics::materials::{GemMaterial, variants::ColorVariant};
use pleochroma_cut_core::material::pattern::{ColorPattern, OwnColor, allowed_rank};
use pleochroma_editor::{
    color_pattern::{
        presets::PresetState,
        session::PatternTarget,
        stone::{StoneCheck, StonePatternApply},
    },
    guide::viewing_events as events,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{CloseRequestResponse, ComponentHandle, Timer};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::Instant,
};
use tracing::warn;

/// What a session opens with.
pub(super) struct Opening {
    /// The saved material name, or the stone session's target label.
    pub material_name: String,
    pub stone_apply: Option<Rc<StonePatternApply>>,
    /// Asks whether the stone of `stone_apply` can still take the pattern.
    pub still_there: Option<Rc<StoneCheck>>,
    pub material_apply: Option<Rc<MaterialPatternApply>>,
    pub targets_design: bool,
    /// The pattern to edit.
    pub pattern: ColorPattern,
    /// What the session is for or where the pattern came from, if it was not stored as a
    /// pattern.
    pub note: Option<String>,
    /// The stone width the pattern is resolved at, millimeters.
    pub stone_width_mm: f64,
    /// The material the Current Design preview renders the pattern in.
    pub base_material: GemMaterial,
    /// Whether the material is birefringent, so a zone may have two colors.
    pub two_colors_allowed: bool,
    /// The color the stone has without a pattern, per direction; `None`: worked out from the base
    /// material, with the pattern's base zone as the color of a stone without pleochroism.
    pub own: Option<OwnColor>,
    /// The lists the session shows, as the library held them.
    pub stored: StoredForSession,
}

/// The lists of the library a session shows.
pub(super) struct StoredForSession {
    /// The presets the cutter saved.
    pub saved_presets: Vec<(String, ColorPattern)>,
    /// The stored presets this build cannot read.
    pub unreadable_presets: Vec<(String, PresetState)>,
    /// The cutter's saved color variants of the material.
    pub user_variants: Vec<ColorVariant>,
}

/// Reads the lists of a session on `material`. It runs off the window thread. A list that cannot
/// be read is empty (logged).
pub(super) fn read_for_session(db: &Database, material: &str) -> StoredForSession {
    let (saved_presets, unreadable_presets) = store::preset_lists(db).unwrap_or_else(|error| {
        warn!("Color pattern presets could not be read: {error:#}");
        (Vec::new(), Vec::new())
    });
    StoredForSession {
        saved_presets,
        unreadable_presets,
        user_variants: saved_zone_variants(db, material),
    }
}

/// Another Preview Backdrop was chosen: the open editor draws its stone again.
pub fn backdrop_changed(drafts: &DraftSession) {
    HostSlot::of(drafts).on_host(|host| preview::refresh(host));
}

/// Registers the callbacks of the template gallery and of the saved presets.
fn wire_gallery_and_presets(model: &ColorPatternModel<'_>, slot: &WeakHostSlot) {
    model.on_open_gallery(on_host_cb!(slot, host, || actions::open_gallery(host)));
    model.on_close_gallery(on_host_cb!(slot, host, || actions::close_gallery(host)));
    model.on_template_picked(on_host_cb!(slot, host, |index| actions::template_picked(
        host, index
    )));
    model.on_typical_picked(on_host_cb!(slot, host, |index| actions::typical_picked(
        host, index
    )));
    model.on_preset_picked(on_host_cb!(slot, host, |index| actions::preset_picked(
        host, index
    )));
    model.on_preset_delete(on_host_cb!(slot, host, |key| {
        actions::preset_delete(host, key.as_str());
    }));
    model.on_preset_delete_confirmed(on_host_cb!(
        slot,
        host,
        || actions::preset_delete_confirmed(host)
    ));
    model.on_preset_delete_cancelled(on_host_cb!(
        slot,
        host,
        || actions::preset_delete_cancelled(host)
    ));
    model.on_save_preset(on_host_cb!(slot, host, || actions::save_preset(host)));
    model.on_preset_name_committed(on_host_cb!(slot, host, |name| {
        actions::preset_name_committed(host, name.as_str());
    }));
    model.on_preset_name_cancelled(on_host_cb!(slot, host, || actions::preset_name_cancelled(
        host
    )));
    model.on_preset_name_edited(on_host_cb!(slot, host, || actions::preset_name_edited(
        host
    )));
}

/// Registers the callbacks of the zone rows: selecting, adding, ordering and editing a row and
/// its shape, parameters and size.
fn wire_zone_rows(model: &ColorPatternModel<'_>, slot: &WeakHostSlot) {
    model.on_select_layer(on_host_cb!(slot, host, |id| actions::select_layer(host, id)));
    model.on_add_zone(on_host_cb!(slot, host, |index| actions::add_zone(
        host, index
    )));
    model.on_duplicate_layer(on_host_cb!(slot, host, |id| actions::duplicate_layer(
        host, id
    )));
    model.on_delete_layer(on_host_cb!(slot, host, |id| actions::delete_layer(host, id)));
    model.on_move_layer(on_host_cb!(slot, host, |id, delta| actions::move_layer(
        host, id, delta
    )));
    model.on_reorder_layer(on_host_cb!(slot, host, |id, to| actions::reorder_layer(
        host, id, to
    )));
    model.on_toggle_layer(on_host_cb!(slot, host, |id| actions::toggle_layer(host, id)));
    model.on_start_rename(on_host_cb!(slot, host, |id| rename::start(host, id)));
    model.on_rename_draft_changed(on_host_cb!(slot, host, || rename::draft_changed(host)));
    model.on_commit_rename(on_host_cb!(slot, host, || rename::settle_typed(host)));
    model.on_cancel_rename(on_host_cb!(slot, host, || rename::cancel(host)));
    model.on_shape_changed(on_host_cb!(slot, host, |index| actions::shape_changed(
        host, index
    )));
    model.on_param_changed(on_host_cb!(
        slot,
        host,
        |row, value| actions::param_changed(host, row, value)
    ));
    model.on_size_changed(on_host_cb!(slot, host, |value| actions::size_changed(
        host, value
    )));
}

/// Registers every callback of the window's `ColorPatternModel`.
fn wire(window: &ColorPatternWindow, slot: &WeakHostSlot) {
    let model = window.global::<ColorPatternModel>();
    wire_gallery_and_presets(&model, slot);

    model.on_view_changed(on_host_cb!(slot, host, |view| actions::view_changed(
        host, view
    )));
    model.on_swap_views(on_host_cb!(slot, host, || actions::swap_views(host)));
    model.on_slice_changed(on_host_cb!(slot, host, |position| actions::slice_changed(
        host, position
    )));
    model.on_viewport_pointer(on_host_cb!(slot, host, |fx, fy, kind| {
        actions::pointer(host, fx, fy, kind);
    }));
    model.on_stage_resized(on_host_cb!(slot, host, || actions::stage_resized(host)));

    wire_zone_rows(&model, slot);

    model.on_variant_picked(on_host_cb!(slot, host, |index| actions::variant_picked(
        host, index
    )));
    model.on_convert_legacy(on_host_cb!(slot, host, || actions::convert_legacy(host)));

    model.on_axis_changed(on_host_cb!(slot, host, |index| actions::axis_changed(
        host, index
    )));
    model.on_tilt_turn_changed(on_host_cb!(slot, host, |tilt, turn| {
        actions::tilt_turn_changed(host, tilt, turn);
    }));
    model.on_scale_mode_changed(on_host_cb!(slot, host, |relative| {
        actions::scale_mode_changed(host, relative);
    }));
    model.on_softness_changed(on_host_cb!(slot, host, |value| actions::softness_changed(
        host, value
    )));

    model.on_undo(on_host_cb!(slot, host, || actions::undo(host)));
    model.on_redo(on_host_cb!(slot, host, || actions::redo(host)));
    model.on_cancel(on_host_cb!(slot, host, || actions::cancel(host)));
    model.on_discard_confirmed(on_host_cb!(slot, host, || actions::discard_confirmed(host)));
    model.on_discard_declined(on_host_cb!(slot, host, || actions::discard_declined(host)));
    model.on_save(on_host_cb!(slot, host, || save::store_pattern(host)));
    model.on_drain_inbox(on_host_cb!(slot, host, || host.inbox.run_on(host)));
    picker::wire(window, slot);

    // The title bar's close button is Cancel: it asks first when there are edits.
    let cancel = slot.clone();
    window.window().on_close_requested(move || {
        cancel.on_host(|host| actions::cancel(host));
        CloseRequestResponse::KeepWindowShown
    });
}

/// Builds the window, its workers and the host; `None` when the window cannot be created.
fn create(main: &MainWindow, deps: &Deps) -> Option<Rc<Host>> {
    create_with(main, deps, |inbox| {
        let solve_inbox = inbox.clone();
        let solver = SolveWorker::new(
            move |solved: Solved, failed, purpose: SolveFor, cancelled| {
                solve_inbox.post(move |host| {
                    if !cancelled.load(Ordering::SeqCst) {
                        let failure = failed.then(|| actions::COLOR_FAILED.to_owned());
                        actions::solve_ended(host, solved, purpose, failure);
                    }
                });
            },
        );
        let post_inbox = inbox.clone();
        let outline_inbox = inbox.clone();
        let painted_inbox = inbox.clone();
        let picture_inbox = inbox.clone();
        let failure_inbox = inbox.clone();
        let preview = PreviewWorker::new(
            Arc::new(move |ticket: u64, result: Rendered| {
                post_inbox.post(move |host| preview::deliver(host, ticket, result));
            }),
            Arc::new(move |key: OutlineKey, outline: Option<Vec<(f64, f64)>>| {
                outline_inbox.post(move |host| preview::deliver_outline(host, key, outline));
            }),
            Arc::new(move |key: PaintKey, painted: Painted| {
                painted_inbox.post(move |host| preview::deliver_picture(host, key, painted));
            }),
            Arc::new(move |session: u64, picture: Picture, pixels| {
                picture_inbox.post(move |host| pictures::land(host, session, picture, pixels));
            }),
            Arc::new(move |session: u64| {
                failure_inbox.post(move |host| {
                    pictures::not_drawn(
                        host,
                        session,
                        "The pictures of the gallery and the color picker could not be drawn.",
                    );
                });
            }),
        );
        (solver, preview)
    })
}

/// [`create`] with the workers that `workers` makes for the host's inbox.
pub(super) fn create_with(
    main: &MainWindow,
    deps: &Deps,
    workers: impl FnOnce(&Inbox) -> (SolveWorker, PreviewWorker),
) -> Option<Rc<Host>> {
    let window = match ColorPatternWindow::new() {
        Ok(window) => window,
        Err(error) => {
            warn!("Could not create the color pattern window: {error}");
            return None;
        }
    };
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    crate::gui::help::wire_help_buttons(&window, &main.as_weak());
    crate::gui::preferences::bind_window_theme(&window);
    super::view::present_constants(&window);
    // The window, its workers and its timers belong to the host, so they reach it through a weak
    // slot: a strong one would keep the main window's session, and the host, alive forever.
    let slot = HostSlot::of(&deps.drafts).downgrade();
    wire(&window, &slot);
    // The worker threads cannot reach the host (it is not `Send`): they post to its inbox, and a
    // post wakes the UI thread through the window's `Send` weak handle, which runs the window's
    // `drain_inbox` callback (the host runs what was queued).
    let wake = window.as_weak();
    let inbox = Inbox::new(move || {
        let _ = wake.upgrade_in_event_loop(|window| {
            window.global::<ColorPatternModel>().invoke_drain_inbox();
        });
    });
    let (solver, preview) = workers(&inbox);
    let host = Rc::new(Host {
        window,
        main: main.as_weak(),
        deps: deps.handles(),
        slot,
        inbox,
        session: RefCell::new(None),
        solver,
        preview,
        picker_timer: Timer::default(),
        render_timer: Timer::default(),
        opened: Instant::now(),
    });
    HostSlot::of(&deps.drafts).set_host(&host);
    Some(host)
}

/// The open editor comes forward and says there why nothing else was opened.
fn refuse_while_open(slot: &HostSlot) {
    if let Some(host) = slot.host() {
        if let Err(error) = window_front::show_in_front(&host.window) {
            warn!("Could not show the color pattern window: {error}");
        }
        actions::notify(
            &host,
            "Finish or cancel the open Color Pattern editor first.",
            MessageKind::Warning,
        );
    }
}

/// Ends what a session before left open for a layer row: the name field and the drag.
fn forget_row_state(model: &ColorPatternModel<'_>) {
    model.set_rename_id(-1);
    model.set_drag_id(-1);
}

/// Opens the editor on `opening`: creates the window on the first call, then shows it.
pub(super) fn open_session(main: &MainWindow, deps: &Deps, opening: Opening) {
    let slot = HostSlot::of(&deps.drafts);
    if slot
        .with_host(|host| {
            host.session
                .try_borrow()
                .map_or(true, |session| session.is_some())
        })
        .unwrap_or(false)
    {
        refuse_while_open(&slot);
        return;
    }
    let Some(host) = slot.host().or_else(|| create(main, deps)) else {
        show_toast(
            main,
            "The color pattern window could not be opened.",
            MessageKind::Error,
        );
        return;
    };
    let StoredForSession {
        saved_presets,
        unreadable_presets,
        user_variants,
    } = opening.stored;
    let target = if opening.stone_apply.is_some() {
        PatternTarget::Stone
    } else {
        PatternTarget::Material {
            name: opening.material_name.clone(),
        }
    };
    let stone = Stone {
        rank: allowed_rank(&opening.base_material, opening.two_colors_allowed),
        user_variants,
        base_material: opening.base_material,
        width_mm: opening.stone_width_mm,
        own: opening.own,
        // The Slice until the design on view is taken, below.
        design_open: false,
        target,
        saved_presets,
        unreadable_presets,
    };
    let session = Session {
        material_name: opening.material_name,
        stone_apply: opening.stone_apply,
        still_there: opening.still_there,
        material_apply: opening.material_apply,
        targets_design: opening.targets_design,
        note: opening.note,
        ..Session::new(opening.pattern, stone)
    };
    // What the window itself held for the session before goes before anything of this one shows.
    host.window.global::<PatternUi>().invoke_start_session();
    forget_row_state(&host.window.global::<ColorPatternModel>());
    if let Ok(mut slot) = host.session.try_borrow_mut() {
        *slot = Some(session);
    }
    // An open design is in the Stone view from the first frame.
    follow_stone::take_stone_on_view(&host);
    main.global::<Zoning>().set_pattern_editor_open(true);
    if let Err(error) = window_front::show_in_front(&host.window) {
        warn!("Could not show the color pattern window: {error}");
        actions::close(&host);
        return;
    }
    actions::ensure_solved(&host);
    actions::refresh_all(&host);
    raise(main, events::PATTERN_EDITOR_OPENED);
}

/// Closes the window and lets its session go (the main window is closing).
///
/// It asks nothing: `gui::window_close` has asked.
pub fn close_window(drafts: &DraftSession) {
    HostSlot::of(drafts).on_host(|host| actions::close(host));
}

/// What closing the app would lose in the Color Pattern window.
pub fn work_at_risk(drafts: &DraftSession) -> Option<Risk> {
    HostSlot::of(drafts)
        .with_host(|host| {
            // A name that is still in the rename field counts as an edit.
            rename::settle_typed(host);
            let session = host
                .session
                .try_borrow()
                .ok()
                .map(|open| open.as_ref().is_some_and(|session| session.core.dirty()));
            pattern_dirty(
                session,
                host.window.global::<ColorPatternModel>().get_dirty(),
            )
        })
        .unwrap_or(false)
        .then(|| {
            Risk::Unsaved("The Color Pattern window has changes that are not saved.".to_owned())
        })
}

/// Whether the window holds edits: what the session says, or what the window shows while the
/// session is in use.
const fn pattern_dirty(session: Option<bool>, shown: bool) -> bool {
    matches!(session, Some(true)) || (session.is_none() && shown)
}

/// The open Color Pattern window, if one was created (the UI harness reads it).
#[cfg(feature = "ui-harness")]
pub fn harness_window(drafts: &DraftSession) -> Option<ColorPatternWindow> {
    HostSlot::of(drafts).with_host(|host| host.window.clone_strong())
}

/// Opens the window on a Watermelon pattern with solved colors, for the UI harness: no worker
/// and no vault row are needed.
#[cfg(feature = "ui-harness")]
pub fn harness_open(main: &MainWindow, drafts: &DraftSession) {
    use pleochroma_cut_core::material::pattern::{
        PatternAxis, PatternColor, TemplateId, ZoneColor, template,
    };
    use std::sync::PoisonError;
    let Some(deps) = HostSlot::of(drafts).deps() else {
        return;
    };
    // The harness opens the window in the same call, on the presets it has seeded.
    let stored = read_for_session(
        &deps.db.lock().unwrap_or_else(PoisonError::into_inner),
        "Sapphire",
    );
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved(
        [55.0, 35.0, 140.0],
        vec![[600.0, 40.0, 0.5]],
    ));
    pattern.zones[0].color = PatternColor::Single(ZoneColor::solved(
        [60.0, 35.0, 0.0],
        vec![[520.0, 40.0, 0.5]],
    ));
    open_session(
        main,
        &deps,
        Opening {
            material_apply: None,
            material_name: "Harness Material".to_owned(),
            stone_apply: None,
            still_there: None,
            targets_design: false,
            pattern,
            note: None,
            stone_width_mm: 8.0,
            // A sapphire, so the window shows its row of typical patterns.
            base_material: GemMaterial::sapphire(),
            two_colors_allowed: true,
            own: None,
            stored,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessageModel, gui::color_pattern::test_host};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use slint::{
        SharedString,
        platform::{Key, WindowEvent},
    };

    /// Presses `text` with the modifier keys held, so a capital letter can come without Shift
    /// (Caps Lock).
    fn press(window: &ColorPatternWindow, text: &str, ctrl: bool, shift: bool) {
        let send = |text: SharedString, down: bool| {
            window.window().dispatch_event(if down {
                WindowEvent::KeyPressed { text }
            } else {
                WindowEvent::KeyReleased { text }
            });
        };
        let modifiers = [(ctrl, Key::Control), (shift, Key::Shift)];
        for (held, key) in modifiers {
            if held {
                send(key.into(), true);
            }
        }
        send(text.into(), true);
        send(text.into(), false);
        for (held, key) in modifiers {
            if held {
                send(key.into(), false);
            }
        }
    }

    #[test]
    fn the_pattern_window_undoes_and_redoes_with_every_spelling_of_the_keys() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let model = window.global::<ColorPatternModel>();
            let undone = Calls::<()>::default();
            let sink = undone.sink();
            model.on_undo(move || sink(()));
            let redone = Calls::<()>::default();
            let sink = redone.sink();
            model.on_redo(move || sink(()));
            for (text, ctrl, shift, expected) in [
                ("z", true, false, (1, 0)),
                ("Z", true, true, (0, 1)),
                ("z", true, true, (0, 1)),
                ("Z", true, false, (1, 0)),
                ("y", true, false, (0, 1)),
                ("Y", true, false, (0, 1)),
                ("y", true, true, (0, 0)),
                ("z", false, false, (0, 0)),
            ] {
                press(&window, text, ctrl, shift);
                assert_eq!(
                    (undone.take().len(), redone.take().len()),
                    expected,
                    "{text} {ctrl} {shift}"
                );
            }
        });
    }

    #[test]
    fn a_new_pattern_session_starts_without_old_state() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let state = window.global::<PatternUi>();
            let held = || {
                (
                    [
                        state.get_drag_from(),
                        state.get_drag_target(),
                        state.get_moved_id(),
                        state.get_menu_id(),
                    ],
                    [
                        state.get_menu_is_base(),
                        state.get_menu_can_up(),
                        state.get_menu_can_down(),
                    ],
                    state.get_picker_y(),
                )
            };
            let fresh = held();
            assert_eq!(fresh.0, [-1; 4]);
            state.set_drag_from(1);
            state.set_drag_target(1);
            state.set_moved_id(7);
            state.set_menu_id(7);
            state.set_menu_is_base(true);
            state.set_menu_can_up(true);
            state.set_menu_can_down(true);
            state.set_picker_y(120.0);
            for round in 0..2 {
                state.invoke_start_session();
                assert_eq!(held(), fresh, "round {round}");
            }
        });
    }

    #[test]
    fn the_wizard_and_the_pattern_window_say_what_they_hold() {
        for (session, shown, dirty) in [
            (Some(true), false, true),
            (Some(false), true, false),
            (None, true, true),
            (None, false, false),
        ] {
            assert_eq!(pattern_dirty(session, shown), dirty, "{session:?} {shown}");
        }
        on_ui_thread(|| {
            assert_eq!(work_at_risk(&DraftSession::default()), None);
        });
    }

    #[test]
    fn a_new_session_forgets_an_open_rename_and_drag() {
        on_ui_thread(|| {
            let window = ColorPatternWindow::new().expect("the window is built");
            let model = window.global::<ColorPatternModel>();
            model.set_rename_id(4);
            model.set_drag_id(5);
            for round in 0..2 {
                forget_row_state(&model);
                assert_eq!(
                    (model.get_rename_id(), model.get_drag_id()),
                    (-1, -1),
                    "round {round}"
                );
            }
        });
    }

    #[test]
    fn an_open_editor_is_brought_forward() {
        on_ui_thread(|| {
            let t = test_host::open(test_host::solved_session());
            let id = t.read(|session| session.id);
            let opening = Opening {
                material_name: "Second".to_owned(),
                stone_apply: None,
                still_there: None,
                material_apply: None,
                targets_design: false,
                pattern: test_host::solved_pattern(),
                note: None,
                stone_width_mm: 7.0,
                base_material: GemMaterial::sapphire(),
                two_colors_allowed: true,
                own: None,
                stored: StoredForSession {
                    saved_presets: Vec::new(),
                    unreadable_presets: Vec::new(),
                    user_variants: Vec::new(),
                },
            };
            open_session(t.main(), &t.deps(), opening);
            let message = t.host.window.global::<MessageModel>();
            assert_eq!(
                message.get_text(),
                "Finish or cancel the open Color Pattern editor first."
            );
            assert_eq!(message.get_kind(), "warning");
            assert!(!t.main().get_toast_visible());
            assert_eq!(t.read(|session| session.id), id);
            assert!(t.host.window.window().is_visible());
        });
    }
}
