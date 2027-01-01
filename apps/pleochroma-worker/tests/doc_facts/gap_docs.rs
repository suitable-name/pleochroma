//! Sentences of the README and the documents that earlier rounds corrected, held as phrases the
//! text must say and stale phrases it must not bring back (the numbers are rows of the facts
//! table). A phrase is read with white space collapsed, so a sentence may wrap.

use super::{
    gap_sources::{Sentence, problems},
    tree::{anchors, read_doc},
};

const README: &str = "README.md";

/// What the README says about the build, the update
/// notice, the refusal log line, the bind flags and the reference sections.
pub const README_SENTENCES: &[Sentence] = &[Sentence {
    file: README,
    says: &[
        // The default build has `worker` and the GPU; library-only is a flag away.
        "(on in the default build, since `gui` and `gpu` imply it)",
        "`--no-default-features` alone builds the library-only server",
        "serves the **library** protocol only; a `worker` build (the default build is one) serves both",
        "Windows, macOS and Linux",
        // Both paths of the new-version notice, the record and the setting.
        "### New-version notice",
        "**The window** asks at most once every 24 hours, on a thread of its own (at most 2 s)",
        "**A command** asks at most once every 24 hours, on a thread of its own (at most 2 s)",
        "remembers the answer in `update-check.json` (in `%LOCALAPPDATA%\\pleochroma`, \
         `$XDG_STATE_HOME/pleochroma` or `~/.local/state/pleochroma`)",
        "`serve` and `join` log the remembered notice at start, with no request on that path, \
         so a service journal shows it",
        "so does the `update_check` setting turned off in the settings file",
        // The refusal line the code logs, and a link that leads somewhere.
        "`rejecting viewer certificate <fingerprint>: not present in <allowlist path>`",
        "(`rejecting worker certificate",
        "](docs/architecture.md#cancellation)",
        // No arguments, the four bind flags, host or ip, what a refusal is on.
        "no arguments at all does too in a build without `gui`",
        "`--bind <ip:port>`",
        "`--enroll-bind <ip:port>`",
        "`--worker-bind <ip:port>`",
        "`--worker-enroll-bind <ip:port>`",
        "(--host <name> | --ip <addr>)",
        "at least one of `--host <name>` / `--ip <addr>`",
        "a different protocol version or crate version is refused unconditionally",
        "a different source hash of the physics code only logs a warning",
        // The engine is in the render reference, the reference has its own section.
        "[--engine <path|ray>]",
        "## Scene and protocol reference",
        "and what the wire carries",
        // The examples give the token as a file, so it stays out of the shell history.
        "join --coordinator coordinator.example:7880 --token-file <token-file> --cert-dir worker-cert",
        "cert claim --token-file <token-file> --addr coordinator.example:7879 --out certs",
        "`--token-file <file holding the token>` the first time",
        // The bare line, the library switch, the engine flag and what `--config` does headless.
        "Started with no arguments, the program opens the coordinator window",
        "[--db <path> | --no-library]",
        "| `--no-library` | off |",
        "| `--engine <path\\|ray>` | no |",
        "`cert issue-token` takes the coordinator's name and ports for the pairing link from it",
    ],
    never: &[
        "off-by-default `worker`",
        "A default build serves the **library** protocol only",
        "Optional, off by default",
        "At start, before the command runs",
        "Only then it logs one `info` line",
        "rejecting client certificate",
        "](#cancellation)",
        "this is verified behavior",
        "`--bind <host:port>`",
        "`--enroll-bind <host:port>`",
        "`--worker-bind <host:port>`",
        "`--worker-enroll-bind <host:port>`",
        "Rebuild both sides from the same source tree",
        "Release note",
        "release notes",
        "--token GW1-",
    ],
}];

/// The other documents: the default build in the architecture, the viewer name prefixes and the
/// build check in the security notes, the protocol additions without release-note framing.
pub const DOCUMENT_SENTENCES: &[Sentence] = &[
    Sentence {
        file: "docs/architecture.md",
        says: &[
            "because splitting measured **42% slower** than GPU-only",
            "a live view takes the own lane plus every idle worker, so with workers joined it becomes a Job",
        ],
        never: &[
            "the 0.7-old/0.3-new moving average above",
            "Optional, off by default",
        ],
    },
    Sentence {
        file: "docs/security.md",
        says: &[
            "`--name` may not start with `worker:`, `monitor:` or `admin:`",
            "A viewer label may not start with `worker:`, `monitor:` or `admin:`",
            "an unknown source hash only logs a warning and pairs",
            // The run-time readers of `ca.key`, how names accumulate, what is wiped.
            "`serve` reads `ca.key` at run time, on three paths",
            "the start's server-certificate migration and the address watch's reissue",
            "A certificate is built from the settings' extra names and the addresses the computer has now, \
             and from nothing else",
            "The issued pairing code and link in an `Issued` reply are wiped when the reply (`IssuedToken`) \
             is dropped",
            // Reissued certificates list virtual adapters only as the fallback.
            "virtual adapters such as Hyper-V, WSL, Docker and VPN tunnels are left out unless nothing \
             else exists",
            // A certificate of no allowlist holds a slot only while the handshake and the `HELLO` read last.
            "The hold is bounded by the handshake deadline and the small `HELLO` read limit",
        ],
        never: &[
            "`--no-enroll` avoids this entirely",
            "The issued pairing code in an `Issued` reply is not covered",
        ],
    },
    Sentence {
        file: "docs/protocol.md",
        says: &[
            "## What the wire carries",
            "**Batches.**",
            "**Devices, status and logs.**",
            "**Single replies.**",
        ],
        never: &[
            "Release note",
            "## Release notes",
            "arrive in the same release",
            "moves to 50 in one update",
            "## What protocols 47 to 50 carry",
            "## What protocols 47 to 51 carry",
            "Protocol 47:",
            "Protocol 48:",
            "Protocol 49:",
            "Protocol 50:",
            "Protocol 51:",
        ],
    },
    Sentence {
        file: "docs/scene.md",
        says: &[],
        never: &["Release note"],
    },
];

/// The README's Testing section is about tests: it names no render engine, and the heading of
/// the engine reference is not inside it. The cancellation link of the README leads to a heading.
pub fn structure_problems() -> Vec<String> {
    let readme = read_doc(README).text;
    let mut out = Vec::new();
    match readme.find("\n## Testing\n") {
        Some(start) => {
            let body = &readme[start + 1..];
            let end = body[3..].find("\n## ").map_or(body.len(), |n| n + 3);
            for stale in ["--engine", "Ray-Traced Engine", "Release note"] {
                if body[..end].contains(stale) {
                    out.push(format!("the README's Testing section holds {stale:?}"));
                }
            }
        }
        None => out.push("the README has no Testing section".to_owned()),
    }
    let architecture = read_doc("docs/architecture.md").text;
    if !anchors(&architecture)
        .iter()
        .any(|anchor| anchor == "cancellation")
    {
        out.push("docs/architecture.md has no `Cancellation` heading".to_owned());
    }
    out
}

/// Every problem of the sentence lists of this file.
pub fn all_problems() -> Vec<String> {
    let mut out = problems(README_SENTENCES);
    out.extend(problems(DOCUMENT_SENTENCES));
    out.extend(structure_problems());
    out
}
