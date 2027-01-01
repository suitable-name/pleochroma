//! The numbers typed in the wizard's window: what their texts are, and how the state takes them.
//!
//! The state owns every number. [`State::settle_typed`] takes the texts before an action, or
//! says why the first of them cannot be taken; [`text_for`] says what a field has to show.

use super::{fitwork::SurfaceChoice, state::State, zone_rows};
use crate::locate_io::rig_form::parse_number;
use pleochroma::cast::f64_to_f32;
use pleochroma_cut_core::rough_plan::colour_fit::zones::{
    DEFAULT_REFINE_ITERATIONS, MAX_REFINE_ITERATIONS, ZoneEdit,
};
use std::{cmp::Ordering, ops::RangeInclusive};

#[cfg(test)]
mod tests;

/// The distance of the backlight panel behind the stone's center until another is typed, mm.
pub const DEFAULT_PANEL_SETBACK_MM: f64 = 40.0;

/// The side of the square backlight panel until another is typed, mm.
pub const DEFAULT_PANEL_SIZE_MM: f64 = 200.0;

/// The roughness of a frosted skin until another is typed.
pub const DEFAULT_ROUGHNESS: f32 = 0.2;

/// The planned girdle width until another is typed, mm.
pub const DEFAULT_PLANNED_MM: f64 = 12.0;

/// The largest edge band in working pixels.
pub const MAX_EDGE_BAND_PX: usize = 20;

/// The roughness a frosted skin can have.
const ROUGHNESS_RANGE: RangeInclusive<f64> = 0.001..=1.0;

/// The texts of the window's number fields, as they stand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypedTexts {
    /// "Softness (mm)".
    pub softness: String,
    /// The values of the parameter rows of the selected zone, from top to bottom.
    pub params: Vec<String>,
    /// "Panel Behind Stone (mm)".
    pub panel_setback: String,
    /// "Panel Size (mm)".
    pub panel_size: String,
    /// "Roughness (GGX Alpha)".
    pub roughness: String,
    /// "Planned Girdle Width (mm)".
    pub planned: String,
    /// "Refinement Iterations".
    pub iterations: String,
    /// "Edge Band (px)".
    pub edge_band: String,
}

/// The typed numbers a job reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypedInputs {
    /// The distance of the backlight panel behind the stone's center, mm.
    pub panel_setback_mm: f64,
    /// The side of the backlight panel, mm.
    pub panel_size_mm: f64,
    /// The roughness of a frosted skin.
    pub roughness: f32,
    /// The planned girdle width, mm.
    pub planned_mm: f64,
    /// The most rounds of a refinement.
    pub iterations: usize,
}

impl Default for TypedInputs {
    fn default() -> Self {
        Self {
            panel_setback_mm: DEFAULT_PANEL_SETBACK_MM,
            panel_size_mm: DEFAULT_PANEL_SIZE_MM,
            roughness: DEFAULT_ROUGHNESS,
            planned_mm: DEFAULT_PLANNED_MM,
            iterations: DEFAULT_REFINE_ITERATIONS,
        }
    }
}

/// What settling did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SettleReport {
    /// Something in the state changed.
    pub changed: bool,
    /// The sentence about the first text that could not be taken.
    pub refused: Option<String>,
    /// The typed edge band, when it is another than the one in use. The state keeps the old one
    /// until the masks are made.
    pub edge_band: Option<usize>,
}

impl SettleReport {
    /// Notes the answer of one field: whether it changed something, or why it was refused.
    fn note(&mut self, answer: Result<bool, String>) {
        match answer {
            Ok(changed) => self.changed |= changed,
            Err(sentence) => {
                self.refused.get_or_insert(sentence);
            }
        }
    }
}

/// The text a field gets for `value`; `None` when what it shows means `value` already, or is
/// a text nobody can read yet: that one stays for the person who types it.
#[must_use]
pub fn text_for(shown: &str, value: f32) -> Option<String> {
    if !shown.is_empty() {
        let number = parse_number(shown, "").ok()?;
        if same(f64_to_f32(number), value) {
            return None;
        }
    }
    Some(format!("{value}"))
}

/// Whether two numbers are the same one.
fn same(a: f32, b: f32) -> bool {
    a.partial_cmp(&b) == Some(Ordering::Equal)
}

/// The whole number `text` holds, when it is in `range`; else `refusal`.
fn whole_in(text: &str, range: RangeInclusive<usize>, refusal: &str) -> Result<usize, String> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|number| range.contains(number))
        .ok_or_else(|| refusal.to_owned())
}

/// The tooltip of "Refinement Iterations".
#[must_use]
pub fn iterations_hint() -> String {
    format!(
        "How many rounds the zone boundaries are moved at most. Each round costs (free parameters + 1) full trace-and-fit passes, and refining stops early when a step no longer improves the fit. From 1 to {MAX_REFINE_ITERATIONS}."
    )
}

/// The tooltip of "Edge Band (px)".
#[must_use]
pub fn edge_band_hint() -> String {
    format!(
        "How many working pixels at the stone's rim are left out, because the rim is where the model is least exact. Enter applies it. From 0 to {MAX_EDGE_BAND_PX}."
    )
}

impl State {
    /// Takes the typed numbers into the state, in the order of the steps. A refused text does
    /// not stop the ones after it. While a step runs nothing is read: the fields are off then.
    pub fn settle_typed(&mut self, typed: &TypedTexts) -> SettleReport {
        let mut report = SettleReport::default();
        if self.job.is_some() {
            return report;
        }
        let setback = self.settle_setback(&typed.panel_setback);
        report.note(setback);
        let size = self.settle_size(&typed.panel_size);
        report.note(size);
        match self.typed_band(&typed.edge_band) {
            Ok(band) => report.edge_band = band,
            Err(sentence) => report.note(Err(sentence)),
        }
        let roughness = self.settle_roughness(&typed.roughness);
        report.note(roughness);
        let planned = self.settle_planned(&typed.planned);
        report.note(planned);
        let mut taken = false;
        let params = self.settle_params(&typed.params, &mut taken);
        report.changed |= taken;
        report.note(params.map(|()| false));
        let softness = self.settle_softness(&typed.softness);
        report.note(softness);
        let iterations = self.settle_iterations(&typed.iterations);
        report.note(iterations);
        report
    }

    fn settle_setback(&mut self, text: &str) -> Result<bool, String> {
        let value = parse_number(text, "The panel distance")?;
        if value < 0.0 {
            return Err("The panel distance must not be negative.".to_owned());
        }
        if same(f64_to_f32(value), f64_to_f32(self.inputs.panel_setback_mm)) {
            return Ok(false);
        }
        self.inputs.panel_setback_mm = value;
        self.forget_fit();
        Ok(true)
    }

    fn settle_size(&mut self, text: &str) -> Result<bool, String> {
        let value = parse_number(text, "The panel size")?;
        if value <= 0.0 {
            return Err("The panel size must be positive.".to_owned());
        }
        if same(f64_to_f32(value), f64_to_f32(self.inputs.panel_size_mm)) {
            return Ok(false);
        }
        self.inputs.panel_size_mm = value;
        self.forget_fit();
        Ok(true)
    }

    /// The typed edge band when it is another than the one in use.
    fn typed_band(&self, text: &str) -> Result<Option<usize>, String> {
        let refusal = format!(
            "The edge band must be a whole number of pixels from 0 to {MAX_EDGE_BAND_PX}."
        );
        let band = whole_in(text, 0..=MAX_EDGE_BAND_PX, &refusal)?;
        Ok((band != self.edge_band_px).then_some(band))
    }

    /// Read only while the skin is frosted with a typed roughness.
    fn settle_roughness(&mut self, text: &str) -> Result<bool, String> {
        if !matches!(self.surface, SurfaceChoice::Frosted(_)) {
            return Ok(false);
        }
        let value = parse_number(text, "The roughness")?;
        if !ROUGHNESS_RANGE.contains(&value) {
            return Err("The roughness must be between 0.001 and 1.".to_owned());
        }
        let roughness = f64_to_f32(value);
        if same(roughness, self.inputs.roughness) {
            return Ok(false);
        }
        self.inputs.roughness = roughness;
        self.surface = SurfaceChoice::Frosted(roughness);
        self.forget_fit();
        Ok(true)
    }

    /// The planned width does not enter the fit, so the fit stays.
    fn settle_planned(&mut self, text: &str) -> Result<bool, String> {
        let value = parse_number(text, "The planned girdle width")?;
        if value <= 0.0 {
            return Err("The planned girdle width must be positive.".to_owned());
        }
        if same(f64_to_f32(value), f64_to_f32(self.inputs.planned_mm)) {
            return Ok(false);
        }
        self.inputs.planned_mm = value;
        Ok(true)
    }

    /// The typed numbers of the selected zone. A row whose text is the one the state gives is
    /// not read, so a rounded display changes nothing. The changed rows are gone over until no
    /// pass takes one any more: two numbers may be valid only together. The error is the first
    /// refusal that is left; `taken` says whether a number was taken.
    fn settle_params(&mut self, texts: &[String], taken: &mut bool) -> Result<(), String> {
        let shown = zone_rows::param_rows(
            &self.geometry_or_empty(),
            &self.locks,
            self.selected_zone,
        );
        let mut pending: Vec<(usize, &str, &str)> = shown
            .iter()
            .zip(texts)
            .enumerate()
            .filter(|(_, (row, text))| row.value != **text)
            .map(|(at, (row, text))| (at, row.name.as_str(), text.as_str()))
            .collect();
        loop {
            let mut applied = false;
            let mut first = None;
            let mut refused = Vec::new();
            for (at, name, text) in pending {
                match self.apply_param(at, name, text) {
                    Ok(changed) => applied |= changed,
                    Err(sentence) => {
                        first.get_or_insert(sentence);
                        refused.push((at, name, text));
                    }
                }
            }
            *taken |= applied;
            match first {
                Some(sentence) if !applied => return Err(sentence),
                Some(_) => pending = refused,
                None => return Ok(()),
            }
        }
    }

    /// One parameter row of the selected zone, named `name` in a refusal.
    fn apply_param(&mut self, row: usize, name: &str, text: &str) -> Result<bool, String> {
        let edit = zone_rows::edit_from_text(
            &self.geometry_or_empty(),
            self.selected_zone,
            row,
            text,
        )
        .map_err(|sentence| format!("{name}: {sentence}"))?;
        self.apply_zone_edit(&edit)
            .map_err(|error| format!("{name}: The zone edit was refused: {error}"))
    }

    fn settle_softness(&mut self, text: &str) -> Result<bool, String> {
        let value = parse_number(text, "The softness")?;
        if value < 0.0 {
            return Err("The softness must not be negative.".to_owned());
        }
        let millimetres = f64_to_f32(value);
        self.apply_zone_edit(&ZoneEdit::SetSoftness { millimetres })
            .map_err(|error| format!("The zone edit was refused: {error}"))
    }

    /// The rounds of a refinement do not enter the fit, so the fit stays.
    fn settle_iterations(&mut self, text: &str) -> Result<bool, String> {
        let refusal = format!(
            "The refinement iterations must be a whole number from 1 to {MAX_REFINE_ITERATIONS}."
        );
        let iterations = whole_in(text, 1..=MAX_REFINE_ITERATIONS, &refusal)?;
        if iterations == self.inputs.iterations {
            return Ok(false);
        }
        self.inputs.iterations = iterations;
        Ok(true)
    }
}
