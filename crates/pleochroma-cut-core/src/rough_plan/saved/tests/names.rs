//! The one-line summary of a stored plan and the `name` line of its text.

use super::super::{
    fixtures::{plain_block, sample_layout, write},
    format::{checked_payload_with_name, parse_and_validate_plan, plan_summary},
};

#[test]
fn the_list_summary_and_the_renamed_payload_read_the_stored_text() {
    let text = write(&plain_block(), &[sample_layout(), sample_layout()]);
    assert_eq!(
        plan_summary(&text),
        "Block \u{b7} Aquamarine \u{b7} 2 layouts"
    );
    let one = write(&plain_block(), &[sample_layout()]);
    assert_eq!(
        plan_summary(&one),
        "Block \u{b7} Aquamarine \u{b7} 1 layout"
    );
    let none = write(&plain_block(), &[]);
    assert_eq!(
        plan_summary(&none),
        "Block \u{b7} Aquamarine \u{b7} 0 layouts"
    );
    assert_eq!(plan_summary("not a plan"), "Saved plan");

    let renamed = checked_payload_with_name(&text, "Better name").expect("renamed payload");
    let loaded = parse_and_validate_plan(&renamed).expect("still a plan");
    assert_eq!(loaded.name, "Better name");
    assert_eq!(loaded.layouts.len(), 2);
    assert!(
        checked_payload_with_name("junk", "x")
            .expect_err("invalid document is refused")
            .contains("could not be located")
    );
}

/// The lines of `text` with the top-level `name` line taken out, and that line.
fn without_name_line(text: &str) -> (Vec<&str>, &str) {
    let mut name_line = "";
    let rest = text
        .lines()
        .filter(|line| {
            if line.starts_with("name =") && name_line.is_empty() {
                name_line = *line;
                false
            } else {
                true
            }
        })
        .collect();
    (rest, name_line)
}

#[test]
fn a_rename_changes_the_name_line_and_nothing_else_of_the_text() {
    let text = write(&plain_block(), &[sample_layout()]);
    // Something this build does not know, a comment, and a comment on the name line itself.
    let annotated = format!("# written by a newer tool\nfuture_key = [1, 2]\n{text}").replacen(
        "name = \"Test plan\"",
        "name = \"Test plan\" # the label",
        1,
    );
    let renamed =
        checked_payload_with_name(&annotated, "Better \"quoted\" name").expect("renamed payload");
    let (before, old_line) = without_name_line(&annotated);
    let (after, new_line) = without_name_line(&renamed);
    assert_eq!(before, after, "every other line is untouched");
    assert_eq!(old_line, "name = \"Test plan\" # the label");
    assert!(new_line.ends_with(" # the label"), "{new_line}");
    let loaded = parse_and_validate_plan(&renamed).expect("still a plan");
    assert_eq!(loaded.name, "Better \"quoted\" name");
}

#[test]
fn every_form_of_the_name_line_is_patched_in_place() {
    let text = write(&plain_block(), &[]);
    let new_value = toml::Value::String("Back\\slash".to_string()).to_string();
    // (the whole line as it is written, the string value on it)
    for (line, value) in [
        ("name = \"Test plan\"", "\"Test plan\""),
        ("name='Test plan'", "'Test plan'"),
        ("  name   =   \"Test plan\"", "\"Test plan\""),
    ] {
        let edited = text.replacen("name = \"Test plan\"", line, 1);
        assert!(edited.contains(line));
        let renamed = checked_payload_with_name(&edited, "Back\\slash").expect("renamed payload");
        assert_eq!(
            parse_and_validate_plan(&renamed).expect("loads").name,
            "Back\\slash",
            "{line}"
        );
        // Byte for byte: only the value on that line changed.
        assert_eq!(renamed, edited.replacen(value, &new_value, 1), "{line}");
    }
    // Windows line endings survive.
    let crlf = text.replace('\n', "\r\n");
    let renamed = checked_payload_with_name(&crlf, "New").expect("renamed payload");
    assert_eq!(
        renamed.matches("\r\n").count(),
        crlf.matches("\r\n").count()
    );
    assert_eq!(
        parse_and_validate_plan(&renamed).expect("loads").name,
        "New"
    );
}

#[test]
fn a_name_line_of_another_form_is_rewritten_through_the_document() {
    let text = write(&plain_block(), &[]);
    let multiline = text.replacen("name = \"Test plan\"", "name = \"\"\"Test plan\"\"\"", 1);
    let renamed = checked_payload_with_name(&multiline, "Plain").expect("renamed payload");
    assert_eq!(
        parse_and_validate_plan(&renamed).expect("loads").name,
        "Plain"
    );
}
