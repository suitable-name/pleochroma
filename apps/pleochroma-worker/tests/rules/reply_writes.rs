//! The `REPLY_WRITE` rule: a single reply of a connection (a library reply, a `PONG`, a refusal,
//! a `WELCOME`) is written by `ReplyWrites` in `src/serve/timeouts.rs`, under one deadline for the
//! whole reply, in every build. The code of `src/serve/connection/` therefore holds no plain
//! write of such a reply: no call of `write_message`, `write_message_streamed` or `write_frame`,
//! and no `refuse` of a message (`message.refuse(stream, ..)` writes to the stream without a
//! deadline; `replies.refuse(..)` is the bounded one).
//!
//! This includes capacity, certificate and compatibility refusals. The batch event stream
//! and heartbeats use their own streaming bounds. Test code is excluded.

use pleochroma_rules::{Breach, code_view};

use super::{breach, code_identifiers, is_test_file};

/// A plain write of a single reply in `src/serve/connection/`.
pub const REPLY_WRITE: &str = "REPLY_WRITE";

/// The writers that put a reply on a stream without a deadline.
const WRITERS: &[&str] = &[
    "write_message",
    "write_message_streamed",
    "write_frame",
    "write_welcome_message",
    "write_control_message",
];

/// The receiver of the `.refuse(` call on a line of code, if the line has one.
fn refuse_receivers(code_line: &str) -> Vec<String> {
    code_line
        .match_indices(".refuse(")
        .map(|(at, _)| {
            let before = &code_line[..at];
            let start = before
                .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(0, |index| index + 1);
            before[start..].to_owned()
        })
        .collect()
}

/// Mask only the body of an inline test module. A feature-gated fixture must not be
/// treated as production, and production code after the module must still be inspected.
fn test_lines(lines: &[&str]) -> Vec<bool> {
    let mut masked = vec![false; lines.len()];
    let mut test_only = false;
    let mut depth = 0_usize;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if depth == 0 {
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with("#[") {
                let compact: String = trimmed.split_whitespace().collect();
                test_only |= compact == "#[cfg(test)]" || compact.starts_with("#[cfg(all(test,");
                continue;
            }
            let inline = test_only && trimmed.starts_with("mod ") && trimmed.contains('{');
            test_only = false;
            if !inline {
                continue;
            }
        }
        masked[index] = true;
        for c in line.chars() {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    masked
}

/// The plain reply writes of one file.
pub fn reply_write_breaches(path: &str, text: &str) -> Vec<Breach> {
    let rust_source = std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
    if !(path.starts_with("src/serve/connection/") || path == "src/serve/handshake.rs")
        || !rust_source
        || is_test_file(path)
    {
        return Vec::new();
    }
    let ids = code_identifiers(path, text);
    let lines: Vec<&str> = text.lines().collect();
    let code = code_view(path, text);
    let code_lines: Vec<&str> = code.lines().collect();
    let masked = test_lines(&code_lines);
    let mut out = Vec::new();
    for (line, word) in &ids {
        if masked.get(line - 1) == Some(&true) {
            continue;
        }
        let raw = lines.get(line - 1).copied().unwrap_or("");
        let plain_call = WRITERS.contains(&word.as_str());
        let refuses = word == "refuse"
            && code_lines.get(line - 1).is_some_and(|code_line| {
                refuse_receivers(code_line).iter().any(|r| r != "replies")
            });
        if !(plain_call || refuses) {
            continue;
        }
        out.push(breach(path, *line, REPLY_WRITE, raw));
    }
    out
}

#[test]
fn the_rule_reports_its_samples() {
    let positives = [
        (
            "src/serve/connection/watch.rs",
            "#[cfg(all(test, feature = \"adaptive-sampling\"))]\nmod tests {\n}\nfn live() { write_message(s, x) }",
        ),
        (
            "src/serve/connection/watch.rs",
            "#[cfg(any(test, feature = \"adaptive-sampling\"))]\nmod live {\n    fn f() { write_message(s, x) }\n}",
        ),
        (
            "src/serve/connection/mod.rs",
            "pub fn refuse_for_capacity() {\n    let _ = write_message(stream, &x);\n}\n",
        ),
        (
            "src/serve/connection/worker.rs",
            "pub fn refuse_incompatible_handshake() {\n    let _ = pleochroma_net::messages::write_message(s, &e);\n}\n",
        ),
        (
            "src/serve/handshake.rs",
            "fn send_refusal_to() { write_message(stream, refusal) }\n",
        ),
        (
            "src/serve/connection/worker.rs",
            "fn serve() { write_welcome_message(&mut stream, &welcome)?; }",
        ),
        (
            "src/serve/connection/mod.rs",
            "fn answer(stream: &mut S) {\n    write_message(stream, &x);\n}\n",
        ),
        (
            "src/serve/connection/in_flight.rs",
            "fn f() {\n    pleochroma_net::messages::write_message_streamed(out, r)\n}\n",
        ),
        (
            "src/serve/connection/worker.rs",
            "fn serve() {\n    msg.refuse(stream, CODE, text)?;\n}\n",
        ),
        (
            "src/serve/connection/worker.rs",
            "fn serve() {\n    message.refuse(stream, CODE, text)\n}\n",
        ),
        (
            "src/serve/connection/mod.rs",
            "fn refuse_for_capacity() {}\nfn other() { write_frame(a, b) }\n",
        ),
        (
            "src/serve/connection/mod.rs",
            "fn f() {}\n#[cfg(test)]\nmod tests;\nfn g() { write_message(a, b) }\n",
        ),
    ];
    for (path, text) in positives {
        assert!(
            !reply_write_breaches(path, text).is_empty(),
            "the rule misses: {path}: {text}"
        );
    }
}

#[test]
fn the_rule_passes_its_samples() {
    let negatives = [
        (
            "src/serve/connection/watch.rs",
            "#[cfg(all(test, any(feature = \"adaptive-sampling\", feature = \"gpu\")))]\nmod tests {\n    fn fixture() { write_message(s, x) }\n}",
        ),
        (
            "src/serve/connection/in_flight.rs",
            "fn f() {\n    replies.refuse(stream, &message, (CODE, text))\n}\n",
        ),
        (
            "src/serve/connection/in_flight.rs",
            "fn f() {\n    replies.library(stream, &response)\n}\n",
        ),
        (
            "src/serve/connection/batch.rs",
            "fn f() {\n    write_stream_event(stream, &event, None)?;\n}\n",
        ),
        (
            "src/serve/connection/mod.rs",
            "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn g() { write_message(a, b) }\n}\n",
        ),
        (
            "src/serve/connection/reply_deadline_tests.rs",
            "fn g() { write_message(a, b) }\n",
        ),
        (
            "src/serve/connection/mod.rs",
            "// write_message(stream, &x) is a plain write\nfn f() { let s = \"msg.refuse(\"; }\n",
        ),
    ];
    for (path, text) in negatives {
        let found = reply_write_breaches(path, text);
        assert!(
            found.is_empty(),
            "the rule reports {found:?} for: {path}: {text}"
        );
    }
}

/// The folder is walked and the one bounded writer exists: a rule over a folder it never reads,
/// or against a helper that lost its writes, would pass for nothing.
#[test]
fn the_rule_reads_the_connection_folder_and_the_reply_helper_exists() {
    let files = super::walked();
    for expected in [
        "src/serve/connection/mod.rs",
        "src/serve/connection/in_flight.rs",
        "src/serve/connection/library_only.rs",
        "src/serve/connection/worker.rs",
    ] {
        assert!(
            files.iter().any(|file| file.path == expected),
            "the walk misses {expected}"
        );
    }
    let helper = files
        .iter()
        .find(|file| file.path == "src/serve/timeouts.rs")
        .and_then(pleochroma_rules::SourceFile::text)
        .expect("src/serve/timeouts.rs is walked");
    for writer in WRITERS.iter().take(2) {
        assert!(
            helper.contains(writer),
            "ReplyWrites no longer writes with {writer}"
        );
    }
}
