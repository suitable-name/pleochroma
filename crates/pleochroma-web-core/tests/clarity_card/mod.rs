//! The Clarity card's Inclusions group on the browser's Stone tab: the words are the
//! desktop's, the card is never behind Advanced and guards every control that edits the
//! design, its model is exported for Rust, and the page's glue applies each change as one
//! undoable edit with no lesson event.
//!
//! The page is wasm32-only, so its panels are checked as text here.

use pleochroma_editor::guide::{
    Guide, GuideCategory, GuideStep, STONE_TAB_DESKTOP_PARTS, web_text_problems,
};

use super::{common::web_app, read_source};

/// Every string literal in `source` (the text between its double quotes, as written, with the
/// backslash escapes the source carries), in order.
fn string_literals(source: &str) -> Vec<String> {
    let mut literals = Vec::new();
    let mut chars = source.chars();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut text = String::new();
        while let Some(inner) = chars.next() {
            match inner {
                '\\' => {
                    text.push('\\');
                    if let Some(escaped) = chars.next() {
                        text.push(escaped);
                    }
                }
                '"' => break,
                other => text.push(other),
            }
        }
        literals.push(text);
    }
    literals
}

/// The desktop app's folder, or `None` when this crate was built without the workspace around
/// it.
fn desktop_app() -> Option<std::path::PathBuf> {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut");
    app.join("ui").is_dir().then_some(app)
}

/// The Clarity card carries every literal of the desktop's Inclusions group verbatim and in
/// the desktop's order, is never behind Advanced, and guards every control that edits the
/// design with the guide's design-settings lock; Show Silk Directions is a view aid and stays
/// usable. It is mounted inside the Clarity fold card, after the Inclusion Haze row.
#[test]
fn the_clarity_card_copies_the_desktop_inclusions_group_verbatim() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_clarity_card.slint");
    for banned in ["allows-advanced", "shows-advanced"] {
        assert!(
            !card.contains(banned),
            "stone_clarity_card.slint reads {banned:?}: the card is not Advanced-only"
        );
    }
    if let Some(desktop) = desktop_app() {
        let desktop_text = std::fs::read_to_string(
            desktop.join("ui/components/parameters_panel/inclusions_section.slint"),
        )
        .expect("the desktop Inclusions group");
        // Read the component from its declaration on, never the file's comments.
        let component = desktop_text
            .find("export component InclusionsSection")
            .expect("the desktop InclusionsSection component");
        let mut at = 0_usize;
        let mut checked = 0_usize;
        for literal in string_literals(&desktop_text[component..]) {
            if literal.is_empty() {
                continue;
            }
            let found = card[at..].find(&literal).unwrap_or_else(|| {
                panic!("stone_clarity_card.slint lacks the desktop literal {literal:?} in order")
            });
            at += found + literal.len();
            checked += 1;
        }
        assert!(
            checked >= 30,
            "only {checked} desktop literals were checked"
        );
    }
    let gates = card
        .matches("enabled: GuideModel.allows-design-settings()")
        .count();
    assert_eq!(
        gates, 7,
        "the gated controls are None, the preset rows, Density, Set Silk Turn, Silk Turn and the \
         Sheen and Silk Color pills"
    );
    let locks = card
        .matches("locked: !GuideModel.allows-design-settings()")
        .count();
    assert_eq!(
        locks, 2,
        "the Sheen and Silk Color pills carry the lock tip"
    );
    // The preset buttons are drawn on the kit's press area, which shows `reason` as the tooltip
    // of a greyed button: the locked hint while the guide locks design settings, and the
    // blocked hint of a preset that is not available.
    for wiring in [
        "enabled: root.enabled && root.available;",
        "reason: root.enabled ? root.hint : GuideModel.locked-hint;",
    ] {
        assert!(
            card.contains(wiring),
            "the preset buttons carry no lock tip: {wiring:?}"
        );
    }
    let show_at = card
        .find("text: \"Show Silk Directions\";")
        .expect("the Show Silk Directions switch");
    let show_end = card[show_at..]
        .find('}')
        .map_or(card.len(), |end| show_at + end);
    assert!(
        !card[show_at..show_end].contains("allows-design-settings"),
        "Show Silk Directions is a view aid and must stay usable while the guide locks design \
         settings: {}",
        &card[show_at..show_end]
    );
    let tab = read_source(&app, "ui/editor/stone_tab.slint");
    assert!(
        tab.contains("import { StoneClarityCard } from \"stone_clarity_card.slint\";"),
        "stone_tab.slint does not import the Clarity card"
    );
    let fold = tab
        .find("if !StoneModel.clarity-folded: VerticalLayout {")
        .expect("the Clarity fold body");
    let haze = tab[fold..]
        .find("Inclusion Haze")
        .expect("the Inclusion Haze row")
        + fold;
    let card_at = tab[fold..]
        .find("StoneClarityCard {}")
        .expect("the Inclusions group in the Clarity card")
        + fold;
    let next = tab[fold..]
        .find("if StructureCardModel.shown")
        .expect("the Play-of-Color card after Clarity")
        + fold;
    assert!(
        haze < card_at && card_at < next,
        "the Inclusions group is not inside the Clarity fold card after the Inclusion Haze row"
    );
}

/// The `ClarityModel` global lives in `stone_model.slint`, `StoneClarityCard` in the card's
/// own file, and `app.slint` exports the global as a Rust type for
/// `src/editor/stone/clarity.rs`.
#[test]
fn the_clarity_card_model_is_exported_with_its_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_clarity_card.slint");
    assert!(card.contains("export component StoneClarityCard"));
    let model = read_source(&app, "ui/editor/stone_model.slint");
    assert!(model.contains("export global ClarityModel"));
    for member in [
        "in property <[string]> names",
        "in property <[bool]> blocked",
        "in property <string> preset",
        "property <float> density",
        "property <bool> turn-set",
        "property <float> turn",
        "property <int> sheen",
        "property <int> silk-color",
        "in property <string> note",
        "property <int> own-count",
        "in property <string> own-text",
        "property <bool> show-silk-directions",
        "in property <bool> ray-traced",
        "callback preset-chosen(string)",
        "callback density-moved(float)",
        "callback density-released()",
        "callback turn-set-toggled(bool)",
        "callback turn-moved(float)",
        "callback turn-released()",
        "callback sheen-chosen(int)",
        "callback silk-color-chosen(int)",
        "callback show-silk-toggled(bool)",
    ] {
        assert!(model.contains(member), "ClarityModel lacks {member:?}");
    }
    let app_slint = read_source(&app, "ui/app.slint");
    assert!(
        app_slint.contains("import { ClarityModel } from \"editor/stone_model.slint\";"),
        "app.slint does not import ClarityModel"
    );
    assert!(
        app_slint.contains("export { ClarityModel }"),
        "app.slint does not export ClarityModel as a Rust type"
    );
}

/// The page's Clarity glue applies every click as one undoable `Edit::SetRenderEffects`
/// through the shared `inclusions` rules, coalesces the Density and Silk Turn gestures under
/// keys of its own, skips an edit whose effects the design already has, raises no lesson
/// event, turns the silk directions on the session overlay and pushes the engine's
/// Ray-Traced state; it is wired from `stone::wire` and `stone::push`.
#[test]
fn the_clarity_card_glue_applies_and_coalesces_the_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let clarity = read_source(&app, "src/editor/stone/clarity.rs");
    for needle in [
        "clarity_card(pcx.design, pcx.custom)",
        "set_rows(&model, &card.rows)",
        "model.set_preset(card.chosen.as_str().into())",
        "model.set_density(card.controls.density)",
        "model.set_turn_set(card.controls.turn_set)",
        "model.set_turn(card.controls.turn_deg)",
        "model.set_sheen(card.controls.sheen)",
        "model.set_silk_color(card.controls.color)",
        "inclusions::choose_preset",
        "inclusions::with_controls",
        "inclusions::controls_for",
        "effects_edit(&session.design, next)",
        "session.apply(edit)",
        "session.apply_coalescing(edit, key, moved.now)",
        "end_coalesce_run()",
        "state.moved(anchor, coalesce_now, ())",
        "finish_no_tier(ctx)",
        "pcx.app.settings.engine == 1",
        "model.set_ray_traced(pcx.app.settings.engine == 1)",
        "model.set_show_silk_directions(pcx.app.show_silk_directions)",
        "axis_overlay::show_for_session(ctx)",
        "axis_overlay::refresh(ctx)",
    ] {
        assert!(
            clarity.contains(needle),
            "stone/clarity.rs lacks {needle:?}"
        );
    }
    assert!(
        !clarity.contains("raise("),
        "the Inclusions group raises no lesson event: the silk goals read the design"
    );
    let keys = ["0x5354_4C4B_0000_0006", "0x5354_4C4B_0000_0007"];
    for key in keys {
        assert!(
            clarity.contains(key),
            "stone/clarity.rs lacks the coalescing key {key}"
        );
    }
    for other in [
        "src/editor/stone/look.rs",
        "src/editor/stone/axis.rs",
        "src/editor/stone/structure.rs",
    ] {
        let text = read_source(&app, other);
        for key in keys {
            assert!(!text.contains(key), "{key} is also a slider key of {other}");
        }
    }
    let module = read_source(&app, "src/editor/stone/mod.rs");
    assert!(module.contains("mod clarity;"));
    assert!(module.contains("clarity::wire(ui, ctx);"));
    let push = read_source(&app, "src/editor/stone/push.rs");
    assert!(push.contains("clarity::push(pcx);"));
    assert!(push.contains("clarity::clear(ui);"));
    let effects = read_source(&app, "src/render/live/effects.rs");
    assert!(
        effects.contains("edits the inclusions and play-of-color"),
        "the live effects doc does not say the Stone tab's Clarity card edits inclusions"
    );
    assert!(
        effects.contains("Play-of-Color (Schiller) card"),
        "the live effects doc does not say the Stone tab edits play-of-color"
    );
}

/// A web lesson line may name Inclusions on the Stone tab: the browser draws the Clarity
/// card's Inclusions group, so neither "Inclusions" nor "INCLUSIONS" is a part of the desktop
/// Stone tab the browser lacks.
#[test]
fn a_stone_tab_line_may_name_inclusions() {
    for drawn in ["Inclusions", "INCLUSIONS"] {
        assert!(
            !STONE_TAB_DESKTOP_PARTS.contains(&drawn),
            "STONE_TAB_DESKTOP_PARTS still lists {drawn}, which the Stone tab draws"
        );
    }
    let guide = Guide::new(
        "clarity-sample",
        "Sample",
        "A sample.",
        GuideCategory::Materials,
    )
    .step(GuideStep::new(
        "Read",
        "In the Stone tab, open the Clarity card and find Inclusions. Click Star Silk.",
    ));
    assert_eq!(
        web_text_problems(&guide, false),
        Vec::<String>::new(),
        "a Stone tab line naming Inclusions is flagged"
    );
}
