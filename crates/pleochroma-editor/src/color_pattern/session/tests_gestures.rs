//! Tests of the handle drag, the preset name refusal and the seeded solve cache.

use super::*;
use crate::color_pattern::{
    colors::cache_key,
    presets::{PresetState, gallery_templates},
    zone_rows::ShapeKind,
};
use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
use pleochroma_cut_core::{
    material::pattern::{PatternAxis, PatternColor, TemplateId, ZoneColor, template},
    rough_plan::colour_fit::zones::{ZoneParameter, parameter_value},
};

fn context<'a>(
    host: &'a GemMaterial,
    unreadable: &'a [(String, PresetState)],
) -> PatternContext<'a> {
    PatternContext {
        host,
        rank: TensorRank::Isotropic,
        user_variants: &[],
        presets: &[],
        unreadable,
        stone_width_mm: 7.0,
        own: None,
    }
}

/// A watermelon with every color solved.
fn solved_watermelon() -> ColorPattern {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
    }
    pattern
}

fn session(ctx: &PatternContext<'_>) -> PatternSession {
    PatternSession::new(solved_watermelon(), PatternTarget::Stone, false, ctx)
}

/// The first handle parameter of the core zone and its stored value.
fn core_size(session: &PatternSession) -> (ZoneParameter, f64) {
    let pattern = session.pattern();
    let zone = pattern.zone(1).expect("the core");
    let handle = crate::color_pattern::cross_section::handles_for(1, zone, true, 7.0)[0];
    let value = parameter_value(&zone.shape, handle.parameter).expect("a value");
    (handle.parameter, value)
}

/// The moves of one handle drag are one undo step, and a second
/// drag of the same handle 100 ms later is its own. Fails when drags join by the slider's
/// coalescing clock, or when each move records a step.
#[test]
fn each_handle_drag_is_its_own_undo_step() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    let mut session = session(&ctx);
    let start = session.pattern().clone();
    let (parameter, value) = core_size(&session);
    let drag = |value| PatternAction::DragHandle {
        zone: 1,
        parameter,
        value,
    };
    assert!(session.apply(drag(value * 0.9), &ctx, 0.0).changed);
    assert!(session.apply(drag(value * 0.8), &ctx, 10.0).changed);
    session.apply(PatternAction::DragEnd, &ctx, 20.0);
    let after_first = session.pattern().clone();
    assert!(session.apply(drag(value * 0.7), &ctx, 120.0).changed);
    session.apply(PatternAction::DragEnd, &ctx, 130.0);

    session.apply(PatternAction::Undo, &ctx, 200.0);
    assert_eq!(*session.pattern(), after_first, "the second drag alone");
    session.apply(PatternAction::Undo, &ctx, 210.0);
    assert_eq!(*session.pattern(), start, "the whole first drag");
    assert!(!session.can_undo());
}

/// A preset name whose stored row this build cannot read is
/// refused at once, in either letter case; another name is accepted.
#[test]
fn a_preset_name_of_an_unreadable_row_is_refused() {
    let host = GemMaterial::diamond();
    let unreadable = [("Future".to_owned(), PresetState::Newer)];
    let ctx = context(&host, &unreadable);
    let mut session = session(&ctx);
    for attempt in 0..2 {
        let outcome = session.apply(
            PatternAction::PresetNameCommitted("future".to_owned()),
            &ctx,
            f64::from(attempt),
        );
        assert_eq!(
            outcome.message.as_deref(),
            Some("The preset 'Future' was saved by a newer version or is damaged, so it is kept.")
        );
    }
    let accepted = session.apply(
        PatternAction::PresetNameCommitted("Mine".to_owned()),
        &ctx,
        2.0,
    );
    assert_eq!(accepted.message, None);
}

/// The browser's and the desktop's one session joins two changes of a
/// slider 100 ms apart into one undo step and keeps changes 2000 ms apart as two.
#[test]
fn a_run_of_one_slider_joins_by_the_callers_clock() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    for (gap, joined) in [(100.0, true), (2000.0, false)] {
        let mut session = session(&ctx);
        let start = session.pattern().softness;
        let soften = PatternAction::SoftnessChanged;
        assert!(session.apply(soften(0.83), &ctx, 0.0).changed);
        let first = session.pattern().softness;
        assert!(session.apply(soften(0.37), &ctx, gap).changed);
        session.apply(PatternAction::Undo, &ctx, gap + 1.0);
        let expected = if joined { start } else { first };
        assert_eq!(session.pattern().softness, expected, "{gap} ms");
        assert_eq!(session.can_undo(), !joined, "{gap} ms");
    }
}

/// Three layers before the session opens, so that the history begins empty.
fn three_layers(ctx: &PatternContext<'_>) -> PatternSession {
    let mut pattern = solved_watermelon();
    for _ in 0..2 {
        pattern = edit::add_zone(&pattern, ShapeKind::Slab, 7.0)
            .expect("room")
            .0;
    }
    PatternSession::new(pattern, PatternTarget::Stone, false, ctx)
}

/// The layers' numbers by stored index, without the base.
fn numbers(session: &PatternSession) -> Vec<i32> {
    (1..=session.pattern().zones.len())
        .map(|stored| session.layer_at(stored).expect("a layer").number())
        .collect()
}

/// The numbers of the hidden layers.
fn hidden(session: &PatternSession) -> Vec<i32> {
    (1..=session.pattern().zones.len())
        .filter(|stored| session.is_hidden(*stored))
        .map(|stored| session.layer_at(stored).expect("a layer").number())
        .collect()
}

fn watermelon_at() -> usize {
    gallery_templates("Diamond")
        .iter()
        .position(|id| *id == TemplateId::Watermelon)
        .expect("Diamond lists the Watermelon template")
}

#[test]
fn a_layer_keeps_its_number_through_every_edit_and_back() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    let mut session = three_layers(&ctx);
    assert_eq!(numbers(&session), [1, 2, 3]);
    let edits: [(PatternAction, &[i32]); 4] = [
        (PatternAction::ReorderRow(2, 0), &[2, 3, 1]),
        (PatternAction::DuplicateRow(1), &[2, 3, 4, 1]),
        (PatternAction::DeleteRow(0), &[2, 3, 4]),
        (PatternAction::AddZone(0), &[2, 3, 4, 5]),
    ];
    let mut now = 0.0;
    for (action, expected) in edits {
        now += 1_000.0;
        session.apply(action, &ctx, now);
        assert_eq!(numbers(&session), expected);
    }
    while session.can_undo() {
        now += 1_000.0;
        session.apply(PatternAction::Undo, &ctx, now);
    }
    assert_eq!(numbers(&session), [1, 2, 3]);
    while session.can_redo() {
        now += 1_000.0;
        session.apply(PatternAction::Redo, &ctx, now);
    }
    assert_eq!(numbers(&session), [2, 3, 4, 5]);
    session.apply(
        PatternAction::TemplatePicked(watermelon_at()),
        &ctx,
        now + 1_000.0,
    );
    assert_eq!(numbers(&session), [6]);
}

#[test]
fn a_hidden_layer_and_the_selection_follow_their_layer_through_undo() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    let mut session = three_layers(&ctx);
    let act = |session: &mut PatternSession, action| {
        session.apply(action, &ctx, 1_000.0);
    };

    act(&mut session, PatternAction::ToggleHidden(1));
    act(&mut session, PatternAction::SelectRow(0));
    act(&mut session, PatternAction::ReorderRow(2, 0));
    assert_eq!(hidden(&session), [2]);
    assert_eq!(session.selected(), 3);
    act(&mut session, PatternAction::Undo);
    assert_eq!(hidden(&session), [2]);
    assert_eq!(session.selected(), 1);

    act(&mut session, PatternAction::DeleteRow(1));
    assert_eq!(hidden(&session), Vec::<i32>::new());
    assert_eq!(session.selected(), 1);
    act(&mut session, PatternAction::Undo);
    assert_eq!(hidden(&session), [2]);
    assert_eq!(session.selected(), 1);

    act(&mut session, PatternAction::AddZone(0));
    let added = session.selected_layer();
    act(&mut session, PatternAction::Undo);
    assert_eq!(session.index_of_layer(added), None);
    assert_eq!(session.selected(), 3);

    act(&mut session, PatternAction::TemplatePicked(0));
    act(&mut session, PatternAction::Undo);
    assert_eq!(hidden(&session), [2]);

    let plain = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    let mut same = PatternSession::new(plain, PatternTarget::Stone, false, &ctx);
    act(&mut same, PatternAction::ToggleHidden(0));
    act(&mut same, PatternAction::SelectRow(1));
    act(&mut same, PatternAction::TemplatePicked(watermelon_at()));
    assert_eq!(numbers(&same), [1]);
    assert_eq!(hidden(&same), [1]);
    assert_eq!(same.selected(), 1);
    assert!(!same.can_undo());
}

/// The cache is seeded by sliders only when the stored rows still show them: a base color
/// whose rows were replaced and whose sliders stayed is not seeded under its old sliders.
#[test]
fn only_rows_that_show_their_sliders_seed_the_solve_cache() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    let path = face_up_path_mm(Some(7.0));
    let rows = vec![[600.0_f32, 40.0, 0.5]];
    let shown = lch_of_rows(&rows, path);
    let mut stale = shown;
    stale[0] = (stale[0] + 30.0).min(100.0);
    let seeded = |lch| {
        let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
        pattern.base.color = PatternColor::Single(ZoneColor::solved(lch, rows.clone()));
        PatternSession::new(pattern, PatternTarget::Stone, false, &ctx)
    };
    assert_eq!(
        seeded(shown).cache().get(&cache_key(shown, path)),
        Some(&rows)
    );
    assert!(seeded(stale).cache().is_empty());
}
