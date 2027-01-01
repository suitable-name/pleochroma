//! The saved color variants in `IndexedDB`, the browser counterpart of the desktop vault's
//! `material_color_variants` table.
//!
//! One object store (`color_variants`, created by the version 3 upgrade in [`super::idb`]),
//! keyed by the variant key (`user.<uuid>`), with one record per saved variant:
//!
//! | field | value |
//! |---|---|
//! | `key` | the variant key (also the store key) |
//! | `material_name` | the material it belongs to |
//! | `label` | the display label |
//! | `version` | `RECORD_VERSION` |
//! | `variant_json` | `{"unit","reference_path_mm","absorption"}`, the desktop vault's JSON |
//! | `created_ms`, `updated_ms` | `Date.now()` of the first and the latest write |
//!
//! The record shape, the JSON and the checks are `pleochroma_web_core::design_color`
//! (native-tested). This module only moves them in and out of the store. Each function
//! opens the database for the call, resolves when its transaction has completed, and
//! reports a failure as `Err(String)` for the caller to log. Nothing here touches the
//! autosave or the library stores.

use super::{
    LocalFuture,
    idb::{STORE_COLOR_VARIANTS, with_db},
};
use crate::platform::{self, Key, Mode, Value};
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_web_core::design_color::{
    ColorVariantRecord, record_for, user_key, variant_from_record,
};

/// What [`list`] read.
#[derive(Debug, Clone, Default)]
pub struct SavedColors {
    /// Every readable saved variant, in key order.
    pub variants: Vec<ColorVariant>,
    /// One message per record this build cannot read (a newer version, damaged JSON). Such
    /// records are skipped, not deleted.
    pub skipped: Vec<String>,
}

/// A fresh key for a variant that has none yet (`user.<uuid v4>`).
#[must_use]
pub fn fresh_key() -> String {
    user_key(platform::random_bytes())
}

/// A string field of a stored record.
fn field_string(record: &Value, name: &str) -> Option<String> {
    record.field(name)?.as_text().map(str::to_owned)
}

/// A number field of a stored record.
fn field_number(record: &Value, name: &str) -> Option<f64> {
    record.field(name)?.as_number()
}

/// The record as stored. `created_ms` is the first write's time, passed in by the caller.
fn record_value(record: &ColorVariantRecord, created_ms: f64, updated_ms: f64) -> Value {
    let text = |name: &str, value: &str| (name.to_owned(), Value::Text(value.to_owned()));
    let number = |name: &str, value: f64| (name.to_owned(), Value::Number(value));
    Value::Record(vec![
        text("key", &record.key),
        text("material_name", &record.material_name),
        text("label", &record.label),
        number("version", f64::from(record.version)),
        text("variant_json", &record.variant_json),
        number("created_ms", created_ms),
        number("updated_ms", updated_ms),
    ])
}

/// The record in a stored value; `Err` names what is missing.
fn record_from_value(value: &Value) -> Result<ColorVariantRecord, String> {
    let text = |name: &str| {
        field_string(value, name)
            .ok_or_else(|| format!("a saved color record has no '{name}' field"))
    };
    let version = field_number(value, "version")
        .filter(|v| v.is_finite() && *v >= 0.0 && *v <= f64::from(u32::MAX))
        .ok_or_else(|| "a saved color record has no version".to_owned())?;
    let version = pleochroma::cast::f64_to_u32(version);
    Ok(ColorVariantRecord {
        key: text("key")?,
        material_name: text("material_name")?,
        label: text("label")?,
        version,
        variant_json: text("variant_json")?,
    })
}

/// Every saved variant that can be read, plus a message for each record that cannot.
///
/// # Errors
///
/// `IndexedDB` is unavailable or the read failed.
pub fn list() -> LocalFuture<'static, Result<SavedColors, String>> {
    Box::pin(async {
        let values = with_db(|db| async move {
            let tx = db.transaction(&[STORE_COLOR_VARIANTS], Mode::Read)?;
            tx.store(STORE_COLOR_VARIANTS)?.get_all(None).await
        })
        .await?;
        let mut saved = SavedColors::default();
        for value in &values {
            match record_from_value(value).and_then(|record| variant_from_record(&record)) {
                Ok(variant) => saved.variants.push(variant),
                Err(sentence) => saved.skipped.push(sentence),
            }
        }
        Ok(saved)
    })
}

/// Writes `variant`, replacing the record under its key. The first write's `created_ms` is kept.
///
/// # Errors
///
/// The variant is invalid (`design_color::record_for`: a blank name, a key without the
/// `user.` prefix, a non-finite number), `IndexedDB` is unavailable, or the write failed
/// (quota included).
pub fn save(variant: &ColorVariant) -> LocalFuture<'_, Result<(), String>> {
    Box::pin(async move {
        let record = record_for(variant)?;
        with_db(|db| async move {
            let tx = db.transaction(&[STORE_COLOR_VARIANTS], Mode::Write)?;
            let colors = tx.store(STORE_COLOR_VARIANTS)?;
            let key = Key::Text(record.key.clone());
            let now = platform::epoch_ms();
            let created = colors
                .get(&key)
                .await?
                .and_then(|earlier| field_number(&earlier, "created_ms"))
                .unwrap_or(now);
            colors.put(record_value(&record, created, now), &key)?;
            tx.done().await
        })
        .await
    })
}
