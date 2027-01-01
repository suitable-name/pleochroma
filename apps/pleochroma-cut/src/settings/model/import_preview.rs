//! [`ImportPreviewChoice`]: what to do about catalogue previews after an import, once
//! the user has asked for the answer to be remembered.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The remembered answer to "generate preview images for what was just imported?".
///
/// `Ask` (the default) shows the question after every import; the other choices are the
/// answers the question's "remember my choice" box stores, applied without asking.
///
/// Stored as `ask`, `full`, `solid`, `skip` or `ray`; read in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImportPreviewChoice {
    /// Show the question after every import.
    #[default]
    Ask,
    /// Render the full traced previews right away.
    Full,
    /// Draw fast solid previews right away; the traced ones can follow later.
    Solid,
    /// Generate nothing after an import.
    Skip,
    /// Make quick deterministic drafts after an import.
    Ray,
}

/// Every choice.
const ALL: [ImportPreviewChoice; 5] = [
    ImportPreviewChoice::Ask,
    ImportPreviewChoice::Full,
    ImportPreviewChoice::Solid,
    ImportPreviewChoice::Skip,
    ImportPreviewChoice::Ray,
];

/// The words of the settings file, in the order of `ALL`.
const WORDS: &[&str] = &[
    ALL[0].word(),
    ALL[1].word(),
    ALL[2].word(),
    ALL[3].word(),
    ALL[4].word(),
];

impl ImportPreviewChoice {
    /// The word of this choice in the settings file.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Full => "full",
            Self::Solid => "solid",
            Self::Skip => "skip",
            Self::Ray => "ray",
        }
    }
}

impl Serialize for ImportPreviewChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.word())
    }
}

impl<'de> Deserialize<'de> for ImportPreviewChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        ALL.into_iter()
            .find(|choice| choice.word().eq_ignore_ascii_case(text.trim()))
            .ok_or_else(|| serde::de::Error::unknown_variant(&text, WORDS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::model::SettingsFile;
    use pleochroma_cut_test_support::markdown::Page;

    /// A settings file with one other value and `value` for the choice.
    fn file_with(value: &str) -> Result<SettingsFile, toml::de::Error> {
        toml::from_str(&format!(
            "[settings]\nexposure = 1.5\nimport_preview_choice = {value}\n"
        ))
    }

    #[test]
    fn the_default_asks_and_every_legacy_word_is_rewritten_in_lowercase() {
        use ImportPreviewChoice::{Ask, Full, Ray, Skip, Solid};

        assert_eq!(ImportPreviewChoice::default(), Ask);
        for (legacy, written, choice) in [
            ("Ask", "ask", Ask),
            ("Full", "full", Full),
            ("Solid", "solid", Solid),
            ("Skip", "skip", Skip),
            ("ray", "ray", Ray),
        ] {
            let file = file_with(&format!("\"{legacy}\"")).expect(legacy);
            assert_eq!(file.settings.import_preview_choice, choice, "{legacy:?}");
            assert_eq!(
                file.settings.exposure.to_bits(),
                1.5f32.to_bits(),
                "{legacy:?}"
            );

            let text = toml::to_string_pretty(&file).expect("write settings");
            let expected = format!("import_preview_choice = \"{written}\"");
            assert!(text.lines().any(|line| line == expected), "{expected}");
            let reloaded: SettingsFile = toml::from_str(&text).expect("read rewritten settings");
            assert_eq!(
                reloaded.settings.import_preview_choice, choice,
                "{legacy:?}"
            );
            assert_eq!(
                reloaded.settings.exposure.to_bits(),
                1.5f32.to_bits(),
                "{legacy:?}"
            );
        }
    }

    #[test]
    fn every_documented_word_loads_in_any_case() {
        for (choice, forms) in [
            (ImportPreviewChoice::Ask, ["ask", "ASK", "Ask", " ask "]),
            (
                ImportPreviewChoice::Full,
                ["full", "FULL", "Full", " full "],
            ),
            (
                ImportPreviewChoice::Solid,
                ["solid", "SOLID", "Solid", " solid "],
            ),
            (
                ImportPreviewChoice::Skip,
                ["skip", "SKIP", "Skip", " skip "],
            ),
            (ImportPreviewChoice::Ray, ["ray", "RAY", "Ray", " ray "]),
        ] {
            for word in forms {
                let file = file_with(&format!("\"{word}\"")).expect(word);
                assert_eq!(file.settings.import_preview_choice, choice, "{word:?}");
                assert_eq!(
                    file.settings.exposure.to_bits(),
                    1.5f32.to_bits(),
                    "{word:?}"
                );
            }
        }
    }

    #[test]
    fn an_unknown_word_is_an_error_that_names_the_five() {
        for word in ["later", "", "asks"] {
            let error = file_with(&format!("\"{word}\""))
                .expect_err(word)
                .to_string();
            for expected in ["unknown variant", "ask", "full", "solid", "skip", "ray"] {
                assert!(error.contains(expected), "{word:?}: {expected} in {error}");
            }
        }
        assert!(file_with("3").is_err());
    }

    #[test]
    fn the_settings_page_lists_the_words_of_the_type() {
        let page = Page::open("docs/settings.md");
        for word in WORDS {
            assert!(page.flat().contains(&format!("`\"{word}\"`")), "{word}");
        }
        assert!(page.flat().contains("import_preview_choice = \"ask\""));
    }
}
