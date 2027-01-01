//! Privacy rules shared by the UI test harnesses.
//!
//! Private text is one of the run's words or an IP address of another computer.
//!
//! Plain rules with no window, compiled for tests and for the harness only.

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
};

mod said;
pub use said::Said;
mod screen_guard;
pub use screen_guard::{PRIVATE_ON_SCREEN, ScreenGuard};

/// The first of `words` (lower case) that `text` contains, ignoring case.
#[must_use]
pub fn first_private<'a>(words: &'a [String], text: &str) -> Option<&'a str> {
    let lower = text.to_lowercase();
    words
        .iter()
        .find(|word| lower.contains(word.as_str()))
        .map(String::as_str)
}

/// Whether `text` names an IP address other than this computer's own (loopback, unspecified).
#[must_use]
pub fn names_an_address(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | ':' | '%' | '_')))
        .any(is_foreign_address)
}

fn is_foreign_address(token: &str) -> bool {
    let candidate = token.trim_end_matches('.');
    parsed_ip(candidate)
        .or_else(|| after_address_labels(candidate).and_then(parsed_ip))
        .is_some_and(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// Removes the labels at the left of the token. Hex-only fields can be IPv6 groups.
/// Once the address starts, the whole remainder must parse.
fn after_address_labels(token: &str) -> Option<&str> {
    let mut remaining = token;
    while let Some((label, value)) = remaining.split_once(':') {
        if !label.starts_with(char::is_alphabetic)
            || !label.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
            || label.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            break;
        }
        // A double colon can delimit the label. Two colons still at the start of the
        // address are part of its IPv6 compression.
        remaining = value
            .strip_prefix(':')
            .filter(|after| !after.starts_with(':'))
            .unwrap_or(value);
    }
    (remaining.len() < token.len()).then_some(remaining)
}

/// Parses the whole candidate first, then allows a single colon as prose punctuation.
fn parsed_ip(candidate: &str) -> Option<IpAddr> {
    complete_ip(candidate).or_else(|| candidate.strip_suffix(':').and_then(complete_ip))
}

/// The IP address of a complete candidate, with an optional IPv6 zone or socket port.
fn complete_ip(candidate: &str) -> Option<IpAddr> {
    if let Some((host, zone)) = candidate.split_once('%') {
        if zone.is_empty()
            || !zone
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '.' | '_'))
        {
            return None;
        }
        return host.parse::<Ipv6Addr>().ok().map(IpAddr::V6);
    }
    candidate.parse().ok().or_else(|| {
        candidate
            .parse::<SocketAddr>()
            .ok()
            .map(|socket| socket.ip())
    })
}

fn holds_private(words: &[String], text: &str) -> bool {
    first_private(words, text).is_some() || names_an_address(text)
}

/// The finding for `text` seen in `place` ("the Help window"): `Some` when it holds private
/// text. It carries the place only, never the fragment or the text.
#[must_use]
pub fn finding(words: &[String], text: &str, place: &str) -> Option<String> {
    holds_private(words, text).then(|| format!("private text in {place}"))
}

/// What a log stores instead of a text that holds a private fragment.
pub const MASKED: &str = "[private text masked]";

/// `text` as a log stores it: the text itself, or [`MASKED`].
#[must_use]
pub fn masked(words: &[String], text: &str) -> String {
    if holds_private(words, text) {
        MASKED.to_owned()
    } else {
        text.to_owned()
    }
}

/// `text` for a diagnostic: the text itself, or the [`finding`] for `place`.
///
/// The finding is used when the text holds a private fragment. Every echo of a toast, a panic message, a picker failure, a path or a value
/// read from the screen goes through this before it reaches an error.
#[must_use]
pub fn safe_text(words: &[String], text: &str, place: &str) -> String {
    finding(words, text, place).unwrap_or_else(|| text.to_owned())
}

/// How the harness treats the library it copies.
pub const COPY_NOTE: &str = "opened read-only for one snapshot and never written";

/// Which library a run used, for its report: never the path.
///
/// `copied`: the run has a copy of the file `variable` names; `note`: why that file was not used.
#[must_use]
pub fn library_line(variable: &str, copied: bool, note: Option<&str>) -> String {
    match (copied, note) {
        (true, _) => format!("library: a copy of the library named by {variable} ({COPY_NOTE})"),
        (false, Some(note)) => format!("library: the fixture library ({note})"),
        (false, None) => format!("library: the fixture library ({variable} is not set)"),
    }
}

/// The note for a `variable` that names no file.
#[must_use]
pub fn no_file_note(variable: &str) -> String {
    format!("{variable} names no file; the fixture library is used instead")
}

const PRIVATE_FRAGMENTS: [&str; 4] = [r"\users\", "/users/", "/home/", r"appdata\"];

/// Private fragments from the owner's names and the isolated profile prefix.
#[must_use]
pub fn owner_words_from(names: &[Option<String>], own_prefix: &str) -> Vec<String> {
    let mut words = PRIVATE_FRAGMENTS.map(str::to_owned).to_vec();
    let prefix = own_prefix.to_lowercase();
    if !prefix.is_empty() && !words.contains(&prefix) {
        words.push(prefix);
    }
    for name in names.iter().flatten() {
        let name = name.trim().to_lowercase();
        if name.chars().count() >= 3 && !words.contains(&name) {
            words.push(name);
        }
    }
    words
}

/// Spellings of a report path as displayed, with forward slashes and in escaped text.
#[must_use]
pub fn spellings(folder: &Path) -> Vec<String> {
    if folder.as_os_str().is_empty() {
        return Vec::new();
    }
    let display = folder.to_string_lossy();
    let slash = display.replace('\\', "/");
    let doubled = display.replace('\\', r"\\");
    let fourfold = display.replace('\\', r"\\\\");
    let mut forms = vec![display.into_owned(), slash, doubled, fourfold];
    longest_first(&mut forms);
    forms
}

/// `text` with every spelling of `folder` replaced by `by`; an empty folder changes nothing.
#[must_use]
pub fn folder_replaced(text: &str, folder: &Path, by: &str) -> String {
    spellings(folder)
        .iter()
        .fold(text.to_owned(), |text, form| {
            text.replace(form.as_str(), by)
        })
}

/// `text` without the profile folder `folder`, which holds the user's name on some systems.
#[must_use]
pub(crate) fn without_folder(text: &str, folder: &Path) -> String {
    folder_replaced(text, folder, "<profile>")
}

/// Replaces the owner's paths in their displayed or escaped forms, the longest folder first.
#[must_use]
pub fn scrubbed(text: &str, homes: &[PathBuf]) -> String {
    let mut folders: Vec<&PathBuf> = homes.iter().collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.as_os_str().len()));
    folders.into_iter().fold(text.to_owned(), |text, folder| {
        folder_replaced(&text, folder, "<home>")
    })
}

fn longest_first(forms: &mut Vec<String>) {
    forms.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    forms.dedup();
}

#[cfg(test)]
mod tests;
