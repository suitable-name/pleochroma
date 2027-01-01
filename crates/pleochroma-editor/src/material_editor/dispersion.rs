//! The Gem Material Editor's Refractive Index Curve section: a custom material's
//! refractive-index curve typed as Sellmeier or Cauchy coefficients instead of a refractive
//! index and one `n_F - n_C` number.
//!
//! Everything the section shows is computed here from the typed text ([`Readout::new`]): the
//! labels and examples of the fields, parsing and validation (`DispersionModel::validate`),
//! warnings, the live `n_d` / `n_F` / `n_C` / `n_F - n_C` / Abbe readout and the curve all
//! come back as one [`Readout`]. The model labels ([`KIND_LABELS`]) and the formula lines
//! ([`formula`]) are constants here, so every front end draws the same texts; each dialog
//! hands the data to Slint through its own glue.
//!
//! The stored form is the JSON of `DispersionModelDto` (`pleochroma_cut_core::native`), the
//! same table the design file carries.

use pleochroma::optics::{dispersion::DispersionModel, materials::GemMaterial};
use pleochroma_cut_core::{
    material::{PerAxisDispersion, per_axis_dispersion_of_material},
    native::{dispersion_model_from_json, dispersion_model_to_json},
};

use crate::material_reference::curves::index_curve_path_fitted;

/// The most coefficient fields any model has: a three-term Sellmeier's B1-B3 and C1-C3.
pub const FIELD_COUNT: usize = 6;

/// The first entry of the "Copy from" combo, before any built-in material.
pub const COPY_PROMPT: &str = "Copy from a built-in...";
/// Shown in place of a readout that does not exist yet (an em dash).
pub const NONE_TEXT: &str = "\u{2014}";
/// The hint shown while no coefficient has been typed.
pub const EMPTY_HINT: &str =
    "Type the coefficients from a published fit, or copy them from a built-in material to start.";

/// The labels of the model families the section offers, in the order of the model combo.
pub const KIND_LABELS: [&str; 3] = ["Sellmeier, 1 Term", "Sellmeier, 3 Terms", "Cauchy"];

/// The model families the section offers, in the order of the dialog's model combo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    /// One Sellmeier term.
    Sellmeier1,
    /// Three Sellmeier terms.
    Sellmeier3,
    /// A Cauchy fit.
    Cauchy,
}

impl ModelKind {
    /// Every kind, in combo order.
    pub const ALL: [Self; 3] = [Self::Sellmeier1, Self::Sellmeier3, Self::Cauchy];

    /// The kind at a model-combo index, or `None` for an index outside the combo.
    #[must_use]
    pub fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
    }

    /// The model-combo index of this kind.
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Sellmeier1 => 0,
            Self::Sellmeier3 => 1,
            Self::Cauchy => 2,
        }
    }

    /// The kind of `model`.
    #[must_use]
    pub const fn of(model: &DispersionModel) -> Self {
        match model {
            DispersionModel::Sellmeier1 { .. } => Self::Sellmeier1,
            DispersionModel::Sellmeier3 { .. } => Self::Sellmeier3,
            DispersionModel::Cauchy { .. } => Self::Cauchy,
        }
    }

    /// The label of each coefficient field, with its unit, in field order. The number of
    /// labels is the number of fields this kind needs.
    #[must_use]
    pub const fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Sellmeier1 => &["B1", "C1 (\u{b5}m\u{b2})"],
            Self::Sellmeier3 => &[
                "B1",
                "B2",
                "B3",
                "C1 (\u{b5}m\u{b2})",
                "C2 (\u{b5}m\u{b2})",
                "C3 (\u{b5}m\u{b2})",
            ],
            Self::Cauchy => &["A", "B (\u{b5}m\u{b2})", "C (\u{b5}m\u{2074})"],
        }
    }

    /// An example value for each field, shown greyed while the field is empty. Real fits
    /// (N-BK7 glass for Sellmeier, a typical glass for Cauchy), so the format is clear.
    #[must_use]
    pub const fn placeholders(self) -> &'static [&'static str] {
        match self {
            Self::Sellmeier1 => &["1.03961212", "0.00600069867"],
            Self::Sellmeier3 => &[
                "1.03961212",
                "0.231792344",
                "1.01046945",
                "0.00600069867",
                "0.0200179144",
                "103.560653",
            ],
            Self::Cauchy => &["1.5046", "0.0042", "0"],
        }
    }

    /// How many coefficient fields this kind uses.
    #[must_use]
    pub const fn field_count(self) -> usize {
        self.labels().len()
    }
}

/// The formula line the section shows for `kind`: the equation its coefficients belong to.
#[must_use]
pub const fn formula(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Sellmeier1 => {
            "n\u{b2} = 1 + B1\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C1), with the wavelength \u{3bb} in \u{b5}m."
        }
        ModelKind::Sellmeier3 => {
            "n\u{b2} = 1 + B1\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C1) + B2\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C2) + B3\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C3), with the wavelength \u{3bb} in \u{b5}m."
        }
        ModelKind::Cauchy => {
            "n = A + B/\u{3bb}\u{b2} + C/\u{3bb}\u{2074}, with the wavelength \u{3bb} in \u{b5}m."
        }
    }
}

/// The coefficients of `model` in field order ([`ModelKind::labels`]).
#[must_use]
pub fn coefficients(model: &DispersionModel) -> Vec<f32> {
    match *model {
        DispersionModel::Sellmeier1 { b1, c1 } => vec![b1, c1],
        DispersionModel::Sellmeier3 { b, c } => vec![b[0], b[1], b[2], c[0], c[1], c[2]],
        DispersionModel::Cauchy { a, b, c } => vec![a, b, c],
    }
}

/// `value` as the shortest text that reads back as the identical `f32`, so copying a built-in
/// material's coefficients and saving them again changes nothing.
fn format_coefficient(value: f32) -> String {
    value.to_string()
}

/// The coefficients of `model` as field text, in field order.
#[must_use]
pub fn coefficient_texts(model: &DispersionModel) -> Vec<String> {
    coefficients(model)
        .into_iter()
        .map(format_coefficient)
        .collect()
}

/// The model of `kind` with these coefficients (a missing value reads as 0).
fn model_from_values(kind: ModelKind, values: &[f32]) -> DispersionModel {
    let at = |i: usize| values.get(i).copied().unwrap_or(0.0);
    match kind {
        ModelKind::Sellmeier1 => DispersionModel::Sellmeier1 {
            b1: at(0),
            c1: at(1),
        },
        ModelKind::Sellmeier3 => DispersionModel::Sellmeier3 {
            b: [at(0), at(1), at(2)],
            c: [at(3), at(4), at(5)],
        },
        ModelKind::Cauchy => DispersionModel::Cauchy {
            a: at(0),
            b: at(1),
            c: at(2),
        },
    }
}

/// Why one coefficient field could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldProblem {
    /// Nothing typed.
    Blank,
    /// Not a finite number.
    NotANumber,
}

/// Reads one coefficient field. A comma is a decimal comma when there is no point, so
/// `1,5` is 1.5; anything else that is not a finite number is refused.
///
/// # Errors
///
/// [`FieldProblem::Blank`] for empty text, [`FieldProblem::NotANumber`] for anything that is
/// not a finite number (`abc`, `NaN`, `1e999`, `1,000.5`).
pub fn parse_coefficient(text: &str) -> Result<f32, FieldProblem> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(FieldProblem::Blank);
    }
    let normalised = if trimmed.contains(',') && !trimmed.contains('.') {
        trimmed.replace(',', ".")
    } else {
        trimmed.to_string()
    };
    normalised
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or(FieldProblem::NotANumber)
}

/// The plain-words message for a field that could not be read.
fn problem_message(label: &str, text: &str, problem: FieldProblem) -> String {
    match problem {
        FieldProblem::Blank => {
            let name = label.split(" (").next().unwrap_or(label);
            format!("Enter a number for {name}.")
        }
        FieldProblem::NotANumber => {
            let typed = text.trim();
            format!(
                "'{typed}' is not a number. Use digits and a decimal point, for example 0.0042."
            )
        }
    }
}

/// Everything the Refractive Index Curve section shows for one model kind and one set of
/// typed coefficients.
///
/// That is the field labels and messages, the validation result, the warnings, the live
/// readout and the curve, plus the JSON to store when the model is usable.
#[derive(Debug, Clone, PartialEq)]
pub struct Readout {
    /// The model can be saved: every field is a number and the curve passes
    /// `DispersionModel::validate_for_saving`.
    pub valid: bool,
    /// One label per coefficient field, with its unit.
    pub labels: Vec<String>,
    /// One example value per coefficient field.
    pub placeholders: Vec<String>,
    /// One message per coefficient field, empty when the field is fine.
    pub field_errors: Vec<String>,
    /// A neutral hint, shown while nothing has been typed.
    pub hint: String,
    /// A problem with the curve as a whole (`DispersionError`), empty when there is none.
    pub model_error: String,
    /// Things worth a second look in a usable model.
    pub warnings: Vec<String>,
    /// `n_d`, the index at the sodium D line, as text.
    pub n_d: String,
    /// `n_F`, the index at the blue F line, as text.
    pub n_f: String,
    /// `n_C`, the index at the red C line, as text.
    pub n_c: String,
    /// `n_F - n_C` as text.
    pub delta: String,
    /// The Abbe number as text.
    pub abbe: String,
    /// `n_d` as a number (0 while the model is not usable).
    pub n_d_value: f32,
    /// `n_F - n_C` as a number (0 while the model is not usable).
    pub delta_value: f32,
    /// The curve as SVG path data in a 0..100 square, highest index at the top; empty while
    /// the model is not usable.
    pub curve: String,
    /// The index at the top edge of the plot, as text.
    pub curve_top: String,
    /// The index at the bottom edge of the plot, as text.
    pub curve_bottom: String,
    /// The model as the JSON the material database stores; empty while it is not usable.
    pub model_json: String,
}

impl Readout {
    /// An empty readout for `kind`: labels and examples filled in, nothing typed.
    fn empty(kind: ModelKind) -> Self {
        let owned = |items: &[&str]| {
            items
                .iter()
                .map(|item| (*item).to_owned())
                .collect::<Vec<_>>()
        };
        Self {
            valid: false,
            labels: owned(kind.labels()),
            placeholders: owned(kind.placeholders()),
            field_errors: vec![String::new(); kind.field_count()],
            hint: String::new(),
            model_error: String::new(),
            warnings: Vec::new(),
            n_d: NONE_TEXT.to_string(),
            n_f: NONE_TEXT.to_string(),
            n_c: NONE_TEXT.to_string(),
            delta: NONE_TEXT.to_string(),
            abbe: NONE_TEXT.to_string(),
            n_d_value: 0.0,
            delta_value: 0.0,
            curve: String::new(),
            curve_top: String::new(),
            curve_bottom: String::new(),
            model_json: String::new(),
        }
    }

    /// Reads `texts` (field order, missing ones blank) as a model of `kind` and works out
    /// everything the section shows for it.
    #[must_use]
    pub fn new(kind: ModelKind, texts: &[String]) -> Self {
        let mut readout = Self::empty(kind);
        let text_at = |i: usize| texts.get(i).map_or("", String::as_str);
        let labels = kind.labels();

        if (0..labels.len()).all(|i| text_at(i).trim().is_empty()) {
            readout.hint = EMPTY_HINT.to_string();
            return readout;
        }

        let mut values = Vec::with_capacity(labels.len());
        let mut complete = true;
        for (i, label) in labels.iter().enumerate() {
            match parse_coefficient(text_at(i)) {
                Ok(value) => values.push(value),
                Err(problem) => {
                    complete = false;
                    readout.field_errors[i] = problem_message(label, text_at(i), problem);
                    values.push(0.0);
                }
            }
        }
        if !complete {
            return readout;
        }

        let model = model_from_values(kind, &values);
        if let Err(error) = model.validate_for_saving() {
            readout.model_error = error.to_string();
            return readout;
        }
        readout.fill_from(&model);
        readout
    }

    /// Fills the readout, curve, warnings and JSON from a model that passed validation.
    fn fill_from(&mut self, model: &DispersionModel) {
        self.valid = true;
        self.n_d = format!("{:.4}", model.n_d());
        self.n_f = format!("{:.4}", model.n_f());
        self.n_c = format!("{:.4}", model.n_c());
        self.delta = format!("{:.4}", model.delta_f_c());
        self.abbe = model
            .abbe_number()
            .map_or_else(|| NONE_TEXT.to_string(), |abbe| format!("{abbe:.1}"));
        self.n_d_value = model.n_d();
        self.delta_value = model.delta_f_c();
        self.warnings = warning_texts(model);
        let fitted = index_curve_path_fitted(model);
        self.curve = fitted.path;
        self.curve_top = format!("{:.4}", fitted.top);
        self.curve_bottom = format!("{:.4}", fitted.bottom);
        self.model_json = dispersion_model_to_json(model);
    }
}

/// The amber lines for a usable model, in plain words.
fn warning_texts(model: &DispersionModel) -> Vec<String> {
    let warnings = model.warnings();
    let mut texts = Vec::new();
    if warnings.anomalous {
        texts.push(
            "The index rises with wavelength somewhere between 380 and 780 nm. Real gems fall \
             from violet to red, so check the signs of the coefficients."
                .to_string(),
        );
    }
    if warnings.abbe_out_of_range
        && let Some(abbe) = model.abbe_number()
    {
        texts.push(format!(
            "The Abbe number is {abbe:.1}. Gem materials sit between about 5 and 120, so check \
             the coefficients."
        ));
    }
    if warnings.no_dispersion {
        texts.push(
            "The index is the same at the blue (F) and red (C) lines, so the stone will show \
             no fire."
                .to_string(),
        );
    }
    texts
}

/// The built-in materials whose curve, as `curve` reads it, is a model of `kind` that passes
/// validation.
fn copy_sources(
    kind: ModelKind,
    curve: impl Fn(&GemMaterial) -> Option<DispersionModel>,
) -> Vec<(&'static str, DispersionModel)> {
    GemMaterial::built_in()
        .iter()
        .filter_map(|material| Some((material.name.as_str(), curve(material)?)))
        .filter(|(_, model)| ModelKind::of(model) == kind && model.validate().is_ok())
        .collect()
}

/// The prompt, then the names; empty without a source, which hides the list.
fn options_of(sources: &[(&'static str, DispersionModel)]) -> Vec<String> {
    if sources.is_empty() {
        return Vec::new();
    }
    std::iter::once(COPY_PROMPT)
        .chain(sources.iter().map(|(name, _)| *name))
        .map(str::to_owned)
        .collect()
}

/// The coefficient texts of the source called `name`; empty for the prompt and for a stranger.
fn texts_of(sources: &[(&'static str, DispersionModel)], name: &str) -> Vec<String> {
    sources
        .iter()
        .find(|(source, _)| *source == name)
        .map_or_default(|(_, model)| coefficient_texts(model))
}

/// The entries of the "Copy from" combo for `kind`: a prompt first, then each built-in
/// material with a model of that kind.
///
/// Empty when there is none (no built-in uses a one-term Sellmeier), which hides the combo.
#[must_use]
pub fn copy_options(kind: ModelKind) -> Vec<String> {
    options_of(&copy_sources(kind, |material| Some(material.dispersion)))
}

/// The coefficient text of the built-in material `name`, in field order; empty for the
/// prompt entry or a name that is not an option for `kind`.
#[must_use]
pub fn copied_texts(kind: ModelKind, name: &str) -> Vec<String> {
    texts_of(
        &copy_sources(kind, |material| Some(material.dispersion)),
        name,
    )
}

/// The rays whose curve a per-axis section can copy from a built-in material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisRay {
    /// The extraordinary ray of a uniaxial material.
    Extraordinary,
    /// The `n_alpha` ray of a biaxial material.
    Alpha,
    /// The `n_gamma` ray of a biaxial material.
    Gamma,
}

impl AxisRay {
    /// The ray of a dialog's number: 0 extraordinary, 1 alpha, 2 gamma; `None` for any other.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Extraordinary),
            1 => Some(Self::Alpha),
            2 => Some(Self::Gamma),
            _ => None,
        }
    }

    /// `material`'s own curve for this ray; `None` when it has none.
    fn curve_of(self, material: &GemMaterial) -> Option<DispersionModel> {
        match (self, per_axis_dispersion_of_material(material)?) {
            (Self::Extraordinary, PerAxisDispersion::Uniaxial(e)) => Some(e),
            (Self::Alpha, PerAxisDispersion::Biaxial([alpha, _])) => Some(alpha),
            (Self::Gamma, PerAxisDispersion::Biaxial([_, gamma])) => Some(gamma),
            _ => None,
        }
    }
}

/// The entries of the "Copy From" list of `ray` for `kind`: a prompt first, then each built-in
/// material with a curve of that kind for the ray; empty when there is none.
#[must_use]
pub fn axis_copy_options(ray: AxisRay, kind: ModelKind) -> Vec<String> {
    options_of(&copy_sources(kind, |material| ray.curve_of(material)))
}

/// The coefficient text of the curve of `ray` of the built-in material `name`, in field order;
/// empty for the prompt entry or a name that is not an option.
#[must_use]
pub fn axis_copied_texts(ray: AxisRay, kind: ModelKind, name: &str) -> Vec<String> {
    texts_of(
        &copy_sources(kind, |material| ray.curve_of(material)),
        name,
    )
}

/// The Cauchy coefficients, as field text, that reproduce a refractive index and an
/// `n_F - n_C` figure: the curve the simple mode builds, as a starting point for editing.
#[must_use]
pub fn cauchy_seed_texts(refractive_index: f32, dispersion: f32) -> Vec<String> {
    let seed = GemMaterial::new_custom("seed", refractive_index, dispersion, 0.0, [0.0; 3]);
    coefficient_texts(&seed.dispersion)
}

/// What the section hands the save for `texts` (field order, missing ones blank), typed as
/// `kind` in `mode`.
///
/// That is the dispersion-model JSON to store (`None` in the Simple mode or while the typed
/// model is unusable) and whether that unusable model blocks Save.
#[must_use]
pub fn coefficients_state(mode: i32, kind: ModelKind, texts: &[String]) -> (Option<String>, bool) {
    if mode != 1 {
        return (None, false);
    }
    let readout = Readout::new(kind, texts);
    if readout.valid {
        (Some(readout.model_json), false)
    } else {
        (None, true)
    }
}

/// The model the dialog hands the save, from the JSON its Refractive Index Curve section
/// produced.
///
/// # Errors
///
/// A message for the toast when the text is not blank but is not a usable model. Blank text
/// is `Ok(None)`: the simple refractive-index path.
pub fn model_from_save_json(json: &str) -> Result<Option<DispersionModel>, String> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    dispersion_model_from_json(trimmed)
        .filter(|model| model.validate_for_saving().is_ok())
        .map(Some)
        .ok_or_else(|| {
            "The dispersion coefficients cannot be used. Check the Dispersion section and try \
             again."
                .to_string()
        })
}

/// What the dialog's Refractive Index Curve section starts from when it opens on a stored
/// material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefill {
    /// 0 for the simple mode, 1 for coefficients.
    pub mode: i32,
    /// The model-combo index.
    pub kind: i32,
    /// [`FIELD_COUNT`] field texts, blank where the model has no such coefficient.
    pub texts: Vec<String>,
}

/// The prefill for a stored row's model (`None` for a row on the plain path).
#[must_use]
pub fn prefill_for(model: Option<&DispersionModel>) -> Prefill {
    model.map_or_else(
        || Prefill {
            mode: 0,
            kind: ModelKind::Cauchy.index(),
            texts: vec![String::new(); FIELD_COUNT],
        },
        |model| {
            let mut texts = coefficient_texts(model);
            texts.resize(FIELD_COUNT, String::new());
            Prefill {
                mode: 1,
                kind: ModelKind::of(model).index(),
                texts,
            }
        },
    )
}

/// Whether coefficient texts typed earlier may be shown again.
///
/// That is when something is typed, and the dialog's plain numbers `now` are, bit for bit, the
/// ones the texts were left with. An empty `left_at` means they were never left by the cutter (a
/// template or a host crystal replaced the numbers).
#[must_use]
pub fn texts_still_fit(texts: &[String], left_at: &[f32], now: &[f32]) -> bool {
    let bits = |numbers: &[f32]| {
        numbers
            .iter()
            .map(|number| number.to_bits())
            .collect::<Vec<_>>()
    };
    texts.iter().any(|text| !text.trim().is_empty())
        && !left_at.is_empty()
        && bits(left_at) == bits(now)
}

/// How many curves of the Gem Material Editor are typed as coefficients: the main one (0) and
/// the two per-axis ones (1 and 2).
pub const TYPED_CURVES: usize = 3;

/// What the model lists of one dialog keep while it is open.
///
/// That is, for each typed curve, the coefficient texts of each model kind, and the kind the
/// fields of the curve belong to now. The same number means something else in each equation, so
/// texts are never shown under another kind; they wait until the list comes back to theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindTexts {
    kept: [[Vec<String>; 3]; TYPED_CURVES],
    shown: [ModelKind; TYPED_CURVES],
}

impl Default for KindTexts {
    /// Nothing kept, every curve on Cauchy: the kind an empty section starts with.
    fn default() -> Self {
        Self {
            kept: Default::default(),
            shown: [ModelKind::Cauchy; TYPED_CURVES],
        }
    }
}

/// The place of `kind` in the kept texts of a curve, in the order of [`ModelKind::ALL`].
const fn slot(kind: ModelKind) -> usize {
    match kind {
        ModelKind::Sellmeier1 => 0,
        ModelKind::Sellmeier3 => 1,
        ModelKind::Cauchy => 2,
    }
}

impl KindTexts {
    /// The texts the fields of `curve` show after its model list picked `to`; `fields` are the
    /// texts at the pick.
    #[must_use]
    pub fn switch(&mut self, curve: usize, to: ModelKind, fields: &[String]) -> Vec<String> {
        let Some(&from) = self.shown.get(curve) else {
            return fields.to_vec();
        };
        if from == to {
            return fields.to_vec();
        }
        self.kept[curve][slot(from)] = fields.to_vec();
        self.shown[curve] = to;
        let mut texts = self.kept[curve][slot(to)].clone();
        texts.resize(FIELD_COUNT, String::new());
        texts
    }

    /// The fields of `curve` were filled from somewhere else (an opening, a seed, an undo) and
    /// belong to `kind` now: what its other kinds kept goes.
    pub fn refilled(&mut self, curve: usize, kind: ModelKind) {
        let Some(shown) = self.shown.get_mut(curve) else {
            return;
        };
        *shown = kind;
        self.kept[curve] = Default::default();
    }
}

#[cfg(test)]
mod tests;
