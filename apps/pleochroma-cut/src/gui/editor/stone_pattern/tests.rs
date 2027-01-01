use super::*;
use crate::gui::editor::callbacks::test_window::round_brilliant;
use pleochroma_cut_core::{History, material::pattern::typical_patterns};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::EditorSession;
use slint::Model;
use std::cell::Cell;

/// A port on an open design and the render context that shows it.
pub(super) struct Stone {
    pub(super) port: Port,
    pub(super) state: Rc<RefCell<EditorState>>,
    pub(super) ctx: Arc<Mutex<RenderContext>>,
}

/// The render context showing the editor's design in `material`, 7 mm wide.
fn context(material: &str) -> RenderContext {
    RenderContext {
        material_name: material.to_owned(),
        planes_owner: PlanesOwner::Editor { generation: 0 },
        stone_width_mm: 7.0,
        ..RenderContext::default()
    }
}

/// A round brilliant of `material`, open and on view.
pub(super) fn design_stone(material: &str) -> Stone {
    let mut design = round_brilliant();
    design.material.name = Some(material.to_owned());
    let session = EditorSession::with_history(design, History::new());
    let state = Rc::new(RefCell::new(EditorState::fresh_from_session(session)));
    let ctx = Arc::new(Mutex::new(context(material)));
    let edited = Rc::clone(&state);
    let edit: DesignEdit = Rc::new(move |edit: Edit| {
        let mut st = edited
            .try_borrow_mut()
            .map_err(|_| DESIGN_BUSY_HINT.to_owned())?;
        st.apply(edit).map_err(|error| error.to_string())
    });
    let port = Port {
        state: Rc::clone(&state),
        ctx: Arc::clone(&ctx),
        edit,
        drafts: DraftSession::default(),
        opening: Question::default(),
    };
    Stone { port, state, ctx }
}

/// The typical pattern `index` of `species` with its colors matched.
pub(super) fn solved(species: &str, index: usize) -> ColorPattern {
    let mut pattern = typical_patterns(species)[index].for_stone([40.0, 45.0, 265.0], &[]);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
    }
    pattern
}

/// Puts the typical pattern `index` of `species` on the design, as one step.
fn apply_entry(state: &Rc<RefCell<EditorState>>, species: &str, index: usize) {
    let pattern = solved(species, index);
    let edit = typical_pattern_edit(&state.borrow().design, &[], pattern)
        .expect("the entry applies")
        .expect("an edit");
    state.borrow_mut().apply(edit).expect("the edit applies");
}

/// The window with the handlers of `stone` wired.
fn wired(stone: &Stone) -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    setup(
        &ui,
        &stone.state,
        &stone.ctx,
        Rc::clone(&stone.port.edit),
        &stone.port.drafts,
    );
    ui
}

fn preview(entry_id: i64) -> Target {
    let material = GemMaterial::ametrine();
    Target {
        owner: PlanesOwner::Catalogue { entry_id },
        rendered: material.clone(),
        material,
        custom: Arc::default(),
        width: 7.0,
        design: None,
        epoch: 0,
        pattern: None,
    }
}

/// A request on the design of epoch 2.
fn design_request() -> Target {
    let mut target = preview(12);
    target.owner = PlanesOwner::Editor { generation: 10 };
    target.design = Some(StoneSource {
        epoch: 2,
        selection: MaterialSelection::none(),
        traced: GemMaterial::ametrine(),
        width_mm: 7.0,
    });
    target
}

#[test]
fn a_preview_edit_cannot_land_on_another_stone_or_size() {
    let before = preview(12);
    assert!(same_target(&before, &before));
    assert!(!same_target(&before, &preview(13)));
    let mut resized = before.clone();
    resized.width = 12.0;
    assert!(!same_target(&before, &resized));
}

#[test]
fn replacing_a_design_invalidates_its_pending_pattern() {
    let before = design_request();
    let mut now = before.clone();
    // A delayed preview frame can change its owner stamp without changing the design.
    now.owner = PlanesOwner::Editor { generation: 9 };
    assert_eq!(stale_refusal(&before, &now), None);
    now.design.as_mut().unwrap().epoch = 3;
    assert_eq!(stale_refusal(&before, &now), Some(STONE_CHANGED_HINT));
    now.design.as_mut().unwrap().epoch = 2;
    now.design.as_mut().unwrap().traced = GemMaterial::sapphire();
    assert_eq!(stale_refusal(&before, &now), Some(MATERIAL_CHANGED_HINT));
    assert_eq!(
        stale_refusal(&before, &preview(12)),
        Some(STONE_CHANGED_HINT)
    );

    let mut before = preview(12);
    before.owner = PlanesOwner::Editor { generation: 10 };
    before.epoch = 2;
    let mut edited = before.clone();
    edited.owner = PlanesOwner::Editor { generation: 11 };
    let mut replaced = before.clone();
    replaced.epoch = 3;
    let mut library = before.clone();
    library.owner = PlanesOwner::Catalogue { entry_id: 12 };
    assert_eq!(stale_refusal(&before, &edited), None);
    assert_eq!(stale_refusal(&before, &replaced), Some(STONE_CHANGED_HINT));
    assert_eq!(stale_refusal(&before, &library), Some(STONE_CHANGED_HINT));
}

#[test]
fn the_port_says_whether_its_stone_is_still_there() {
    on_ui_thread(|| {
        let stone = design_stone("Sapphire");
        let expected = RefCell::new(stone.port.capture().expect("the stone is on view"));
        let ask = || stone.port.still_there(&expected);
        let changed = Some(Err(STONE_CHANGED_HINT.to_owned()));
        assert_eq!(ask(), Some(Ok(())));

        stone.state.borrow_mut().design.tiers[0].angle_deg += 1.0;
        assert_eq!(ask(), Some(Ok(())));
        stone.state.borrow_mut().design.material.name = Some("Ruby".to_owned());
        assert_eq!(ask(), changed);
        stone.state.borrow_mut().design.material.name = Some("Sapphire".to_owned());
        assert_eq!(ask(), Some(Ok(())));
        {
            let _held = stone.state.borrow_mut();
            assert_eq!(ask(), None);
        }
        RenderContext::lock(&stone.ctx).planes_owner = PlanesOwner::Catalogue { entry_id: 3 };
        assert_eq!(ask(), changed);
    });
}

#[test]
fn the_card_tells_the_window_about_every_change_of_the_stone() {
    on_ui_thread(|| {
        let stone = design_stone("Sapphire");
        let ui = wired(&stone);
        ui.global::<Zoning>().invoke_refresh_stone_pattern();
        RenderContext::lock(&stone.ctx).active_planes = Arc::default();
        ui.global::<Zoning>().invoke_refresh_stone_pattern();
        assert!(!ui.global::<Zoning>().get_stone_pattern_enabled());
    });
}

#[test]
fn the_zoning_card_reads_the_pattern_the_design_has_now() {
    on_ui_thread(|| {
        let stone = design_stone("Sapphire");
        let ui = wired(&stone);
        let zoning = ui.global::<Zoning>();
        for (step, expected) in [0, 1, 0, -1, 0, 1, -1].into_iter().enumerate() {
            match step {
                0 => apply_entry(&stone.state, "Sapphire", 0),
                1 => apply_entry(&stone.state, "Sapphire", 1),
                2 | 3 => {
                    stone.state.borrow_mut().session.undo().expect("Undo");
                }
                4 | 5 => {
                    stone.state.borrow_mut().session.redo().expect("Redo");
                }
                _ => assert!(stone.state.borrow_mut().session.jump_to(0).is_ok()),
            }
            zoning.invoke_refresh_stone_pattern();
            assert_eq!(zoning.get_typical_pattern_index(), expected, "step {step}");
            assert_eq!(
                zoning.get_stone_pattern_overridden(),
                expected != -1,
                "step {step}"
            );
            let labels: Vec<String> = zoning
                .get_typical_pattern_labels()
                .iter()
                .map(|label| label.to_string())
                .collect();
            assert_eq!(labels, ["Hexagonal Banding", "Parti Color", "Color Band"]);
        }
    });
}

#[test]
fn a_moved_design_refreshes_the_color_controls() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let count = Rc::new(Cell::new(0));
        let counted = Rc::clone(&count);
        ui.global::<ViewportModel>()
            .on_render_color_refresh(move || counted.set(counted.get() + 1));
        design_moved(&ui);
        assert_eq!(count.get(), 1);
        design_moved(&ui);
        assert_eq!(count.get(), 2);
    });
}

#[test]
fn the_layers_hint_follows_the_pattern() {
    on_ui_thread(|| {
        let stone = design_stone("Tourmaline");
        let ui = wired(&stone);
        let zoning = ui.global::<Zoning>();
        let position = |label: &str| {
            typical_patterns("Tourmaline")
                .iter()
                .position(|entry| entry.label == label)
                .expect("a tourmaline entry")
        };
        let read = || {
            zoning.invoke_refresh_stone_pattern();
            (
                zoning.get_pattern_layers_across_axis(),
                zoning.get_typical_pattern_index(),
            )
        };
        apply_entry(&stone.state, "Tourmaline", position("Watermelon"));
        assert_eq!(read(), (false, 0));
        apply_entry(&stone.state, "Tourmaline", position("Bicolor"));
        assert_eq!(read(), (true, 2));
        stone.state.borrow_mut().session.undo().expect("Undo");
        assert_eq!(read(), (false, 0));
    });
}

#[test]
fn an_edit_of_the_design_asks_for_no_refresh_of_its_own() {
    on_ui_thread(|| {
        let stone = design_stone("Sapphire");
        apply_entry(&stone.state, "Sapphire", 0);
        let ui = wired(&stone);
        let count = Rc::new(Cell::new(0));
        let counted = Rc::clone(&count);
        ui.global::<ViewportModel>()
            .on_render_color_refresh(move || counted.set(counted.get() + 1));
        let zoning = ui.global::<Zoning>();

        refresh_preview(&ui, true);
        assert_eq!(count.get(), 0);
        refresh_preview(&ui, false);
        assert_eq!(count.replace(0), 1);

        zoning.invoke_reset_stone_pattern();
        assert_eq!(count.get(), 0);
        let pattern = |stone: &Stone| {
            stone
                .state
                .borrow()
                .design
                .material
                .color_pattern_override
                .clone()
        };
        assert_eq!(pattern(&stone), None);

        apply_entry(&stone.state, "Sapphire", 0);
        let held = stone.state.borrow_mut();
        zoning.invoke_reset_stone_pattern();
        drop(held);
        assert_eq!(count.get(), 0);
        assert_eq!(ui.get_toast_message(), DESIGN_BUSY_HINT);

        {
            let mut ctx = RenderContext::lock(&stone.ctx);
            ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
            ctx.set_view_color_pattern(Some(solved("Sapphire", 0)))
                .expect("a preview pattern");
        }
        zoning.invoke_reset_stone_pattern();
        assert_eq!(count.get(), 1);
    });
}

#[test]
fn the_card_says_the_shared_sentences() {
    let open = || context("Sapphire");
    let refused = |ctx: &RenderContext| on_view(ctx).err();

    let mut unresolved = open();
    unresolved.material_unresolved = Some("X".to_owned());
    assert_eq!(
        refused(&unresolved),
        Some(CaptureRefusal::MaterialUnresolved)
    );
    unresolved.active_planes = Arc::default();
    assert_eq!(
        refused(&unresolved),
        Some(CaptureRefusal::MaterialUnresolved)
    );

    let mut physics = open();
    physics.custom_material_physics = Arc::new(vec!["Sapphire".to_owned()]);
    assert_eq!(refused(&physics), Some(CaptureRefusal::PhysicsRecipe));

    let mut empty = open();
    empty.active_planes = Arc::default();
    assert_eq!(refused(&empty), Some(CaptureRefusal::NoStone));

    let mut unknown = open();
    unknown.material_name = "Nobody".to_owned();
    assert_eq!(refused(&unknown), Some(CaptureRefusal::MaterialUnknown));

    let name = on_view(&open()).ok().map(|view| view.material.name);
    assert_eq!(name.as_deref(), Some("Sapphire"));

    let stone = design_stone("Sapphire");
    RenderContext::lock(&stone.ctx).active_planes = Arc::default();
    assert_eq!(
        stone.port.capture().err().as_deref(),
        Some(CaptureRefusal::NoStone.hint())
    );
}

/// What the Color Zoning card shows: hint, enabled, typical index and number of chips.
fn card(ui: &MainWindow) -> (String, bool, i32, usize) {
    let zoning = ui.global::<Zoning>();
    zoning.invoke_refresh_stone_pattern();
    (
        zoning.get_stone_pattern_hint().to_string(),
        zoning.get_stone_pattern_enabled(),
        zoning.get_typical_pattern_index(),
        zoning.get_typical_pattern_labels().row_count(),
    )
}

#[test]
fn a_design_that_cannot_be_read_turns_the_card_off() {
    on_ui_thread(|| {
        let off = |hint: &str| (hint.to_owned(), false, -1, 0);

        let stone = design_stone("Sapphire");
        let ui = wired(&stone);
        let held = stone.state.borrow_mut();
        assert_eq!(card(&ui), off(DESIGN_BUSY_HINT));
        drop(held);
        assert_eq!(card(&ui), (STONE_PATTERN_HINT.to_owned(), true, -1, 3));

        stone.state.borrow_mut().design.material.name = Some("Nobody".to_owned());
        assert_eq!(card(&ui), off(MATERIAL_UNKNOWN_HINT));

        *stone.state.borrow_mut() = EditorState::fresh();
        assert_eq!(card(&ui), off(NO_DESIGN_HINT));

        RenderContext::lock(&stone.ctx).planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
        assert_eq!(card(&ui), (PREVIEW_PATTERN_HINT.to_owned(), true, -1, 3));
    });
}

#[test]
fn the_editor_opens_only_on_the_stone_it_was_asked_for() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let pattern = solved("Sapphire", 0);

        let changed = design_stone("Sapphire");
        let target = changed.port.capture().expect("the stone is on view");
        changed.state.borrow_mut().design.material.name = Some("Ruby".to_owned());
        assert_eq!(
            changed
                .port
                .open_with(&ui, target, pattern.clone(), &[]),
            Err(STONE_CHANGED_HINT.to_owned())
        );
        assert!(changed.port.drafts.pattern_host().is_none());
        assert_eq!(ui.get_toast_message(), "");

        let same = design_stone("Sapphire");
        let target = same.port.capture().expect("the stone is on view");
        assert_eq!(opening_label(&target), "Sapphire \u{2014} This Stone");
        assert_eq!(
            same.port.open_with(&ui, target, pattern, &[]),
            Ok(())
        );
        // The window of this test has no pattern editor: its answer shows the open was reached.
        assert_eq!(
            ui.get_toast_message(),
            "The color pattern editor is not ready yet."
        );
    });
}

#[test]
fn a_second_press_replaces_the_first() {
    let stone = design_stone("Sapphire");
    let first = stone.port.opening.ask();
    let second = stone.port.opening.ask();
    assert!(!first.still_wanted());
    assert!(second.still_wanted());
}

#[test]
fn a_stone_that_was_left_is_told_from_one_that_changed() {
    let design = design_request();
    let on_library = preview(12);
    let editor = PlanesOwner::Editor { generation: 11 };
    let row = |entry_id| PlanesOwner::Catalogue { entry_id };
    let job = PlanesOwner::Job { job_id: 1 };
    let rows = [
        (&design, ColorTarget::Design, editor, 2, false),
        (&design, ColorTarget::Design, editor, 3, true),
        (&design, ColorTarget::View, row(5), 2, true),
        (&on_library, ColorTarget::View, row(12), 2, false),
        (&on_library, ColorTarget::View, row(13), 2, true),
        (&on_library, ColorTarget::Design, editor, 2, true),
        (&on_library, ColorTarget::View, job, 2, true),
    ];
    for (at, (expected, target, owner, epoch, left)) in rows.into_iter().enumerate() {
        assert_eq!(was_left(expected, target, owner, epoch), left, "row {at}");
    }
}

#[test]
fn a_chip_never_speaks_of_the_pattern_window() {
    for (why, expected) in [
        (STONE_CHANGED_HINT, TYPICAL_STONE_CHANGED_HINT),
        (MATERIAL_CHANGED_HINT, TYPICAL_STONE_CHANGED_HINT),
        (DESIGN_BUSY_HINT, DESIGN_BUSY_HINT),
        ("x", "x"),
    ] {
        let said = chip_refusal(why);
        assert_eq!(said, expected);
        assert!(!said.contains("Reopen Color Pattern"), "{said}");
    }
}
