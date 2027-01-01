//! What the README, `lib.rs` and the manifest say about the crate's modules, its peer roles and
//! the sockets it touches, against the code.

use std::{collections::BTreeSet, path::Path};

use pleochroma_rules::Scan;

use super::{Fact, Rel, check};

/// Whether `path` names a file with the extension `extension`, any letter case.
fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

const README: &str = include_str!("../../README.md");
const LIB: &str = include_str!("../../src/lib.rs");
const MANIFEST: &str = include_str!("../../Cargo.toml");
const HELLO: &str = include_str!("../../src/messages/hello.rs");
const FRAMING: &str = include_str!("../../src/framing/mod.rs");
const HANDSHAKE: &str = include_str!("../../src/handshake/mod.rs");
const TLS: &str = include_str!("../../src/tls/mod.rs");
const CLIENT_MESSAGE: &str = include_str!("../../src/messages/stream/types.rs");
const TILT: &str = include_str!("../../src/messages/tilt.rs");
const LIBRARY_PROTOCOL: &str = include_str!("../../src/library/protocol.rs");
const ADMIN_PROTOCOL: &str = include_str!("../../src/admin/protocol.rs");
/// The enrollment listener lives in the worker; its request cap is the value the handshake doc
/// names. The file belongs to another crate, so it is read at run time, not compiled in.
const WORKER_ENROLL_PATH: &str = "../../apps/pleochroma-worker/src/enroll/connection.rs";

/// The text of the worker's enrollment listener.
fn worker_enroll() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(WORKER_ENROLL_PATH);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// `text` with the line breaks and the comment markers (`//!`, `///`) folded to single spaces.
fn flat(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.trim_start()
                .trim_start_matches("//!")
                .trim_start_matches("///")
                .trim()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The number a small English count word names (`two` is 2), or `None`.
fn number_word(word: &str) -> Option<u64> {
    let words = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    let lower = word.to_ascii_lowercase();
    words
        .iter()
        .position(|candidate| *candidate == lower)
        .and_then(|at| u64::try_from(at).ok())
}

/// The value of `const NAME: ... = a * b * ...;` in `text` (a product of integer literals).
fn const_value(text: &str, name: &str) -> u64 {
    let needle = format!("const {name}:");
    let line = text
        .lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("no `{needle}` in the text"));
    let (_, rest) = line.split_once('=').expect("a const has a value");
    rest.trim()
        .trim_end_matches(';')
        .split('*')
        .map(|term| term.trim().parse::<u64>().expect("an integer literal"))
        .product()
}

/// Every file of the crate (`src`, `tests`, `examples`, ...) as its path and text.
fn crate_files() -> Vec<(String, String)> {
    Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .walk()
        .expect("the crate sources can be read")
        .into_iter()
        .filter_map(|file| file.text().map(|text| (file.path.clone(), text.to_owned())))
        .collect()
}

/// The text between the first `from` and the next `to` after it.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let Some(at) = text.find(from) else {
        return "";
    };
    let rest = &text[at + from.len()..];
    rest.find(to).map_or("", |end| &rest[..end])
}

/// The `pub mod` names of `lib.rs`, sorted, without the helper that has no row in the texts.
fn code_modules() -> Vec<String> {
    let mut names: Vec<String> = LIB
        .lines()
        .filter_map(|line| line.strip_prefix("pub mod "))
        .filter_map(|rest| rest.strip_suffix(';'))
        .filter(|name| *name != "atomic_write")
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

/// The first backticked word of each `//! - ` bullet of the module list of `lib.rs`, sorted.
fn lib_bullet_modules() -> Vec<String> {
    let mut names: Vec<String> = LIB
        .lines()
        .skip_while(|line| *line != "//! # Modules")
        .filter_map(|line| line.strip_prefix("//! - "))
        .filter_map(|rest| rest.split('`').nth(1))
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

/// The module names of the first column of the README's module table, sorted.
fn readme_table_modules() -> Vec<String> {
    let mut names: Vec<String> = README
        .lines()
        .skip_while(|line| !line.starts_with("| Module |"))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| line.trim_start_matches('|').split('|').next())
        .flat_map(|cell| cell.split(" / "))
        .map(|name| name.trim().trim_matches('`').to_owned())
        .collect();
    names.sort();
    names
}

/// The variant names of `PeerRole`, in declaration order.
fn peer_roles() -> Vec<String> {
    HELLO
        .lines()
        .skip_while(|line| !line.starts_with("pub enum PeerRole"))
        .skip(1)
        .take_while(|line| *line != "}")
        .map(str::trim)
        .filter(|line| !line.starts_with("///"))
        .filter_map(|line| line.strip_suffix(','))
        .map(str::to_owned)
        .collect()
}

/// The module table of the README and the module list of `lib.rs` name every module,
/// `admin`, `pairing`, `netinfo` and `discovery` included.
#[test]
fn the_readme_and_lib_rs_list_every_module() {
    check(&[
        Fact {
            row: "README module table lists every pub mod of lib.rs",
            file: "README.md",
            stated: readme_table_modules(),
            rel: Rel::Equal,
            code: code_modules(),
        },
        Fact {
            row: "lib.rs module list names every pub mod",
            file: "src/lib.rs",
            stated: lib_bullet_modules(),
            rel: Rel::Equal,
            code: code_modules(),
        },
    ]);
    let modules = code_modules();
    for name in ["admin", "pairing", "netinfo", "discovery"] {
        assert!(modules.iter().any(|m| m == name), "lib.rs lost `{name}`");
    }
}

/// The README's `HELLO` line lists the four peer roles the code has.
#[test]
fn the_readme_hello_line_lists_the_peer_roles_of_the_code() {
    let stated: Vec<String> = README
        .lines()
        .find_map(|line| line.split_once("role: ").map(|(_, rest)| rest))
        .and_then(|rest| rest.split(',').next())
        .map_or_default(|roles| roles.split(" | ").map(|r| r.trim().to_owned()).collect());
    check(&[Fact {
        row: "README HELLO roles are the variants of PeerRole",
        file: "README.md",
        stated,
        rel: Rel::Equal,
        code: peer_roles(),
    }]);
}

/// No text says the crate opens no sockets or one single connection; each says it
/// accepts no connections and names the pieces that do reach outside.
#[test]
fn the_texts_name_the_sockets_the_crate_opens() {
    for (file, text) in [
        ("README.md", README),
        ("src/lib.rs", LIB),
        ("Cargo.toml", MANIFEST),
    ] {
        let text = text.replace("\n//! ", " ");
        assert!(text.contains("accepts no connections"), "{file}");
        assert!(!text.contains("opens no listening sockets"), "{file}");
        assert!(!text.contains("one outbound TCP connection"), "{file}");
    }
    for name in ["claim_any", "mDNS", "UDP socket", "icacls"] {
        assert!(README.contains(name), "README does not mention {name}");
    }
    assert!(
        MANIFEST.contains("mDNS"),
        "the manifest's pairing text names discovery"
    );
}

/// The protocols the code has, by the item that is the request side of each.
fn protocols_of_the_code() -> Vec<String> {
    [
        ("render", CLIENT_MESSAGE, "pub enum ClientMessage"),
        ("tilt curves", TILT, "pub struct TiltCurvesRequest"),
        ("library", LIBRARY_PROTOCOL, "pub enum LibraryRequest"),
        ("admin", ADMIN_PROTOCOL, "pub enum AdminRequest"),
    ]
    .into_iter()
    .filter(|(_, text, item)| text.contains(item))
    .map(|(name, _, _)| name.to_owned())
    .collect()
}

/// The README names the protocols that share a connection and the one that follows
/// (the count it spells out and the names it bolds) as the code has them.
#[test]
fn the_readme_names_the_protocols_the_code_has() {
    let text = flat(README);
    let paragraph = between(&text, "Three protocols", "`HELLO` role is");
    let stated: Vec<String> = paragraph
        .split("**")
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    check(&[Fact {
        row: "README protocols are the request families of the code",
        file: "README.md",
        stated: stated.clone(),
        rel: Rel::Equal,
        code: protocols_of_the_code(),
    }]);
    let spelled = number_word("three").expect("a count word");
    assert!(text.contains("Three protocols share"), "the count word");
    assert!(
        text.contains("A fourth, the **admin**"),
        "the fourth protocol"
    );
    assert_eq!(
        u64::try_from(stated.len()).expect("a small count"),
        spelled + 1,
        "the README spells out three protocols and a fourth"
    );
}

/// The 1 MiB sentences of the README (the control frame cap, the up-front commit) and
/// the reserve share against the framing constants.
#[test]
fn the_readme_framing_sizes_match_the_constants() {
    let text = flat(README);
    let mib = |bytes: u64| (bytes / (1024 * 1024)).to_string();
    let share = match const_value(FRAMING, "RESERVE_SHARE_DIVISOR") {
        2 => "a half",
        4 => "a quarter",
        8 => "an eighth",
        _ => "no named share",
    };
    check(&[
        Fact {
            row: "README control frame cap is MAX_CONTROL_FRAME_LEN",
            file: "README.md",
            stated: vec![between(&text, "`framing::MAX_CONTROL_FRAME_LEN` (", " MiB)").to_owned()],
            rel: Rel::Equal,
            code: vec![mib(const_value(FRAMING, "MAX_CONTROL_FRAME_LEN"))],
        },
        Fact {
            row: "README up-front commit is INITIAL_PAYLOAD_CAPACITY",
            file: "README.md",
            stated: vec![between(&text, "commits at most ", " MiB").to_owned()],
            rel: Rel::Equal,
            code: vec![mib(const_value(FRAMING, "INITIAL_PAYLOAD_CAPACITY"))],
        },
        Fact {
            row: "README reserve share is RESERVE_SHARE_DIVISOR",
            file: "README.md",
            stated: vec![between(&text, "reserved only once ", " of it has arrived").to_owned()],
            rel: Rel::Equal,
            code: vec![share.to_owned()],
        },
    ]);
}

/// `tls/mod.rs` counts its hand-written `ServerCertVerifier`s; the crate has that many
/// `impl ServerCertVerifier for`.
#[test]
fn the_tls_doc_counts_the_hand_written_verifiers() {
    let text = flat(TLS);
    let marker = " hand-written `ServerCertVerifier`s";
    let stated = text
        .find(marker)
        .and_then(|at| text[..at].rsplit(' ').next())
        .and_then(number_word)
        .map(|count| count.to_string())
        .into_iter()
        .collect();
    let needle = concat!("impl ServerCertVerifier", " for");
    let implemented: usize = crate_files()
        .iter()
        .filter(|(path, _)| path.starts_with("src/") && has_extension(path, "rs"))
        .map(|(_, text)| text.matches(needle).count())
        .sum();
    check(&[Fact {
        row: "tls/mod.rs verifier count is the impls of ServerCertVerifier",
        file: "src/tls/mod.rs",
        stated,
        rel: Rel::Equal,
        code: vec![implemented.to_string()],
    }]);
}

/// The `MAX_HELLO_LEN` doc names the enrollment request cap; it is the worker's
/// `MAX_ENROLL_REQUEST_LEN`.
#[test]
fn the_hello_doc_names_the_enrollment_request_cap() {
    let text = flat(HANDSHAKE);
    check(&[Fact {
        row: "MAX_HELLO_LEN doc enrollment cap is MAX_ENROLL_REQUEST_LEN",
        file: "src/handshake/mod.rs",
        stated: vec![between(&text, "under its own ", "-byte cap").to_owned()],
        rel: Rel::Equal,
        code: vec![const_value(&worker_enroll(), "MAX_ENROLL_REQUEST_LEN").to_string()],
    }]);
}

/// The area a file that uses `serde_json` belongs to: the module of a `src` file, the test
/// target (a file or a folder of one name) of a `tests` file.
fn serde_json_area(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    let second = parts
        .get(1)
        .copied()
        .unwrap_or_default()
        .trim_end_matches(".rs");
    if parts.first() == Some(&"src") {
        second.to_owned()
    } else {
        format!("{}/{second}", parts.first().copied().unwrap_or_default())
    }
}

/// The comment above the `serde_json` dev-dependency names the areas that use it.
#[test]
fn the_manifest_names_the_users_of_serde_json() {
    let lines: Vec<&str> = MANIFEST.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with("serde_json ="))
        .expect("the manifest has the serde_json dev-dependency");
    let mut comment: Vec<&str> = lines[..at]
        .iter()
        .rev()
        .take_while(|line| line.starts_with('#'))
        .copied()
        .collect();
    comment.reverse();
    let stated: BTreeSet<String> = comment
        .join(" ")
        .split('`')
        .skip(1)
        .step_by(2)
        .map(|item| {
            item.trim_end_matches('/')
                .trim_end_matches(".rs")
                .to_owned()
        })
        .collect();
    let needle = concat!("serde_json", "::");
    let code: BTreeSet<String> = crate_files()
        .iter()
        .filter(|(path, text)| has_extension(path, "rs") && text.contains(needle))
        .map(|(path, _)| serde_json_area(path))
        .collect();
    check(&[Fact {
        row: "Cargo.toml serde_json comment names the files that import it",
        file: "Cargo.toml",
        stated: stated.into_iter().collect(),
        rel: Rel::Equal,
        code: code.into_iter().collect(),
    }]);
}

/// The test files the README's testing section names exist, and what it says about
/// the `render` feature, the private test CA and the loopback listeners holds.
#[test]
fn the_readme_testing_section_matches_the_tests() {
    let section = README
        .split_once("\n## Testing")
        .and_then(|(_, rest)| rest.split("\n## ").next())
        .unwrap_or_default();
    let files = crate_files();
    let named: Vec<String> = section
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|item| item.starts_with("tests/") && has_extension(item, "rs"))
        .map(str::to_owned)
        .collect();
    let existing: Vec<String> = named
        .iter()
        .filter(|name| files.iter().any(|(path, _)| path == *name))
        .cloned()
        .collect();
    check(&[Fact {
        row: "README testing section names existing test files",
        file: "README.md",
        stated: named,
        rel: Rel::Equal,
        code: existing,
    }]);
    let manifest = MANIFEST.lines().collect::<Vec<_>>().join("\n");
    assert!(
        section.contains("(`render` feature only)")
            && manifest.contains("name = \"scene_roundtrip\"\nrequired-features = [\"render\"]"),
        "scene_roundtrip is `render` only in the README and the manifest"
    );
    let dev = manifest
        .split("[dev-dependencies]")
        .nth(1)
        .unwrap_or_default();
    assert!(
        section.contains("`tls::test_pki`")
            && files.iter().any(|(path, _)| path == "src/tls/test_pki.rs")
            && dev.contains("rcgen"),
        "the private test CA of the TLS tests"
    );
    assert!(
        section.contains("`127.0.0.1`")
            && files
                .iter()
                .any(|(path, text)| path == "src/enroll/tests.rs" && text.contains("127.0.0.1")),
        "the enrollment tests bind the loopback interface"
    );
}
