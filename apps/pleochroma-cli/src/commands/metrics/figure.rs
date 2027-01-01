//! One figure of the report and its text, JSON and CSV forms.

use crate::format::{PERCENT_DECIMALS, fixed, fixed_or_na, json_optional};
use serde_json::Value;

/// What one figure reads as.
pub(super) enum Reading {
    /// A whole number.
    Count(usize),
    /// A measurement with a fixed number of decimals; `None` when it cannot be read off this
    /// stone (a design with no girdle has no girdle thickness).
    Number { value: Option<f64>, decimals: usize },
    /// A word of a fixed list; `None` when there is none.
    Word(Option<&'static str>),
}

/// One figure of the report.
pub(super) struct Figure {
    /// The group it is printed under.
    pub(super) group: &'static str,
    /// The JSON key and the CSV column.
    pub(super) key: &'static str,
    /// The text label.
    pub(super) label: &'static str,
    /// The unit printed after the value in text (`%`, or nothing).
    pub(super) unit: &'static str,
    /// The value.
    pub(super) reading: Reading,
}

impl Figure {
    pub(super) const fn percent(
        group: &'static str,
        key: &'static str,
        label: &'static str,
        value: Option<f64>,
    ) -> Self {
        Self {
            group,
            key,
            label,
            unit: "%",
            reading: Reading::Number {
                value,
                decimals: PERCENT_DECIMALS,
            },
        }
    }

    pub(super) const fn plain(
        group: &'static str,
        key: &'static str,
        label: &'static str,
        value: Option<f64>,
    ) -> Self {
        Self {
            unit: "",
            ..Self::percent(group, key, label, value)
        }
    }

    pub(super) const fn count(
        group: &'static str,
        key: &'static str,
        label: &'static str,
        value: usize,
    ) -> Self {
        Self {
            group,
            key,
            label,
            unit: "",
            reading: Reading::Count(value),
        }
    }

    pub(super) const fn word(
        group: &'static str,
        key: &'static str,
        label: &'static str,
        value: Option<&'static str>,
    ) -> Self {
        Self {
            group,
            key,
            label,
            unit: "",
            reading: Reading::Word(value),
        }
    }

    /// The value as text, without its unit.
    pub(super) fn value_text(&self) -> String {
        match &self.reading {
            Reading::Count(count) => count.to_string(),
            Reading::Number { value, decimals } => fixed_or_na(*value, *decimals),
            Reading::Word(word) => word.unwrap_or("n/a").to_owned(),
        }
    }

    /// The value and its unit, as the text report prints them.
    pub(super) fn text(&self) -> String {
        if self.unit.is_empty() {
            self.value_text()
        } else {
            format!("{} {}", self.value_text(), self.unit)
        }
    }

    pub(super) fn json(&self) -> Value {
        match &self.reading {
            Reading::Count(count) => Value::from(*count),
            Reading::Number { value, decimals } => {
                json_optional(*value, i32::try_from(*decimals).unwrap_or(2))
            }
            Reading::Word(word) => word.map_or(Value::Null, Value::from),
        }
    }

    pub(super) fn csv(&self) -> String {
        match &self.reading {
            Reading::Count(count) => count.to_string(),
            Reading::Number { value, decimals } => {
                value.map_or_else(String::new, |v| fixed(v, *decimals))
            }
            Reading::Word(word) => word.unwrap_or_default().to_owned(),
        }
    }
}
