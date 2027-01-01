//! What the settings file holds about the HDR map of the lighting.

/// The `env_map_path` line of the `[settings]` table, empty without one.
#[must_use]
pub fn setting_line(text: &str) -> &str {
    let mut table = "";
    for line in text.lines() {
        if line.starts_with('[') {
            table = line;
        } else if table == "[settings]" && line.starts_with("env_map_path") {
            return line;
        }
    }
    ""
}

/// The `env_map_path` line of the saved lighting `name`, empty without one.
#[must_use]
pub fn preset_line<'a>(text: &'a str, name: &str) -> &'a str {
    let wanted = format!("name = \"{name}\"");
    text.split("[[presets]]")
        .find(|table| table.lines().any(|line| line == wanted))
        .and_then(|table| table.lines().find(|line| line.starts_with("env_map_path")))
        .unwrap_or_default()
}

/// Why `line` does not name exactly the map `wanted`; with `None` it must name no `.hdr` file.
#[must_use]
pub fn source_problem(line: &str, wanted: Option<&str>) -> Option<String> {
    wanted.map_or_else(
        || {
            line.contains(".hdr")
                .then(|| format!("the settings file holds {line:?}, expected no map"))
        },
        |name| {
            (!line.contains(name))
                .then(|| format!("the settings file holds {line:?}, expected {name}"))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"[settings]
exposure = 1.0
env_map_path = "C:/s/hdr_b.hdr"
[settings.remote]
env_map_path = "wrong.hdr"
[[presets]]
name = "Other"
env_map_path = "x.hdr"
[[presets]]
name = "Harness Map"
env_map_path = "C:/s/hdr_a.hdr"
"#;

    #[test]
    fn a_map_stored_by_a_late_answer_is_named() {
        let stored = "env_map_path = \"C:/s/hdr_b.hdr\"";
        assert_eq!(setting_line(TEXT), stored);
        assert_eq!(setting_line(""), "");
        assert_eq!(setting_line("[settings]\nexposure = 1.0\n"), "");

        assert_eq!(
            preset_line(TEXT, "Harness Map"),
            "env_map_path = \"C:/s/hdr_a.hdr\""
        );
        assert_eq!(preset_line(TEXT, "Gone"), "");
        assert_eq!(preset_line("[[presets]]\nname = \"Bare\"\n", "Bare"), "");

        assert_eq!(source_problem(stored, Some("hdr_b.hdr")), None);
        assert!(
            source_problem(stored, Some("hdr_a.hdr"))
                .is_some_and(|why| why.ends_with("expected hdr_a.hdr"))
        );
        assert!(
            source_problem(stored, None).is_some_and(|why| why.ends_with("expected no map"))
        );
        assert_eq!(source_problem("", None), None);
        assert_eq!(source_problem("env_map_path = \"\"", None), None);
        assert!(source_problem("", Some("hdr_a.hdr")).is_some());
    }
}
