//! [`Value`] and [`Key`] as `IndexedDB` holds them (the record shapes are listed in
//! `db`'s module doc).

use js_sys::{Array, Object, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};

use super::js_text;
use crate::platform::{Key, Value};

/// The stored form of `value`.
pub(super) fn to_js(value: Value) -> Result<JsValue, String> {
    Ok(match value {
        Value::Text(text) => JsValue::from_str(&text),
        Value::Number(number) => JsValue::from_f64(number),
        Value::Bool(flag) => JsValue::from_bool(flag),
        Value::Bytes(bytes) => Uint8Array::from(bytes.as_slice()).into(),
        Value::List(values) => {
            let array = Array::new();
            for item in values {
                array.push(&to_js(item)?);
            }
            array.into()
        }
        Value::Record(fields) => {
            let object = Object::new();
            for (name, item) in fields {
                Reflect::set(&object, &JsValue::from_str(&name), &to_js(item)?)
                    .map_err(|error| js_text(&error))?;
            }
            object.into()
        }
        Value::Nothing => JsValue::NULL,
    })
}

/// What a stored value holds. A field a record lacks stays lacking; a kind the app never
/// stores (a date, a buffer of another type) reads as [`Value::Nothing`].
pub(super) fn from_js(value: &JsValue) -> Value {
    if value.is_undefined() || value.is_null() {
        return Value::Nothing;
    }
    if let Some(text) = value.as_string() {
        return Value::Text(text);
    }
    if let Some(number) = value.as_f64() {
        return Value::Number(number);
    }
    if let Some(flag) = value.as_bool() {
        return Value::Bool(flag);
    }
    if let Some(bytes) = value.dyn_ref::<Uint8Array>() {
        return Value::Bytes(bytes.to_vec());
    }
    if Array::is_array(value) {
        return Value::List(
            Array::from(value)
                .iter()
                .map(|item| from_js(&item))
                .collect(),
        );
    }
    let Some(object) = value.dyn_ref::<Object>() else {
        return Value::Nothing;
    };
    Value::Record(
        Object::keys(object)
            .iter()
            .filter_map(|name| {
                let field = Reflect::get(object, &name).ok()?;
                Some((name.as_string()?, from_js(&field)))
            })
            .collect(),
    )
}

/// The stored form of `key`.
pub(super) fn key_to_js(key: &Key) -> JsValue {
    match key {
        Key::Text(text) => JsValue::from_str(text),
        Key::Number(number) => JsValue::from_f64(*number),
    }
}

/// A stored key. A kind the app never stores reads as a number that is no number, so that a
/// list of keys keeps its positions.
pub(super) fn key_from_js(value: &JsValue) -> Key {
    value.as_string().map_or_else(
        || Key::Number(value.as_f64().unwrap_or(f64::NAN)),
        Key::Text,
    )
}
