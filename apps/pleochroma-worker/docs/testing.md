# pleochroma-worker — testing

```
cargo test -p pleochroma-worker
```

Run it once per feature set (`cargo test -p pleochroma-worker --features worker`, and
`--features gpu` on a machine with an adapter) — most of the crate only compiles with
`worker`. A few tests are `#[ignore]`d because they need a real GPU adapter or are
long-running reproductions; `cargo test` skips them unless you pass `--ignored`.
The live-pass tests (`serve::tests::live_pass`, `coordinator::tests::live_pass`,
`render_core::live`, `render_core::live_cache`) compile and run with
`--features worker,adaptive-sampling`; a build without that feature runs
`serve::tests::live_pass_off` and the `live_pass_refusal_tests` of `serve::connection::requests`
instead, which check that every live pass is refused.
Coverage is inline `#[cfg(test)]` throughout the crate, not concentrated in one or two
files:

| Module | Builds | Covers |
|---|---|---|
| `cli/` | all | argument parsing for every subcommand (`render`, `serve`, `join`, `cert`), per-topic `-h`/`--help` resolution, error messages for missing/malformed flags |
| `serve/` | all (render paths: `worker`) | the `HELLO`/`WELCOME` handshake (including a build-hash mismatch and role refusal), request validation keeping the connection open, real loopback round trips, `FinalOnly` still emitting `PROGRESS`, `CANCEL` mid-stream, stale `request_id` identifiability, the pipelined-`RenderRequest`-as-implicit-cancel path, the `TILT_CURVES` family, the v14 message set, HDR assets over the request loop, mutual TLS with real throwaway certificates, the connection limiter, and the library request/response dispatch |
| `coordinator/` | `worker` | the joined-worker registry and advertisement, and end-to-end runs of a real coordinator on ephemeral loopback ports with real TLS, `join`, enrollment tokens and liveness: job splitting, whole-picture routing and concurrent small jobs, per-viewer queues and the memory cap, pinned interactive workers, final pictures and display frames, HDR maps forwarded to joined workers |
| `assets/` | `worker` | the bounded on-disk cache (hash naming, verification, eviction, atomic writes), the HDR routing policy, and the resolve order |
| `join/` | `worker` | reconnect backoff and the default enrollment address |
| `validate/` | `worker` | every limit in the table above, both accepted and rejected |
| `stream_emit/` | `worker` | delta coalescing, adaptive sub-batch sizing, preview downsampling, cadence, liveness heartbeats, display frames, and the write-timeout/backpressure paths |
| `render_core/` | `worker` | including that single- and multi-threaded traces agree bit-exactly, that splitting a sample range across two calls sums to the same result as one, and the CPU+GPU hybrid split |
| `enroll/` | all | the token registry: single use, expiry, wrong token, allowlist-only-after-claim, loopback-only issuing, the pending cap, role mismatch, and that a claim connection cannot serve a render request |
| `pki/` | all | the certificate workflow and certificate roles |
| `render_cmd/` | `worker` | including a real, fast end-to-end smoke test running the full JSON-load → validate → trace → tone-map → PNG-encode path at 8×8 @ 4spp |
| `enroll_client/` | all | real loopback-TLS round trips through the actual pinning verifier — one successful claim, one refusing a token whose CA fingerprint does not match the server |
| `png_out/` | `worker` | PNG encoding of a traced buffer |
| `platform/` | all (the operating system's own parts on that system) | the firewall readers (single ports, ranges, `LIMIT` rows, port rules on Windows), the bounded command runner and its time limit, the login entry and the program path it starts, the tray host, the one-window lock |

The `GW1-` token codec and the CA-pinning claim client live in `crates/pleochroma-net`
(`token`, `enroll`), shared with the viewer, and are tested there.

Much of this needs no real I/O: `serve/`'s tests mostly drive `handle_connection` over
an in-memory duplex double or a loopback `TcpStream` with TLS skipped, and `pki/`
exercises certificate generation and ACL-setting without starting `serve`.

The exceptions are deliberate. `enroll_client/`, `serve/`'s mutual-TLS tests and the
coordinator's end-to-end tests perform **real loopback TLS handshakes**, because the
thing under test is the TLS behaviour itself — the pinning verifier, the role and
allowlist checks, a real `join`. Mocking the handshake there would test the mock. They
still need no external network and no provisioned certificates — every CA and
certificate is generated in-process, and every listener binds an ephemeral loopback
port.

## A GPU round

A GPU test without an adapter returns early and passes. `PLEOCHROMA_REQUIRE_GPU=1` turns that
skip into a failure; it is the only switch that does. A round needs the `gpu` feature and a
clean Clippy run first. On a Linux RADV machine also set `ACO_DEBUG=nosched` and point
`MESA_SHADER_CACHE_DIR` at a folder used for these runs alone.

A green exit is no proof by itself, so the served-image test is certified from its saved output
(standard output and standard error):

```
PLEOCHROMA_REQUIRE_GPU=1 cargo test --profile quick-release -p pleochroma-worker --features gpu --lib -- --exact serve::tests::render_roundtrip::hybrid_gpu_and_cpu_split_sums_to_the_same_result_as_tracing_the_range_directly --nocapture --test-threads=1 > gpu-round.log 2>&1
```

Then run the check with `PLEOCHROMA_GPU_ROUND_LOG` set to the absolute path of that file:

```
cargo test --profile quick-release -p pleochroma-worker --features gpu --lib -- --ignored --exact test_support::tests::evidence::certify_the_saved_gpu_round --nocapture
```

It accepts the log only when the run selected that one test, passed it with none ignored,
printed no skip line, and the test reported after its assertions the required switch, the
`worker` and `gpu` features and the adapter it traced on. Write down the adapter and the
selected, passed, ignored and skipped counts with the result.

## The documents are tested too

`tests/doc_facts/main.rs` reads the README, these documents and the packaging files and compares
them with the code: every flag and command they name exists, every command example parses,
every default, port, limit and file name they state is the one the code has, every link and
path leads somewhere, and the service files run the program the way it is built.
