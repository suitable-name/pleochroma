//! The material editor's Gem Data section: the values a user enters for a custom material
//! (Mohs range, toughness range, cleavage, fracture, care and source) as the dialog holds them,
//! their check, and their conversion to and from the stored JSON of a [`CustomGemDataTable`].
//!
//! The fields live in `ViewportModel.gem_data_*`. [`GemDataForm::push`] fills them when the
//! dialog's pre-fill is pushed and [`GemDataForm::read`] reads them when Save runs, so the save
//! callback keeps its signature. No database here.

use crate::{MainWindow, ViewportModel};
use pleochroma_cut_core::material::LibraryMaterial;
use pleochroma_editor::loading::{NumberExprError, eval_number};
use pleochroma_formats::native::{CustomGemDataTable, GEM_TOUGHNESS_WORDS};
use slint::ComponentHandle;

/// The most characters the care note holds.
pub(super) const CARE_LIMIT: usize = 200;

/// The gem data of the dialog's Gem Data section, exactly as typed or chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GemDataForm {
    /// The Mohs "from" field; blank means not recorded.
    pub(super) mohs_from: String,
    /// The Mohs "to" field; blank means the same as "from".
    pub(super) mohs_to: String,
    /// The toughness "from" combo: 0 is "Not recorded", 1 to 6 are the grades weakest first.
    pub(super) toughness_from: i32,
    /// The toughness "to" combo, in the same numbering.
    pub(super) toughness_to: i32,
    /// The cleavage text.
    pub(super) cleavage: String,
    /// The fracture text.
    pub(super) fracture: String,
    /// The care text.
    pub(super) care: String,
    /// The source text.
    pub(super) source: String,
}

/// The Mohs figure typed in `text`: `Ok(None)` for a blank field, an error for anything that is
/// not a number from 1 to 10. Read by `eval_number`: a decimal comma and arithmetic are fine.
fn parse_mohs(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match eval_number(text, None) {
        Ok(value) if (1.0..=10.0).contains(&value) => Ok(Some(value)),
        // "6,5 + 0.5": say what to type, as every number field does.
        Err(error @ NumberExprError::CommaDecimal { .. }) => {
            Err(error.message("Mohs hardness", text))
        }
        _ => Err("The Mohs hardness must be a number from 1 to 10.".to_owned()),
    }
}

/// Why a typed Mohs figure cannot be saved, `None` when it can (a blank field can).
pub(super) fn mohs_problem(text: &str) -> Option<String> {
    parse_mohs(text).err()
}

/// Why a typed care note cannot be saved, `None` when it can: it holds at most [`CARE_LIMIT`]
/// characters, counted without the blanks around it.
pub(super) fn care_problem(text: &str) -> Option<String> {
    (trimmed(text)?.chars().count() > CARE_LIMIT)
        .then(|| format!("The care note can be at most {CARE_LIMIT} characters."))
}

/// The file's toughness word for a combo index (1 to 6), `None` for "Not recorded".
fn toughness_word(index: i32) -> Option<String> {
    let position = usize::try_from(index.checked_sub(1)?).ok()?;
    GEM_TOUGHNESS_WORDS
        .get(position)
        .map(|word| (*word).to_owned())
}

/// The entries of the two toughness combos, by index: "Not recorded", then the grades of the
/// file's words, weakest first, as they are printed everywhere.
pub(super) fn toughness_options() -> Vec<String> {
    let grades = (0_u8..)
        .take(GEM_TOUGHNESS_WORDS.len())
        .filter_map(LibraryMaterial::toughness_from_rank)
        .map(|grade| grade.label().to_owned());
    std::iter::once("Not recorded".to_owned())
        .chain(grades)
        .collect()
}

/// `text` trimmed, `None` when nothing is left.
fn trimmed(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl GemDataForm {
    /// The dialog's current gem data fields.
    pub(super) fn read(ui: &MainWindow) -> Self {
        let model = ui.global::<ViewportModel>();
        Self {
            mohs_from: model.get_gem_data_mohs_from().to_string(),
            mohs_to: model.get_gem_data_mohs_to().to_string(),
            toughness_from: model.get_gem_data_toughness_from(),
            toughness_to: model.get_gem_data_toughness_to(),
            cleavage: model.get_gem_data_cleavage().to_string(),
            fracture: model.get_gem_data_fracture().to_string(),
            care: model.get_gem_data_care().to_string(),
            source: model.get_gem_data_source().to_string(),
        }
    }

    /// Fills the dialog's gem data fields.
    pub(super) fn push(&self, ui: &MainWindow) {
        let model = ui.global::<ViewportModel>();
        model.set_gem_data_mohs_from(self.mohs_from.as_str().into());
        model.set_gem_data_mohs_to(self.mohs_to.as_str().into());
        model.set_gem_data_toughness_from(self.toughness_from);
        model.set_gem_data_toughness_to(self.toughness_to);
        model.set_gem_data_cleavage(self.cleavage.as_str().into());
        model.set_gem_data_fracture(self.fracture.as_str().into());
        model.set_gem_data_care(self.care.as_str().into());
        model.set_gem_data_source(self.source.as_str().into());
    }

    /// The form of a stored table: a value that is not on its scale (a Mohs figure off the
    /// scale, an unknown toughness word) comes back blank, as the file's checked views read
    /// them; a save then keeps it. `None` gives the empty form.
    pub(super) fn from_table(table: Option<&CustomGemDataTable>) -> Self {
        let Some(table) = table else {
            return Self::default();
        };
        let (mohs_from, mohs_to) = table
            .mohs_range()
            .map_or_default(|(from, to)| (from.to_string(), to.to_string()));
        let (toughness_from, toughness_to) = table
            .toughness_ranks()
            .map_or_default(|(from, to)| (i32::from(from) + 1, i32::from(to) + 1));
        Self {
            mohs_from,
            mohs_to,
            toughness_from,
            toughness_to,
            cleavage: table.cleavage.clone().unwrap_or_default(),
            fracture: table.fracture.clone().unwrap_or_default(),
            care: table.care.clone().unwrap_or_default(),
            source: table.source.clone().unwrap_or_default(),
        }
    }

    /// The form of the stored JSON text (the `gem_data_json` column); the empty form for a
    /// missing or unreadable text.
    pub(super) fn from_json(json: Option<&str>) -> Self {
        let table = json.and_then(LibraryMaterial::decode_gem_data);
        Self::from_table(table.as_ref())
    }

    /// The table the form describes: a Mohs field left blank takes the other one's figure (a
    /// single figure is a range of one value), likewise the toughness; blank text is not
    /// recorded. `Ok(None)` when nothing was entered.
    ///
    /// # Errors
    ///
    /// A sentence for a Mohs figure that is not a number from 1 to 10, or a care note over
    /// [`CARE_LIMIT`] characters.
    pub(super) fn to_table(&self) -> Result<Option<CustomGemDataTable>, String> {
        let from = parse_mohs(&self.mohs_from)?;
        let to = parse_mohs(&self.mohs_to)?;
        let mohs = match (from, to) {
            (Some(a), Some(b)) => Some([a, b]),
            (Some(a), None) | (None, Some(a)) => Some([a, a]),
            (None, None) => None,
        };
        let toughness = match (
            toughness_word(self.toughness_from),
            toughness_word(self.toughness_to),
        ) {
            (Some(a), Some(b)) => Some([a, b]),
            (Some(a), None) | (None, Some(a)) => Some([a.clone(), a]),
            (None, None) => None,
        };
        if let Some(problem) = care_problem(&self.care) {
            return Err(problem);
        }
        let care = trimmed(&self.care);
        let table = CustomGemDataTable {
            mohs,
            toughness,
            cleavage: trimmed(&self.cleavage),
            fracture: trimmed(&self.fracture),
            care,
            source: trimmed(&self.source),
            unknown: toml::Table::new(),
        };
        Ok((!table.is_empty()).then_some(table))
    }

    /// The text for `MaterialSaveFields::gem_data_json`: the JSON of [`Self::to_table`], blank
    /// when nothing was entered (which clears the stored data).
    ///
    /// `stored` is the JSON the material holds now. Its keys this build does not read, the
    /// values of fields it could not read, and a value that is not on its scale are written
    /// back with the entered fields, so an edit never drops what a newer build stored. A key
    /// whose field was entered is not kept.
    ///
    /// # Errors
    ///
    /// The sentence [`Self::to_table`] gives.
    pub(super) fn to_json(&self, stored: Option<&str>) -> Result<String, String> {
        Ok(keep_unread_keys(self.to_table()?, stored)
            .and_then(|table| LibraryMaterial::encode_gem_data(&table))
            .unwrap_or_default())
    }
}

/// `table` with the keys of the `stored` JSON that no form field covers (the table's
/// `unknown`), except those whose field `table` holds a value for, and with a stored Mohs range
/// or toughness that is not on its scale, which the form showed blank. `None` when nothing is
/// left.
fn keep_unread_keys(
    table: Option<CustomGemDataTable>,
    stored: Option<&str>,
) -> Option<CustomGemDataTable> {
    let Some(stored) = stored.and_then(LibraryMaterial::decode_gem_data) else {
        return table;
    };
    let mut table = table.unwrap_or_default();
    // A stored figure the form showed blank because it is off the scale or an unknown word.
    if table.mohs.is_none() && stored.mohs_range().is_none() {
        table.mohs = stored.mohs;
    }
    if table.toughness.is_none() && stored.toughness_ranks().is_none() {
        table.toughness.clone_from(&stored.toughness);
    }
    for (key, value) in stored.unknown {
        let entered = match key.as_str() {
            "mohs" => table.mohs.is_some(),
            "toughness" => table.toughness.is_some(),
            "cleavage" => table.cleavage.is_some(),
            "fracture" => table.fracture.is_some(),
            "care" => table.care.is_some(),
            "source" => table.source.is_some(),
            _ => false,
        };
        if !entered {
            table.unknown.insert(key, value);
        }
    }
    (!table.is_empty()).then_some(table)
}

#[cfg(test)]
mod tests {
    use super::{
        CARE_LIMIT, GemDataForm, care_problem, mohs_problem, parse_mohs, toughness_options,
        toughness_word,
    };
    use pleochroma_cut_core::material::LibraryMaterial;
    use pleochroma_formats::native::gem_toughness_rank;

    #[test]
    fn every_toughness_choice_is_the_word_of_its_rank() {
        let options = toughness_options();
        assert_eq!(
            options,
            [
                "Not recorded",
                "Very poor",
                "Poor",
                "Fair",
                "Good",
                "Excellent",
                "Exceptional",
            ]
        );
        for (index, rank) in (1_i32..=6).zip(0_u8..) {
            let shown = &options[usize::try_from(index).expect("a small index")];
            assert_eq!(gem_toughness_rank(shown), Some(rank), "{shown}");
            let stored = toughness_word(index).expect("a grade");
            assert_eq!(gem_toughness_rank(&stored), Some(rank), "{stored}");
        }
        assert_eq!(toughness_word(0), None);
        assert_eq!(toughness_word(7), None);
    }

    fn form_with_care(care: &str) -> GemDataForm {
        GemDataForm {
            care: care.into(),
            ..GemDataForm::default()
        }
    }

    #[test]
    fn figures_the_form_cannot_show_survive_an_edit() {
        for text in [
            r#"{"mohs":[0.5,3]}"#,
            r#"{"toughness":["superb","superb"]}"#,
            r#"{"toughness":["good","superb"]}"#,
            r#"{"mohs":[0.5,3],"toughness":["superb","superb"],"future_key":"kept"}"#,
        ] {
            let mut form = GemDataForm::from_json(Some(text));
            assert_eq!(form.mohs_from, "", "{text}");
            assert_eq!(form.toughness_from, 0, "{text}");
            form.care = "Dry with a cloth".into();
            let json = form.to_json(Some(text)).expect("valid");
            let kept = LibraryMaterial::decode_gem_data(&json).expect("a table");
            let stored = LibraryMaterial::decode_gem_data(text).expect("a table");
            assert_eq!(kept.mohs, stored.mohs, "{text}");
            assert_eq!(kept.toughness, stored.toughness, "{text}");
            assert_eq!(kept.care.as_deref(), Some("Dry with a cloth"));
            assert_eq!(kept.unknown, stored.unknown, "{text}");
        }
    }

    #[test]
    fn an_entered_or_cleared_figure_wins() {
        let decoded = |form: &GemDataForm, stored: &str| {
            LibraryMaterial::decode_gem_data(&form.to_json(Some(stored)).expect("valid"))
        };
        let blank = GemDataForm::default();
        let seven = GemDataForm {
            mohs_from: "7".into(),
            ..GemDataForm::default()
        };
        let table = decoded(&seven, r#"{"mohs":[0.5,3]}"#).expect("a table");
        assert_eq!(table.mohs, Some([7.0, 7.0]));
        assert_eq!(
            decoded(&blank, r#"{"mohs":[7,8]}"#).and_then(|t| t.mohs),
            None
        );
        let good = GemDataForm {
            toughness_from: 4,
            ..GemDataForm::default()
        };
        let table = decoded(&good, r#"{"toughness":["superb","superb"]}"#).expect("a table");
        assert_eq!(table.toughness, Some(["good".to_owned(), "good".to_owned()]));
        assert_eq!(
            decoded(&blank, r#"{"toughness":["good","good"]}"#).and_then(|t| t.toughness),
            None
        );
        let table = decoded(&blank, r#"{"mohs":[0.5,3]}"#).expect("a table");
        assert_eq!(table.mohs, Some([0.5, 3.0]));
        assert_eq!(blank.to_json(None), Ok(String::new()));
        assert_eq!(seven.to_json(Some("not json")), seven.to_json(None));
    }

    #[test]
    fn the_field_and_the_save_count_the_same_characters() {
        let accent_200 = format!("{}e\u{301}", "a".repeat(198));
        let accent_201 = format!("{}e\u{301}", "a".repeat(199));
        let padded = format!("  {} ", "a".repeat(198));
        for (text, fine) in [
            (String::new(), true),
            ("a".repeat(200), true),
            ("a".repeat(201), false),
            (accent_200, true),
            (accent_201, false),
            (padded, true),
        ] {
            assert_eq!(care_problem(&text).is_none(), fine, "{text:?}");
            assert_eq!(form_with_care(&text).to_table().is_ok(), fine, "{text:?}");
        }
        for (text, fine) in [
            ("", true),
            (" ", true),
            ("7", true),
            (" 7 ", true),
            ("1", true),
            ("10", true),
            ("0.99", false),
            ("10.01", false),
            ("11", false),
            ("6,5", true),
            ("NaN", false),
            ("inf", false),
            ("hard", false),
        ] {
            let form = GemDataForm {
                mohs_from: text.into(),
                ..GemDataForm::default()
            };
            assert_eq!(mohs_problem(text).is_none(), fine, "{text:?}");
            assert_eq!(form.to_table().is_ok(), fine, "{text:?}");
        }
    }

    #[test]
    fn a_mohs_figure_reads_a_decimal_comma() {
        let range = || Err("The Mohs hardness must be a number from 1 to 10.".to_owned());
        let mixed = "Mohs hardness '6,5 + 0.5' uses a comma as the decimal mark: type 6.5 + 0.5.";
        let rows: [(&str, Result<Option<f64>, String>); 19] = [
            ("6,5", Ok(Some(6.5))),
            ("6.5", Ok(Some(6.5))),
            (" 6,5 ", Ok(Some(6.5))),
            ("10,0", Ok(Some(10.0))),
            ("13/2", Ok(Some(6.5))),
            ("", Ok(None)),
            ("  ", Ok(None)),
            ("10,01", range()),
            ("0,99", range()),
            ("11", range()),
            ("NaN", range()),
            ("inf", range()),
            ("hard", range()),
            ("6,", range()),
            (",5", range()),
            ("1,2,3", range()),
            ("6,5-7,5", range()),
            ("6,5 + 0.5", Err(mixed.to_owned())),
            ("1", Ok(Some(1.0))),
        ];
        for (text, expected) in rows {
            assert_eq!(parse_mohs(text), expected, "{text:?}");
            assert_eq!(mohs_problem(text), parse_mohs(text).err(), "{text:?}");
        }
        let table = |from: &str, to: &str| {
            GemDataForm {
                mohs_from: from.into(),
                mohs_to: to.into(),
                ..GemDataForm::default()
            }
            .to_table()
            .map(|table| table.and_then(|table| table.mohs))
        };
        assert_eq!(table("6,5", "7,5"), Ok(Some([6.5, 7.5])));
        assert_eq!(table("6,5", ""), Ok(Some([6.5, 6.5])));
        assert_eq!(table("", "6,5"), Ok(Some([6.5, 6.5])));
        assert_eq!(table("6,5", "hard").err(), range().err());
        let json = GemDataForm {
            mohs_from: "6,5".into(),
            mohs_to: "7,5".into(),
            ..GemDataForm::default()
        }
        .to_json(None)
        .expect("valid");
        let form = GemDataForm::from_json(Some(&json));
        assert_eq!((form.mohs_from.as_str(), form.mohs_to.as_str()), ("6.5", "7.5"));
    }

    fn entered() -> GemDataForm {
        GemDataForm {
            mohs_from: "7.5".into(),
            mohs_to: "8".into(),
            toughness_from: 4,
            toughness_to: 5,
            cleavage: " Imperfect basal ".into(),
            fracture: "Conchoidal".into(),
            care: "Avoid sudden temperature changes while dopping.".into(),
            source: "My notes, 2026".into(),
        }
    }

    /// Every field reaches the table, the toughness as the file's words and the text trimmed.
    #[test]
    fn a_full_form_becomes_the_table_of_the_file() {
        let table = entered().to_table().expect("valid").expect("not empty");
        assert_eq!(table.mohs, Some([7.5, 8.0]));
        assert_eq!(
            table.toughness,
            Some(["good".to_owned(), "excellent".to_owned()])
        );
        assert_eq!(table.cleavage.as_deref(), Some("Imperfect basal"));
        assert_eq!(table.fracture.as_deref(), Some("Conchoidal"));
        assert_eq!(table.source.as_deref(), Some("My notes, 2026"));
    }

    /// The table read back gives the form it came from (the toughness through its rank).
    #[test]
    fn a_stored_table_fills_the_form_it_was_made_from() {
        let json = entered().to_json(None).expect("valid");
        let form = GemDataForm::from_json(Some(&json));
        assert_eq!(form.mohs_from, "7.5");
        assert_eq!(form.mohs_to, "8");
        assert_eq!((form.toughness_from, form.toughness_to), (4, 5));
        assert_eq!(form.cleavage, "Imperfect basal");
    }

    /// A blank form stores nothing and clears what was stored (blank JSON text).
    #[test]
    fn a_blank_form_is_blank_text() {
        assert_eq!(GemDataForm::default().to_table(), Ok(None));
        assert_eq!(GemDataForm::default().to_json(None), Ok(String::new()));
        assert_eq!(GemDataForm::from_json(None), GemDataForm::default());
        assert_eq!(
            GemDataForm::from_json(Some("not json")),
            GemDataForm::default()
        );
    }

    /// A key this build does not read survives an edit of the form and a save; a parked value
    /// of a field the form now holds is replaced by the entered one.
    #[test]
    fn keys_a_newer_build_stored_survive_an_edit() {
        let stored = r#"{"mohs":[7.0,8.0],"future_key":"kept","care":{"unreadable":true}}"#;
        let form = GemDataForm {
            mohs_from: "6".into(),
            care: "Dry with a cloth".into(),
            ..GemDataForm::default()
        };
        let json = form.to_json(Some(stored)).expect("valid");
        let table = LibraryMaterial::decode_gem_data(&json).expect("a table");
        assert_eq!(table.mohs, Some([6.0, 6.0]));
        assert_eq!(table.care.as_deref(), Some("Dry with a cloth"));
        assert_eq!(
            table
                .unknown
                .get("future_key")
                .and_then(toml::Value::as_str),
            Some("kept")
        );
        assert!(!table.unknown.contains_key("care"), "the entered note wins");
        // A blank form still keeps what it cannot read.
        let blank = GemDataForm::default().to_json(Some(stored)).expect("valid");
        assert!(blank.contains("future_key"));
    }

    /// One figure is a range of one value; so is one toughness grade.
    #[test]
    fn a_single_end_fills_both_ends() {
        let form = GemDataForm {
            mohs_to: "6.5".into(),
            toughness_from: 3,
            ..GemDataForm::default()
        };
        let table = form.to_table().expect("valid").expect("not empty");
        assert_eq!(table.mohs, Some([6.5, 6.5]));
        assert_eq!(
            table.toughness,
            Some(["fair".to_owned(), "fair".to_owned()])
        );
    }

    /// A Mohs figure off the scale or not a number, and a care note over the limit, refuse the
    /// save with a sentence.
    #[test]
    fn invalid_entries_are_refused() {
        for bad in ["0.5", "11", "hard", "NaN", "6,5 + 0.5"] {
            let form = GemDataForm {
                mohs_from: bad.into(),
                ..GemDataForm::default()
            };
            assert!(form.to_table().is_err(), "{bad}");
        }
        let long = GemDataForm {
            care: "x".repeat(CARE_LIMIT + 1),
            ..GemDataForm::default()
        };
        assert!(long.to_table().is_err());
        let exact = GemDataForm {
            care: "x".repeat(CARE_LIMIT),
            ..GemDataForm::default()
        };
        assert!(exact.to_table().is_ok());
    }
}
