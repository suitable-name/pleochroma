//! Control names in authored guide text. Public display strings omit authored delimiters.
//! Byte ranges refer to the displayed string so overlays can edit what the reader sees.

use std::{borrow::Cow, ops::Range};

/// Find one name, excluding its two pairs of ASCII delimiters. Also used at compile
/// time for the shared walkthrough. Every reported byte offset is a UTF-8 boundary.
pub(super) const fn next_name(
    text: &str,
    mut at: usize,
) -> Result<Option<Range<usize>>, &'static str> {
    let bytes = text.as_bytes();
    let mut start = None;
    while at + 1 < bytes.len() {
        match (bytes[at], bytes[at + 1]) {
            (b'[', b'[') => {
                if start.is_some() {
                    return Err("nested control marks");
                }
                start = Some(at + 2);
                at += 2;
            }
            (b']', b']') => {
                return match start {
                    None => Err("stray closing control mark"),
                    Some(left) if left == at => Err("empty control name"),
                    Some(left) => Ok(Some(left..at)),
                };
            }
            _ => at += 1,
        }
    }
    if start.is_some() {
        Err("unclosed control mark")
    } else {
        Ok(None)
    }
}

fn names(text: &str) -> impl Iterator<Item = Result<Range<usize>, &'static str>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let name = next_name(text, at);
        at = text.len();
        match name {
            Ok(Some(range)) => {
                let name = &text[range.clone()];
                if name.trim().is_empty() {
                    return Some(Err("blank control name"));
                }
                if name.contains([
                    '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
                ]) {
                    return Some(Err("a control name must fit on one line"));
                }
                at = range.end + 2;
                Some(Ok(range))
            }
            Ok(None) => None,
            Err(problem) => Some(Err(problem)),
        }
    })
}

/// The first syntax problem in authored text, including an unmatched closing pair.
pub(super) fn marks_problem(text: &str) -> Option<String> {
    names(text).find_map(Result::err).map(str::to_owned)
}

/// Control names in reading order, with repetitions and original punctuation.
pub fn control_names(text: &str) -> impl Iterator<Item = &str> {
    names(text)
        .map_while(Result::ok)
        .map(move |name| &text[name])
}

/// Display an authored string, borrowing it unchanged when it contains no controls.
/// Already projected fields and literal user data must never pass through this parser.
#[must_use]
pub fn screen_text(text: &str) -> Cow<'_, str> {
    project(text).0
}

/// The prose outside authored control names, retaining all surrounding white space.
#[must_use]
pub fn outside_marks(text: &str) -> String {
    let mut prose = String::new();
    let mut start = 0;
    for name in names(text).map_while(Result::ok) {
        prose.push_str(&text[start..name.start - 2]);
        start = name.end + 2;
    }
    prose.push_str(&text[start..]);
    prose
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Control,
    Literal,
}

#[derive(Clone, Debug)]
struct Span {
    bytes: Range<usize>,
    kind: Kind,
}

#[derive(Clone, Debug, Default)]
struct Marks {
    spans: Vec<Span>,
    problem: Option<&'static str>,
}

fn project(text: &str) -> (Cow<'_, str>, Marks) {
    let mut visible = String::new();
    let mut marks = Marks::default();
    let mut start = 0;
    for result in names(text) {
        let name = match result {
            Ok(name) => name,
            Err(problem) => {
                marks.problem = Some(problem);
                break;
            }
        };
        visible.push_str(&text[start..name.start - 2]);
        let left = visible.len();
        visible.push_str(&text[name.clone()]);
        marks.spans.push(Span {
            bytes: left..visible.len(),
            kind: Kind::Control,
        });
        start = name.end + 2;
    }
    if start == 0 {
        return (Cow::Borrowed(text), marks);
    }
    visible.push_str(&text[start..]);
    (Cow::Owned(visible), marks)
}

/// Text for a guide builder.
///
/// Strings are authored prose with optional `[[control]]` names. Insert design
/// data with [`Self::literal`], even when it contains brackets. Compose parts before passing them to a builder, for example
/// `GuideText::from("Set [[Name]] to ").then(GuideText::literal(name)).then(".")`.
#[derive(Clone, Debug, Default)]
pub struct GuideText {
    visible: String,
    marks: Marks,
}

impl<T: Into<String>> From<T> for GuideText {
    fn from(value: T) -> Self {
        let source = value.into();
        let (screen, marks) = project(&source);
        let visible = match screen {
            Cow::Borrowed(_) => source,
            Cow::Owned(display) => display,
        };
        Self { visible, marks }
    }
}

impl GuideText {
    /// Insert a name or other data exactly as supplied, without reading any markup.
    #[must_use]
    pub fn literal(value: impl Into<String>) -> Self {
        let visible = value.into();
        let mut marks = Marks::default();
        if !visible.is_empty() {
            marks.spans.push(Span {
                bytes: 0..visible.len(),
                kind: Kind::Literal,
            });
        }
        Self { visible, marks }
    }

    /// The displayed string, including any literal brackets.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.visible
    }

    /// Append a complete authored or literal part.
    pub fn push(&mut self, part: impl Into<Self>) {
        let part = part.into();
        let offset = self.visible.len();
        self.marks.problem = self.marks.problem.or(part.marks.problem);
        // Joining plain prose must not manufacture a delimiter the parser never saw.
        // Brackets belonging to controls or literal data stay in their own spans.
        if self.marks.problem.is_none()
            && matches!(
                (
                    self.visible.as_bytes().last().copied(),
                    part.visible.as_bytes().first().copied()
                ),
                (Some(b'['), Some(b'[')) | (Some(b']'), Some(b']'))
            )
            && self
                .marks
                .spans
                .last()
                .is_none_or(|span| span.bytes.end < offset)
            && part
                .marks
                .spans
                .first()
                .is_none_or(|span| span.bytes.start > 0)
        {
            self.marks.problem = Some("control mark split across prose fragments");
        }
        self.visible.push_str(&part.visible);
        for span in part.marks.spans {
            self.marks.spans.push(Span {
                bytes: offset + span.bytes.start..offset + span.bytes.end,
                kind: span.kind,
            });
        }
    }

    /// Chain another authored or literal part.
    #[must_use]
    pub fn then(mut self, part: impl Into<Self>) -> Self {
        self.push(part);
        self
    }

    fn ranges(&self, kind: Kind) -> impl Iterator<Item = Range<usize>> {
        self.marks
            .spans
            .iter()
            .filter(move |span| span.kind == kind)
            .map(|span| span.bytes.clone())
    }

    fn literals(&self) -> impl Iterator<Item = &str> {
        self.ranges(Kind::Literal)
            .map(move |range| &self.visible[range])
    }

    // Only called at boundaries between spans. Keep the original syntax diagnostic
    // through partial edits until the author replaces the field explicitly.
    fn slice(&self, range: Range<usize>) -> Self {
        let mut part = Self {
            visible: self.visible[range.clone()].to_owned(),
            ..Self::default()
        };
        for span in &self.marks.spans {
            if range.contains(&span.bytes.start) {
                part.marks.spans.push(Span {
                    bytes: span.bytes.start - range.start..span.bytes.end - range.start,
                    kind: span.kind,
                });
            }
        }
        part
    }

    pub(super) fn replace(&self, range: Range<usize>, replacement: Self) -> Result<Self, String> {
        if self.visible.get(range.clone()).is_none() {
            return Err("invalid visible text range".to_owned());
        }
        for span in &self.marks.spans {
            for at in [range.start, range.end] {
                if span.bytes.start < at && at < span.bytes.end {
                    return Err(format!("edit splits a {:?} span", span.kind));
                }
            }
        }
        let mut literals = self
            .ranges(Kind::Literal)
            .filter(|bytes| range.contains(&bytes.start))
            .map(|bytes| &self.visible[bytes])
            .peekable();
        if literals.peek().is_some() && !literals.eq(replacement.literals()) {
            return Err("edit would change literal data".to_owned());
        }
        let mut text = self.slice(0..range.start);
        text.marks.problem = self.marks.problem;
        text.push(replacement);
        text.push(self.slice(range.end..self.visible.len()));
        Ok(text)
    }
}

/// Only non-plain fields need a saved display string. It guards against direct
/// mutation of a public string invalidating byte ranges or a syntax diagnostic.
#[derive(Clone, Debug, Default)]
pub(super) struct Labels(Option<Box<GuideText>>);

pub(super) static PLAIN: Labels = Labels(None);

impl Labels {
    pub(super) fn split(text: impl Into<GuideText>) -> (String, Self) {
        let text = text.into();
        if text.marks.spans.is_empty() && text.marks.problem.is_none() {
            (text.visible, Self::default())
        } else {
            (text.visible.clone(), Self(Some(Box::new(text))))
        }
    }

    pub(super) const fn is_plain(&self) -> bool {
        self.0.is_none()
    }

    pub(super) fn problem(&self, visible: &str, heading: bool) -> Option<String> {
        let Some(text) = &self.0 else {
            // A direct assignment may supply plain prose, never markup. Don't parse it.
            return (visible.contains("[[") || visible.contains("]]"))
                .then(|| "unexpected control marks in display text".to_owned());
        };
        if text.visible != visible {
            return Some("display text changed without updating its labels".to_owned());
        }
        if let Some(problem) = text.marks.problem {
            return Some(problem.to_owned());
        }
        if heading && text.ranges(Kind::Control).next().is_some() {
            return Some("control names are not allowed in titles or summaries".to_owned());
        }
        None
    }

    fn current(&self, visible: &str) -> Option<&GuideText> {
        self.0.as_deref().filter(|text| text.visible == visible)
    }

    pub(super) fn checked_text(&self, visible: &str, heading: bool) -> Result<GuideText, String> {
        if let Some(problem) = self.problem(visible, heading) {
            return Err(problem);
        }
        Ok(self.current(visible).cloned().unwrap_or_else(|| GuideText {
            visible: visible.to_owned(),
            marks: Marks::default(),
        }))
    }

    pub(super) fn controls(&self, visible: &str) -> impl Iterator<Item = Range<usize>> {
        self.current(visible)
            .into_iter()
            .flat_map(|text| text.ranges(Kind::Control))
    }

    pub(super) fn literals(&self, visible: &str) -> impl Iterator<Item = Range<usize>> {
        self.current(visible)
            .into_iter()
            .flat_map(|text| text.ranges(Kind::Literal))
    }

    pub(super) fn prose(&self, visible: &str) -> String {
        let Some(text) = self.current(visible) else {
            return visible.to_owned();
        };
        let mut prose = String::new();
        let mut start = 0;
        for span in &text.marks.spans {
            prose.push_str(&visible[start..span.bytes.start]);
            start = span.bytes.end;
        }
        prose.push_str(&visible[start..]);
        prose
    }
}

#[cfg(test)]
mod tests {
    use super::{Cow, control_names, marks_problem, outside_marks, screen_text};

    #[test]
    fn marks_come_off_for_the_screen_and_name_the_controls() {
        let line = "Click [[Add This Tier]].";
        assert_eq!(screen_text(line), "Click Add This Tier.");
        assert_eq!(control_names(line).collect::<Vec<_>>(), ["Add This Tier"]);
        assert_eq!(outside_marks("Click [[Compare...]] now."), "Click  now.");
        for bad in ["[[open", "[[]]", "[[a [[b]] c]]"] {
            assert!(marks_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn plain_text_is_borrowed_and_names_keep_unicode_adjacency_and_order() {
        for plain in ["", "Click [a] row.", "A ü ♥"] {
            assert!(matches!(screen_text(plain), Cow::Borrowed(value) if value == plain));
            assert_eq!(outside_marks(plain), plain);
            assert_eq!(control_names(plain).count(), 0);
            assert_eq!(marks_problem(plain), None);
        }
        let line = "é[[一]][[Compare...]][[一]]!";
        assert_eq!(screen_text(line), "é一Compare...一!");
        assert_eq!(
            control_names(line).collect::<Vec<_>>(),
            ["一", "Compare...", "一"]
        );
        assert_eq!(outside_marks(line), "é!");
        assert_eq!(marks_problem(line), None);
    }
}
