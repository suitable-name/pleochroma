//! Telling a text the cutter typed from one the window wrote into a text field.

/// What the window last wrote into one text field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShownText(String);

impl ShownText {
    /// The text to write now that the value reads `wanted`; `None` leaves the field alone.
    ///
    /// A value that did not change never writes over the field, so a typed text stays. A new
    /// value is kept, and written when the field does not hold it already.
    pub fn show(&mut self, field: &str, wanted: &str) -> Option<String> {
        if wanted == self.0 {
            return None;
        }
        wanted.clone_into(&mut self.0);
        (field != wanted).then(|| wanted.to_owned())
    }

    /// The text in the field when the cutter typed it.
    #[must_use]
    pub fn typed<'a>(&self, field: &'a str) -> Option<&'a str> {
        (field != self.0).then_some(field)
    }

    /// The text in the field was applied, or belongs to something that is gone.
    pub fn accept(&mut self, field: &str) {
        field.clone_into(&mut self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field the window wrote "10" into once.
    fn shown_ten() -> ShownText {
        let mut shown = ShownText::default();
        let _ = shown.show("", "10");
        shown
    }

    #[test]
    fn a_field_is_typed_when_it_differs_from_what_was_shown() {
        assert_eq!(ShownText::default().show("", "10"), Some("10".to_owned()));
        let mut already = ShownText::default();
        assert_eq!(already.show("10", "10"), None);
        assert_eq!(already.typed("10"), None);

        assert_eq!(shown_ten().typed("10"), None);
        assert_eq!(shown_ten().typed("25"), Some("25"));
        assert_eq!(shown_ten().typed(""), Some(""));

        assert_eq!(shown_ten().show("25", "10"), None);

        let mut shown = shown_ten();
        assert_eq!(shown.show("25", "12"), Some("12".to_owned()));
        assert_eq!(shown.typed("12"), None);

        let mut shown = shown_ten();
        shown.accept("25.0");
        assert_eq!(shown.typed("25.0"), None);
        assert_eq!(shown.show("25.0", "25"), Some("25".to_owned()));

        // A value of 12.345 is shown rounded, and the rounded text is not typed.
        let mut rounded = shown_ten();
        let _ = rounded.show("", "12.35");
        assert_eq!(rounded.typed("12.35"), None);
    }
}
