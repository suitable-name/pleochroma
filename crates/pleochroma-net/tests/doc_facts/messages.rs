//! Sentences of the message docs and the README, each held against what the code has.

use super::{Fact, Rel, check, values_after};

const HELLO: &str = include_str!("../../src/messages/hello.rs");
const ZONING: &str = include_str!("../../src/messages/zoning.rs");
const JOB: &str = include_str!("../../src/messages/job.rs");
const MESSAGES: &str = include_str!("../../src/messages/mod.rs");
const WIRE: &str = include_str!("../../src/messages/stream/wire.rs");
const TYPES: &str = include_str!("../../src/messages/stream/types.rs");
const FINAL_IMAGE: &str = include_str!("../../src/messages/final_image.rs");
const README: &str = include_str!("../../README.md");

/// One row about a sentence that must be gone: `stated` says whether the text still holds it.
fn absent(row: &'static str, file: &'static str, text: &str, needle: &str) -> Fact {
    let state = if text.contains(needle) {
        "present"
    } else {
        "absent"
    };
    Fact {
        row,
        file,
        stated: vec![state.to_owned()],
        rel: Rel::Equal,
        code: vec!["absent".to_owned()],
    }
}

/// The `Welcome::zoning` doc says a coordinator advertises zoning; the code does.
#[test]
fn welcome_zoning_doc_says_a_coordinator_advertises_it() {
    let doc_says_advertises = if HELLO.contains("advertises it as well and forwards") {
        "advertises"
    } else {
        "missing"
    };
    check(&[
        absent(
            "Welcome::zoning is not `false` for a coordinator",
            "src/messages/hello.rs",
            HELLO,
            "`false` for a coordinator",
        ),
        Fact {
            row: "Welcome::zoning doc: a coordinator advertises it",
            file: "src/messages/hello.rs",
            stated: vec![doc_says_advertises.to_owned()],
            rel: Rel::Equal,
            code: vec!["advertises".to_owned()],
        },
    ]);
}

/// The zoning doc names the enum indices the `ClientMessage` docs give.
#[test]
fn zoning_doc_names_the_last_client_message_index() {
    let start = TYPES.find("pub enum ClientMessage").unwrap_or(0);
    let tail = &TYPES[start..];
    let end = tail[1..]
        .find("\npub enum ")
        .map_or(tail.len(), |at| at + 1);
    let highest = values_after(&tail[..end], "index ")
        .iter()
        .filter_map(|value| value.parse::<u32>().ok())
        .max()
        .map(|value| value.to_string())
        .into_iter()
        .collect();
    check(&[
        Fact {
            row: "zoning.rs: the variants appended after index 9 reach the last index",
            file: "src/messages/zoning.rs",
            stated: values_after(ZONING, "up to index "),
            rel: Rel::Equal,
            code: highest,
        },
        Fact {
            row: "zoning.rs: ZoningPayload is index 9",
            file: "src/messages/zoning.rs",
            stated: values_after(ZONING, "enum index "),
            rel: Rel::Equal,
            code: values_after(TYPES, "no protocol bump; index "),
        },
    ]);
}

/// The crate docs do not claim "no compatibility shim" (the zoning marker and the
/// path-cache flag in a request id are two), and the diagram lists the batch and job messages.
#[test]
fn message_docs_name_the_shims_and_the_whole_diagram() {
    let head: String = MESSAGES.lines().take(40).collect::<Vec<_>>().join("\n");
    let names = [
        "BatchRenderRequest",
        "Job",
        "BatchItemProgress",
        "BatchItemDone",
        "BatchItemFailed",
        "BatchDone",
        "Preparing",
        "JobResponse",
    ];
    check(&[
        absent(
            "messages docs do not claim no compatibility shim",
            "src/messages/mod.rs",
            MESSAGES,
            "no compatibility shim",
        ),
        Fact {
            row: "the diagram lists the batch and job messages",
            file: "src/messages/mod.rs",
            stated: names
                .iter()
                .filter(|name| head.contains(**name))
                .map(|name| (*name).to_owned())
                .collect(),
            rel: Rel::Equal,
            code: names.iter().map(|name| (*name).to_owned()).collect(),
        },
    ]);
}

/// The payload-carrying variants the docs list are the variants `payload_len()` answers.
#[test]
fn payload_variant_lists_match_payload_len() {
    let mut code: Vec<String> = TYPES
        .lines()
        .filter(|line| line.contains("=> Some(h.payload_len)"))
        .flat_map(|line| values_after(line, "Self::"))
        .collect();
    code.sort();
    let sorted = |text: &str| {
        let mut names = values_after(text, "`");
        names.sort();
        names
    };
    let wire_head: String = WIRE.lines().skip(2).take(2).collect::<Vec<_>>().join("\n");
    let wire_doc = wire_head
        .split_once("for ")
        .map_or(String::new(), |(_, names)| names.to_owned());
    let types_doc: String = TYPES
        .lines()
        .skip_while(|line| !line.starts_with("/// `Frame`, `Preview`, `DisplayFrame`"))
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    check(&[
        Fact {
            row: "wire.rs module doc lists the payload-carrying variants",
            file: "src/messages/stream/wire.rs",
            stated: sorted(&wire_doc),
            rel: Rel::Equal,
            code: code.clone(),
        },
        Fact {
            row: "StreamEvent doc lists the payload-carrying variants",
            file: "src/messages/stream/types.rs",
            stated: sorted(&types_doc),
            rel: Rel::Equal,
            code,
        },
    ]);
}

/// `#[serde(default)]` on postcard-only fields has no effect and is absent from the
/// final-picture types, and the README does not call rejection "the wrong shape".
#[test]
fn postcard_only_fields_carry_no_serde_default_and_the_readme_names_refusal() {
    check(&[
        absent(
            "final_image.rs has no serde(default)",
            "src/messages/final_image.rs",
            FINAL_IMAGE,
            "#[serde(default)]",
        ),
        absent(
            "stream types have no serde(default)",
            "src/messages/stream/types.rs",
            TYPES,
            "#[serde(default)]",
        ),
        absent(
            "README does not call discovery by rejection the wrong shape",
            "README.md",
            README,
            "the wrong shape",
        ),
    ]);
}

/// The code lines (comments dropped) of the item whose signature starts with `signature`, up to
/// the closing brace at the start of a line.
fn code_of_item(text: &str, signature: &str) -> String {
    let Some(at) = text.find(signature) else {
        return String::new();
    };
    let rest = &text[at..];
    let end = rest.find("\n}").map_or(rest.len(), |end| end + 2);
    rest[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The writers and the `tagged` helper serialise from the borrow.
///
/// None of them clones, copies or boxes the payload, which is the allocation that boxing
/// `ClientMessage::Job(Box<..>)` would need. A clone-counting payload is not possible, because
/// the writers take the concrete `&JobRequest`, `&JobInfo` and `&ZoningPayload`, whose fields
/// are plain data. The byte equality with the tagged encoding is pinned by the in-crate tests.
#[test]
fn the_payload_writers_serialise_from_the_borrow_without_a_clone() {
    let forbidden = [".clone()", ".to_owned()", ".to_vec()", "Box::new", "Box<"];
    let items = [
        ("src/messages/job.rs", JOB, "fn tagged<T: Serialize>("),
        ("src/messages/job.rs", JOB, "pub fn write_job_request<"),
        ("src/messages/job.rs", JOB, "pub fn write_job_result<"),
        (
            "src/messages/zoning.rs",
            ZONING,
            "pub fn write_zoning_payload<",
        ),
    ];
    let facts: Vec<Fact> = items
        .iter()
        .map(|(file, text, signature)| {
            let code = code_of_item(text, signature);
            let found: Vec<String> = if code.is_empty() {
                vec!["the item was not found".to_owned()]
            } else {
                forbidden
                    .iter()
                    .filter(|needle| code.contains(**needle))
                    .map(|needle| (*needle).to_owned())
                    .collect()
            };
            Fact {
                row: "payload writer clones nothing",
                file,
                stated: if found.is_empty() {
                    vec!["serialises from the borrow".to_owned()]
                } else {
                    found
                },
                rel: Rel::Equal,
                code: vec!["serialises from the borrow".to_owned()],
            }
        })
        .collect();
    check(&facts);
}
