//! The one filmed route of the New Design dialog. Every lookup in it is bound to the dialog:
//! its labels are also those of controls in the window behind it.

use crate::{
    debug_log::debug_check, director::Film, pacing, support::app::pump,
    targets,
};
use pleochroma_cut::{
    EditorModel, TemplateGalleryModel,
    harness_routes::{control::Control, lists},
};
use pleochroma_cut_core::{FreshDesignSpec, PreformShape};
use pleochroma_editor::material::gear_index_from_teeth;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

/// The dialog's component.
const DIALOG: &str = "NewDesignDialog";

impl Film<'_> {
    /// Opens the New Design dialog from the File menu of the Design place. Nothing is clicked
    /// when it is open already.
    ///
    /// # Errors
    ///
    /// The menu or its item is not on screen, or the click did not open the dialog.
    pub(crate) fn open_new_design(&mut self) -> Result<(), String> {
        if self.ui.global::<EditorModel>().get_new_dialog_open() {
            return Ok(());
        }
        self.ensure_design_place()?;
        let file = targets::file_button(&self.view()).ok_or("File menu is missing")?;
        self.click_and_invoke(&file)?;
        pump(100);
        self.rec.hold(pacing::MENU_HOLD)?;
        let item = targets::menu_item(self.ui, &self.view(), "New Design...")
            .ok_or("New Design menu item is missing")?;
        self.click_and_invoke(&item)?;
        pump(150);
        if !self.ui.global::<EditorModel>().get_new_dialog_open() {
            return Err("New Design menu click did not open the dialog".into());
        }
        self.rec.hold(pacing::STAGE_HOLD)
    }

    /// Films the New Design dialog: opens it, fills the Empty or Template form and clicks Create.
    pub(super) fn film_new_design(
        &mut self,
        template_index: i32,
        spec: &FreshDesignSpec,
    ) -> Result<(), String> {
        self.open_new_design()?;
        if template_index == 0 {
            self.fill_empty_template(spec)?;
        } else {
            self.pick_template_card(template_index)?;
        }
        self.click_create_design()
    }

    /// Picks `entry` of the dialog's drop-down labelled `label`.
    fn choose_in_list(&mut self, label: &str, entry: &str) -> Result<(), String> {
        let combo = Control::named(label)
            .role(AccessibleRole::Combobox)
            .inside_component(DIALOG);
        lists::pick_entry(self, combo, entry)?;
        pump(60);
        Ok(())
    }

    /// Types `text` into the dialog's field labelled `label`.
    fn type_dialog_field(&mut self, label: &str, text: &str) -> Result<(), String> {
        let spot = targets::role_label(
            &self.view(),
            label,
            AccessibleRole::TextInput,
            Some(DIALOG),
        )
        .ok_or_else(|| format!("New Design field {label:?} is missing"))?;
        self.click_and_type(&spot, text)
    }

    /// Films the Empty template of the New Design dialog: picks its card and fills the preform,
    /// the gear, the symmetry and the mirror switch from `spec`.
    fn fill_empty_template(&mut self, spec: &FreshDesignSpec) -> Result<(), String> {
        let empty_card = targets::run_label_start_in(&self.view(), DIALOG, "Empty")
            .ok_or("Empty design card is missing")?;
        self.click_and_invoke(&empty_card)?;
        let picked = self.ui.global::<EditorModel>().get_new_template_index();
        debug_check("template index after the Empty card", &0, &picked);
        if picked != 0 {
            return Err("Empty card did not select the empty template".into());
        }
        pump(80);
        self.rec.hold(pacing::FIELD_PAUSE)?;

        let (shape_index, shape) = match spec.preform.shape {
            PreformShape::Block | PreformShape::Planes(_) => (0, "Block"),
            PreformShape::Cylinder { .. } => (1, "Cylinder"),
        };
        let ed = self.ui.global::<EditorModel>();
        if ed.get_new_preform_shape_index() != shape_index {
            self.choose_in_list("Preform Shape", shape)?;
            let picked = ed.get_new_preform_shape_index();
            debug_check("preform shape after its list", &shape_index, &picked);
            if picked != shape_index {
                return Err(format!(
                    "the Preform Shape list reads entry {picked}, not {shape_index}"
                ));
            }
        }
        pump(60);
        self.rec.hold(pacing::FIELD_PAUSE)?;

        for (cur, val, label) in [
            (
                ed.get_new_preform_half_width().to_string(),
                spec.preform.half_width.to_string(),
                "Half-Width of the Rough",
            ),
            (
                ed.get_new_preform_length_over_width().to_string(),
                spec.preform.length_over_width.to_string(),
                "Length over Width of the Rough",
            ),
            (
                ed.get_new_preform_depth().to_string(),
                spec.preform.depth.to_string(),
                "Depth of the Rough",
            ),
        ] {
            if cur != val {
                self.type_dialog_field(label, &val)?;
            }
        }
        let gear_index = gear_index_from_teeth(spec.gear_teeth);
        if ed.get_new_gear_index() != gear_index {
            let entry = if gear_index == ed.get_gear_custom_index() {
                "Custom".to_owned()
            } else {
                spec.gear_teeth.to_string()
            };
            self.choose_in_list("Index Gear", &entry)?;
            let picked = ed.get_new_gear_index();
            debug_check("gear after its list", &gear_index, &picked);
            if picked != gear_index {
                return Err(format!(
                    "the Index Gear list reads entry {picked}, not {gear_index}"
                ));
            }
        }
        if gear_index == ed.get_gear_custom_index() {
            self.type_dialog_field("Teeth on the Custom Gear", &spec.gear_teeth.to_string())?;
        }
        let sym = spec.symmetry_order.to_string();
        if ed.get_new_symmetry_order_text().as_str() != sym {
            self.type_dialog_field("Symmetry Order", &sym)?;
        }
        if ed.get_new_mirror() != spec.mirror {
            let mirror = targets::role_label(
                &self.view(),
                "Mirror",
                AccessibleRole::Checkbox,
                Some(DIALOG),
            )
            .ok_or("Mirror checkbox is missing")?;
            self.click_and_invoke(&mirror)?;
        }
        pump(60);
        Ok(())
    }

    /// Films picking the gallery card of template `template_index` in the New Design dialog.
    ///
    /// # Errors
    ///
    /// The gallery has no such card, it is not on screen, or the click did not select it.
    pub(crate) fn pick_template_card(&mut self, template_index: i32) -> Result<(), String> {
        let gallery = self.ui.global::<TemplateGalleryModel>();
        let card = gallery
            .get_shapes()
            .iter()
            .chain(gallery.get_variants().iter())
            .chain(gallery.get_blank().iter())
            .find(|card| card.template_index == template_index)
            .ok_or_else(|| format!("template card {template_index} is not in the gallery"))?;
        let label = if card.shape.is_empty() {
            card.name.to_string()
        } else {
            format!("{}, {}", card.name, card.shape)
        };
        let spot = self.scoped_button(DIALOG, &label)?;
        self.click_and_invoke(&spot)?;
        let picked = self.ui.global::<EditorModel>().get_new_template_index();
        debug_check("template index after the card", &template_index, &picked);
        if picked != template_index {
            return Err(format!(
                "template card click did not select {template_index}"
            ));
        }
        pump(80);
        self.rec.hold(pacing::FIELD_PAUSE)
    }

    /// Clicks Create in the New Design dialog and checks that the dialog closed.
    ///
    /// # Errors
    ///
    /// The button is not on screen, or the dialog stayed open.
    pub(crate) fn click_create_design(&mut self) -> Result<(), String> {
        let create = self.scoped_button(DIALOG, "Create")?;
        self.click_and_invoke(&create)?;
        pump(100);
        if self.ui.global::<EditorModel>().get_new_dialog_open() {
            return Err("Create click left the New Design dialog open".into());
        }
        Ok(())
    }
}
