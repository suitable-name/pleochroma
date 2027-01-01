use super::*;
use crate::bridge::render_thread::{PlanesOwner, ViewFollows};

/// A view of Sapphire at 7 mm that does not follow the design's material.
fn previewed() -> RenderContext {
    RenderContext {
        material_name: "Sapphire".into(),
        stone_width_mm: 7.0,
        follows: ViewFollows {
            material_linked: false,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn a_view_color_is_refused_once_the_picture_shows_the_design() {
    let mut ctx = previewed();
    let bound = ViewTicket::now(&ctx);
    assert!(bound.is_some());
    ctx.planes_owner = PlanesOwner::Editor { generation: 1 };
    let unlinked = ViewTicket::now(&ctx);
    assert!(unlinked.is_some());
    ctx.follows.material_linked = true;
    let design = ViewTicket::now(&ctx);
    assert!(design.is_none());

    for (bound, now) in [
        (bound.as_ref(), design.as_ref()),
        (design.as_ref(), bound.as_ref()),
        (design.as_ref(), design.as_ref()),
    ] {
        assert_eq!(ViewTicket::refusal(bound, now), Some(PICTURE_SHOWS_DESIGN));
    }
}

#[test]
fn a_view_color_is_refused_for_another_material_width_or_unit() {
    let bound = ViewTicket::now(&previewed()).expect("a view");
    let refusal = |bound: &ViewTicket, ctx: &RenderContext| {
        ViewTicket::refusal(Some(bound), ViewTicket::now(ctx).as_ref())
    };
    let ruby = RenderContext {
        material_name: "Ruby".into(),
        ..previewed()
    };
    assert_eq!(refusal(&bound, &ruby), Some(MATERIAL_CHANGED));
    let wider = RenderContext {
        stone_width_mm: 8.0,
        ..previewed()
    };
    assert_eq!(refusal(&bound, &wider), Some(WIDTH_CHANGED));
    let mut per_unit = bound.clone();
    per_unit.unit = bound.unit.map(|unit| match unit {
        AbsorptionUnit::PerMm => AbsorptionUnit::ModelUnit,
        AbsorptionUnit::ModelUnit => AbsorptionUnit::PerMm,
    });
    assert_eq!(refusal(&per_unit, &previewed()), Some(UNITS_CHANGED));
    let unknown = RenderContext {
        material_name: "No Such Material".into(),
        ..previewed()
    };
    let no_host = ViewTicket::now(&unknown).expect("a view");
    assert_eq!(no_host.host, None);
    assert_eq!(refusal(&bound, &unknown), Some(MATERIAL_CHANGED));
    assert_eq!(refusal(&bound, &previewed()), None);
}

#[test]
fn a_design_in_use_is_told_with_the_one_sentence() {
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let bound = ColorTicket::now(&state, &ctx).expect("readable");
    let _edit = state.borrow_mut();
    assert_eq!(
        ColorTicket::now(&state, &ctx),
        Err(BUSY_EDIT_TEXT.to_owned())
    );
    assert_eq!(
        ColorTicket::check(Some(&bound), &state, &ctx),
        Err(BUSY_EDIT_TEXT.to_owned())
    );
}

/// The ticket of the open design (`capture`, what the commit compares) moves with the
/// girdle width and with a wholesale replacement of the design, and with nothing else of an edit.
#[test]
fn the_captured_ticket_follows_the_width_and_the_design_epoch() {
    let mut state = EditorState::fresh();
    let before = ColorTicket::capture(&state, None);
    assert_eq!(before.refusal(&ColorTicket::capture(&state, None)), None);

    state.design.girdle_diameter_mm = Some(9.0);
    assert!(
        before
            .refusal(&ColorTicket::capture(&state, None))
            .is_some()
    );

    let narrow = ColorTicket::capture(&state, None);
    state.design_epoch.fetch_add(1, Ordering::SeqCst);
    assert!(
        narrow
            .refusal(&ColorTicket::capture(&state, None))
            .is_some()
    );
}

/// Rows that belong to no design (the dialog's, the view-only color's) carry no ticket and are
/// never refused by it.
#[test]
fn rows_without_a_ticket_are_never_refused() {
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    assert_eq!(ColorTicket::check(None, &state, &ctx), Ok(()));
    let bound = ColorTicket::now(&state, &ctx).expect("readable");
    assert_eq!(ColorTicket::check(Some(&bound), &state, &ctx), Ok(()));
    state.borrow_mut().design.girdle_diameter_mm = Some(11.0);
    assert!(ColorTicket::check(Some(&bound), &state, &ctx).is_err());
}
