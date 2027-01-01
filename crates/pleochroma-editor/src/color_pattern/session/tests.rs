use super::*;
use crate::color_pattern::presets::gallery_templates;
use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

/// A template with every color solved, one distinct band row each. The rows are deep
/// absorbers, so they do not show the template's sliders and never seed the solve cache.
fn solved(id: TemplateId) -> ColorPattern {
    let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
    for (n, at) in pattern.unsolved_colors().into_iter().enumerate() {
        let centre = 40.0_f32.mul_add(f32::from(u8::try_from(n).unwrap_or(u8::MAX)), 450.0);
        assert!(pattern.set_color_bands(at, vec![[centre, 30.0, 2.0]]));
    }
    pattern
}

fn context<'a>(host: &'a GemMaterial, presets: &'a [(String, ColorPattern)]) -> PatternContext<'a> {
    PatternContext {
        host,
        rank: TensorRank::Isotropic,
        user_variants: &[],
        presets,
        unreadable: &[],
        stone_width_mm: 7.0,
        own: None,
    }
}

fn watermelon_index() -> usize {
    gallery_templates("Diamond")
        .iter()
        .position(|id| *id == TemplateId::Watermelon)
        .expect("Diamond lists the Watermelon template")
}

#[test]
fn a_template_pick_is_one_undo_step_and_says_so() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let original = solved(TemplateId::Uniform);
    let mut session = PatternSession::new(
        original.clone(),
        PatternTarget::Material {
            name: "Diamond".to_owned(),
        },
        false,
        &ctx,
    );
    let picked = session.apply(
        PatternAction::TemplatePicked(watermelon_index()),
        &ctx,
        1_000.0,
    );
    assert!(picked.changed);
    assert_eq!(
        picked.event,
        Some(crate::guide::viewing_events::PATTERN_TEMPLATE_PICKED)
    );
    assert_eq!(session.pattern().template, Some(TemplateId::Watermelon));
    assert_ne!(session.pattern(), &original);
    assert!(session.dirty());
    assert_eq!(
        picked.needs_colors.len(),
        2,
        "the template's two colors are still to solve"
    );
    assert!(session.solving());

    let undone = session.apply(PatternAction::Undo, &ctx, 2_000.0);
    assert!(undone.changed);
    assert_eq!(undone.event, None);
    assert_eq!(session.pattern(), &original);
    assert!(!session.dirty());
    assert!(!session.solving());
    let again = session.apply(PatternAction::Undo, &ctx, 3_000.0);
    assert!(!again.changed, "the pick was one undo step");

    let redone = session.apply(PatternAction::Redo, &ctx, 4_000.0);
    assert!(redone.changed);
    assert_eq!(session.pattern().template, Some(TemplateId::Watermelon));
}

#[test]
fn cancel_with_changes_asks_to_discard() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let original = solved(TemplateId::Uniform);
    let mut clean = PatternSession::new(original.clone(), PatternTarget::Stone, true, &ctx);
    let closed = clean.apply(PatternAction::Cancel, &ctx, 1_000.0);
    assert_eq!(closed.close, Some(Close::Now));
    assert!(!clean.confirm_discard());

    let mut session = PatternSession::new(original, PatternTarget::Stone, true, &ctx);
    let picked = session.apply(
        PatternAction::TemplatePicked(watermelon_index()),
        &ctx,
        1_000.0,
    );
    assert!(picked.changed);
    let asked = session.apply(PatternAction::Cancel, &ctx, 2_000.0);
    assert!(asked.changed);
    assert_eq!(asked.close, None);
    assert_eq!(asked.message, None);
    assert!(session.confirm_discard(), "Cancel with edits asks first");
    assert!(session.dirty());

    // Keep Editing closes the bar and keeps the edits.
    let kept = session.apply(PatternAction::DiscardDeclined, &ctx, 3_000.0);
    assert!(kept.changed);
    assert!(!session.confirm_discard());
    assert!(session.dirty());

    // Cancel asks again; Discard closes the window.
    assert!(session.apply(PatternAction::Cancel, &ctx, 4_000.0).changed);
    let discarded = session.apply(PatternAction::DiscardConfirmed, &ctx, 5_000.0);
    assert_eq!(discarded.close, Some(Close::Now));
}

#[test]
fn cancel_closes_the_gallery_before_it_asks_to_discard() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let original = solved(TemplateId::Uniform);
    let mut session = PatternSession::new(original, PatternTarget::Stone, false, &ctx);
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 1_000.0)
            .changed
    );
    assert!(session.gallery_open());
    let picked = session.apply(
        PatternAction::TemplatePicked(watermelon_index()),
        &ctx,
        2_000.0,
    );
    assert!(picked.changed);
    assert_eq!(
        picked.needs_colors.len(),
        2,
        "the pick leaves two colors to solve"
    );
    assert!(!session.gallery_open(), "a pick closes the gallery");
    assert!(session.dirty());
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 3_000.0)
            .changed
    );
    let cancel = session.apply(PatternAction::Cancel, &ctx, 4_000.0);
    assert!(cancel.changed);
    assert_eq!(cancel.close, None);
    assert!(!session.gallery_open());
    assert!(
        !session.confirm_discard(),
        "the gallery closes before the question"
    );
}

#[test]
fn save_hands_a_valid_pattern_to_the_caller_and_waits_for_the_store() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let original = solved(TemplateId::Uniform);
    let mut session = PatternSession::new(original.clone(), PatternTarget::Stone, true, &ctx);
    let save = session.apply(PatternAction::Save, &ctx, 1_000.0);
    assert_eq!(save.save.as_ref(), Some(&original));
    assert_eq!(save.close, Some(Close::AfterSave));
    assert!(!save.changed);

    // The caller stores the pattern and reports it back: the session is clean again.
    let picked = session.apply(
        PatternAction::TemplatePicked(watermelon_index()),
        &ctx,
        2_000.0,
    );
    assert!(picked.changed);
    assert!(session.dirty());
    // An unsolved pattern is not handed over.
    let refused = session.apply(PatternAction::Save, &ctx, 3_000.0);
    assert_eq!(refused.save, None);
    assert_eq!(refused.close, None);
    assert_eq!(refused.message, None);

    let stored = session.pattern().clone();
    session.saved(&stored);
    assert!(!session.dirty());
    assert_eq!(session.baseline(), &stored);
}

/// Solves every color `session` still misses with one deep band row each.
fn solve_all(session: &mut PatternSession, ctx: &PatternContext<'_>) {
    let solved = session
        .ensure_solved(ctx)
        .into_iter()
        .map(|lch| (lch, vec![[500.0, 30.0, 2.0]]))
        .collect();
    session.take_solved(solved, false, ctx);
    session.ensure_solved(ctx);
}

/// Only the Watermelon picked in this session and stored with a
/// material reports the lesson's save. Fails when a plain save, a replaced template, a pick of
/// another session or a save on one stone reports it.
#[test]
fn only_a_picked_watermelon_stored_with_its_material_names_the_lesson_event() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let material = PatternTarget::Material {
        name: "Diamond".to_owned(),
    };
    let watermelon = Some(crate::guide::viewing_events::PATTERN_WATERMELON_SAVED);
    let save = |session: &mut PatternSession| {
        solve_all(session, &ctx);
        let outcome = session.apply(PatternAction::Save, &ctx, 9_000.0);
        assert!(outcome.save.is_some(), "the solved pattern saves");
        outcome.save_event
    };
    let pick = |session: &mut PatternSession, index: usize, at: f64| {
        assert!(
            session
                .apply(PatternAction::TemplatePicked(index), &ctx, at)
                .changed
        );
    };
    let open = |start: ColorPattern, target: PatternTarget| {
        PatternSession::new(start, target, false, &ctx)
    };

    let mut session = open(solved(TemplateId::Uniform), material.clone());
    pick(&mut session, watermelon_index(), 1_000.0);
    assert_eq!(save(&mut session), watermelon);

    // Another template replaces it before the save.
    let other = gallery_templates("Diamond")
        .iter()
        .position(|id| *id == TemplateId::Bicolor)
        .expect("Diamond lists the Bicolor template");
    pick(&mut session, other, 10_000.0);
    assert_eq!(save(&mut session), None);

    // A Watermelon that was stored earlier and only opened again.
    let mut reopened = open(solved(TemplateId::Watermelon), material);
    assert_eq!(save(&mut reopened), None);

    // One stone, not the material.
    let mut stone = open(solved(TemplateId::Uniform), PatternTarget::Stone);
    pick(&mut stone, watermelon_index(), 1_000.0);
    assert_eq!(save(&mut stone), None);
}

#[test]
fn the_view_switch_starts_on_the_stone_only_with_a_design_open() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let original = solved(TemplateId::Uniform);
    let mut preview = PatternSession::new(original.clone(), PatternTarget::Stone, false, &ctx);
    assert_eq!(preview.view(), VIEW_SLICE);
    let stone = preview.apply(PatternAction::ViewChanged(VIEW_STONE), &ctx, 1_000.0);
    assert!(stone.changed);
    assert_eq!(preview.view(), VIEW_SLICE, "Stone needs an open design");
    assert!(
        preview
            .apply(PatternAction::ViewChanged(VIEW_CRYSTAL), &ctx, 2_000.0)
            .changed
    );
    assert_eq!(preview.view(), VIEW_CRYSTAL);
    assert!(
        preview
            .apply(PatternAction::SwapViews, &ctx, 3_000.0)
            .changed
    );
    assert_eq!(preview.view(), VIEW_SLICE);

    let mut design = PatternSession::new(original, PatternTarget::Stone, true, &ctx);
    assert_eq!(design.view(), VIEW_STONE);
    assert!(
        design
            .apply(PatternAction::SwapViews, &ctx, 4_000.0)
            .changed
    );
    assert_eq!(design.view(), VIEW_SLICE);
    assert!(
        design
            .apply(PatternAction::SwapViews, &ctx, 5_000.0)
            .changed
    );
    assert_eq!(design.view(), VIEW_STONE);
}

#[test]
fn a_delete_prompt_closes_with_the_gallery_and_when_a_tile_is_picked() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let prompt = || crate::color_pattern::presets::PresetDeletePrompt {
        name: "Broken".to_owned(),
        sentence: "The preset 'Broken' is unreadable.".to_owned(),
        can_delete: true,
    };
    let mut session = PatternSession::new(
        solved(TemplateId::Uniform),
        PatternTarget::Stone,
        false,
        &ctx,
    );
    assert!(session.delete_prompt().is_none());
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 1_000.0)
            .changed
    );
    session.set_delete_prompt(prompt());
    assert!(session.delete_prompt().is_some());
    let closed = session.apply(PatternAction::CloseGallery, &ctx, 2_000.0);
    assert!(closed.changed);
    assert!(
        session.delete_prompt().is_none(),
        "closing the gallery closes its delete bar"
    );
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 3_000.0)
            .changed
    );
    session.set_delete_prompt(prompt());
    let picked = session.apply(
        PatternAction::TemplatePicked(watermelon_index()),
        &ctx,
        4_000.0,
    );
    assert!(picked.changed);
    assert!(!session.gallery_open());
    assert!(
        session.delete_prompt().is_none(),
        "a picked tile closes the gallery and its delete bar"
    );
    session.set_delete_prompt(prompt());
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 5_000.0)
            .changed
    );
    let cancelled = session.apply(PatternAction::Cancel, &ctx, 6_000.0);
    assert!(cancelled.changed);
    assert!(!session.gallery_open());
    assert!(
        session.delete_prompt().is_none(),
        "Cancel closes the gallery before the delete bar"
    );
    session.set_delete_prompt(prompt());
    session.clear_delete_prompt();
    assert!(
        session.delete_prompt().is_none(),
        "the delete bar's Cancel or Close clears the prompt"
    );
}

/// A delete bar for the preset "Broken".
fn broken_prompt() -> crate::color_pattern::presets::PresetDeletePrompt {
    crate::color_pattern::presets::PresetDeletePrompt {
        name: "Broken".to_owned(),
        sentence: "The preset 'Broken' is unreadable.".to_owned(),
        can_delete: true,
    }
}

#[test]
fn the_gallery_asks_one_thing_at_a_time() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let mut session = PatternSession::new(
        solved(TemplateId::Uniform),
        PatternTarget::Stone,
        false,
        &ctx,
    );
    session.apply(PatternAction::OpenGallery, &ctx, 1_000.0);

    session.apply(PatternAction::SavePreset, &ctx, 2_000.0);
    assert!(session.naming_preset());
    assert!(session.delete_prompt().is_none());

    session.set_delete_prompt(broken_prompt());
    assert!(!session.naming_preset(), "the question replaces the name field");
    assert!(session.delete_prompt().is_some());

    session.apply(PatternAction::SavePreset, &ctx, 3_000.0);
    assert!(session.naming_preset());
    assert!(session.delete_prompt().is_none(), "the name field replaces the question");

    session.apply(PatternAction::PresetNameCancelled, &ctx, 4_000.0);
    session.set_delete_prompt(broken_prompt());
    session.clear_delete_prompt();
    assert!(!session.naming_preset());
    assert!(session.delete_prompt().is_none());
    assert!(session.gallery_open());
}

#[test]
fn closing_the_gallery_forgets_the_replace_question() {
    let presets = [("Mine".to_owned(), solved(TemplateId::Uniform))];
    let ways_out = [
        PatternAction::CloseGallery,
        PatternAction::Cancel,
        PatternAction::TemplatePicked(0),
        PatternAction::PresetPicked(0),
        PatternAction::TypicalPicked(0),
        PatternAction::PresetNameCancelled,
        PatternAction::SavePreset,
    ];
    for way_out in ways_out {
        let label = format!("{way_out:?}");
        let mut host = GemMaterial::diamond();
        // Diamond has no typical patterns; a cubic species with some keeps the context's rank.
        if matches!(way_out, PatternAction::TypicalPicked(_)) {
            host.name = "Fluorite".into();
        }
        let ctx = context(&host, &presets);
        let mut session = PatternSession::new(
            solved(TemplateId::Watermelon),
            PatternTarget::Stone,
            false,
            &ctx,
        );
        let ask = |session: &mut PatternSession| {
            session.apply(PatternAction::OpenGallery, &ctx, 1_000.0);
            session.apply(PatternAction::SavePreset, &ctx, 2_000.0);
            session
                .apply(
                    PatternAction::PresetNameCommitted("Mine".to_owned()),
                    &ctx,
                    3_000.0,
                )
                .message
        };
        assert!(ask(&mut session).is_some(), "{label}: the first Save asks");
        assert!(session.naming_preset(), "{label}");
        session.apply(way_out, &ctx, 4_000.0);
        solve_all(&mut session, &ctx);
        assert!(ask(&mut session).is_some(), "{label}: it asks again");
        assert!(session.naming_preset(), "{label}");

        let accepted = session.apply(
            PatternAction::PresetNameCommitted("Mine".to_owned()),
            &ctx,
            5_000.0,
        );
        assert_eq!(accepted.message, None, "{label}: a second Save replaces");
        assert!(!session.naming_preset(), "{label}");
    }
}

/// A session on `pattern` with the gallery and the name field open.
fn naming(pattern: ColorPattern, ctx: &PatternContext<'_>) -> PatternSession {
    let mut session = PatternSession::new(pattern, PatternTarget::Stone, false, ctx);
    session.apply(PatternAction::OpenGallery, ctx, 1_000.0);
    session.apply(PatternAction::SavePreset, ctx, 2_000.0);
    session
}

fn commit(session: &mut PatternSession, name: &str, ctx: &PatternContext<'_>) -> Outcome {
    session.apply(
        PatternAction::PresetNameCommitted(name.to_owned()),
        ctx,
        3_000.0,
    )
}

#[test]
fn a_taken_name_turns_save_into_replace_until_it_is_edited() {
    let taken = "A preset called 'Mine' exists already. Press Replace to overwrite it.";
    let presets = [("Mine".to_owned(), solved(TemplateId::Uniform))];
    let host = GemMaterial::diamond();
    let ctx = context(&host, &presets);
    let mut session = naming(solved(TemplateId::Watermelon), &ctx);
    let asks = |session: &mut PatternSession, name: &str| {
        let outcome = commit(session, name, &ctx);
        assert_eq!(outcome.message.as_deref(), Some(taken), "{name}");
        assert_eq!(session.preset_name_refusal(), Some(taken), "{name}");
        assert!(session.replaces_preset() && session.naming_preset(), "{name}");
    };
    asks(&mut session, "mine");
    session.preset_name_edited();
    assert_eq!(session.preset_name_refusal(), None);
    assert!(!session.replaces_preset());
    asks(&mut session, "mine");

    for name in [" MINE ", "Other"] {
        if name == "Other" {
            session = naming(solved(TemplateId::Watermelon), &ctx);
            asks(&mut session, "mine");
        }
        let accepted = commit(&mut session, name, &ctx);
        assert_eq!(accepted.message, None, "{name}");
        assert!(!session.naming_preset() && !session.replaces_preset(), "{name}");
        assert_eq!(session.preset_name_refusal(), None, "{name}");
    }
}

#[test]
fn every_name_that_cannot_be_saved_is_refused_with_its_sentence() {
    let host = GemMaterial::diamond();
    let unreadable = [(
        "Broken".to_owned(),
        crate::color_pattern::presets::PresetState::Damaged,
    )];
    let ctx = PatternContext {
        unreadable: &unreadable,
        ..context(&host, &[])
    };
    let finished = || solved(TemplateId::Watermelon);
    let unfinished = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for (pattern, name, sentence) in [
        (finished(), "", "Give the preset a name."),
        (finished(), "   ", "Give the preset a name."),
        (
            unfinished,
            "Rim",
            "Finish the pattern before saving it as a preset.",
        ),
        (
            finished(),
            "ametrine",
            "That name belongs to a built-in preset. Choose another one.",
        ),
        (
            finished(),
            "broken",
            "The preset 'Broken' was saved by a newer version or is damaged, so it is kept.",
        ),
    ] {
        let mut session = naming(pattern, &ctx);
        let refused = commit(&mut session, name, &ctx);
        assert_eq!(refused.message.as_deref(), Some(sentence), "{name:?}");
        assert!(refused.changed && session.naming_preset(), "{name:?}");
        assert!(!session.replaces_preset(), "{name:?}");
        assert_eq!(session.preset_name_refusal(), Some(sentence), "{name:?}");
        for way_out in [
            PatternAction::SavePreset,
            PatternAction::PresetNameCancelled,
            PatternAction::CloseGallery,
        ] {
            commit(&mut session, name, &ctx);
            session.apply(way_out.clone(), &ctx, 4_000.0);
            assert_eq!(session.preset_name_refusal(), None, "{name:?} {way_out:?}");
        }
    }
}

#[test]
fn a_preset_that_was_not_stored_opens_its_field_again() {
    let host = GemMaterial::diamond();
    let ctx = context(&host, &[]);
    for closed in [false, true] {
        let mut session = naming(solved(TemplateId::Uniform), &ctx);
        assert_eq!(commit(&mut session, "Rim", &ctx).message, None);
        if closed {
            session.apply(PatternAction::CloseGallery, &ctx, 4_000.0);
        }
        let back = session.preset_not_stored("disk full".to_owned());
        assert_eq!(back.as_deref(), closed.then_some("disk full"));
        assert_eq!(session.naming_preset(), !closed);
        assert_eq!(session.preset_name_refusal(), (!closed).then_some("disk full"));
        assert!(!session.replaces_preset());
        assert_eq!(session.gallery_open(), !closed);
    }
}

#[test]
fn leaving_the_gallery_closes_all_its_forms() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let ways_out = [
        PatternAction::CloseGallery,
        PatternAction::Cancel,
        PatternAction::TemplatePicked(0),
    ];
    for way_out in ways_out {
        for naming in [true, false] {
            let label = format!("{way_out:?}, naming {naming}");
            let mut session = PatternSession::new(
                solved(TemplateId::Uniform),
                PatternTarget::Stone,
                false,
                &ctx,
            );
            session.apply(PatternAction::OpenGallery, &ctx, 1_000.0);
            if naming {
                session.apply(PatternAction::SavePreset, &ctx, 2_000.0);
            } else {
                session.set_delete_prompt(broken_prompt());
            }
            let out = session.apply(way_out.clone(), &ctx, 3_000.0);
            assert!(!session.gallery_open(), "{label}");
            assert!(!session.naming_preset(), "{label}");
            assert!(session.delete_prompt().is_none(), "{label}");
            if matches!(way_out, PatternAction::Cancel) {
                assert_eq!(out.close, None, "{label}");
                assert!(!session.confirm_discard(), "{label}");
            }
        }
    }

    // A tile that does not exist changes nothing and leaves the form open.
    let mut session = PatternSession::new(
        solved(TemplateId::Uniform),
        PatternTarget::Stone,
        false,
        &ctx,
    );
    session.apply(PatternAction::OpenGallery, &ctx, 1_000.0);
    session.apply(PatternAction::SavePreset, &ctx, 2_000.0);
    let none = session.apply(PatternAction::TemplatePicked(99), &ctx, 3_000.0);
    assert!(!none.changed);
    assert!(session.gallery_open());
    assert!(session.naming_preset());
}

/// What one action of [`looking_around_keeps_the_picker_and_an_edit_ends_it`] starts from.
#[derive(Clone, Copy, Debug)]
enum Before {
    Nothing,
    Edit,
    EditAndUndo,
    Gallery,
}

#[test]
fn looking_around_keeps_the_picker_and_an_edit_ends_it() {
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let mut pattern = solved(TemplateId::Watermelon);
    for _ in 0..2 {
        pattern = crate::color_pattern::edit::add_zone(
            &pattern,
            crate::color_pattern::zone_rows::ShapeKind::Slab,
            7.0,
        )
        .expect("room")
        .0;
    }
    let top = pattern.zones.len();
    let zone = pattern.zone(top).expect("a slab");
    let handle = crate::color_pattern::cross_section::handles_for(top, zone, true, 7.0)[0];
    let stored =
        pleochroma_cut_core::rough_plan::colour_fit::zones::parameter_value(
            &zone.shape,
            handle.parameter,
        )
        .expect("a value");
    let size = crate::color_pattern::model::size_spec(&zone.shape, true, 7.0)
        .expect("a size")
        .value;
    let drag = PatternAction::DragHandle {
        zone: top,
        parameter: handle.parameter,
        value: stored * 0.9,
    };
    let edit = PatternAction::SizeChanged(size * 0.5);
    let cases = [
        (Before::Nothing, PatternAction::SliceChanged(0.3), false),
        (Before::Nothing, PatternAction::ViewChanged(2), false),
        (Before::Nothing, PatternAction::SwapViews, false),
        (Before::Nothing, PatternAction::ToggleHidden(0), false),
        (Before::Nothing, PatternAction::SelectRow(0), false),
        (Before::Nothing, drag, false),
        (Before::Nothing, PatternAction::DragEnd, false),
        (Before::Nothing, PatternAction::SizeChanged(size), false),
        (Before::Nothing, PatternAction::SelectRow(1), true),
        (Before::Nothing, edit.clone(), true),
        (Before::Edit, PatternAction::Undo, true),
        (Before::EditAndUndo, PatternAction::Redo, true),
        (Before::Nothing, PatternAction::OpenGallery, true),
        (Before::Nothing, PatternAction::TemplatePicked(0), true),
        (Before::Nothing, PatternAction::DeleteRow(0), true),
        (
            Before::Nothing,
            PatternAction::RenameRow(0, "Rim".to_owned()),
            true,
        ),
        (Before::Gallery, PatternAction::SliceChanged(0.4), true),
    ];
    for (before, action, ends) in cases {
        let mut session =
            PatternSession::new(pattern.clone(), PatternTarget::Stone, false, &ctx);
        session.apply(PatternAction::SelectRow(0), &ctx, 0.0);
        match before {
            Before::Nothing => {}
            Before::Edit => {
                session.apply(edit.clone(), &ctx, 1_000.0);
            }
            Before::EditAndUndo => {
                session.apply(edit.clone(), &ctx, 1_000.0);
                session.apply(PatternAction::Undo, &ctx, 2_000.0);
            }
            Before::Gallery => {
                session.apply(PatternAction::OpenGallery, &ctx, 1_000.0);
            }
        }
        let said = format!("{before:?}, {action:?}");
        let outcome = session.apply(action, &ctx, 5_000.0);
        assert_eq!(outcome.ends_pick, ends, "{said}");
    }
}

#[test]
fn the_first_design_shows_the_stone_until_a_view_was_chosen() {
    use PatternAction::{SwapViews, ViewChanged};
    let host = GemMaterial::diamond();
    let presets = [];
    let ctx = context(&host, &presets);
    let open = || {
        PatternSession::new(
            solved(TemplateId::Uniform),
            PatternTarget::Stone,
            false,
            &ctx,
        )
    };
    let act = |session: &mut PatternSession, action| {
        session.apply(action, &ctx, 1_000.0);
    };

    let mut untouched = open();
    untouched.set_design_open(true);
    assert_eq!(untouched.view(), VIEW_STONE);

    let mut chose_crystal = open();
    act(&mut chose_crystal, ViewChanged(2));
    chose_crystal.set_design_open(true);
    assert_eq!(chose_crystal.view(), VIEW_CRYSTAL);

    let mut swapped = open();
    act(&mut swapped, SwapViews);
    swapped.set_design_open(true);
    assert_eq!(swapped.view(), VIEW_CRYSTAL);

    let mut closed_again = open();
    closed_again.set_design_open(true);
    closed_again.set_design_open(false);
    assert_eq!(closed_again.view(), VIEW_SLICE);
    act(&mut closed_again, ViewChanged(0));
    assert_eq!(closed_again.view(), VIEW_SLICE);

    let mut crystal_without_design = open();
    act(&mut crystal_without_design, ViewChanged(2));
    crystal_without_design.set_design_open(false);
    assert_eq!(crystal_without_design.view(), VIEW_CRYSTAL);

    let mut opened_twice = open();
    opened_twice.set_design_open(true);
    opened_twice.set_design_open(true);
    assert_eq!(opened_twice.view(), VIEW_STONE);

    let mut back_to_stone = open();
    back_to_stone.set_design_open(true);
    act(&mut back_to_stone, ViewChanged(1));
    act(&mut back_to_stone, ViewChanged(0));
    back_to_stone.set_design_open(false);
    assert_eq!(back_to_stone.view(), VIEW_SLICE);
    back_to_stone.set_design_open(true);
    assert_eq!(back_to_stone.view(), VIEW_STONE);

    let mut kept_slice = open();
    kept_slice.set_design_open(true);
    act(&mut kept_slice, ViewChanged(1));
    kept_slice.set_design_open(false);
    kept_slice.set_design_open(true);
    assert_eq!(kept_slice.view(), VIEW_SLICE);

    let mut stone_without_design = open();
    act(&mut stone_without_design, ViewChanged(0));
    assert_eq!(stone_without_design.view(), VIEW_SLICE);
    stone_without_design.set_design_open(true);
    assert_eq!(stone_without_design.view(), VIEW_STONE);
}
