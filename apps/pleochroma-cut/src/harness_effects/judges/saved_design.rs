//! What a design must look like right after Save As: clean, and opened over without a question.

/// Why a design that was just saved does not count as clean.
///
/// `path` is the file that was written, `dirty` whether the design is marked as unsaved, `asked`
/// whether File > Open asked about unsaved changes.
#[must_use]
pub fn unclean_after_save(path: &str, dirty: bool, asked: bool) -> Option<String> {
    if dirty {
        Some(format!(
            "the design still counts as unsaved after Save As wrote {path}"
        ))
    } else if asked {
        Some("File > Open asked about unsaved changes right after a save".to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::unclean_after_save;

    #[test]
    fn a_saved_design_that_is_not_clean_is_named() {
        let unsaved = "the design still counts as unsaved after Save As wrote C:/x/a.psdd";
        let asked_sentence = "File > Open asked about unsaved changes right after a save";
        for (dirty, asked, expected) in [
            (false, false, None),
            (true, false, Some(unsaved)),
            (false, true, Some(asked_sentence)),
            (true, true, Some(unsaved)),
        ] {
            assert_eq!(
                unclean_after_save("C:/x/a.psdd", dirty, asked).as_deref(),
                expected,
                "dirty {dirty}, asked {asked}"
            );
        }
    }
}
