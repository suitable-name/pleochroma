//! The Play-of-Color (Schiller) card on the browser's Stone tab: the lessons that use it
//! outline the Stone tab the Stone pill draws, the card's Slint file carries the desktop's
//! words, gated like the tab's other controls and never behind Advanced, and the page's glue
//! applies each change as one undoable design edit.
//!
//! The page is wasm32-only, so its panels are checked as text here.

use pleochroma_editor::guide::{GuideCatalog, WebLibrary};

use super::{common::web_app, read_source};

/// The Stone tab draws the card last under MATERIAL EFFECTS, after Clarity and before Reset
/// This Tab; its title and fold state come from `StructureCardModel`, which `app.slint`
/// exports as a Rust type.
#[test]
fn the_stone_tab_draws_the_structure_card_last_under_material_effects() {
    let Some(app) = web_app() else {
        return;
    };
    let tab = read_source(&app, "ui/editor/stone_tab.slint");
    assert!(
        tab.contains("stone_structure_card.slint"),
        "stone_tab.slint does not import the card"
    );
    assert!(tab.contains("if StructureCardModel.shown: VerticalLayout {"));
    assert!(tab.contains("title: StructureCardModel.title;"));
    assert!(tab.contains("if !StructureCardModel.folded: StoneStructureCard {}"));
    let clarity = tab
        .find("title: \"Clarity\"")
        .expect("the Clarity fold card");
    let card = tab
        .find("if StructureCardModel.shown")
        .expect("the Play-of-Color fold card");
    let reset = tab
        .find("text: \"Reset This Tab\"")
        .expect("Reset This Tab");
    assert!(
        clarity < card && card < reset,
        "the Play-of-Color card is not last under MATERIAL EFFECTS"
    );
    let app_slint = read_source(&app, "ui/app.slint");
    assert!(
        app_slint
            .contains("import { StructureCardModel } from \"editor/stone_structure_card.slint\";"),
        "app.slint does not import StructureCardModel"
    );
    assert!(
        app_slint.contains("export { StructureCardModel }"),
        "app.slint does not export StructureCardModel as a Rust type"
    );
}

/// The card is not behind Advanced, carries the desktop's labels and hints, and every control
/// that edits is gated by `GuideModel.allows-design-settings()` and the card's `editable`.
#[test]
fn the_structure_card_is_never_behind_advanced_and_guards_every_control() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_structure_card.slint");
    for banned in ["allows-advanced", "shows-advanced"] {
        assert!(
            !card.contains(banned),
            "stone_structure_card.slint reads {banned:?}: the card is not Advanced-only"
        );
    }
    for wanted in [
        "\"Show \" + StructureCardModel.title",
        "\"Pattern\"",
        "\"Set Patch Size\"",
        "\"Size\"",
        "\"Color Range, Low End\"",
        "\"Color Range, High End\"",
        "\"Purity\"",
        "\"Coverage\"",
        "\"Seed \" + StructureCardModel.seed",
        "\"Reseed\"",
        "It is part of the material and is edited in the Material Editor.",
        "StructureCardModel.ray-traced-note(StructureCardModel.title)",
        "RenderModel.engine == 1",
        "StructureCardModel.own-text",
    ] {
        assert!(
            card.contains(wanted),
            "stone_structure_card.slint lacks {wanted:?}"
        );
    }
    for hint in [
        "Draw the flashes of color this stone shows as it\\nor the light moves. Off keeps the plain stone.\\nSaved in the design.",
        "Pattern: how big the patches of color are. Pinfire is many tiny\\npoints, Harlequin medium patches, Broad Flash a few large flashes.\\nSaved in the design.",
        "Draw a new arrangement of the patches. Same\\nsettings, different places. One step you can undo.\\nSaved in the design.",
    ] {
        assert!(
            card.contains(hint),
            "stone_structure_card.slint lacks the desktop hint {hint:?}"
        );
    }
    let gate = "GuideModel.allows-design-settings() && StructureCardModel.editable";
    let gates = card.matches(gate).count();
    assert!(
        gates >= 10,
        "only {gates} places carry the guide and editable gate"
    );
    assert!(
        card.contains(
            "GuideLockTip { locked: !(GuideModel.allows-design-settings() && StructureCardModel.editable); }"
        ),
        "the pattern pills carry no lock tip"
    );
}

/// The `StructureCardModel` global and the `StoneStructureCard` component live in the card's
/// own Slint file and carry the properties and callbacks `src/editor/stone/structure.rs`
/// shares with them.
#[test]
fn the_structure_card_model_is_exported_with_its_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_structure_card.slint");
    assert!(card.contains("export global StructureCardModel"));
    assert!(card.contains("export component StoneStructureCard"));
    for member in [
        "in property <bool> shown",
        "in property <string> title",
        "in property <bool> editable",
        "in property <bool> controls-available",
        "in property <bool> own-structure",
        "in property <string> own-text",
        "in-out property <bool> folded",
        "in-out property <bool> on",
        "in-out property <int> pattern",
        "in-out property <bool> size-set",
        "in-out property <float> size",
        "in-out property <float> low-nm",
        "in-out property <float> high-nm",
        "in-out property <float> purity",
        "in-out property <float> coverage",
        "in-out property <string> seed",
        "in property <[string]> pattern-labels",
        "pure callback ray-traced-note(string) -> string",
        "callback structure-edited()",
        "callback structure-moved()",
        "callback structure-released()",
        "callback structure-reseed()",
    ] {
        assert!(card.contains(member), "StructureCardModel lacks {member:?}");
    }
}

/// The page's Play-of-Color glue applies every click as one undoable `Edit::SetRenderEffects`
/// through the shared `structure_card` rules, coalesces slider gestures under a key of its
/// own, and is wired from `stone::wire` and `stone::push`.
#[test]
fn the_structure_card_glue_applies_and_reseeds_the_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let structure = read_source(&app, "src/editor/stone/structure.rs");
    for needle in [
        "fn card_state(design: &Design) -> CardState",
        "structure_card_state(design)",
        "structure_card(pcx.design, pcx.custom)",
        "shared::structure_edited(&before, now.clone(), &material_name)",
        "shared::effects_from_controls(controls, base.structure.as_ref())",
        "effects_edit(&session.design, next)",
        "session.apply(edit)",
        "session.apply_coalescing(edit, STRUCTURE_SLIDER_KEY, moved.now)",
        "session.end_coalesce_run()",
        "state.moved(anchor, coalesce_now, ())",
        "shared::reseed(&mut controls)",
        "shared::ray_traced_note(&title)",
        "OWN_STRUCTURE_TEXT",
        "PATTERN_LABELS",
        "finish_no_tier(ctx)",
    ] {
        assert!(
            structure.contains(needle),
            "stone/structure.rs lacks {needle:?}"
        );
    }
    let key = "0x5354_4C4B_0000_0005";
    assert!(
        structure.contains(key),
        "stone/structure.rs lacks the coalescing key {key}"
    );
    let look = read_source(&app, "src/editor/stone/look.rs");
    let axis = read_source(&app, "src/editor/stone/axis.rs");
    assert!(
        !look.contains(key) && !axis.contains(key),
        "{key} is also a look or angle slider's coalescing key"
    );
    let module = read_source(&app, "src/editor/stone/mod.rs");
    assert!(module.contains("mod structure;"));
    assert!(module.contains("structure::wire(ui, ctx);"));
    let push = read_source(&app, "src/editor/stone/push.rs");
    assert!(push.contains("structure::push(pcx);"));
    assert!(push.contains("structure::clear(ui);"));
    let effects = read_source(&app, "src/render/live/effects.rs");
    assert!(
        effects.contains("Play-of-Color (Schiller) card"),
        "the live effects doc does not say the Stone tab edits play-of-color"
    );
    assert!(
        !effects.contains("view-only"),
        "the live effects doc still calls play-of-color view-only"
    );
}

/// The two structure lessons outline the Stone tab, which the Stone pill in
/// `inspector.slint` draws; there is no card target of its own.
#[test]
fn the_structure_lessons_outline_the_stone_tab_the_pill_draws() {
    let Some(app) = web_app() else {
        return;
    };
    let inspector = read_source(&app, "ui/editor/inspector.slint");
    assert!(
        inspector.contains("highlight-target == \"stone_tab\""),
        "the Stone pill draws no outline for stone_tab"
    );
    assert!(
        inspector.contains("label: \"Stone\";"),
        "the inspector has no Stone pill"
    );
    let catalogue = GuideCatalog::new();
    for (id, titles) in [
        (
            "materials-opal-play-of-color",
            &[
                "The flashes are on",
                "Choose Pinfire",
                "Move the color range",
                "Draw the patches again",
                "Try a black opal",
            ][..],
        ),
        (
            "materials-labradorite-schiller",
            &["The Schiller is on", "Change the coverage"][..],
        ),
    ] {
        let guide = catalogue
            .web_guide(id, WebLibrary::Unavailable)
            .unwrap_or_else(|| panic!("{id} is offered on the web"));
        for title in titles {
            let step = guide
                .steps
                .iter()
                .find(|step| step.title == *title)
                .unwrap_or_else(|| panic!("{id} has no step {title:?}"));
            assert_eq!(step.highlight_target, "stone_tab", "{id} / {title}");
        }
    }
}
