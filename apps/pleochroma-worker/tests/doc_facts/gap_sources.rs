//! Doc comments of the source files that a fix round corrected, held as sentences: each entry
//! names a file, the phrases its comments must still say and the stale phrases they must not
//! bring back. A comment is read as prose (the `//!`, `///` and `//` markers are dropped and white
//! space is collapsed, so a sentence may wrap). Where a behavior exists, a test of the module
//! owns it; the entries here are for the sentences that state no behavior of their own.

use super::tree::{worker_dir, workspace_dir};
use std::fs;

/// One file and what its comments say.
pub struct Sentence {
    pub file: &'static str,
    pub says: &'static [&'static str],
    pub never: &'static [&'static str],
}

/// The prose of a source file: comment markers dropped, white space collapsed.
fn prose(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim_start();
            ["//!", "///", "//"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .collect();
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The file below the crate directory, or below the workspace root for a `crates/` path.
fn read(rel: &str) -> String {
    let base = if rel.starts_with("crates/") || rel.starts_with("apps/") {
        workspace_dir()
    } else {
        worker_dir()
    };
    let path = base.join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

/// The problems of a list of sentences, one line each.
pub fn problems(list: &[Sentence]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in list {
        let text = prose(&read(entry.file));
        for phrase in entry.says {
            if !text.contains(phrase) {
                out.push(format!("{} no longer says {phrase:?}", entry.file));
            }
        }
        for phrase in entry.never {
            if text.contains(phrase) {
                out.push(format!("{} says {phrase:?} again", entry.file));
            }
        }
    }
    out
}

/// The platform module names its five services and refuses other targets with
/// the exact cfg the three supported targets leave out.
pub const PLATFORM: &[Sentence] = &[Sentence {
    file: "src/platform/mod.rs",
    says: &[
        "The five coordinator services are keeping the computer awake (`KeepAwake`)",
        "(`firewall_state`, `network_profile`)",
        "([`autostart`])",
        "([`instance`])",
        "([`tray`], `gui` builds)",
        "per-user application data path ([`user_data_dir`])",
        "is built for Windows, macOS and Linux",
        "feature = \"gui\", not(any(windows, target_os = \"macos\", target_os = \"linux\"))",
        "compile_error!(",
        "--no-default-features --features worker",
    ],
    never: &["awake, and the read-only firewall"],
}];

/// The coordinator's module list and the sentences its corrections left.
pub const COORDINATOR: &[Sentence] = &[
    Sentence {
        file: "src/coordinator/mod.rs",
        says: &[
            "[`tilt`], `ri_range` and `pattern_score` route their single-reply analysis requests",
            "the steps they share are in `forward`, the viewer poll's time budget in `budget`",
            "`live_pass` (`adaptive-sampling` builds) forwards an adaptive `LivePassRequest` whole to one idle joined worker",
            "through the relay in `relay`",
            "(else this build's `MIN_CADENCE_FLOOR_MS`: the workers' reported floors are not consulted)",
        ],
        never: &["the own lane's cadence floor (else the workers')"],
    },
    Sentence {
        file: "src/coordinator/registry.rs",
        says: &[
            "a returned [`WorkerHandle`] whose holder saw the stream's own events",
            "so a handle that was held without any I/O does not make a silent connection look fresh",
        ],
        never: &[],
    },
    Sentence {
        file: "src/coordinator/lanes/chunk.rs",
        says: &["[`Reply::settle`] decides it in one place"],
        never: &["never trips the deadline mid-transfer"],
    },
    Sentence {
        file: "src/coordinator/lanes/mod.rs",
        says: &["(bounded by its absolute deadline, and only after a long silence)"],
        never: &[],
    },
    Sentence {
        file: "src/coordinator/live_pass.rs",
        says: &[
            "`DONE { cancelled: true }` after a `CANCEL`",
            "the viewer still receives the worker's terminal event",
        ],
        never: &[],
    },
    Sentence {
        file: "src/coordinator/job/mod.rs",
        says: &[
            "The per-viewer limit follows what a job takes, not its transfer mode.",
            "waits in its viewer's FIFO: one active job per viewer certificate; whole-image jobs count against [`JobConfig::jobs_per_viewer`] instead.",
            "Direct own-lane requests are exempt",
        ],
        never: &["`producer::run`, the one caller, could pass one"],
    },
];

/// The analysis requests run on a scoped thread, and the library comments are exact.
pub const SERVE_DOCS: &[Sentence] = &[
    Sentence {
        file: "src/serve/ri_range.rs",
        says: &["on a scoped thread while the connection thread polls the socket for a `CANCEL`"],
        never: &["run inline on the connection thread"],
    },
    Sentence {
        file: "src/serve/pattern_score.rs",
        says: &[
            "runs on a scoped thread while the connection thread polls the socket for a `CANCEL`",
        ],
        never: &[
            "run inline on the connection thread",
            "The machine's parallelism, at most 16",
        ],
    },
    Sentence {
        file: "src/serve/pattern_score.rs",
        says: &["let environment = canonical_environment();"],
        never: &["IsoHemisphere.studio"],
    },
    Sentence {
        file: "src/serve/tilt.rs",
        says: &["The sweep takes no lighting: it rates under the tilt standard"],
        never: &["lighting_preset.studio", "canonical_environment"],
    },
    Sentence {
        file: "crates/pleochroma-net/src/messages/tilt.rs",
        says: &[
            "every curve is scored under the one grading standard, `pleochroma::color::metrics::canonical_environment()`",
        ],
        never: &[],
    },
    Sentence {
        file: "src/serve/tilt.rs",
        says: &[
            "# One reply at the end, on a scoped thread",
            "A `CANCEL` therefore takes effect within one pose, also during the last axis",
        ],
        never: &[
            "TILT_CURVES and RI_RANGE",
            "Zones of a request pipelined behind this one are kept for it",
            "permit-acquiring helper",
            "inline on the connection thread",
            "at most 16",
            "at most one axis",
        ],
    },
    Sentence {
        file: "src/serve/library/mod.rs",
        says: &[
            "so a reply is one snapshot",
            "inside one read transaction (`Database::read_design_snapshot`), so the token always belongs to the content it came with",
            "so a token taken before such a write never validates after it",
        ],
        never: &["older than the content", "primary-key lookup"],
    },
    Sentence {
        file: "src/serve/library/convert.rs",
        says: &["so the token always belongs to the content it is"],
        never: &["older than the content", "primary-key lookup"],
    },
    Sentence {
        file: "src/serve/library/handlers.rs",
        says: &[],
        never: &["so the conversion never saturates", "'s .asc attachment"],
    },
    Sentence {
        file: "src/serve/zoning.rs",
        says: &["claimed by the request it names"],
        never: &["consumed on use"],
    },
];

/// The emitter's corrected sentences.
pub const EMITTER: &[Sentence] = &[
    Sentence {
        file: "src/stream_emit/emitter/accum.rs",
        says: &[
            "Called by [`EmitterAccum::swap_and_fold`] (the emitter's tick and final emission) and",
        ],
        never: &["The only caller is `EmitterAccum::swap_and_fold`"],
    },
    Sentence {
        file: "src/stream_emit/mod.rs",
        says: &["~50 setsockopt syscalls/s"],
        never: &["~100 setsockopt", "about 100 setsockopt"],
    },
    Sentence {
        file: "src/stream_emit/producer.rs",
        says: &["deterministic in the merge order, not bit for bit"],
        never: &["bit-deterministic for a fixed chunk partition"],
    },
    Sentence {
        file: "src/stream_emit/tests/liveness.rs",
        says: &["`run_stream_with` takes any producer"],
        never: &["only with a real tracer thread"],
    },
    Sentence {
        file: "src/stream_emit/emitter/mod.rs",
        says: &[],
        never: &["computed once by `run_stream`"],
    },
    Sentence {
        file: "src/stream_emit/emitter/emit.rs",
        says: &["the cadence pacing"],
        never: &["backstop machinery", "super::wait_for_tracer_to_stop"],
    },
    Sentence {
        file: "src/stream_emit/tracer.rs",
        says: &[],
        never: &["clippy's argument"],
    },
    Sentence {
        file: "src/serve/tests/mod.rs",
        says: &["the `FinalOnly` single `FRAME`"],
        never: &["`FinalOnly` progress"],
    },
    Sentence {
        file: "src/cli/args.rs",
        says: &["read from `--token -` (standard input) or `--token-file <path>`"],
        never: &["--token GW1-"],
    },
    Sentence {
        file: "src/join/mod.rs",
        says: &["`--token -` (standard input) or `--token-file <path>`"],
        never: &["--token GW1-"],
    },
    Sentence {
        file: "ui/pages/render_add_dialog.slint",
        says: &["background: Theme.swatch-white;"],
        never: &["the only literal color", "background: white;"],
    },
    Sentence {
        file: "src/serve/tests/live_pass.rs",
        says: &[],
        never: &["consecutive_passes_on_one_connection_add_up_to_the_longer_pass"],
    },
];

/// The certificate and enrollment texts that describe the code as it is.
pub const CERTIFICATES: &[Sentence] = &[
    Sentence {
        file: "src/pki/mod.rs",
        says: &[
            "with four client roles (viewer, joining worker, and the remote-administration monitor and admin",
            "allowlist-monitors.txt trusted MONITOR certificate fingerprints",
            "allowlist-admins.txt trusted ADMIN certificate fingerprints",
            "issue.secret the operator secret `cert issue-token` presents",
            "only then do two renames follow back to back, the certificate first",
            "Only a crash exactly between the two renames can leave the new certificate beside the old key",
            "`issue-client` takes `viewer` or `worker`",
            "a running coordinator calls this for each enrollment token and each certificate reissue",
        ],
        never: &[
            "two client roles",
            "the key is moved into place atomically",
            "Each `issue-*` subcommand is a fresh process",
        ],
    },
    Sentence {
        file: "src/pki/role.rs",
        says: &["# One allowlist per role"],
        never: &["two allowlist files"],
    },
    Sentence {
        file: "src/enroll/mod.rs",
        says: &["(`allowlist-viewers.txt`, `allowlist-workers.txt`, ...)"],
        never: &["(`allowlist.txt`)", "authenticated-phase"],
    },
    Sentence {
        file: "src/enroll/mod.rs",
        says: &["so they also bound post-handshake connections"],
        never: &[],
    },
    Sentence {
        file: "src/enroll/mod.rs",
        says: &["A plain `Issue`, which carries no secret, is always refused"],
        never: &["sends its `Issue` name"],
    },
    Sentence {
        file: "src/enroll_client/link.rs",
        says: &["the one type with a `Debug` impl, [`QrStyle`], holds a drawing choice only"],
        never: &[],
    },
    Sentence {
        file: "src/enroll/registry.rs",
        says: &[
            "The implementation behind [`Self::issue_for_role`] and [`Self::issue_with_ttl`].",
            "It goes through one name rule first ([`clean_enrollment_name`]:",
        ],
        never: &[],
    },
];

/// The render core's entries and links.
pub const RENDER_CORE: &[Sentence] = &[
    Sentence {
        file: "src/render_core/mod.rs",
        says: &[
            "The whole-frame convenience entries `trace_samples` and `trace_samples_with_gpu` live in `test_support::trace`",
            "Called by `render_cmd` and by the serve batch path (`serve::connection::batch_trace`)",
        ],
        never: &[
            "used by `render_cmd`",
            "used by `stream_emit::tracer::run_tracer`",
            "Used by `stream_emit::tracer::run_tracer`",
        ],
    },
    Sentence {
        file: "src/render_core/live_cache.rs",
        says: &[],
        never: &["super::live::reference_live_pass"],
    },
];

/// The window's corrected docs. The pairing dialog says what it wipes;
/// the wizard names no hook, no twin type and no caller that does not exist.
pub const WINDOW: &[Sentence] = &[
    Sentence {
        file: "src/gui/pages/pair.rs",
        says: &[
            "What is wiped, and what is not.",
            "(`IssuedToken` wipes both on drop; `take_secrets` hands them over and the code is wiped at once)",
            "the link this dialog keeps while the code is live (`LiveCode`)",
            "`LiveCode` asks the clipboard thread to clear a copied link.",
            "`ClipboardHolder` compares the current clipboard text with the retained secret and clears the system clipboard only on a match.",
            "Clearing the system clipboard does not wipe its memory.",
            "the QR picture (a Slint image: replacing it frees the pixels without zeroing them)",
        ],
        never: &[],
    },
    Sentence {
        file: "src/gui/util/clipboard.rs",
        says: &[
            "[`ClipboardHolder`] keeps the copied secret in [`WipedText`].",
            "[`ClipboardHolder::clear_secret`] compares it with the current clipboard text",
            "the text read back for comparison is also held in [`WipedText`].",
            "Each buffer is wiped on drop, even if the texts differ or clearing the clipboard fails.",
        ],
        never: &[],
    },
    Sentence {
        file: "src/gui/pages/wizard.rs",
        says: &[
            "On finish it writes `coordinator.toml` and the certificates",
            "[`WizardChoices`]",
        ],
        never: &[
            "FINISH_HOOK",
            "set_finish_hook",
            "so can \"Run the setup again\"",
            "pub enum RenderChoice",
            "pub fn choices",
            "_backend: &Active",
        ],
    },
    Sentence {
        file: "src/gui/pages/wizard.rs",
        says: &["It is applied right after the wizard finishes"],
        never: &["the settings page switches"],
    },
    Sentence {
        file: "ui/wizard.slint",
        says: &["The choice is applied right after the wizard finishes"],
        never: &["Stored as a choice only"],
    },
    Sentence {
        file: "ui/pages/devices.slint",
        says: &["\"Connected for 12 min\" or \"Last seen 3 h ago\"."],
        never: &["Connected since 14:02"],
    },
    Sentence {
        file: "ui/pages/settings_state.slint",
        says: &["\"Now\" while it is connected, otherwise how long ago it was seen"],
        never: &["Today 09:12"],
    },
    Sentence {
        file: "ui/pages/tools.slint",
        says: &["A path box the owner can type in or fill with Browse"],
        never: &["A read-only path box", "see the packaging folder"],
    },
    Sentence {
        file: "src/gui/pages/log.rs",
        says: &["called once by `gui::app::run_with_instance`"],
        never: &["gui::app::run`"],
    },
    Sentence {
        file: "src/gui/pages/tools.rs",
        says: &["called once by `gui::app::run_with_instance`"],
        never: &["gui::app::run`"],
    },
    Sentence {
        file: "src/main.rs",
        says: &["`gui::app::run_with_instance`"],
        never: &["gui::app::run`"],
    },
    Sentence {
        file: "src/gui/app.rs",
        says: &[],
        never: &["a remote one later"],
    },
    // The window's start and quit go through the functions the behaviour tests run: the quit
    // sequence after the event loop (the `gui_screens` check `quit_cancels_the_live_pairing_code`)
    // and the start that waits for the port of the run that is ending (`app/start_wait.rs`).
    Sentence {
        file: "src/gui/app.rs",
        says: &[
            "slint::run_event_loop_until_quit().map_err(|e| GuiError::Failed(e.to_string())); timer::stop_feed(); drop(tray_poll); session_end::shut_down(instance_handle, &local, backend.writes());",
            "start_at_launch(&local, &folder, &start_wait::Launch::program(&local));",
            "start_wait::start_behind_previous_run(launch, args);",
            "wire_pages(&window, &backend); wire_wizard_start(&local, &folder, backend.writes());",
            "pages::wizard::set_written_hook(move || start_after_wizard(&local, &folder, &writes));",
        ],
        never: &[
            "handle.release();",
            "worker_mode::shutdown();",
            "hand_off_wizard",
            "wizard_pending",
            "writes: &WriteQueue) { let _ = settings::init(",
        ],
    },
    Sentence {
        file: "src/gui/app/tray_wire.rs",
        says: &[
            "match close_choice(close_to_tray(), &tray) {",
            "close_to_tray: || window_settings().close_to_tray,",
        ],
        never: &["close_action(close_to_tray()", "marker.exists() =>"],
    },
    Sentence {
        file: "src/gui/pages/jobs.rs",
        says: &["412 MB of 8.0 GB"],
        never: &["412 MB of 8 GB"],
    },
    Sentence {
        file: "src/gui/local/coordinator_folder.rs",
        says: &["A folder with explicit locations ([`Self::locate`] and the tests)."],
        never: &["existing folder"],
    },
    // Code that nothing called is gone, and the window is asked for the focus through winit
    // (the test backend has none, so no behaviour test reaches that call).
    Sentence {
        file: "src/gui/local.rs",
        says: &[],
        never: &["fn restart_now", "fn is_active"],
    },
    Sentence {
        file: "src/gui/qr.rs",
        says: &[],
        never: &["pub modules"],
    },
    Sentence {
        file: "src/gui/app.rs",
        says: &["with_winit_window(slint::winit_030::winit::window::Window::focus_window)"],
        never: &[],
    },
];

/// The durable jobs' shutdown text names the checkpoint, and the asset docs state how a
/// decoded map is recognised and what the executor does with a bad environment value.
pub const JOBS: &[Sentence] = &[
    Sentence {
        file: "src/jobs/mod.rs",
        says: &[
            "saved as its checkpoint",
            "goes on from it after the next start",
            "on from its checkpoint after the next start (from the start when none was saved)",
            "storage settings name (a build with the `gui` feature; the settings file)",
            "the one-shot render only up to floating-point rounding",
        ],
        never: &[
            "renders again from the start",
            "its progress (kept in memory only) is lost",
        ],
    },
    Sentence {
        file: "src/assets/registry.rs",
        says: &["`EnvironmentMap::id()`"],
        never: &["recognises a map by its address"],
    },
    Sentence {
        file: "src/assets/decoded.rs",
        says: &["`EnvironmentMap::id()`"],
        never: &["recognises a map by its address"],
    },
    Sentence {
        file: "src/assets/fetch.rs",
        says: &["they are read from `cache` and verified"],
        never: &["(not read now)"],
    },
    Sentence {
        file: "src/assets/mod.rs",
        says: &["storage settings name (a build with the `gui` feature; the settings file)"],
        never: &["(not read now)"],
    },
    Sentence {
        file: "src/jobs/render.rs",
        says: &["up to the order the floating-point sums are added in"],
        never: &[],
    },
];

/// Whether `text` names a protocol by number: the word followed by digits, with a space, a dash
/// or a `v` between.
pub fn names_protocol_number(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.match_indices("protocol").any(|(at, word)| {
        let rest = lower[at + word.len()..].trim_start_matches([' ', '-']);
        let rest = rest.strip_prefix('v').unwrap_or(rest);
        rest.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// The module list of `serve/tests/mod.rs` names every module file of its folder, says
/// no stale thing about them, and no test module doc names a protocol number.
pub fn serve_tests_problems() -> Vec<String> {
    let dir = worker_dir().join("src/serve/tests");
    let mut problems = Vec::new();
    let module = read("src/serve/tests/mod.rs");
    let doc: String = module
        .lines()
        .take_while(|line| line.starts_with("//!") || line.trim().is_empty())
        .map(|line| line.trim_start_matches("//!"))
        .collect::<Vec<_>>()
        .join(" ");
    let doc = doc.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    assert!(
        names.len() >= 25,
        "only {} entries in serve/tests",
        names.len()
    );
    for name in &names {
        let Some(stem) = name.strip_suffix(".rs") else {
            continue;
        };
        if stem != "mod" && !doc.contains(&format!("`{stem}`")) {
            problems.push(format!(
                "src/serve/tests/mod.rs does not name the module `{stem}`"
            ));
        }
        let text = read(&format!("src/serve/tests/{name}"));
        let head: Vec<&str> = text
            .lines()
            .take_while(|line| line.starts_with("//"))
            .collect();
        if names_protocol_number(&head.join(" ")) {
            problems.push(format!(
                "src/serve/tests/{name}: the module doc names a protocol number"
            ));
        }
        if stem == "mtls" && !text.starts_with("//!") {
            problems.push("src/serve/tests/mtls.rs has no `//!` module doc".to_owned());
        }
    }
    if doc.contains("is a larger suite in its own file") {
        problems.push("src/serve/tests/mod.rs calls mtls a larger suite again".to_owned());
    }
    for (file, stale) in [
        ("zoning", "Runs in `zoning` builds"),
        ("handshake", "the reader hits EOF"),
        ("cancellation", "the reader hits EOF"),
        ("batch", "it rides the GPU half of the batch"),
    ] {
        let text = prose(&read(&format!("src/serve/tests/{file}.rs")));
        if text.contains(stale) {
            problems.push(format!("src/serve/tests/{file}.rs says {stale:?} again"));
        }
    }
    problems
}

#[test]
fn a_protocol_number_in_a_test_doc_is_found_and_other_words_are_not() {
    for text in [
        "//! Protocol v14 end to end",
        "protocol 42",
        "the protocol-7 peer",
    ] {
        assert!(names_protocol_number(text), "{text:?}");
    }
    for text in [
        "a HELLO of another protocol version",
        "the protocol is refused",
        "protocol buffers",
    ] {
        assert!(!names_protocol_number(text), "{text:?}");
    }
}

#[test]
fn comment_prose_drops_markers_and_joins_wrapped_lines() {
    let text = "//! One sentence that\n//!   wraps.\n/// Second.\n    // Third\ncode();";
    assert_eq!(
        prose(text),
        "One sentence that wraps. Second. Third code();"
    );
}
