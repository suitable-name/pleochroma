//! The zone lesson's goals read the open design and the events the browser raises, so the
//! Color Pattern window's own Watermelon pick, From variant picks and Done meet the variant
//! step.

use super::design_of;
use crate::{
    design_color::stone_width_mm,
    guide_judge::{UiFacts, goal_is_met},
    pattern_route::{Effect, route},
    stone_tab::{stone_material, stone_pattern_edit},
};
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_cut_core::{
    Design,
    material::pattern::{
        PatternAxis, PatternColor, TemplateId, allowed_rank, template, typical_patterns,
    },
};
use pleochroma_editor::{
    EditorSession,
    color_pattern::{
        session::{Outcome, PatternAction, PatternContext, PatternSession, PatternTarget},
        stone::takes_two_colors,
        zone_variants,
    },
    guide::{
        Guide, GuideCatalog, GuideStep, WebLibrary,
        viewing_events::{PATTERN_SAVED, PATTERN_TEMPLATE_PICKED},
    },
};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the zone lesson has no step titled {title:?}"))
}

/// The From variant menu index of the variant `key` in `variants`: entry 0 is Custom color,
/// so the variant at `at` is picked with `at + 1`.
fn from_variant_index(variants: &[ColorVariant], key: &str) -> usize {
    variants
        .iter()
        .position(|variant| variant.key == key)
        .map_or_else(
            || panic!("Tourmaline lists no variant {key:?}"),
            |at| at + 1,
        )
}

/// Builds Watermelon in the browser's Color Pattern window on `design`'s Tourmaline: Start
/// From..., Watermelon under Typical for Tourmaline, Rubellite for the Core and Verdelite for
/// the Rim, then Done; returns the Save outcome.
fn watermelon_from_variants(design: &Design) -> Outcome {
    let host = stone_material(design, &[]).expect("Tourmaline resolves");
    let rank = allowed_rank(&host, takes_two_colors(&host));
    let ctx = PatternContext {
        host: &host,
        rank,
        user_variants: &[],
        presets: &[],
        unreadable: &[],
        stone_width_mm: stone_width_mm(design),
        own: None,
    };
    let variants = zone_variants(&host, rank, &[]);
    let labels: Vec<&str> = variants
        .iter()
        .map(|variant| variant.label.as_str())
        .collect();
    assert!(
        labels.contains(&"Rubellite") && labels.contains(&"Verdelite"),
        "Tourmaline's From variant list holds Rubellite and Verdelite: {labels:?}"
    );
    let start = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    let mut session = PatternSession::new(start, PatternTarget::Stone, true, &ctx);
    assert!(
        session
            .apply(PatternAction::OpenGallery, &ctx, 1_000.0)
            .changed,
        "Start From... opens the gallery"
    );
    let watermelon = typical_patterns(&host.name)
        .iter()
        .position(|entry| entry.template == TemplateId::Watermelon)
        .expect("Tourmaline has the Watermelon typical pattern");
    let picked = session.apply(PatternAction::TypicalPicked(watermelon), &ctx, 2_000.0);
    assert!(picked.changed, "the Watermelon tile replaces the layers");
    assert_eq!(
        picked.event,
        Some(PATTERN_TEMPLATE_PICKED),
        "the Watermelon tile raises the template event"
    );
    assert_eq!(session.selected(), 1, "the Core layer is selected");
    let core = session.apply(
        PatternAction::VariantPicked(from_variant_index(&variants, "tourmaline.rubellite")),
        &ctx,
        3_000.0,
    );
    assert!(core.message.is_none(), "{:?}", core.message);
    assert!(
        session
            .apply(PatternAction::SelectRow(1), &ctx, 4_000.0)
            .changed,
        "the Rim row is picked"
    );
    let rim = session.apply(
        PatternAction::VariantPicked(from_variant_index(&variants, "tourmaline.verdelite")),
        &ctx,
        5_000.0,
    );
    assert!(rim.message.is_none(), "{:?}", rim.message);
    let pattern = session.pattern();
    let core_color = &pattern
        .zone(1)
        .expect("the Watermelon template has the Core zone")
        .color;
    assert!(
        matches!(core_color, PatternColor::Variant { label, .. } if label == "Rubellite"),
        "the Core is colored from the Rubellite variant: {core_color:?}"
    );
    assert!(
        matches!(&pattern.base.color, PatternColor::Variant { label, .. } if label == "Verdelite"),
        "the Rim is colored from the Verdelite variant: {:?}",
        pattern.base.color
    );
    session.apply(PatternAction::Save, &ctx, 6_000.0)
}

#[test]
fn the_zone_lesson_goals_follow_the_browsers_pattern_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide(
            "materials-zone-colors-from-variants",
            WebLibrary::Unavailable,
        )
        .expect("the zone lesson is offered without the library");
    let step = step_titled(&guide, "Take the zone colors from variants");
    let facts = UiFacts::default();
    let no_events: [String; 0] = [];
    let mut editor = EditorSession::fresh();
    editor.design = design_of("Tourmaline");
    assert!(
        !goal_is_met(step, Some(&editor.design), &facts, &no_events),
        "a tourmaline with no pattern has no zone colored from a variant"
    );

    let done = watermelon_from_variants(&editor.design);
    assert_eq!(
        route(&done, &PatternTarget::Stone),
        [
            Effect::DesignEdit,
            Effect::Raise(PATTERN_SAVED),
            Effect::Toast,
        ],
        "Done stores the stone's pattern and raises the save event after the store"
    );
    let stored = done.save.expect("Done hands the validated pattern on");
    let saved = [PATTERN_SAVED.to_owned()];
    assert!(
        !goal_is_met(step, Some(&editor.design), &facts, &saved),
        "the save event without the pattern on the stone is not enough"
    );
    let edit = stone_pattern_edit(&editor.design, Some(stored.clone()))
        .expect("the pattern is a change to the stone's material");
    editor.apply(edit).expect("the pattern edit applies");
    assert_eq!(
        editor.design.material.color_pattern_override.as_ref(),
        Some(&stored)
    );
    assert!(
        !goal_is_met(step, Some(&editor.design), &facts, &no_events),
        "the pattern on the stone without Done's event is not saved yet"
    );
    assert!(
        goal_is_met(step, Some(&editor.design), &facts, &saved),
        "a zone colored from a variant, saved with Done, meets the zone step"
    );
    assert!(
        editor.undo().expect("undo runs").is_some(),
        "Done is one undo step"
    );
    assert_eq!(
        editor.design.material.color_pattern_override, None,
        "one undo takes the stone's pattern off again"
    );
}
