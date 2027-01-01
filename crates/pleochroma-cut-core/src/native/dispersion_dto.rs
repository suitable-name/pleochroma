//! Converts a custom material's dispersion curve between [`DispersionModel`] and the plain
//! number [`DispersionModelDto`] that the design file and the material database store.
//!
//! The format crate does not depend on `pleochroma`, so the conversion lives here. A table the
//! renderer cannot use ([`DispersionModel::validate`]) reads as `None`, and the caller falls
//! back to the refractive index and `n_F - n_C` pair that every custom material carries.

use super::convert::{narrow, stored_f64};
use pleochroma::optics::dispersion::DispersionModel;
use pleochroma_formats::native::DispersionModelDto;

/// The file form of `model`.
///
/// Every coefficient goes through [`stored_f64`], its shortest
/// round-trip decimal, so a file reads `1.0396122` rather than `1.0396122051239014` and
/// [`dispersion_model_from_dto`] gets the identical bits back.
#[must_use]
pub fn dispersion_model_dto(model: &DispersionModel) -> DispersionModelDto {
    match *model {
        DispersionModel::Sellmeier1 { b1, c1 } => DispersionModelDto::Sellmeier1 {
            b1: stored_f64(b1),
            c1: stored_f64(c1),
        },
        DispersionModel::Sellmeier3 { b, c } => DispersionModelDto::Sellmeier3 {
            b: b.map(stored_f64),
            c: c.map(stored_f64),
        },
        DispersionModel::Cauchy { a, b, c } => DispersionModelDto::Cauchy {
            a: stored_f64(a),
            b: stored_f64(b),
            c: stored_f64(c),
        },
    }
}

/// The model `dto` describes, or `None` when [`DispersionModel::validate`] refuses it.
///
/// Refused: a coefficient that is not finite, a resonance inside the visible band, or an
/// index at or below 1.
#[must_use]
pub fn dispersion_model_from_dto(dto: &DispersionModelDto) -> Option<DispersionModel> {
    usable_model(match *dto {
        DispersionModelDto::Sellmeier1 { b1, c1 } => Some(DispersionModel::Sellmeier1 {
            b1: narrow(b1),
            c1: narrow(c1),
        }),
        DispersionModelDto::Sellmeier3 { b, c } => Some(DispersionModel::Sellmeier3 {
            b: b.map(narrow),
            c: c.map(narrow),
        }),
        DispersionModelDto::Cauchy { a, b, c } => Some(DispersionModel::Cauchy {
            a: narrow(a),
            b: narrow(b),
            c: narrow(c),
        }),
        // A model kind a newer format crate adds: this build cannot evaluate it, so it reads
        // as no model and the caller falls back to the index pair.
        _ => None,
    })
}

/// `converted` (the model of a kind this build knows, `None` for a kind it does not) when
/// [`DispersionModel::validate`] accepts it. Pulled out of [`dispersion_model_from_dto`] so the
/// unknown-kind answer is tested without such a kind, which cannot be built outside the format
/// crate.
fn usable_model(converted: Option<DispersionModel>) -> Option<DispersionModel> {
    converted.filter(|model| model.validate().is_ok())
}

/// `model` as the JSON text of a material row's `dispersion_model_json` column, the same
/// table the design file holds, for example `{"kind":"cauchy","a":1.7,"b":0.006,"c":0.0}`.
#[must_use]
pub fn dispersion_model_to_json(model: &DispersionModel) -> String {
    // Plain numbers always serialise; the empty fallback would read back as no model.
    serde_json::to_string(&dispersion_model_dto(model)).unwrap_or_default()
}

/// The file form of the model stored as `json`. `None` for blank text, text that is not a
/// dispersion table, or a table [`dispersion_model_from_dto`] refuses.
#[must_use]
pub fn dispersion_dto_from_json(json: &str) -> Option<DispersionModelDto> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return None;
    }
    let dto = serde_json::from_str::<DispersionModelDto>(trimmed).ok()?;
    dispersion_model_from_dto(&dto).map(|_| dto)
}

/// The model stored as `json`, or `None` wherever [`dispersion_dto_from_json`] gives `None`.
#[must_use]
pub fn dispersion_model_from_json(json: &str) -> Option<DispersionModel> {
    dispersion_dto_from_json(json).and_then(|dto| dispersion_model_from_dto(&dto))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models() -> [DispersionModel; 3] {
        [
            DispersionModel::Sellmeier1 {
                b1: 1.039_612_2,
                c1: 0.006_000_699,
            },
            DispersionModel::Sellmeier3 {
                b: [1.039_612_2, 0.231_792_35, 1.010_469_4],
                c: [0.006_000_699, 0.020_017_914, 103.560_65],
            },
            DispersionModel::Cauchy {
                a: 1.7,
                b: 0.006,
                c: -0.000_01,
            },
        ]
    }

    /// The file form and back gives the identical `f32` bits for every kind, and the
    /// file holds the short decimal, not the widened `f32` digits. It fails if the writer
    /// stopped using the guarded `stored_f64` (a plain `f64::from` writes `1.7000000476837158`).
    #[test]
    fn the_file_form_round_trips_every_kind_bit_for_bit() {
        for model in models() {
            let dto = dispersion_model_dto(&model);
            assert_eq!(dispersion_model_from_dto(&dto), Some(model), "{model:?}");
        }
        assert_eq!(
            dispersion_model_dto(&DispersionModel::Cauchy {
                a: 1.7,
                b: 0.006,
                c: 0.0
            }),
            DispersionModelDto::Cauchy {
                a: 1.7,
                b: 0.006,
                c: 0.0
            }
        );
    }

    /// The JSON form round-trips too, and is the same table the file holds.
    #[test]
    fn the_json_form_round_trips_every_kind() {
        for model in models() {
            let json = dispersion_model_to_json(&model);
            assert!(json.contains("\"kind\""), "{json}");
            assert_eq!(dispersion_model_from_json(&json), Some(model), "{json}");
            assert_eq!(
                dispersion_dto_from_json(&json),
                Some(dispersion_model_dto(&model))
            );
        }
        assert_eq!(
            dispersion_model_to_json(&DispersionModel::Cauchy {
                a: 1.7,
                b: 0.006,
                c: 0.0
            }),
            r#"{"kind":"cauchy","a":1.7,"b":0.006,"c":0.0}"#
        );
    }

    /// Blank, foreign and unusable JSON all read as "no model", never a half-built one.
    #[test]
    fn unusable_json_reads_as_no_model() {
        for json in [
            "",
            "   ",
            "not json",
            "{}",
            r#"{"kind":"tabulated"}"#,
            r#"{"kind":"cauchy","a":1.7}"#,
            r#"{"kind":"sellmeier1","b1":1.0,"c1":0.36}"#,
            r#"{"kind":"cauchy","a":0.5,"b":0.0,"c":0.0}"#,
        ] {
            assert_eq!(dispersion_model_from_json(json), None, "{json}");
            assert_eq!(dispersion_dto_from_json(json), None, "{json}");
        }
    }

    /// A model kind this build does not know converts to `None`, so the caller falls back
    /// to the index pair; a known, valid kind passes through unchanged.
    #[test]
    fn an_unknown_model_kind_reads_as_no_model() {
        assert_eq!(usable_model(None), None);
        for model in models() {
            assert_eq!(usable_model(Some(model)), Some(model), "{model:?}");
        }
        let resonant = DispersionModel::Sellmeier1 { b1: 1.0, c1: 0.36 };
        assert_eq!(usable_model(Some(resonant)), None);
    }

    /// A file table that fails validation (a resonance at 600 nm) does not become a model.
    #[test]
    fn an_invalid_table_is_refused() {
        let dto = DispersionModelDto::Sellmeier1 { b1: 1.0, c1: 0.36 };
        assert_eq!(dispersion_model_from_dto(&dto), None);
    }
}
