//! Color variants: picking a named color of a material, setting the color of each direction by
//! hand and keeping it as a variant, and taking a pattern zone's color from a variant.
//!
//! Manual chapters: "Materials" and "Custom Materials and Color Patterns".
//!
//! The variants lesson runs in the browser too, on the Stone tab's COLOR tiles, through its
//! overlay in `web_offer/data_viewing.rs`. The zone lesson runs in the browser too: the Color
//! Pattern card of the Stone tab opens the Color Pattern window. Their goals read the design
//! where it holds the result: the color a design carries is a snapshot of the variant in its
//! material selection, and a stone's own pattern is its material selection's pattern override.
//! What only happens on screen is the event the Color Pattern window already reports (see
//! [`crate::guide::tutorials::viewing_events`]).

use super::{EFFECTS, check, event, path_traced, pick_material};
use crate::guide::{
    Goal, GoalContext, Guide, GuideCategory, GuideStep, StartingState,
    tutorials::viewing_events::{PATTERN_EDITOR_OPENED, PATTERN_SAVED, PATTERN_TEMPLATE_PICKED},
};
use pleochroma::optics::{
    materials::variants::{ColorVariant, built_in_variants},
    zoning::ZoneShape,
};
use pleochroma_cut_core::material::{
    CUSTOM_VARIANT_KEY,
    pattern::{ColorPattern, EXACT_COLOR_KEY, PatternColor, PatternZone},
};

/// The start of the key of a variant the cutter saved (`user.<uuid>`).
const SAVED_KEY_PREFIX: &str = "user.";

/// The material the zone lesson colors.
const ZONE_MATERIAL: &str = "Tourmaline";

/// The keys of the two variants the zone lesson asks for.
const RUBELLITE_KEY: &str = "tourmaline.rubellite";
const VERDELITE_KEY: &str = "tourmaline.verdelite";

/// The lessons of this file, in browser order.
pub fn guides() -> Vec<Guide> {
    vec![color_variants(), zone_colors_from_variants()]
}

/// The design carries a color picked from a material's list of variants (a built-in or a saved
/// one), not a Custom Color and not the material's own color.
fn variant_picked(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .material
        .color_variant_override
        .as_ref()
        .is_some_and(|choice| choice.key != CUSTOM_VARIANT_KEY)
}

/// The design carries a Custom Color made in the per-direction editor and applied.
fn custom_color_applied(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .material
        .color_variant_override
        .as_ref()
        .is_some_and(|choice| choice.key == CUSTOM_VARIANT_KEY)
}

/// The design carries a variant the cutter saved under a name of their own.
fn saved_variant_picked(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .material
        .color_variant_override
        .as_ref()
        .is_some_and(|choice| choice.key.starts_with(SAVED_KEY_PREFIX))
}

/// The key of the variant `zone` takes its color from, `None` for a picked color.
fn variant_of(zone: &PatternZone) -> Option<&str> {
    match &zone.color {
        PatternColor::Variant { key, .. } => Some(key),
        _ => None,
    }
}

/// The core of a watermelon: the only layer over the rim, a solid three-sided prism.
///
/// The layers are told apart by where they lie, never by their names, which the cutter can
/// change. A second layer over the rim leaves it open which one is the core.
fn watermelon_core(pattern: &ColorPattern) -> Option<&PatternZone> {
    let [core] = pattern.zones.as_slice() else {
        return None;
    };
    matches!(
        core.shape,
        ZoneShape::CoaxialPrism { n_sides: 3, r_in, .. } if r_in <= 0.0
    )
    .then_some(core)
}

/// Whether the rim (the base) takes Verdelite and the core takes Rubellite. When `listed`, the
/// material's variants, has no Rubellite, the core may take any other variant.
fn core_and_rim_hold(pattern: &ColorPattern, listed: &[ColorVariant]) -> bool {
    let Some(core) = watermelon_core(pattern) else {
        return false;
    };
    let rubellite_listed = listed.iter().any(|variant| variant.key == RUBELLITE_KEY);
    let core_holds = variant_of(core).is_some_and(|key| {
        if rubellite_listed {
            key == RUBELLITE_KEY
        } else {
            key != EXACT_COLOR_KEY
        }
    });
    core_holds && variant_of(&pattern.base) == Some(VERDELITE_KEY)
}

/// The stone is a tourmaline and its own color pattern has the lesson's two variants on the
/// Core and the Rim.
fn zones_take_their_variants(ctx: &GoalContext<'_>) -> bool {
    let material = &ctx.design.material;
    let Some(name) = material.name.as_deref() else {
        return false;
    };
    name.eq_ignore_ascii_case(ZONE_MATERIAL)
        && material
            .color_pattern_override
            .as_ref()
            .is_some_and(|pattern| core_and_rim_hold(pattern, &built_in_variants(ZONE_MATERIAL)))
}

fn color_variants() -> Guide {
    Guide::new(
        "materials-color-variants",
        "Color Variants",
        "Show a sapphire in one of its color variants, set the color of each direction yourself, and keep it as a variant of your own.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "What a color variant is",
            "A color variant is a named color of one material, such as a yellow or a pink sapphire. You pick it for a design without making a custom material.",
        )
        .actions([
            "A variant keeps everything else about the material and changes only how it absorbs light.",
            "A crystal that shows a different color in each direction (pleochroism) keeps that in every variant, so a variant is a color for each direction, not one flat color.",
            "Material Default is the material's own color. Many built-in variants are fitted to measured spectra, but almost all of them use a strength chosen for a typical face-up color, and the tip on each estimated one says which part is estimated.",
            "A variant you save yourself is listed after the built-in ones, for every design of that material.",
        ])
        .why("A design keeps its own copy of the color it uses, so renaming or deleting a saved variant later never changes a design.")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(pick_material(
        "Sapphire",
        "A sapphire is a crystal with one special direction, so its variants hold a color for each of the two directions.",
        "A material that looks the same in every direction, such as Diamond, lists a few generic colors instead of variants.",
    ))
    .step(
        GuideStep::new(
            "Pick a built-in variant",
            "The COLOR tiles of the Stone tab hold the material's own color, its color variants and Custom.",
        )
        .actions([
            "In the Stone tab find the COLOR section, a grid of tiles.",
            "A sapphire shows Default first, then its color variants, and [[Custom]] last. The generic colors are not offered, because a sapphire shows a different color in each direction.",
            "Pick the [[Yellow]] tile, or any other variant. It applies at once.",
        ])
        .check("Each tile shows the face-up color, and the line under the tiles names the color Along the Axis and Across the Axis.")
        .why("It is one step in the history and Undo takes it back. Hover the swatch to read the same words as a tip.")
        .goal(check("a color variant chosen", variant_picked), "a color variant chosen")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(path_traced(
        "The color of each direction shows where light travels through the stone, so the Path-Traced view is where to look.",
    ))
    .step(
        GuideStep::new(
            "Set the Along color yourself",
            "Custom opens an editor with one row for each direction of the stone.",
        )
        .actions([
            "In the Stone tab pick the [[Custom]] tile of the COLOR section. The color editor opens under the tiles.",
            "A sapphire has two rows, [[Along the Axis]] and [[Across the Axis]]. Each shows a swatch and the coarse color of that direction. Under the sliders, Face-Up and one swatch for each direction show the solved colors.",
            "Click the [[Along the Axis]] row, move [[Tone]], [[Saturation]] and [[Hue]] to a color you like, and wait for Matching... to end.",
            "Click [[Apply Color]].",
        ])
        .check("The Custom tile is on and the editor has closed. Choose Color... opens it again, with a swatch for the color of each direction.")
        .why("A direction you do not touch keeps its color, so the stone keeps its color shading by direction. The color is the closest one the material model can reach at the size of the stone.")
        .goal(check("a Custom Color applied", custom_color_applied), "a Custom Color applied")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Save it as a variant",
            "A Custom Color can be kept under a name and picked again for any design of the same material.",
        )
        .actions([
            "Click [[Choose Color...]], under the COLOR tiles, to open the editor again.",
            "Move a slider a little, so the colors are matched again, and wait for Matching... to end. Save as Variant... stays dimmed until they are.",
            "Click [[Save as Variant...]] and a name row opens with a suggested name. Type a name of your own, for example Sunset Sapphire, and click [[Save]].",
        ])
        .check("A COLOR tile shows your name, and the design uses that variant.")
        .why("The variant is saved on this computer for the material, and it is one step in the history. The design keeps its own copy of the color.")
        .goal(
            check("a saved variant on the design", saved_variant_picked),
            "a saved variant chosen",
        )
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Find it in Color Variants",
            "The Gem Material Editor lists every color variant of a material, the built-in ones and your own.",
        )
        .actions([
            "Read this step, then click the [[Material Menu]] button (\u{2026}) on the material card in the Stone tab and choose [[New/Edit Material...]]. The [[Gem Material Editor]] opens over the window.",
            "Scroll to Color Variants. Its Material list starts on the material of this stone. Your variant sits after the built-in ones and says Saved by you.",
            "Built-in variants are read-only, and the estimated ones carry an Estimated tag. [[Duplicate]] makes a copy of any variant that you can rename and delete. Rename and [[Delete]] work on your own, and [[Delete]] asks again first.",
            "Close the [[Gem Material Editor]] with Cancel when you are done.",
        ])
        .why("Renaming or deleting a variant never changes a design that already uses it. Every control is unlocked again."),
    )
}

fn zone_colors_from_variants() -> Guide {
    Guide::new(
        "materials-zone-colors-from-variants",
        "Zone Colors From Variants",
        "Give the rim and the core of a tourmaline the colors of its Verdelite and Rubellite variants in the Color Pattern window.",
        GuideCategory::Materials,
    )
    .starting(StartingState::Template(5))
    .step(
        GuideStep::new(
            "A zone color from a variant",
            "A zone of a color pattern can take its color from a color variant of the stone's material, instead of a color you pick.",
        )
        .actions([
            "Rubellite is the pink of a tourmaline and Verdelite its green. A variant has a color for each direction of the crystal, which one picked color cannot have.",
            "The zone keeps its own copy of the variant, so changing or deleting the variant later does not change the stone.",
            "This lesson zones a tourmaline like a watermelon: a Verdelite rim around a Rubellite core.",
        ])
        .why("A pattern that uses a variant can be opened only by a program that has color variants.")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(pick_material(
        "Tourmaline",
        "A tourmaline is a crystal with one special direction, and it has variants named for its colors.",
        "A zone takes its variants from the stone's own material, so the list of variants in the Color Pattern window changes with the material.",
    ))
    .step(
        GuideStep::new(
            "Open the Color Pattern window",
            "The Color Pattern window opens over the editor, so this step and the next two carry everything you need.",
        )
        .actions([
            "In the Stone tab find the Color Pattern card.",
            "Click [[Edit...]] on that card. The Color Pattern window opens.",
        ])
        .check("A window called Color Pattern opens with the stone on a stage, a Layers panel at the right and Start From..., Cancel and Done in its frame.")
        .why("Done stores the pattern with this stone and closes the window, and Cancel closes it and keeps the pattern as it was.")
        .goal(event(PATTERN_EDITOR_OPENED), "The Color Pattern window opened")
        .highlight("stone_tab")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Start from the Watermelon template",
            "A template gives the stone its zones, and the variants then color them.",
        )
        .actions([
            "Click [[Start From]]... in the header of the window. A gallery opens with Typical for Tourmaline, Templates and [[My Presets]].",
            "Under Typical for Tourmaline click [[Watermelon]], and wait for Solving colors... to end. It is built from the stone's own colors and variants.",
        ])
        .check("The Layers panel lists a Rim and a Core, top layer first.")
        .why("Picking a tile of the gallery replaces the layers, and Undo brings them back. The next step changes where the colors of the layers come from.")
        .goal(event(PATTERN_TEMPLATE_PICKED), "The Watermelon template chosen")
        .allow(EFFECTS),
    )
    .step(
        GuideStep::new(
            "Take the zone colors from variants",
            "From variant says where the color of the selected layer comes from: Custom color, a color you pick, or a color variant of the material.",
        )
        .actions([
            "In the Layers panel click the card named Core. Open its [[From variant]] list.",
            "Pick the variant named Rubellite. The card now reads From Rubellite. If the list has no Rubellite, pick any other variant of it.",
            "Click the card named Rim, open [[From variant]] and pick the variant named Verdelite.",
            "Click [[Done]].",
        ])
        .check("The window closes, and the stone shows a green rim around a pink core.")
        .why("The From variant list holds Custom color first, then the variants of the material. Picking Custom color again turns the layer into a color you pick, starting from the variant's colors. Done stores the pattern with this stone.")
        .goal(
            Goal::All(vec![
                event(PATTERN_SAVED),
                check("a zone colored from a variant", zones_take_their_variants),
            ]),
            "The Core and the Rim colored from their variants, saved with Done",
        )
        .allow(EFFECTS),
    )
    .step(path_traced(
        "The zones show where light travels through the stone, so the Path-Traced view is where to look.",
    ))
    .step(
        GuideStep::new(
            "Color tiles, From variant and typical zoning",
            "The selected layer shows Color tiles, one for each direction of the crystal, and a stone offers typical patterns that use variants.",
        )
        .actions([
            "Click [[Done]] in the Color Pattern window if it is still open.",
            "The Color tiles say how many colors a layer you pick has: one Color tile, [[Along c]] and [[Across c]] for a crystal with two directions, or the three tiles α, β and γ for three. Click a tile to bring up the picker, and [[Use Color]] keeps the color. A layer with a single color on such a crystal shows an amber notice with Convert, which gives it a color for each direction.",
            "In the Stone tab, Typical Zoning for Tourmaline now colors its watermelon patterns with the Rubellite and Verdelite variants, when the material has them.",
        ])
        .why("Every control is unlocked again."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    /// The Watermelon pattern with the Core from `core` and the Rim from `rim`.
    fn zoned(core: &ColorVariant, rim: &ColorVariant) -> ColorPattern {
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        pattern.zones[0].color = PatternColor::from_variant(core);
        pattern.base.color = PatternColor::from_variant(rim);
        pattern
    }

    /// Fails when the Core may take any variant although Rubellite is listed, or when
    /// the lesson's stated alternative is refused on a list without Rubellite.
    #[test]
    fn the_core_takes_another_variant_only_when_rubellite_is_not_listed() {
        let listed = built_in_variants("Tourmaline");
        let variant = |key: &str| {
            listed
                .iter()
                .find(|variant| variant.key == key)
                .cloned()
                .unwrap_or_else(|| panic!("Tourmaline lists no {key}"))
        };
        let rubellite = variant("tourmaline.rubellite");
        let verdelite = variant("tourmaline.verdelite");
        let other = listed
            .iter()
            .find(|variant| {
                variant.key != "tourmaline.rubellite" && variant.key != "tourmaline.verdelite"
            })
            .cloned()
            .expect("Tourmaline lists a third variant");
        let without: Vec<ColorVariant> = listed
            .iter()
            .filter(|variant| variant.key != "tourmaline.rubellite")
            .cloned()
            .collect();

        assert!(core_and_rim_hold(&zoned(&rubellite, &verdelite), &listed));
        assert!(!core_and_rim_hold(&zoned(&other, &verdelite), &listed));
        assert!(core_and_rim_hold(&zoned(&other, &verdelite), &without));
        // The alternative is for the Core alone: the Rim still needs Verdelite.
        assert!(!core_and_rim_hold(&zoned(&other, &other), &without));
    }

    /// Fails when the roles are read from the names, or a lookalike shape counts.
    #[test]
    fn the_roles_come_from_the_shape_and_not_from_the_names() {
        let listed = built_in_variants("Tourmaline");
        let variant = |key: &str| {
            listed
                .iter()
                .find(|variant| variant.key == key)
                .cloned()
                .unwrap_or_else(|| panic!("Tourmaline lists no {key}"))
        };
        let (rubellite, verdelite) = (
            variant("tourmaline.rubellite"),
            variant("tourmaline.verdelite"),
        );
        let right = zoned(&rubellite, &verdelite);

        let mut renamed = right.clone();
        "Heart".clone_into(&mut renamed.zones[0].name);
        "Shell".clone_into(&mut renamed.base.name);
        assert!(core_and_rim_hold(&renamed, &listed));

        // The names and the colors exchanged together: the stone is inside out.
        let mut inside_out = zoned(&verdelite, &rubellite);
        "Rim".clone_into(&mut inside_out.zones[0].name);
        "Core".clone_into(&mut inside_out.base.name);
        assert!(!core_and_rim_hold(&inside_out, &listed));

        let mut lookalike = template(TemplateId::CoreAndRim, PatternAxis::TABLE_NORMAL);
        lookalike.zones[0].color = PatternColor::from_variant(&rubellite);
        lookalike.base.color = PatternColor::from_variant(&verdelite);
        assert!(!core_and_rim_hold(&lookalike, &listed), "a round core");

        let mut tube = right.clone();
        if let ZoneShape::CoaxialPrism { r_in, .. } = &mut tube.zones[0].shape {
            *r_in = 0.1;
        }
        assert!(!core_and_rim_hold(&tube, &listed), "a ring is no core");

        let mut twice = right;
        let copy = twice.zones[0].clone();
        twice.zones.push(copy);
        assert!(!core_and_rim_hold(&twice, &listed), "two cores");
    }
}
