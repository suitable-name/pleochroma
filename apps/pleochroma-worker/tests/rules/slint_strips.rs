//! Source rule of the failure text of the window's pages:
//!
//! - `SLINT_STRIP_PINNED`: the `MessageStrip` of Jobs, Devices, Render computers, Library and
//!   Settings is no descendant of a `ScrollView` (the failure text stays in view when the page
//!   scrolls), and each of these pages has one (otherwise the rule would check nothing).
//!
//! - `SLINT_DEAD_WIDTH`: no page in `ui/pages` tests `root.width >= Npx` (or `self.width`, also
//!   with `>`) with an `N` that the narrowest page already has: such a branch is always taken
//!   and no window check can see it come back. The narrowest page is the window's `min-width`
//!   less the icon-only side bar, both read from the sources.
//!
//! The rules have samples (text that must be reported, text that must not).

use pleochroma_rules::Breach;

use super::{
    Sample, assert_samples, breach,
    slint_sources::{line_of, name_char, raw_line, slint_files},
    slint_views,
};

const SLINT_STRIP_PINNED: &str = "SLINT_STRIP_PINNED";
const SLINT_DEAD_WIDTH: &str = "SLINT_DEAD_WIDTH";

/// The pages whose failure text is a `MessageStrip` outside their scrolling content.
const STRIP_PAGES: &[&str] = &[
    "ui/pages/jobs.slint",
    "ui/pages/devices.slint",
    "ui/pages/render.slint",
    "ui/pages/library.slint",
    "ui/pages/settings.slint",
];

/// The elements `Name { ... }` of a code view: the byte of the opening brace, the name, and the
/// names of the elements around it (outermost first).
fn element_nesting(code: &str) -> Vec<(usize, String, Vec<String>)> {
    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (at, c) in code.char_indices() {
        match c {
            '{' => {
                let mut name: Vec<char> = code[..at]
                    .trim_end()
                    .chars()
                    .rev()
                    .take_while(|c| name_char(*c))
                    .collect();
                name.reverse();
                let name: String = name.into_iter().collect();
                out.push((at, name.clone(), stack.clone()));
                stack.push(name);
            }
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    out
}

/// A `MessageStrip` inside a `ScrollView`: the failure text would scroll away with the content.
fn strip_in_scroll_breaches(path: &str, text: &str) -> Vec<Breach> {
    let code = slint_views(text).code;
    element_nesting(&code)
        .into_iter()
        .filter(|(_, name, around)| {
            name == "MessageStrip" && around.iter().any(|outer| outer == "ScrollView")
        })
        .map(|(at, _, _)| {
            let line = line_of(&code, at);
            breach(path, line, SLINT_STRIP_PINNED, raw_line(text, line))
        })
        .collect()
}

/// A page of [`STRIP_PAGES`] with no `MessageStrip` element at all (the rule above would pass
/// without looking at anything), or one that is not among the files.
fn strip_missing_breaches(files: &[(String, String)]) -> Vec<Breach> {
    STRIP_PAGES
        .iter()
        .filter(|page| {
            !files.iter().any(|(path, text)| {
                path == *page
                    && element_nesting(&slint_views(text).code)
                        .iter()
                        .any(|(_, name, _)| name == "MessageStrip")
            })
        })
        .map(|page| breach(page, 1, SLINT_STRIP_PINNED, "no MessageStrip element"))
        .collect()
}

/// The first whole number (in px) that follows `marker` in `code`.
fn px_after(code: &str, marker: &str) -> Option<u32> {
    let rest = code[code.find(marker)? + marker.len()..].trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    rest[digits.len()..]
        .starts_with("px")
        .then(|| digits.parse().ok())
        .flatten()
}

/// The smallest width a page can get, read from the sources: the window's `min-width`
/// (`ui/app.slint`) less the side bar of the icon-only layout (`width: root.compact ? Npx : ...`
/// in `ui/frame.slint`), which is the narrowest the side bar gets.
fn smallest_page_width(files: &[(String, String)]) -> Option<u32> {
    let code_of = |path: &str| {
        files
            .iter()
            .find(|(file, _)| file == path)
            .map(|(_, text)| slint_views(text).code)
    };
    let window = px_after(&code_of("ui/app.slint")?, "min-width:")?;
    let side_bar = px_after(&code_of("ui/frame.slint")?, "width: root.compact ?")?;
    window.checked_sub(side_bar)
}

/// A width test of a page (`root.width >= Npx`, `self.width > Npx`) that every page width
/// satisfies, because `N` is at or below `smallest` (for `>`: below it): the branch is dead.
fn dead_width_breaches(path: &str, text: &str, smallest: u32) -> Vec<Breach> {
    if !path.starts_with("ui/pages/") {
        return Vec::new();
    }
    let code = slint_views(text).code;
    let mut out = Vec::new();
    for owner in ["root.width", "self.width"] {
        for (at, _) in code.match_indices(owner) {
            if code[..at].chars().next_back().is_some_and(name_char) {
                continue;
            }
            let rest = code[at + owner.len()..].trim_start();
            let (strict, rest) = match rest.strip_prefix(">=") {
                Some(tail) => (false, tail),
                None => match rest.strip_prefix('>') {
                    Some(tail) => (true, tail),
                    None => continue,
                },
            };
            let rest = rest.trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let Ok(limit) = digits.parse::<u32>() else {
                continue;
            };
            if !rest[digits.len()..].starts_with("px") {
                continue;
            }
            if limit < smallest || (!strict && limit == smallest) {
                let line = line_of(&code, at);
                out.push(breach(path, line, SLINT_DEAD_WIDTH, raw_line(text, line)));
            }
        }
    }
    out
}

#[test]
fn no_page_tests_a_width_it_always_has() {
    let files = slint_files();
    let smallest = smallest_page_width(&files);
    assert!(
        smallest.is_some_and(|width| width > 400),
        "the smallest page width could not be read from the sources: {smallest:?}"
    );
    let smallest = smallest.unwrap_or(0);
    let mut breaches = Vec::new();
    for (path, text) in &files {
        breaches.extend(dead_width_breaches(path, text, smallest));
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
}

#[test]
fn dead_width_rule_reports_its_samples() {
    let rule = |path: &str, text: &str| dead_width_breaches(path, text, 584);
    let positives: &[Sample<'_>] = &[
        ("ui/pages/a.slint", "if root.width >= 560px: X {}"),
        (
            "ui/pages/a.slint",
            "property <bool> show: root.width >= 584px;",
        ),
        ("ui/pages/a.slint", "if self.width>=100px: X {}"),
        ("ui/pages/a.slint", "if root.width > 583px: X {}"),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/pages/a.slint", "if root.width >= 700px: X {}"),
        (
            "ui/pages/a.slint",
            "property <bool> a: root.width >= 912px;",
        ),
        ("ui/pages/a.slint", "if root.width > 584px: X {}"),
        ("ui/pages/a.slint", "// if root.width >= 560px: X {}"),
        (
            "ui/pages/a.slint",
            "Text { text: \"root.width >= 560px\"; }",
        ),
        ("ui/pages/a.slint", "if root.width < 560px: X {}"),
        ("ui/pages/a.slint", "if other.width >= 560px: X {}"),
        ("ui/frame.slint", "property <bool> a: root.width >= 560px;"),
    ];
    assert_samples("dead width rule", rule, positives, negatives);
}

#[test]
fn smallest_page_width_is_read_from_the_window_and_the_side_bar() {
    let files = [
        (
            "ui/app.slint".to_owned(),
            "export component AppWindow {\n    min-width: 640px;\n    min-height: 480px;\n}"
                .to_owned(),
        ),
        (
            "ui/frame.slint".to_owned(),
            "Rectangle { width: root.compact ? 56px : 232px; }".to_owned(),
        ),
    ];
    assert_eq!(smallest_page_width(&files), Some(584));
    assert_eq!(smallest_page_width(&files[..1]), None);
}

#[test]
fn the_failure_text_of_the_pages_is_outside_their_scrolling_content() {
    let files = slint_files();
    let mut breaches = strip_missing_breaches(&files);
    for (path, text) in &files {
        breaches.extend(strip_in_scroll_breaches(path, text));
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
}

#[test]
fn strip_pinned_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "ui/pages/a.slint",
            "VerticalLayout {\n    ScrollView {\n        VerticalLayout {\n            if Err.error != \"\": MessageStrip { text: Err.error; }\n        }\n    }\n}",
        ),
        (
            "ui/pages/a.slint",
            "ScrollView { MessageStrip { text: \"a\"; } }",
        ),
        (
            "ui/pages/a.slint",
            "scroller := ScrollView {\n    Rectangle {\n        MessageStrip { }\n    }\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/pages/a.slint",
            "VerticalLayout {\n    if Err.error != \"\": MessageStrip { text: Err.error; }\n    ScrollView {\n        VerticalLayout { }\n    }\n}",
        ),
        (
            "ui/pages/a.slint",
            "VerticalLayout {\n    ScrollView { Text { } }\n    MessageStrip { }\n}",
        ),
        (
            "ui/pages/a.slint",
            "// ScrollView {\nVerticalLayout { MessageStrip { } }",
        ),
        (
            "ui/pages/page_parts.slint",
            "export component MessageStrip inherits Rectangle {\n    Text { }\n}",
        ),
    ];
    assert_samples(
        "strip pinned rule",
        strip_in_scroll_breaches,
        positives,
        negatives,
    );
}

#[test]
fn strip_missing_rule_reports_its_samples() {
    let all: Vec<(String, String)> = STRIP_PAGES
        .iter()
        .map(|page| {
            (
                (*page).to_owned(),
                "VerticalLayout { MessageStrip { } }".to_owned(),
            )
        })
        .collect();
    let breaches = strip_missing_breaches(&all);
    assert!(breaches.is_empty(), "{breaches:#?}");
    // A page without the element, and a page that is not there at all, are reported.
    let mut without = all.clone();
    without[0].1 = "VerticalLayout { Text { } }".to_owned();
    assert_eq!(strip_missing_breaches(&without).len(), 1);
    assert_eq!(strip_missing_breaches(&all[1..]).len(), 1);
}
