//! The New Design dialog's template gallery and options: the Rust side of
//! `ui/models/templates.slint`'s `TemplateGalleryModel`.
//!
//! The template data itself lives in `pleochroma_cut_core::templates` (nine entries, each
//! a statically verified closed solid) and the decisions in `pleochroma_editor::templates`
//! (the grouped cards, which gears a template allows, how a choice becomes a design);
//! this module is the glue:
//!
//! - [`setup_template_gallery`] pushes the cards, in the dialog's three sections ("Shapes",
//!   "Round variants and teaching designs", the blank design), once at startup. Every card
//!   carries its template index, so regrouping never changes what an index means.
//! - [`GalleryDialog`] answers the dialog's callbacks: what it opened on
//!   ([`GalleryDialog::shown`]), what a picked card offers ([`GalleryDialog::template_chosen`]:
//!   only the gears the template's facets still land on, the template's own material as the
//!   default, the "designed for" line), what a picked material means for the angles
//!   ([`GalleryDialog::material_chosen`]), and what Create asks for
//!   ([`GalleryDialog::choice`]). Building the design is `new_design.rs`'s job.
//! - The thumbnails ([`thumbnails`]) are drawn by a worker thread the first time the dialog
//!   opens and set on their cards as they arrive ([`set_thumbnail`]).

mod thumbnails;

use crate::{
    EditorModel, MainWindow, TemplateCardData, TemplateGalleryModel,
    bridge::render_thread::RenderContext,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{MaterialSelection, templates::TemplateSpec};
use pleochroma_editor::{
    material::{
        GEAR_PRESETS, design_material_index_from_name, design_material_name_from_index,
        design_material_options,
    },
    retarget::view::resolved_material_from_selection,
    templates::{
        GalleryCard, GalleryGroup, NewDesignChoice, gallery_cards, gallery_design, material_note,
        parse_new_girdle_width, template_spec,
    },
};
use slint::{
    ComponentHandle as _, Image, Model as _, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
};
use std::{
    cell::OnceCell,
    sync::{Arc, Mutex},
};

/// The template the dialog opens on when `EditorModel.new_template_index` names none:
/// "Standard Round Brilliant".
const DEFAULT_TEMPLATE_INDEX: i32 = 1;

/// A card as the Slint model holds it: no picture yet.
fn card_data(card: &GalleryCard) -> TemplateCardData {
    TemplateCardData {
        name: SharedString::from(card.name.as_str()),
        shape: SharedString::from(card.shape.as_str()),
        description: SharedString::from(card.description.as_str()),
        template_index: card.template_index,
        designed_for: SharedString::from(card.designed_for()),
        thumbnail: Image::default(),
        has_thumbnail: false,
    }
}

/// The cards of one section, in section order.
fn card_rows(group: GalleryGroup) -> ModelRc<TemplateCardData> {
    ModelRc::new(VecModel::from(
        gallery_cards()
            .iter()
            .filter(|card| card.group == group)
            .map(card_data)
            .collect::<Vec<_>>(),
    ))
}

/// A Slint string list.
fn string_model(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Pushes the template gallery into `TemplateGalleryModel` once, at startup: the
/// `pleochroma_editor::templates::gallery_cards` in their three sections, none with a picture
/// yet (the worker draws those when the dialog first opens).
pub(in crate::gui::editor) fn setup_template_gallery(ui: &MainWindow) {
    let gallery = ui.global::<TemplateGalleryModel>();
    gallery.set_shapes(card_rows(GalleryGroup::Shapes));
    gallery.set_variants(card_rows(GalleryGroup::Variants));
    gallery.set_blank(card_rows(GalleryGroup::Blank));
}

/// Puts a finished thumbnail on the card of `template_index`. UI thread only (it makes the
/// `slint::Image`).
fn set_thumbnail(ui: &MainWindow, template_index: i32, pixels: &SharedPixelBuffer<Rgba8Pixel>) {
    let gallery = ui.global::<TemplateGalleryModel>();
    for rows in [gallery.get_shapes(), gallery.get_variants()] {
        for row in 0..rows.row_count() {
            let Some(mut card) = rows.row_data(row) else {
                continue;
            };
            if card.template_index == template_index {
                card.thumbnail = crate::bridge::pixel_buffer::rgba_image(pixels.clone());
                card.has_thumbnail = true;
                rows.set_row_data(row, card);
            }
        }
    }
}

/// The templates (not the blank design) whose card has no picture yet, in card order --
/// shapes first.
fn missing_thumbnails(ui: &MainWindow) -> Vec<i32> {
    let gallery = ui.global::<TemplateGalleryModel>();
    [gallery.get_shapes(), gallery.get_variants()]
        .iter()
        .flat_map(|rows| rows.iter())
        .filter(|card| card.template_index >= 1 && !card.has_thumbnail)
        .map(|card| card.template_index)
        .collect()
}

/// The material combo's entries: the design material list without its "(none)" first entry
/// and its trailing "Custom RI..." sentinel (a template is cut from a named material).
fn material_labels(custom: &[GemMaterial]) -> Vec<String> {
    let mut options = design_material_options(custom);
    options.pop();
    if !options.is_empty() {
        options.remove(0);
    }
    options
}

/// The selection for the material combo's `ui_index`, or `None` for an index outside the
/// list.
fn material_selection(ui_index: i32, custom: &[GemMaterial]) -> Option<MaterialSelection> {
    let options = design_material_options(custom);
    // The combo omits the list's "(none)" first entry, so its index is one behind.
    let name = design_material_name_from_index(ui_index.checked_add(1)?, &options)?;
    Some(named_selection(&name))
}

/// The plain selection of the material called `name`.
fn named_selection(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// Where the material the combo had selected sits after the catalogue changed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seat {
    /// Nothing was selected: the index is left alone.
    Nothing,
    /// The same material, at this index of the new list (found by name, the stable key).
    Kept(i32),
    /// The material is gone from the catalogue: its name, for the sentence. The combo then shows
    /// no selection rather than the entry that now sits at the old index.
    Removed(String),
}

/// Follows the material selected at `old_index` of `old` into `new` by name (case ignored).
fn reseat(old: &[String], old_index: i32, new: &[String]) -> Seat {
    let Some(name) = usize::try_from(old_index)
        .ok()
        .and_then(|index| old.get(index))
    else {
        return Seat::Nothing;
    };
    new.iter()
        .position(|label| label.eq_ignore_ascii_case(name))
        .and_then(|index| i32::try_from(index).ok())
        .map_or_else(|| Seat::Removed(name.clone()), Seat::Kept)
}

/// The catalogue of custom materials changed (a material saved, edited or deleted): re-lists the
/// New Design dialog's material combo and keeps the chosen material by name. A removed one is
/// shown as removed, with no selection, so Create refuses it instead of cutting another species.
/// A dialog never opened lists fresh when it first opens.
pub(in crate::gui) fn catalogue_changed(ui: &MainWindow, custom: &[GemMaterial]) {
    let gallery = ui.global::<TemplateGalleryModel>();
    let old: Vec<String> = gallery
        .get_material_options()
        .iter()
        .map(|label| label.to_string())
        .collect();
    let new = material_labels(custom);
    if old.is_empty() || old == new {
        return;
    }
    let seat = reseat(&old, gallery.get_material_index(), &new);
    gallery.set_material_options(string_model(new));
    match seat {
        Seat::Nothing => {}
        Seat::Kept(index) => {
            gallery.set_material_index(index);
            let template_index = ui.global::<EditorModel>().get_new_template_index();
            if let Some(spec) = template_spec(template_index) {
                gallery
                    .set_material_note(SharedString::from(material_note_for(spec, index, custom)));
            }
        }
        Seat::Removed(name) => {
            gallery.set_material_index(-1);
            gallery.set_material_note(SharedString::from(removed_sentence(&name)));
        }
    }
}

/// The line under the combo for a chosen material that is no longer in the catalogue.
fn removed_sentence(name: &str) -> String {
    format!("'{name}' was removed from your materials. Pick another material.")
}

/// The material combo's index of the template's own material (the first entry if the list
/// somehow lacks it).
fn default_material_index(spec: &TemplateSpec, custom: &[GemMaterial]) -> i32 {
    let options = design_material_options(custom);
    (design_material_index_from_name(Some(spec.default_material), &options) - 1).max(0)
}

/// The line under the material combo: what the material at `ui_index` means for the
/// template's facet angles. Empty for an index outside the list.
fn material_note_for(spec: &TemplateSpec, ui_index: i32, custom: &[GemMaterial]) -> String {
    let Some(selection) = material_selection(ui_index, custom) else {
        return String::new();
    };
    let label = selection
        .name
        .clone()
        .unwrap_or_else(|| "This material".to_string());
    // The selection names its material, so the schedule index (the 0.0) is never consulted. A
    // name the catalog cannot give shows the editor's sentence instead of another material's
    // index.
    match resolved_material_from_selection(&selection, custom, 0.0) {
        Ok(material) => material_note(spec, &label, material.n_d()),
        Err(problem) => problem.sentence(),
    }
}

/// `template_index` if it names a card of the dialog (a template, or `0` for the blank
/// design), else the round brilliant.
fn sanitized_template_index(template_index: i32) -> i32 {
    if template_index == 0 || template_spec(template_index).is_some() {
        template_index
    } else {
        DEFAULT_TEMPLATE_INDEX
    }
}

/// Fills the dialog's options for `template_index`: its gears (the template's own first),
/// its material as the default, and the lines that describe it. The blank design clears
/// them -- it uses the full form.
fn apply_template(ui: &MainWindow, template_index: i32, custom: &[GemMaterial]) {
    let gallery = ui.global::<TemplateGalleryModel>();
    let card = gallery_cards()
        .into_iter()
        .find(|card| card.template_index == template_index);
    if let (Some(card), Some(spec)) = (card, template_spec(template_index)) {
        gallery.set_gear_options(string_model(
            card.allowed_gears.iter().map(ToString::to_string),
        ));
        gallery.set_gear_index(0);
        let material_index = default_material_index(spec, custom);
        gallery.set_material_index(material_index);
        gallery.set_designed_for(SharedString::from(card.designed_for()));
        gallery.set_description(SharedString::from(card.description.as_str()));
        gallery.set_material_note(SharedString::from(material_note_for(
            spec,
            material_index,
            custom,
        )));
    } else {
        gallery.set_gear_options(string_model(Vec::new()));
        gallery.set_gear_index(0);
        gallery.set_designed_for(SharedString::new());
        gallery.set_description(SharedString::new());
        gallery.set_material_note(SharedString::new());
    }
}

/// What the dialog's Create asks for, validated: the template, the gear its combo offers at
/// `gear_index`, the material at `material_index` of `displayed` (the labels the combo shows;
/// the index is read against what the person saw, never against a list re-sorted since)
/// and the girdle width typed. The chosen material is then looked up in `custom`, the catalogue
/// as it is now: one that was removed meanwhile is refused with its sentence instead of
/// silently becoming another species.
///
/// # Errors
///
/// A sentence for the toast when the template, gear, material or width is not valid.
pub(in crate::gui::editor) fn build_choice(
    template_index: i32,
    gear_index: i32,
    material_index: i32,
    width_text: &str,
    displayed: &[String],
    custom: Arc<Vec<GemMaterial>>,
) -> Result<NewDesignChoice, String> {
    let spec =
        template_spec(template_index).ok_or_else(|| "Pick one of the shapes first.".to_string())?;
    let gear_teeth = usize::try_from(gear_index)
        .ok()
        .and_then(|index| spec.allowed_gears_among(&GEAR_PRESETS).get(index).copied())
        .ok_or_else(|| "Pick an index gear from the list.".to_string())?;
    let name = usize::try_from(material_index)
        .ok()
        .and_then(|index| displayed.get(index))
        .ok_or_else(|| "Pick a material from the list.".to_string())?;
    let material = named_selection(name);
    resolved_material_from_selection(&material, &custom, 0.0)
        .map_err(|problem| problem.sentence())?;
    let girdle_diameter_mm = parse_new_girdle_width(width_text)?;
    Ok(NewDesignChoice {
        template_index,
        gear_teeth,
        material,
        girdle_diameter_mm,
        custom_materials: custom,
    })
}

/// The dialog's template side: answers `TemplateGalleryModel`'s callbacks. One per window,
/// shared by the callback closures.
pub(in crate::gui::editor) struct GalleryDialog {
    /// Source of the custom materials the material combo lists.
    render_ctx: Arc<Mutex<RenderContext>>,
    /// The thumbnail worker, started the first time the dialog opens.
    thumbnails: OnceCell<thumbnails::Thumbnails>,
}

impl GalleryDialog {
    pub(in crate::gui::editor) fn new(render_ctx: &Arc<Mutex<RenderContext>>) -> Self {
        Self {
            render_ctx: Arc::clone(render_ctx),
            thumbnails: OnceCell::new(),
        }
    }

    /// The custom materials the render thread holds: the shared list itself, so reading it
    /// copies no material.
    fn custom_materials(&self) -> Arc<Vec<GemMaterial>> {
        RenderContext::custom_catalog(&self.render_ctx)
    }

    /// The dialog opened: lists the materials, fills the options for the selected
    /// template and asks the worker for the thumbnails still missing.
    pub(in crate::gui::editor) fn shown(&self, ui: &MainWindow) {
        let custom = self.custom_materials();
        ui.global::<TemplateGalleryModel>()
            .set_material_options(string_model(material_labels(&custom)));
        let editor = ui.global::<EditorModel>();
        let template_index = sanitized_template_index(editor.get_new_template_index());
        editor.set_new_template_index(template_index);
        apply_template(ui, template_index, &custom);
        self.thumbnails
            .get_or_init(|| thumbnails::Thumbnails::spawn(ui.as_weak()))
            .request(missing_thumbnails(ui));
    }

    /// A card was picked.
    pub(in crate::gui::editor) fn template_chosen(&self, ui: &MainWindow, template_index: i32) {
        apply_template(
            ui,
            sanitized_template_index(template_index),
            &self.custom_materials(),
        );
    }

    /// The material combo changed: says what that means for the selected template's angles.
    pub(in crate::gui::editor) fn material_chosen(&self, ui: &MainWindow, material_index: i32) {
        let template_index = ui.global::<EditorModel>().get_new_template_index();
        if let Some(spec) = template_spec(template_index) {
            ui.global::<TemplateGalleryModel>()
                .set_material_note(SharedString::from(material_note_for(
                    spec,
                    material_index,
                    &self.custom_materials(),
                )));
        }
    }

    /// What Create asks for -- see [`build_choice`].
    ///
    /// # Errors
    ///
    /// A sentence for the toast when the choice is not valid.
    pub(in crate::gui::editor) fn choice(
        &self,
        ui: &MainWindow,
        template_index: i32,
        gear_index: i32,
        material_index: i32,
        width_text: &str,
    ) -> Result<NewDesignChoice, String> {
        // The index is read against the labels the combo shows now.
        let displayed: Vec<String> = ui
            .global::<TemplateGalleryModel>()
            .get_material_options()
            .iter()
            .map(|label| label.to_string())
            .collect();
        build_choice(
            template_index,
            gear_index,
            material_index,
            width_text,
            &displayed,
            self.custom_materials(),
        )
    }
}

#[cfg(test)]
mod catalogue_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::templates::TEMPLATES;
    use pleochroma_editor::templates::{AngleAdaptation, create_from_template};

    pub(super) fn garnet() -> GemMaterial {
        let mut material = GemMaterial::diamond();
        material.name = "MyGarnet".to_string();
        material
    }

    fn names(rows: &ModelRc<TemplateCardData>) -> Vec<(i32, String)> {
        rows.iter()
            .map(|card| (card.template_index, card.name.to_string()))
            .collect()
    }

    #[test]
    fn the_three_sections_hold_the_cards_in_order() {
        let shapes = names(&card_rows(GalleryGroup::Shapes));
        assert_eq!(
            shapes.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            vec![1, 6, 7, 8, 9]
        );
        assert_eq!(shapes[1].1, "Oval Brilliant");
        let variants = names(&card_rows(GalleryGroup::Variants));
        assert_eq!(
            variants.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            vec![2, 3, 4, 5]
        );
        assert_eq!(
            names(&card_rows(GalleryGroup::Blank)),
            vec![(0, "Empty".to_string())]
        );
    }

    #[test]
    fn a_new_card_has_no_picture_and_says_what_it_was_designed_for() {
        let card = card_rows(GalleryGroup::Shapes)
            .row_data(1)
            .expect("the oval is the second shape");
        assert!(!card.has_thumbnail);
        assert!(
            card.designed_for.starts_with("Designed for Sapphire"),
            "{}",
            card.designed_for
        );
        let blank = card_rows(GalleryGroup::Blank)
            .row_data(0)
            .expect("the blank card");
        assert!(blank.designed_for.is_empty());
    }

    #[test]
    fn the_material_list_leaves_out_none_and_the_custom_ri_entry() {
        let plain = material_labels(&[]);
        assert!(plain.iter().any(|name| name == "Diamond"));
        assert!(
            plain
                .iter()
                .all(|name| name != "(none)" && !name.contains("Custom RI"))
        );
        let with_custom = material_labels(&[garnet()]);
        assert_eq!(with_custom.len(), plain.len() + 1);
        assert!(with_custom.iter().any(|name| name == "MyGarnet"));
    }

    /// The New Design dialog's material list is alphabetical (case-insensitive), the custom
    /// materials among the built-ins rather than after them.
    #[test]
    fn the_material_list_is_alphabetical() {
        let mut lower = GemMaterial::diamond();
        lower.name = "mid custom".to_string();
        for labels in [
            material_labels(&[]),
            material_labels(&[garnet(), lower.clone()]),
        ] {
            assert!(
                labels
                    .windows(2)
                    .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase()),
                "{labels:?}"
            );
        }
        let labels = material_labels(&[lower]);
        assert_ne!(
            labels.iter().position(|name| name == "mid custom"),
            Some(labels.len() - 1)
        );
    }

    #[test]
    fn a_material_index_names_the_material_at_that_position() {
        let custom = [garnet()];
        let labels = material_labels(&custom);
        for (index, label) in labels.iter().enumerate() {
            let selection = material_selection(i32::try_from(index).unwrap(), &custom)
                .unwrap_or_else(|| panic!("index {index} ({label}) has no selection"));
            assert_eq!(selection.name.as_deref(), Some(label.as_str()));
            assert_eq!(selection.refractive_index_override, None);
        }
        assert!(material_selection(-1, &custom).is_none());
        assert!(material_selection(i32::try_from(labels.len()).unwrap(), &custom).is_none());
        assert!(material_selection(i32::MAX, &custom).is_none());
    }

    #[test]
    fn every_template_defaults_to_its_own_material() {
        for custom in [Vec::new(), vec![garnet()]] {
            let labels = material_labels(&custom);
            for spec in TEMPLATES {
                let index = default_material_index(spec, &custom);
                assert_eq!(
                    labels
                        .get(usize::try_from(index).unwrap())
                        .map(String::as_str),
                    Some(spec.default_material),
                    "{}",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn the_note_under_the_material_says_whether_the_angles_change() {
        let oval = template_spec(6).expect("the oval");
        let labels = material_labels(&[]);
        let position = |name: &str| {
            i32::try_from(labels.iter().position(|label| label == name).expect(name)).unwrap()
        };
        let own = material_note_for(oval, position("Sapphire"), &[]);
        assert!(own.contains("used as authored"), "{own}");
        let other = material_note_for(oval, position("Quartz"), &[]);
        assert!(other.contains("adapted"), "{other}");
        assert_eq!(material_note_for(oval, -1, &[]), "");
    }

    #[test]
    fn the_dialog_opens_on_a_real_card() {
        assert_eq!(sanitized_template_index(0), 0);
        assert_eq!(sanitized_template_index(7), 7);
        for stale in [-1, 10, 99, i32::MIN] {
            assert_eq!(sanitized_template_index(stale), DEFAULT_TEMPLATE_INDEX);
        }
    }

    #[test]
    fn a_choice_carries_the_gear_the_combo_shows() {
        let oval = template_spec(6).expect("the oval");
        let gears = oval.allowed_gears_among(&GEAR_PRESETS);
        assert_eq!(gears, vec![96, 80, 64]);
        for (index, gear) in gears.iter().enumerate() {
            let choice = build_choice(
                6,
                i32::try_from(index).unwrap(),
                default_material_index(oval, &[]),
                "7.5",
                &material_labels(&[]),
                Arc::new(Vec::new()),
            )
            .expect("a valid choice");
            assert_eq!(choice.gear_teeth, *gear);
            assert_eq!(choice.template_index, 6);
            assert_eq!(choice.girdle_diameter_mm, Some(7.5));
            assert_eq!(choice.material.name.as_deref(), Some("Sapphire"));
        }
    }

    #[test]
    fn a_choice_outside_the_lists_is_refused_with_a_sentence() {
        for (template, gear, material, width) in [
            (0, 0, 0, "6.5"),
            (42, 0, 0, "6.5"),
            (6, 3, 0, "6.5"),
            (6, -1, 0, "6.5"),
            (6, 0, -1, "6.5"),
            (6, 0, 500, "6.5"),
            (6, 0, 0, "wide"),
        ] {
            let error = build_choice(
                template,
                gear,
                material,
                width,
                &material_labels(&[]),
                Arc::new(Vec::new()),
            )
            .err()
            .unwrap_or_else(|| panic!("({template}, {gear}, {material}, {width:?}) was accepted"));
            assert!(error.ends_with('.'), "{error}");
        }
        let nothing_chosen = build_choice(6, 0, -1, "6.5", &material_labels(&[]), Arc::new(Vec::new()));
        assert_eq!(
            nothing_chosen.err().as_deref(),
            Some("Pick a material from the list.")
        );
    }

    /// The index is read against the labels the combo displays, and a
    /// material removed from the catalogue since is refused with its sentence, never swapped for
    /// the entry that now sits at that index.
    #[test]
    fn a_choice_follows_the_listed_material_and_refuses_a_removed_one() {
        let mut ruby_like = GemMaterial::diamond();
        ruby_like.name = "AAA First".to_string();
        let listed = Arc::new(vec![ruby_like, garnet()]);
        let displayed = material_labels(&listed);
        let index = i32::try_from(
            displayed
                .iter()
                .position(|label| label == "MyGarnet")
                .expect("the garnet is listed"),
        )
        .unwrap();

        // Unchanged catalogue: the chosen name is the one the person saw.
        let choice =
            build_choice(6, 0, index, "6.5", &displayed, Arc::clone(&listed)).expect("valid");
        assert_eq!(choice.material.name.as_deref(), Some("MyGarnet"));

        // The garnet was deleted meanwhile: the shown index still names it, so it is refused.
        let current = Arc::new(vec![listed[0].clone()]);
        let error = build_choice(6, 0, index, "6.5", &displayed, current).expect_err("refused");
        assert!(error.ends_with('.'), "{error}");
        assert!(error.contains("MyGarnet"), "{error}");
    }

    /// The dialog's combo follows the chosen material by name when the catalogue changes
    /// while it is open (entries inserted, deleted, reordered); a removed material has no seat, so
    /// no other entry takes its index, and Create refuses the empty selection.
    #[test]
    fn the_combo_keeps_the_chosen_material_by_name_when_the_catalogue_changes() {
        let mut first = GemMaterial::diamond();
        first.name = "AAA First".to_string();
        let before = material_labels(&[garnet()]);
        let garnet_at =
            i32::try_from(before.iter().position(|l| l == "MyGarnet").unwrap()).unwrap();

        // A material inserted in front moves the garnet down by one.
        let after = material_labels(&[first.clone(), garnet()]);
        let moved = reseat(&before, garnet_at, &after);
        let Seat::Kept(index) = moved else {
            panic!("the garnet is still listed: {moved:?}");
        };
        assert_eq!(index, garnet_at + 1);
        assert_eq!(after[usize::try_from(index).unwrap()], "MyGarnet");

        // The garnet deleted: removed, never the entry that now sits at its index.
        let without = material_labels(&[first]);
        assert_eq!(
            reseat(&before, garnet_at, &without),
            Seat::Removed("MyGarnet".to_string())
        );
        assert!(removed_sentence("MyGarnet").contains("removed"));
        // Nothing selected stays nothing; no selection (-1) is refused by Create.
        assert_eq!(reseat(&before, -1, &without), Seat::Nothing);
        let error = build_choice(6, 0, -1, "6.5", &without, Arc::new(Vec::new())).expect_err("refused");
        assert_eq!(error, "Pick a material from the list.");
    }

    /// The dialog reads the render's own material list; fails
    /// when a read copies the catalogue.
    #[test]
    fn reading_the_catalogue_copies_no_material() {
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&render_ctx).custom_materials = Arc::new(vec![garnet()]);
        let dialog = GalleryDialog::new(&render_ctx);
        let read = dialog.custom_materials();
        assert!(Arc::ptr_eq(
            &read,
            &RenderContext::lock(&render_ctx).custom_materials
        ));
        assert_eq!(read[0].name, "MyGarnet");
    }

    /// The dialog's defaults build the template as authored, for every card.
    #[test]
    fn the_default_choice_for_every_card_builds_the_design() {
        for spec_index in 1..=i32::try_from(TEMPLATES.len()).unwrap() {
            let spec = template_spec(spec_index).expect("a template");
            let choice = build_choice(
                spec_index,
                0,
                default_material_index(spec, &[]),
                "6.5",
                &material_labels(&[]),
                Arc::new(Vec::new()),
            )
            .expect("the defaults are a valid choice");
            let created = create_from_template(&choice).expect("the defaults build");
            assert_eq!(
                created.adaptation,
                AngleAdaptation::NotNeeded,
                "{}",
                spec.name
            );
            assert_eq!(created.session.design.girdle_diameter_mm, Some(6.5));
            assert_eq!(created.session.design.meta.gear_teeth, 96);
        }
    }
}
