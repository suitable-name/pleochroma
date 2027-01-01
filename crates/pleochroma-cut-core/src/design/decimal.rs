/// Returns `text` with its decimal commas as points, or `None` when it has none.
/// Every slice boundary is at an ASCII comma or immediately after it.
#[must_use]
pub fn decimal_points(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut bracketed = false;
    let mut corrected = String::new();
    let mut start = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        match byte {
            b'[' => bracketed = true,
            b']' => bracketed = false,
            b',' if !bracketed
                && i > 0
                && bytes[i - 1].is_ascii_digit()
                && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) =>
            {
                corrected.push_str(&text[start..i]);
                corrected.push('.');
                start = i + 1;
            }
            _ => {}
        }
    }
    if start == 0 {
        return None;
    }
    corrected.push_str(&text[start..]);
    Some(corrected)
}

/// Whether a point stands outside the names in brackets.
#[must_use]
pub fn has_decimal_point(text: &str) -> bool {
    let mut bracketed = false;
    for &byte in text.as_bytes() {
        match byte {
            b'[' => bracketed = true,
            b']' => bracketed = false,
            b'.' if !bracketed => return true,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_marks_are_found_outside_brackets_only() {
        for (text, expected) in [
            ("6,5", Some("6.5")),
            ("41,5 + 0,25", Some("41.5 + 0.25")),
            ("1,2,3", Some("1.2.3")),
            ("[Main 1,2] + 1,5", Some("[Main 1,2] + 1.5")),
            ("[Main 1,2]", None),
            (",5", None),
            ("5,", None),
            ("1, 2", None),
            ("a,5", None),
            ("", None),
            ("65", None),
            ("ä1,5", Some("ä1.5")),
        ] {
            assert_eq!(decimal_points(text).as_deref(), expected, "{text}");
        }

        for (text, expected) in [
            ("6.5", true),
            ("[Main 1.2] + 1,5", false),
            ("[A.b] + .5", true),
            ("6,5", false),
            ("", false),
            ("[A.b", false),
        ] {
            assert_eq!(has_decimal_point(text), expected, "{text}");
        }
    }
}
