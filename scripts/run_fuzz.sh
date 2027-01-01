#!/usr/bin/env bash
# Fuzzing with cargo-fuzz (libFuzzer): feeds the parsers and wire decoders random and mutated input
# until they panic, hang or run out of memory. It finds the edge cases nobody writes a test for.
# Needs a nightly toolchain and a fuzz/ crate (`cargo fuzz init`) with one target per entry point;
# without it the script says which targets to write first and does nothing else.
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_fuzz.sh [--repo DIR] [--seconds N] [--targets LIST] [--toolchain NAME]
#                            [--coverage] [--timeout DURATION] [--stall SECONDS]
#
#   --repo DIR          repository root (default: the current directory)
#   --seconds N         fuzzing time per target (default 600)
#   --targets LIST      comma list of the targets (default: every target of `cargo fuzz list`)
#   --toolchain NAME    the toolchain for cargo (default: nightly)
#   --coverage          after each target also run `cargo fuzz coverage` on its corpus
#   --timeout DURATION  hard stop per target (default 2h; `timeout` syntax)
#   --stall SECONDS     a target whose log gets no new line for this long is killed (default 1800)
#
# Recommended first targets (a fuzz/fuzz_targets/<name>.rs each):
#   asc_parse            pleochroma_formats::asc::parse_asc_bytes
#   gcs_parse            pleochroma_formats::gcs::parse_gcs_bytes
#   gem_parse            pleochroma_formats::gem::parse_gem
#   psdd_parse           pleochroma_formats::native::design::parse
#   net_frame_read       pleochroma-net framing (the frame reader with its length limits)
#   net_message_decode   pleochroma-net messages::read_message of ClientMessage and StreamEvent
#   enroll_token_parse   the GW1 enrollment token
#   pairing_link_parse   the pleochroma://pair link
#   render_job_from_text pleochroma_render_jobs::from_text
#
# A target that finds a crash leaves the input in fuzz/artifacts/<target>/ and makes the round red;
# reproduce it with `cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>`.
#
# Output: <repo>/owner-run-logs/fuzz-<timestamp>/ with one log per target and summary.md.

set -u

REPO="$(pwd)"
SECONDS_PER_TARGET=600
TARGETS=""
TOOLCHAIN=nightly
COVERAGE=0
TIMEOUT=2h
STALL=1800
RADV=on
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --seconds) SECONDS_PER_TARGET="$2"; shift 2 ;;
        --targets) TARGETS="$2"; shift 2 ;;
        --toolchain) TOOLCHAIN="$2"; shift 2 ;;
        --coverage) COVERAGE=1; shift ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

if ! cargo "+$TOOLCHAIN" fuzz --version > /dev/null 2>&1; then
    echo "cargo-fuzz is not available for +$TOOLCHAIN (cargo install cargo-fuzz; rustup toolchain install $TOOLCHAIN)" >&2
    exit 2
fi

. "$REPO/scripts/lib_checks.sh"
checks_setup fuzz

if [ ! -f "$REPO/fuzz/Cargo.toml" ]; then
    skip_step fuzz "no fuzz/ crate yet (cargo +$TOOLCHAIN fuzz init); targets to write first are listed in the header of this script"
    checks_finish
fi

if [ -n "$TARGETS" ]; then
    IFS=',' read -r -a TARGET_LIST <<< "$TARGETS"
else
    mapfile -t TARGET_LIST < <(cargo "+$TOOLCHAIN" fuzz list 2>/dev/null)
fi
if [ "${#TARGET_LIST[@]}" -eq 0 ]; then
    skip_step fuzz "the fuzz/ crate has no target"
    checks_finish
fi

for t in "${TARGET_LIST[@]}"; do
    run_logged "fuzz-$t" cargo "+$TOOLCHAIN" fuzz run "$t" -- \
        -max_total_time="$SECONDS_PER_TARGET" -rss_limit_mb=4096
    found=$(find "$REPO/fuzz/artifacts/$t" -type f 2>/dev/null | wc -l)
    note="$found crash input(s) in fuzz/artifacts/$t"
    # A crash makes libFuzzer exit non-zero; a clean run with leftover artifacts of an earlier run is
    # still reported, so an unfixed crash does not go unnoticed.
    [ "$found" -eq 0 ] || RED=1
    row "fuzz-$t" "$note"
    if [ "$COVERAGE" -eq 1 ]; then
        step "fuzz-coverage-$t" cargo "+$TOOLCHAIN" fuzz coverage "$t"
    fi
done

checks_finish
