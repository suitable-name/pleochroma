#!/usr/bin/env bash
# Everything the lead currently asks the owner to run, in one go, into ONE text file to hand back.
# The step list below is replaced after every round; the frame around it stays.
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_open_items.sh [--repo DIR] [--out FILE] [--only LIST] [--skip LIST]
#                                  [--label TEXT] [--list]
#
#   --repo DIR     repository root (default: the current directory)
#   --out FILE     the output file (default: owner-run-logs/open-items-<timestamp>.txt)
#   --only LIST    comma list of the steps to run (default: every step)
#   --skip LIST    comma list of the steps to leave out
#   --label TEXT   a word for the header of the file, for example "before" or "after P1"
#   --list         print the step names and exit
#
# A step that fails does not stop the run: its output and exit code are in the file, and the
# summary at the end lists every step with its exit code and its minutes. Colors are off.
#
# Steps of this round (2026-11-27, twenty-fourth version): first-compile alone. The run of 13:28
# (server time) is read: 400 tests pass and the census floor table is as predicted (the row of
# Kim's Anniversary Gem back at 0.012 degrees); its one lint warning, similar_names in
# crates/pleochroma-editor/src/retarget/check.rs (`least` and `last`), is fixed by renaming the
# bindings. A few minutes; the step must list no warning.
#
# The twenty-third version: THE RE-ASK KEEPS ITS CLOSEST STONE,
# UNCOMPILED. The run of 12:51 (eight passes) left 3 library rows over 0.001 degrees under the
# floor (was 8) and 1 over 0.01: Kim's Anniversary Gem to Quartz, 0.020, which was 0.012 with four
# passes, so the re-ask does not always get closer. check.rs shift_attempt now keeps the valid
# stone least under the floor instead of the last one. Same three steps as the twenty-second
# version; ai-check is left out (owner: leave the AI crates for now). About twenty minutes.
#
# The twenty-second version: THE RE-ASK GETS EIGHT PASSES (owner:
# "Yes, raise it"), UNCOMPILED: FLOOR_PASSES in crates/pleochroma-editor/src/retarget/check.rs went
# from 4 to 8, for the 8 library rows of the run of 10:53 that stayed up to 0.048 degrees under
# the margin they keep.
#   first-compile     ONE clippy over the workspace with its tests, then solve_scaling. A gate.
#   tests-floor       the editor's retarget:: and guide::tutorials unit tests (harness profile).
#   census-floor      the library's Shift by the rule and by the whole change, with the
#                     comparison (CENSUS_DB names the library; about 11 minutes). Its table "the
#                     checked stone against its floor" should read 0 rows over 0.01 degrees.
#   ai-check          red until crates/pleochroma-ai/Cargo.lock is refreshed (the owner's).
# About twenty minutes.
#
# The twenty-first version: ai-check alone, for after
# crates/pleochroma-ai/Cargo.lock is refreshed. The run of the twentieth version (2026-11-27 10:53
# server time) is read and green in every step but ai-check: the check holds the floor.
#
# The twentieth version, for the record: THE CHECK HOLDS THE PAVILION FLOOR (owner:
# "Yes, build it"), UNCOMPILED. The census of 01:28 had the check turn the deciding pavilion facet
# back under the 2-degree floor in 36 of 92 library rows that move the pavilion part of the way,
# while the dialog's table showed the plan (Safe 2.00). Now: crates/pleochroma-editor/src/retarget
# check.rs shift_attempt asks a facet the check left under its floor again, that much steeper,
# up to four times, while the stone stays valid (floor_shortfalls; only for a plan that holds the
# floor, RetargetPlan::holds_floor, which the Shift's own plan sets and a census part does not);
# the search starts from the same stone; plan.rs RetargetPlan::with_checked gives the rows of the
# checked stone, which the desktop table (Shift mode, check_run.rs finish_check), the web and
# Android show. Manual chapter 06 says so.
#   first-compile     ONE clippy over the workspace with its tests, then solve_scaling. A gate.
#   tests-retarget    as on 01:28 (every unit test of the editor, web core, mobile core and the
#                     command line, the app's Retarget/template/New Design tests and its static
#                     targets but ui_static); now thirteen named tests, three of them new.
#   tutorials-debug   the two Retarget lessons in debug mode.
#   census-rule       the rule against the whole change, as on 01:28 (about 34 minutes). Its
#                     table "the checked stone against its floor" must now read 0 rows under the
#                     floor for a part between 0 and 1, unless a steeper request was refused.
#   ai-check          red until crates/pleochroma-ai/Cargo.lock is refreshed (the owner's).
#   checks-round      all seven clippy configurations, then the UI harness; LAST. Expected red
#                     for the Android build-script line about ANDROID_BUILD_TOOLS_VERSION alone.
# About an hour and three quarters.
#
# The nineteenth version (ai-check alone) followed the short rerun of 2026-11-27 10:04 server
# time, which is read and green in every step but ai-check.
#
# The eighteenth version, kept for the record: THE SHORT RERUN after the run of
# 2026-11-27 01:28 (server time), which is read. Notes:
# C:/temp/mcp2/impl_plan_2026-11-23/round2/MEASURE_RESULTS.md (the last sections).
# That run: everything compiles; all 3,759 unit tests of the Shift's rule pass (editor 1,894,
# mobile core 711, web core 591, command line 437, the app's 79 and its static targets but one);
# both Retarget lessons pass in debug mode; the UI harness passes with no finding; the census
# has the rule valid in 864 of 888 library rows (the whole change: 546) with a median change of
# brilliance of 0.0 against the unchanged design in every band. What it left, and what changed
# since (UNCOMPILED):
#   1. Five lint warnings of the new code (three first doc paragraphs too long, in
#      retarget/plan.rs and search.rs; a mul_add and a clone in retarget/tests_part3.rs): fixed.
#   2. zoning_validation, suggestion::a_bicolour_hexagonal_prism_... failed again, in a new way:
#      a half space is suggested and ranks first, but 3.4 mm from the boundary. The log's label
#      maps rebuilt in Python (round2/census_2026-11-27_0211_rule/prism_sim.py) say why: with
#      all 59 boundary samples the rule of 11-27 finds the boundary (29 points against 28 for
#      the best tilted plane); the run had 51, the 8 missing are samples whose rays run along
#      the mesh's edge in the plane x = 0 and are not followed in the two oblique views, and
#      without them a plane through the front edge and a line of stray points wins. Two changes
#      in zones/suggest.rs: a boundary sample whose ray cannot be followed is tried a
#      thousandth of a working pixel to each side (back_project_sample), and the plane most
#      points agree on must also divide the surface points of the two clusters about as well as
#      the best plane tried (consensus_plane, divides). One new unit test, checked by a Python
#      copy of the steps (divide_unit_sim.py).
#   3. ui_static (a target no regular run includes; the step of 01:28 named it) reported five
#      Slint callbacks without a handler. Settled (owner: do it here): three are the kit's
#      PleoFigures used as KitFigures, which the scan now follows (export/import renames, a new
#      self-test); KitInlineSlider.released is allow-listed with its reason; the unused
#      ViewSegment of gem_viewport/view_parts.slint is removed (slint-viewer --check 0).
#   4. ai-check: red until crates/pleochroma-ai/Cargo.lock is refreshed, which is the owner's.
# first-compile gates the run: when it fails the steps after it are skipped. A warning does not
# fail it; it lists its warnings at the end, and none is expected.
#   first-compile     ONE clippy over the whole workspace with its tests, default features,
#                     --keep-going; then the timing program solve_scaling. A few minutes.
#   tests-zones       the unit tests of the zones in pleochroma-cut-core, then the zoning
#                     validation (the tracer and the solver), in the harness profile. The
#                     bicolour prism, the unzoned prism and the three unit tests of the plane
#                     must have run and passed. A few minutes.
#   tests-edited      the two tests of retarget/tests_part3.rs that changed for a lint, by name.
#   tests-static      cargo test -p pleochroma-cut --test ui_static (eight checks and the new
#                     self-test of renamed exports).
#   ai-check          clippy of crates/pleochroma-ai (its own manifest and lock file, --locked,
#                     the library only). Red until that crate's Cargo.lock is refreshed.
# Not in this run, on purpose: what was green at 01:28 and what the changes cannot reach (they
# touch the zone suggestion, three doc comments and two test lines): the other tests, the
# lessons, the census, the clippy round, the UI harness.
# Not a step, because it needs Windows: one pin of the desktop app hashes the proposals of the
# legacy Shift, which the rule changes on purpose. It fails there until its three values are
# read from this command and pinned (PowerShell, in the repository):
#   cargo test -p pleochroma-cut --lib retarget_output_is_pinned
# The functions of earlier rounds stay below for the next one: tests_retarget, census_rule,
# checks_round, census_shift_parts, all_checks, on_request, clippy_round, tutorials_debug,
# ui_clippy, clippy_targets, tests_rerun, tests_fixes, tests_targeted, tests_gate,
# census_look, tests_adopt, tests_adoption, tests_all, solver_buffers,
# tests_changes, tests_census, census_library, timing_tools,
# measure_speedups (run of 11:59: the round brilliant 4.19 s with 134 evals, 34.1309 and 2593
# solves; the 103-tier design 208 s with 2, 66.6667 and 631) and row_search_compare (keep-look
# with --row-search and without it on the designs of ROW_DESIGNS; the six designs of 11:59 took
# 64 s for all twelve runs).
# Order of steps: scripts/run_tests_on_request.sh gives every source file the current time when
# the sources changed, so every cargo build after it in the same run builds the workspace again
# (seven minutes for the release CLI at 11:59). A step that calls it goes LAST.
#
# Not a step, and needed before a release: start the desktop app once on a COPY of a real
# library. The campaign and this round add one table (library_writer), two columns on
# diagram_entries and one on render_jobs (revision), and change three migrations.
#
# Not a step either, because it needs Windows: two tests of the key file's access rule run only
# there (PowerShell, in the repository):
#   cargo test -p pleochroma-net --lib -- tls::key_file::tests
#
# Why --keep-going in first-compile: a crate that fails stops only the crates that depend on
# it, so one run shows the errors of every crate that can be reached.

set -u

STEPS="first-compile"
# The steps that gate the run: when one of them fails, the steps after it are skipped.
GATES="first-compile ui-clippy"
# Set by a failed gate.
GATE_FAILED=

REPO="$PWD"
OUT=""
ONLY=""
SKIP=""
LABEL=""
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --out) OUT="$2"; shift 2 ;;
        --only) ONLY=",$2,"; shift 2 ;;
        --skip) SKIP=",$2,"; shift 2 ;;
        --label) LABEL="$2"; shift 2 ;;
        --list) printf '%s\n' $STEPS; exit 0 ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

if [ -z "$STEPS" ]; then
    echo "Nothing to run: the step list is empty (see the top of the file)."
    exit 0
fi

cd "$REPO" || { echo "cannot enter $REPO" >&2; exit 2; }
REPO="$PWD"
if [ ! -f "$REPO/crates/pleochroma/Cargo.toml" ]; then
    echo "$REPO is not the repository root (crates/pleochroma/Cargo.toml is missing)" >&2
    exit 2
fi
for name in $(printf '%s' "$ONLY$SKIP" | tr ',' ' '); do
    case " $STEPS " in
        *" $name "*) ;;
        *) echo "unknown step: $name (see --list)" >&2; exit 2 ;;
    esac
done
if [ -z "$OUT" ]; then
    mkdir -p "$REPO/owner-run-logs"
    OUT="$REPO/owner-run-logs/open-items-$(date +%Y-%m-%d_%H%M%S).txt"
fi
: > "$OUT" || { echo "cannot write $OUT" >&2; exit 2; }

export NO_COLOR=1
export CARGO_TERM_COLOR=never
unset PLEOCHROMA_STAGED PLEOCHROMA_SORTED

# wants NAME: whether the step runs.
wants() {
    case "$SKIP" in *",$1,"*) return 1 ;; esac
    [ -z "$ONLY" ] && return 0
    case "$ONLY" in *",$1,"*) return 0 ;; *) return 1 ;; esac
}

say() { printf '%s\n' "$*" | tee -a "$OUT"; }

SUMMARY=""
# step NAME COMMAND...: runs the command, when the step is wanted, with its output in the file
# and on the terminal.
step() {
    local name="$1"
    shift
    wants "$name" || return 0
    if [ -n "$GATE_FAILED" ]; then
        say ""
        say "===== $name: skipped, $GATE_FAILED did not pass ====="
        SUMMARY="$SUMMARY$name | skipped ($GATE_FAILED failed) | 0
"
        return 0
    fi
    say ""
    say "===== $name ====="
    say "\$ $*"
    local started=$SECONDS status minutes
    "$@" 2>&1 | tee -a "$OUT"
    status=${PIPESTATUS[0]}
    LAST_STATUS=$status
    # A failed gate stops the steps after it: a compile error would only be repeated, and the
    # long comparison must not run on code whose result moved.
    if [ "$status" -ne 0 ]; then
        case " $GATES " in *" $name "*) GATE_FAILED=$name ;; esac
    fi
    minutes=$(awk -v s=$((SECONDS - started)) 'BEGIN { printf "%.1f", s / 60 }')
    say "----- $name: exit $status, $minutes min -----"
    SUMMARY="$SUMMARY$name | $status | $minutes
"
}

# The flags of the beam test build, as scripts/run_beam_tests.sh sets them: an owner's own
# RUSTFLAGS are kept; otherwise the target rustflags of .cargo/config.toml are restated, with the
# mold link only where clang and mold are installed.
beam_rustflags() {
    local base="${RUSTFLAGS:-}"
    if [ -z "$base" ]; then
        case "$(uname -m)" in x86_64|amd64) base="-C target-cpu=x86-64-v3" ;; esac
        if [ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] \
            && command -v clang > /dev/null 2>&1 && command -v mold > /dev/null 2>&1; then
            base="$base -C linker=clang -C link-arg=-fuse-ld=mold"
        fi
    fi
    printf '%s --cfg beam_tests' "$base"
}
BEAM_FLAGS="$(beam_rustflags)"
BEAM_TARGET="$REPO/target/beam-tests"

# profile NAME BENCH CASE [FEATURES]: a flat perf profile, in the v3 build, of the bench case whose name contains
# CASE, when the step is wanted. The case runs for about four seconds (DIVAN_MIN_TIME).
profile() {
    local name="$1" bench="$2" case="$3" features="${4:-}"
    wants "$name" || return 0
    say ""
    say "===== $name ====="
    local started=$SECONDS status=0 minutes bin data
    if ! command -v perf > /dev/null 2>&1; then
        say "perf is not installed: step skipped"
        status=127
    else
        if [ -n "$features" ]; then
            bin=$(env "RUSTFLAGS=$V3_FLAGS" "CARGO_TARGET_DIR=$V3_TARGET" \
                cargo bench -p pleochroma --bench "$bench" --features "$features" --no-run 2>&1 \
                | sed -n 's/^ *Executable .*(\(.*\))$/\1/p' | tail -n 1)
        else
            bin=$(env "RUSTFLAGS=$V3_FLAGS" "CARGO_TARGET_DIR=$V3_TARGET" \
                cargo bench -p pleochroma --bench "$bench" --no-run 2>&1 \
                | sed -n 's/^ *Executable .*(\(.*\))$/\1/p' | tail -n 1)
        fi
        if [ -z "$bin" ] || [ ! -x "$bin" ]; then
            say "the bench binary of $bench was not built (run: cargo bench -p pleochroma --bench $bench --no-run)"
            status=1
        else
            data=$(mktemp /tmp/pleochroma-perf-XXXXXX)
            say "\$ DIVAN_MIN_TIME=4 perf record -F 2999 -o $data -- $bin --bench $case"
            DIVAN_MIN_TIME=4 perf record -F 2999 -o "$data" -- "$bin" --bench "$case" 2>&1 \
                | tee -a "$OUT"
            status=${PIPESTATUS[0]}
            say "--- perf report (self time by library and function, 0.4 % and more) ---"
            perf report -i "$data" --stdio --no-children ${PROFILE_TIME:+--time "$PROFILE_TIME"} \
                --sort dso,symbol --percent-limit 0.4 \
                2> /dev/null | grep -v '^#' | grep -v '^$' | head -n 90 | cut -c1-220 \
                | tee -a "$OUT"
            rm -f "$data"
        fi
    fi
    minutes=$(awk -v s=$((SECONDS - started)) 'BEGIN { printf "%.1f", s / 60 }')
    say "----- $name: exit $status, $minutes min -----"
    SUMMARY="$SUMMARY$name | $status | $minutes
"
}

say "# Open items run${LABEL:+ ($LABEL)}, $(date '+%Y-%m-%d %H:%M')"
say "repo: $REPO (git: $(git -C "$REPO" describe --always --dirty 2> /dev/null || echo unknown))"
say "toolchain: $(rustc --version 2> /dev/null || echo 'rustc not found')"
say "cpu: $(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo 2> /dev/null | head -n 1), $(nproc 2> /dev/null || echo '?') threads"
say "load before the run: $(cut -d' ' -f1-3 /proc/loadavg 2> /dev/null || echo unknown)"
# shellcheck source=scripts/radv_workaround.sh
. "$REPO/scripts/radv_workaround.sh"
radv_test_workaround on "$REPO" > /dev/null
say "GPU driver: $RADV_STATUS"
say "beam build flags: $BEAM_FLAGS"

# ---- the steps of this round ----

# The rustflags of a build with the CPU baseline spelled out, as .cargo/config.toml means it.
V3_FLAGS="${BEAM_FLAGS% --cfg beam_tests}"
V3_TARGET="$REPO/target/v3-check"

# clippy_targets: clippy for wasm32 and for Android, with the commands of
# scripts/run_all_checks.sh. Clippy exits 0 on warnings, so the step lists them at the end and
# fails when there is one. Left out of the file: the NDK's line about the host's processor name,
# printed once per compiler call. Not counted: the build-script notice of
# i-slint-backend-android-activity about ANDROID_BUILD_TOOLS_VERSION.
clippy_targets() {
    local status=0 log found
    log=$(mktemp)
    echo "--- wasm32"
    cargo clippy -p pleochroma-web -p pleochroma-web-gpu -p pleochroma-web-compute \
        --target wasm32-unknown-unknown 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- Android"
    if cargo ndk --version > /dev/null 2>&1; then
        cargo ndk -t arm64-v8a clippy -p pleochroma-mobile-android --all-targets 2>&1 \
            | grep -v -e "is not a recognized processor for this target" \
                -e "^ (ignoring processor)$" | tee -a "$log"
        [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    else
        echo "cargo-ndk is not installed: Android was not checked"
        status=1
    fi
    echo "--- the warnings and errors of the step"
    found=$(grep -E '^(warning|error)(\[|:)' "$log" \
        | grep -v -e 'generated [0-9]* warning' -e 'i-slint-backend-android-activity@' \
        | sort -u)
    if [ -n "$found" ]; then
        printf '%s\n' "$found"
        status=1
    else
        echo "(none)"
    fi
    rm -f "$log"
    return "$status"
}

# tests_look_round: the tests the change touches, by name, in the release build. The command-line
# tool runs on its own, so its dependencies are built once for it and for look_default_check;
# then the three libraries together. The failing tests are listed by name at the end.
tests_look_round() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cli"
    cargo test --release -p pleochroma-cli --lib --bins --no-fail-fast -- \
        optimize_keeps_the_look_only_when_asked \
        optimize_tuning_flags_need_keep_look_and_are_checked \
        keep_look_and_its_tuning_reach_the_plan \
        each_page_names_the_flags_its_command_takes \
        commands::census \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut-core, pleochroma-editor, pleochroma-web-core"
    cargo test --release -p pleochroma-cut-core -p pleochroma-editor -p pleochroma-web-core \
        --lib --no-fail-fast -- \
        optimize::tests::look optimize::tests::rows \
        keep_look_maps_to_the_keep_look_options the_lesson_design_runs_with_the_look_kept \
        keep_look_reaches_the_options \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# measure_speedups: the optimizer's two timing tools, one at a time, each with all threads only,
# with every MEASURE line repeated at the end.
measure_speedups() {
    local status=0 log
    log=$(mktemp)
    PLEOCHROMA_TIMING_DEFAULT_ONLY=1 \
        cargo test --release -p pleochroma-cut-core --lib -- --ignored --exact --nocapture --test-threads=1 \
        optimize::tests::timing_axial::timing_axial_tries_round_brilliant \
        optimize::tests::timing_axial::timing_axial_tries_103_tiers \
        2>&1 | tee "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- every MEASURE line of the step"
    grep -E "^(# |MEASURE )" "$log"
    rm -f "$log"
    return "$status"
}

# run_verdict JSON SCORES EVALUATIONS STARTS [TEXT...]: a keep-look result set against what the
# run of 2026-11-25 11:59 gave for the same search. SCORES are the candidates' scores, best
# first, as one word list ("63.81 63.65 63.58"); every TEXT must be in the run's status
# sentence. Fails when one of them differs.
run_verdict() {
    python3 - "$@" <<'PY'
import json
import sys

path, scores, evaluations, starts = sys.argv[1:5]
texts = sys.argv[5:]
try:
    with open(path, encoding="utf-8") as handle:
        run = json.load(handle)
except (OSError, ValueError) as error:
    print(f"no result to read: {error}")
    sys.exit(1)
ranked = sorted(run.get("candidates", []), key=lambda found: found.get("rank", 0))
found = [candidate.get("display_score") for candidate in ranked]
status = run.get("status") or ""
print(f"candidates {found} | evaluations {run.get('evaluations')} | starts {run.get('starts_run')}")
print(status)
wanted = [float(score) for score in scores.split()]
missed = []
if found != wanted:
    missed.append(f"the candidates {wanted}")
if run.get("evaluations") != int(evaluations):
    missed.append(f"{evaluations} evaluations")
if run.get("starts_run") != int(starts):
    missed.append(f"{starts} start(s)")
missed += [f'"{text}"' for text in texts if text not in status]
if missed:
    print("DIFFERENT from the run of 11:59. Not found: " + "; ".join(missed))
    sys.exit(1)
print("the same result as in the run of 11:59")
PY
}

# look_run LABEL DESIGN FLAGS SCORES EVALUATIONS STARTS [TEXT...]: one keep-look run of the
# release build with FLAGS (a word list, may be empty) after --keep-look, timed alone and
# checked by run_verdict. DESIGN is a path from the repository root.
look_run() {
    local label="$1" design="$REPO/$2" flags="$3" status=0 started out
    shift 3
    if [ ! -f "$design" ]; then
        echo "--- $label: $design is missing"
        return 1
    fi
    out=$(mktemp)
    started=$SECONDS
    # shellcheck disable=SC2086  # FLAGS is a word list
    cargo run --release -q -p pleochroma-cli -- optimize "$design" --keep-look $flags --json \
        > "$out" || status=1
    echo "--- $label: took $((SECONDS - started)) s"
    run_verdict "$out" "$@" || status=1
    rm -f "$out"
    return "$status"
}

# look_default_check: the new default end to end, in the release build. The build is made
# first, so every time is a run's alone. Keep-look alone must be the run without the row search
# of 11:59; the row search asked for, by either flag, must be the run with it.
look_default_check() {
    local status=0
    local heavy="designs/pc01028c.psdd"
    local quick="designs/Asteria_Sapphire/Asteria_Sapphire.psdd"
    cargo build --release -p pleochroma-cli || return 1
    look_run "pc01028c, --keep-look alone (213 s at 11:59)" "$heavy" "" \
        "63.81 63.65 63.58" 208 1 "124 projection(s) rejected" "61 trial stone(s)" || status=1
    look_run "Asteria Sapphire, --keep-look alone (9 s at 11:59)" "$quick" "" \
        "65.78 65.74 65.7" 224 1 || status=1
    look_run "Asteria Sapphire, --row-search (15 s at 11:59)" "$quick" "--row-search" \
        "65.83 65.78 65.73" 446 2 || status=1
    look_run "Asteria Sapphire, --row-share 0.15 (the same run)" "$quick" "--row-share 0.15" \
        "65.83 65.78 65.73" 446 2 || status=1
    return "$status"
}

# The designs of row_search_compare, from the repository root. pc01028c is not among them: its
# two runs are in the run of 2026-11-25 01:55 (63.81 both ways, 821 s and 256 s).
ROW_DESIGNS="${ROW_DESIGNS:-designs/Asteria_Sapphire/Asteria_Sapphire.psdd designs/Iris_Sapphire/Iris_Sapphire.psdd designs/Pentalume_Sapphire/Pentalume_Sapphire.psdd designs/Emerald_Estuary/Emerald_Estuary.psdd designs/Merelani_Lantern/Merelani_Lantern.psdd designs/Peridot_Trefoil_Design_Package/Peridot_Trefoil/Peridot_Trefoil.psdd}"

# rows_line NAME MODE SECONDS EXIT JSON ERR: one ROWS line for a finished run, read from its
# JSON; for a run that printed none, the end of what it wrote to stderr.
rows_line() {
    python3 - "$@" <<'PY'
import json
import sys

name, mode, seconds, code, out, err = sys.argv[1:7]
try:
    with open(out, encoding="utf-8") as handle:
        run = json.load(handle)
except (OSError, ValueError):
    try:
        with open(err, encoding="utf-8", errors="replace") as handle:
            said = " ".join(handle.read().split())[-300:]
    except OSError:
        said = ""
    print(f"ROWS {name} | {mode} | no result (exit {code}, {seconds} s): {said}")
    sys.exit(0)
start = run.get("start", {}).get("display_score")
ranked = sorted(run.get("candidates", []), key=lambda found: found.get("rank", 0))
best = ranked[0].get("display_score") if ranked else None
shown = best if best is not None else "none"
gain = f"{best - start:+.2f}" if start is not None and best is not None else "-"
won = run.get("best_start")
won = won + 1 if isinstance(won, int) else "-"
print(
    f"ROWS {name} | {mode} | start {start} | best {shown} | gain {gain} | "
    f"evaluations {run.get('evaluations')} | starts {run.get('starts_run')} | "
    f"won by start {won} | {seconds} s | exit {code} | {run.get('status')}"
)
PY
}

# rows_table DIR: the two runs of each design side by side, from the JSON files of DIR.
rows_table() {
    python3 - "$1" <<'PY'
import glob
import json
import os
import sys

folder = sys.argv[1]
times = {}
try:
    with open(os.path.join(folder, "seconds.txt"), encoding="utf-8") as handle:
        for line in handle:
            key, _, value = line.strip().partition(" ")
            times[key] = int(value)
except (OSError, ValueError):
    pass


def best_of(path):
    try:
        with open(path, encoding="utf-8") as handle:
            run = json.load(handle)
    except (OSError, ValueError):
        return None
    ranked = sorted(run.get("candidates", []), key=lambda found: found.get("rank", 0))
    return ranked[0].get("display_score") if ranked else None


print("design | best with rows | best without | rows gain | seconds with | seconds without | time factor")
for path in sorted(glob.glob(os.path.join(folder, "*-rows.json"))):
    if path.endswith("-no-rows.json"):
        continue
    name = os.path.basename(path)[: -len("-rows.json")]
    with_rows = best_of(path)
    without = best_of(os.path.join(folder, f"{name}-no-rows.json"))
    took_with = times.get(f"{name}-rows")
    took_without = times.get(f"{name}-no-rows")
    gain = f"{with_rows - without:+.2f}" if with_rows is not None and without is not None else "-"
    factor = f"{took_with / took_without:.1f}" if took_with and took_without else "-"
    print(f"{name} | {with_rows} | {without} | {gain} | {took_with} | {took_without} | {factor}")
PY
}

# row_search_compare: the keep-look run of every design of ROW_DESIGNS with the row search and
# without it, in the release build. The build is made first, so no run's time holds it.
row_search_compare() {
    local status=0 dir design name mode started seconds code
    dir="$REPO/owner-run-logs/row-search-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    echo "--- one line per run; the JSON of every run is in $dir"
    for design in $ROW_DESIGNS; do
        name=$(basename "$design" .psdd)
        if [ ! -f "$REPO/$design" ]; then
            echo "ROWS $name | missing: $design"
            status=1
            continue
        fi
        for mode in rows no-rows; do
            started=$SECONDS
            if [ "$mode" = rows ]; then
                cargo run --release -q -p pleochroma-cli -- optimize "$REPO/$design" \
                    --keep-look --row-search --json > "$dir/$name-$mode.json" 2> "$dir/$name-$mode.err"
            else
                cargo run --release -q -p pleochroma-cli -- optimize "$REPO/$design" \
                    --keep-look --json \
                    > "$dir/$name-$mode.json" 2> "$dir/$name-$mode.err"
            fi
            code=$?
            seconds=$((SECONDS - started))
            [ "$code" -eq 0 ] || status=1
            echo "$name-$mode $seconds" >> "$dir/seconds.txt"
            rows_line "$name" "$mode" "$seconds" "$code" "$dir/$name-$mode.json" \
                "$dir/$name-$mode.err"
        done
    done
    echo "--- the two runs of each design side by side"
    rows_table "$dir"
    return "$status"
}

# The designs of census_look, from the repository root: the six of the row comparison of 11:59.
# designs/pc01028c.psdd is measured apart, with a smaller budget, because one evaluation of it
# takes about a second.
CENSUS_DESIGNS="${CENSUS_DESIGNS:-designs/Asteria_Sapphire/Asteria_Sapphire.psdd designs/Iris_Sapphire/Iris_Sapphire.psdd designs/Pentalume_Sapphire/Pentalume_Sapphire.psdd designs/Emerald_Estuary/Emerald_Estuary.psdd designs/Merelani_Lantern/Merelani_Lantern.psdd designs/Peridot_Trefoil_Design_Package/Peridot_Trefoil/Peridot_Trefoil.psdd}"

# census_changed CSV: per mode and target how many Valid rows keep the look, the same for all
# targets together, how a Search compares with the Shift of the same design and target, how
# many searches ran again without the look gate, how many took their options from a second
# start, a part of the Shift change that keeps the look (and those rows), then every Valid
# row whose look changed, from a census file.
census_changed() {
    python3 - "$1" <<'PY'
import csv
import sys

try:
    with open(sys.argv[1], encoding="utf-8", newline="") as handle:
        rows = list(csv.DictReader(line for line in handle if not line.startswith("#")))
except OSError as error:
    print(f"no census file to read: {error}")
    sys.exit(1)
valid = []
others = {}
for row in rows:
    if row.get("status") == "valid" and row.get("look_status") in ("kept", "changed"):
        valid.append(row)
    else:
        word = row.get("status") or "none"
        others[word] = others.get(word, 0) + 1
counts = {}
for row in valid:
    key = (row["mode"], row["target"])
    kept, total = counts.get(key, (0, 0))
    counts[key] = (kept + (row["look_status"] == "kept"), total + 1)
print("mode | target | valid rows measured | shares and order kept")
for (mode, target), (kept, total) in sorted(counts.items()):
    print(f"{mode} | {target} | {total} | {kept}")
print("--- all targets together")
for mode in sorted({row["mode"] for row in valid}):
    of_mode = [row for row in valid if row["mode"] == mode]
    kept = sum(row["look_status"] == "kept" for row in of_mode)
    print(f"{mode}: the look is kept in {kept} of {len(of_mode)} valid rows")
pairs = {}
for row in valid:
    pairs.setdefault((row["key"], row["target"]), {})[row["mode"]] = row
both = [pair for pair in pairs.values() if "shift" in pair and "optimize" in pair]
lost = sum(
    pair["shift"]["look_status"] == "kept" and pair["optimize"]["look_status"] == "changed"
    for pair in both
)
alone = [pair["optimize"] for pair in pairs.values() if "optimize" in pair and "shift" not in pair]
alone_kept = sum(row["look_status"] == "kept" for row in alone)
searches = [row for row in valid if row["mode"] == "optimize"]
again = sum(row.get("look_fallback") == "1" for row in searches)
parted = [row for row in searches if row.get("look_start") == "1"]
parted_kept = sum(row["look_status"] == "kept" for row in parted)
print(
    f"design and target with a valid Shift and a valid Search: {len(both)}; "
    f"Shift kept the look and Search changed it: {lost}"
)
print(f"design and target with a valid Search only: {len(alone)}; the look is kept in {alone_kept}")
print(f"valid Searches that ran again without the look gate: {again} of {len(searches)}")
print(
    f"valid Searches whose options come from a second start (a part of the Shift change that "
    f"keeps the look): {len(parted)} of {len(searches)}; the look is kept in {parted_kept}"
)
if parted:
    print("--- the searches whose options come from the second start")
    print("key | target | strategy | look | share ratio | options kept | brilliance: unchanged, result")
    for row in parted:
        print(
            f"{row['key']} | {row['target']} | {row['strategy']} | {row['look_status']} | "
            f"{row['look_share_ratio']} | {row['look_options_kept']}/{row['look_options']} | "
            f"{row['score_unchanged_in_target']}, {row['score_after']}"
        )
changed = [row for row in valid if row["look_status"] == "changed"]
print(f"--- the {len(changed)} valid row(s) whose look changed")
print("key | target | mode | strategy | share ratio | share change | row | swaps | inversion deg | options kept | ran again | second start")
for row in changed:
    options = f"{row['look_options_kept']}/{row['look_options']}" if row["look_options"] else "-"
    print(
        f"{row['key']} | {row['target']} | {row['mode']} | {row['strategy']} | "
        f"{row['look_share_ratio']} | {row['look_share_change']} | {row['look_share_tier']} | "
        f"{row['look_order_swaps']} | {row['look_order_inversion_deg'] or '-'} | {options} | "
        f"{row.get('look_fallback') or '-'} | {row.get('look_start') or '-'}"
    )
print("--- rows not counted, by status: " + (" ".join(f"{word}={count}" for word, count in sorted(others.items())) or "none"))
ends = {}
for row in rows:
    key = (row.get("mode") or "-", row.get("census_status") or "none")
    ends[key] = ends.get(key, 0) + 1
print("--- where the rows end (census_status), by mode: " + " ".join(f"{mode}:{word}={count}" for (mode, word), count in sorted(ends.items())))
probed = []
for row in rows:
    try:
        probed.append((float(row["probe_miss_ppm"]), float(row.get("probe_cut_ppm") or 0.0)))
    except (KeyError, TypeError, ValueError):
        pass
if probed:
    print(f"--- how far the {len(probed)} refused shift row(s) with a reached state are from keeping their meets")
    print("largest opening of a meet, millionths of the stone | rows | of them with a meet cut away by more than 2")
    low = 0
    for high in (10, 50, 100, 300, 1000, 3000, 10000, 100000, None):
        group = [cut for miss, cut in probed if miss >= low and (high is None or miss < high)]
        label = f"{low} to {high}" if high is not None else f"{low} and more"
        print(f"{label} | {len(group)} | {sum(1 for cut in group if cut > 2.0)}")
        if high is not None:
            low = high


def number(row, name):
    try:
        return float(row[name])
    except (KeyError, TypeError, ValueError):
        return None


def median(values):
    values = sorted(value for value in values if value is not None)
    return f"{values[len(values) // 2]:.1f}" if values else "-"


gated = [row for row in rows if row.get("probe_gate")]
groups = (
    ("every refused shift row with a reached state", gated),
    ("of them the rows that miss no meet", [row for row in gated if row.get("probe_meets_missed") == "0"]),
)
for title, group in groups:
    if not group:
        continue
    print(f"--- what the gate objects to at the reached state: {title} ({len(group)})")
    print(
        "check | rows | past the bound | cut | own miss of the junction | corners left of the facet | "
        "shortest edge now | shortest edge of the design   (medians; millionths of the stone)"
    )
    checks = {}
    for row in group:
        checks.setdefault(row["probe_gate"], []).append(row)
    for check, members in sorted(checks.items(), key=lambda item: -len(item[1])):
        print(
            f"{check} | {len(members)} | "
            f"{median(number(row, 'probe_gate_excess_ppm') for row in members)} | "
            f"{median(number(row, 'probe_gate_cut_ppm') for row in members)} | "
            f"{median(number(row, 'probe_gate_slack_ppm') for row in members)} | "
            f"{median(number(row, 'probe_facet_corners') for row in members)} | "
            f"{median(number(row, 'probe_min_edge_ppm') for row in members)} | "
            f"{median(number(row, 'min_edge_ppm') for row in members)}"
        )
unfound = [
    row for row in gated
    if row.get("probe_meets_missed") == "0" and row["probe_gate"].startswith("junction_")
]
if unfound:
    print(f"--- the {len(unfound)} row(s) that miss no meet and fail a junction check, by the junction that is not found")
    print(
        "check | facets of the junction | another facet at the stone's junction | rows | past the bound | "
        "from the junction's own crossing | its largest row | shortest edge now   (medians; millionths of the stone)"
    )
    kinds = {}
    for row in unfound:
        planes = number(row, "probe_gate_planes")
        extra = number(row, "probe_gate_extra_planes")
        facets = "-" if planes is None else "three" if planes == 3 else "four or more"
        more = "-" if extra is None else "yes" if extra > 0 else "no"
        kinds.setdefault((row["probe_gate"], facets, more), []).append(row)
    for (check, facets, more), members in sorted(kinds.items(), key=lambda item: (-len(item[1]), item[0])):
        print(
            f"{check} | {facets} | {more} | {len(members)} | "
            f"{median(number(row, 'probe_gate_excess_ppm') for row in members)} | "
            f"{median(number(row, 'probe_gate_gap_ppm') for row in members)} | "
            f"{median(number(row, 'probe_gate_row_ppm') for row in members)} | "
            f"{median(number(row, 'probe_min_edge_ppm') for row in members)}"
        )
PY
}

# census_radius_compare BASE OTHER RADIUS: what another identification radius changes in the
# verdicts of the same designs and targets (BASE is the census at the product's radius, which
# is read from its identify_ppm column).
census_radius_compare() {
    python3 - "$1" "$2" "$3" <<'PY'
import csv
import sys


def read(path):
    with open(path, encoding="utf-8", newline="") as handle:
        return list(csv.DictReader(line for line in handle if not line.startswith("#")))


def number(row, name):
    try:
        return float(row[name])
    except (KeyError, TypeError, ValueError):
        return None


base_rows, other_rows, radius = read(sys.argv[1]), read(sys.argv[2]), sys.argv[3]
own = next((row["identify_ppm"].split(".")[0] for row in base_rows if row.get("identify_ppm")), "?")
base = {(row["key"], row["target"]): row for row in base_rows if row.get("mode") == "shift"}
other = {(row["key"], row["target"]): row for row in other_rows if row.get("mode") == "shift"}
print(f"--- the verdicts with meets identified at {radius} millionths, against the product's {own}")
uncaptured = sorted({row["key"] for row in other_rows if row.get("capture") != "ok"} - {row["key"] for row in base_rows if row.get("capture") != "ok"})
print(f"designs captured at {own} and not at {radius}: {len(uncaptured)}" + (": " + " ".join(uncaptured[:30]) if uncaptured else ""))
moves = {}
for key, old in base.items():
    new = other.get(key)
    pair = (old["status"] or "none", (new["status"] or "none") if new is not None else "no row")
    moves[pair] = moves.get(pair, 0) + 1
print(f"at {own} -> at {radius} | rows")
for (was, now), count in sorted(moves.items()):
    print(f"{was} -> {now} | {count}")
print(
    f"valid rows: {sum(1 for row in base.values() if row['status'] == 'valid')} at {own}, "
    f"{sum(1 for row in other.values() if row['status'] == 'valid')} at {radius}"
)
print(f"shortest edge of the design at {own}, millionths | designs | valid rows at {own} | valid rows at {radius} | designs without a valid target at {own} | at {radius}")
low = 0
for high in (300, 1000, 3000, 10000, None):
    keys = set()
    for (key, _), row in base.items():
        edge = number(row, "min_edge_ppm")
        if edge is not None and edge >= low and (high is None or edge < high):
            keys.add(key)
    was = [row for (key, _), row in base.items() if key in keys]
    now = [row for (key, _), row in other.items() if key in keys]
    valid_was = {row["key"] for row in was if row["status"] == "valid"}
    valid_now = {row["key"] for row in now if row["status"] == "valid"}
    label = f"{low} to {high}" if high is not None else f"{low} and more"
    print(
        f"{label} | {len(keys)} | {sum(1 for row in was if row['status'] == 'valid')} of {len(was)} | "
        f"{sum(1 for row in now if row['status'] == 'valid')} of {len(now)} | "
        f"{len(keys - valid_was)} | {len(keys - valid_now)}"
    )
    if high is not None:
        low = high
lost = [(key, row) for key, row in other.items() if key in base and base[key]["status"] == "valid" and row["status"] != "valid"]
print(f"--- the {len(lost)} row(s) valid at {own} and refused at {radius} (the first 25)")
for (key, target), row in lost[:25]:
    print(f"{key} | {target} | own miss at {own} {base[(key, target)]['max_slack_ppm']} -> {row['max_slack_ppm']} | {row['census_status']} | {row['reasons'][:150]}")
widest = max(float(radius), float(own) if own != "?" else 0.0)
exact = [key for key, row in base.items() if (number(row, "max_slack_ppm") or 0.0) <= 2.0 and (number(row, "min_edge_ppm") or 0.0) >= 3.0 * widest]
same = sum(1 for key in exact if key in other and other[key]["status"] == base[key]["status"] and other[key]["score_after"] == base[key]["score_after"])
print(f"rows of designs without a miss of their own and with every edge at least three times the wider radius long: {len(exact)}; the same verdict and score in {same}")
PY
}

# census_run LABEL OUT ARGS...: one census of the release build into OUT, its summary printed,
# then the rows whose look changed.
census_run() {
    local label="$1" out="$2" status=0 started=$SECONDS
    shift 2
    echo "--- $label"
    echo "\$ pleochroma-cli census $* --out $out"
    cargo run --release -q -p pleochroma-cli -- census "$@" --out "$out" || status=1
    echo "--- $label: took $((SECONDS - started)) s; the rows are in $out"
    census_changed "$out" || status=1
    return "$status"
}

# census_look: how the results of Retarget keep the look of the designs they start from, as the
# new look_ columns of the census say it (owner 2026-11-25: "Measure first"). Shift and Search
# to five materials, Search with the dialog's own 300 steps, on the nine templates, the two
# fixtures and CENSUS_DESIGNS; with CENSUS_PORTUGUESE=1 designs/pc01028c.psdd with 100 steps as
# well. With CENSUS_DB set to
# a library file, the Shift of its first CENSUS_LIMIT designs (default 200) as well
# (CENSUS_LIBRARY=0 leaves it out); a library of an older version cannot be read, which is
# said and does not fail the step.
census_look() {
    local status=0 dir design library_log radius files=()
    dir="$REPO/owner-run-logs/census-look-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    for design in $CENSUS_DESIGNS; do
        if [ -f "$REPO/$design" ]; then
            files+=("$REPO/$design")
        else
            echo "census-look: $design is missing"
            status=1
        fi
    done
    if [ -n "${CENSUS_DB:-}" ] && [ "${CENSUS_ONLY_LIBRARY:-0}" = 1 ]; then
        echo "--- the designs of the repository are left out (CENSUS_ONLY_LIBRARY=1)"
    else
        census_run "templates, fixtures and ${#files[@]} designs, shift and search (300 steps)" \
            "$dir/designs.csv" --templates --fixtures "${files[@]}" \
            --modes shift,optimize --budget 300 || status=1
    fi
    if [ "${CENSUS_PORTUGUESE:-0}" != 1 ]; then
        echo "--- pc01028c is left out of this round (CENSUS_PORTUGUESE=1 measures it)"
    elif [ -f "$REPO/designs/pc01028c.psdd" ]; then
        census_run "pc01028c, shift and search (100 steps)" "$dir/pc01028c.csv" \
            "$REPO/designs/pc01028c.psdd" --modes shift,optimize --budget 100 || status=1
    else
        echo "census-look: designs/pc01028c.psdd is missing"
        status=1
    fi
    if [ -n "${CENSUS_DB:-}" ] && [ "${CENSUS_LIBRARY:-1}" != 1 ]; then
        echo "--- the library is left out (CENSUS_LIBRARY=0)"
    elif [ -n "${CENSUS_DB:-}" ]; then
        library_log=$(mktemp)
        census_run "library $CENSUS_DB, shift, the first ${CENSUS_LIMIT:-200} designs" \
            "$dir/library.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
            --modes shift 2>&1 | tee "$library_log"
        if [ "${PIPESTATUS[0]}" -ne 0 ]; then
            if grep -q "last written by an older version" "$library_log"; then
                echo "--- the library was NOT measured: it is of an older version (the message above says what to do); the step does not fail for it"
            else
                status=1
            fi
        fi
        rm -f "$library_log"
        # The experiment: the same designs with meets identified at the radii of CENSUS_RADII
        # (none by default). The product is not changed by it; the rows say how the verdicts
        # would move.
        for radius in ${CENSUS_RADII:-}; do
            [ -f "$dir/library.csv" ] || break
            census_run "library $CENSUS_DB, shift, meets identified at $radius millionths (experiment)" \
                "$dir/library_$radius.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
                --modes shift --identify-ppm "$radius" || status=1
            if [ -f "$dir/library_$radius.csv" ]; then
                census_radius_compare "$dir/library.csv" "$dir/library_$radius.csv" "$radius"
            fi
        done
    else
        echo "--- no library measured (set CENSUS_DB=/path/to/facet_diagrams.sqlite to add one)"
    fi
    return "$status"
}

# first_compile: one clippy over the workspace with its tests, then the timing program
# solve_scaling (an example is no test target, so the first command does not compile it). The
# warnings are counted at the end. Only an error fails the step: with a warning the tests and
# the measurements still run, and the warning is fixed with the rest of the findings.
first_compile() {
    local status=0 log found
    log=$(mktemp)
    cargo clippy --workspace --tests --keep-going 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the timing program crates/pleochroma-cut-core/examples/solve_scaling.rs"
    cargo clippy -p pleochroma-cut-core --example solve_scaling 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the warnings and errors of the step, counted"
    found=$(grep -E '^(warning|error)(\[|:)' "$log" | grep -v -e 'generated [0-9]* warning' \
        | sort | uniq -c)
    if [ -n "$found" ]; then
        printf '%s\n' "$found"
    else
        echo "(none)"
    fi
    rm -f "$log"
    return "$status"
}

# ui_clippy: clippy over the UI test targets of pleochroma-cut that need the feature ui-harness
# and that a workspace clippy leaves out. Clippy exits 0 on warnings, so the step lists them at
# the end. Only an error fails the step: it is a gate, and one lint warning must not cost the
# run its tests and measurements (it did on 2026-11-25 14:37).
ui_clippy() {
    local status=0 log found
    log=$(mktemp)
    cargo clippy -p pleochroma-cut --features ui-harness --test ui_harness --test ui_static \
        --test ui_screens --test tutorial_videos 2>&1 | tee "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the warnings and errors of the step"
    found=$(grep -E '^(warning|error)(\[|:)' "$log" | grep -v -e 'generated [0-9]* warning' \
        | sort | uniq -c)
    if [ -n "$found" ]; then
        printf '%s\n' "$found"
    else
        echo "(none)"
    fi
    rm -f "$log"
    return "$status"
}

# tests_rerun: the unit tests outside pleochroma-cut-core that the tutorial fixes and the three
# changes touch, by name, in the harness profile (the one tutorials_debug builds in). The failing
# tests are listed by name at the end.
tests_rerun() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-editor: the guide, the cutting sheet, cutting mode, the relations"
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast -- \
        guide:: cut_sheet:: cutting_mode::tests session::relations:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: a click on a library row, a landing design, the sheet files"
    cargo test -p pleochroma-cut --features ui-harness --profile harness --lib --no-fail-fast -- \
        tier_actions::lifecycle::tests editor::landing::tests editor::cut_sheet:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: a concave tier through a file and back"
    cargo test -p pleochroma-cut --features ui-harness --profile harness \
        --test concave_tier_round_trip --no-fail-fast 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-mobile-core: the sheet"
    cargo test -p pleochroma-mobile-core --profile harness --lib --no-fail-fast -- cutting:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# The tutorials of tutorials_debug: words of tutorial ids. This round's default is the two
# Retarget lessons, which changed with the Shift's rule; a blank (TUTORIALS=" ") runs all of them.
TUTORIALS="${TUTORIALS:-optimizing-retarget-shift optimizing-retarget-optimize}"

# tutorials_debug: the tutorials in debug mode (step logs and pictures instead of a video). The
# run writes under target/tutorial-videos-debug; the report and the debug folders of the
# tutorials with a finding are copied to owner-run-logs/tutorials-<time>/, so only those travel.
tutorials_debug() {
    local status=0 dir out report id copied=0
    dir="$REPO/owner-run-logs/tutorials-$(date +%Y-%m-%d_%H%M%S)"
    out="${CARGO_TARGET_DIR:-$REPO/target}/tutorial-videos-debug"
    report="${CARGO_TARGET_DIR:-$REPO/target}/tutorial-videos"
    mkdir -p "$dir" "$out" || return 1
    # What an earlier run left: its report, and failure pictures this run would not replace.
    rm -f "$report/report.md" "$report/report.json"
    rm -rf "$out/failures"
    # shellcheck disable=SC2086  # TUTORIALS is a word list
    PLEOCHROMA_VIDEOS_DEBUG=1 PLEOCHROMA_VIDEOS_OUT="$out" \
        cargo test -p pleochroma-cut --features ui-harness --profile harness \
        --test tutorial_videos -- $TUTORIALS || status=1
    if [ ! -f "$report/report.md" ]; then
        echo "--- no report was written under $report"
        return 1
    fi
    cp "$report/report.md" "$dir/"
    [ -f "$report/report.json" ] && cp "$report/report.json" "$dir/"
    echo "--- the report's first line and its findings (all of it: $dir/report.md)"
    sed -n '3p' "$dir/report.md"
    awk '/^## -$/ { on = 1 } /^## Notes$/ { on = 0 } on' "$dir/report.md"
    echo "--- the tutorials with a finding; their step logs and pictures are copied"
    for id in $(sed -n 's/^- `video:\([^`]*\)`: [1-9][0-9]* finding.*/\1/p' "$dir/report.md"); do
        echo "$id"
        if [ -d "$out/debug/$id" ]; then
            mkdir -p "$dir/debug"
            cp -r "$out/debug/$id" "$dir/debug/"
            copied=$((copied + 1))
        fi
    done
    if [ -d "$out/failures" ]; then
        cp -r "$out/failures" "$dir/"
    fi
    echo "--- $copied debug folder(s) copied to $dir"
    return "$status"
}

# tests_census: the tests of the census's look columns (pleochroma-cli) and the two tests of
# pleochroma-cut-core that changed after the run of 13:16, in the release build. The failing
# tests are listed by name at the end.
tests_census() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cut-core"
    cargo test --release -p pleochroma-cut-core --lib --no-fail-fast -- \
        optimize::tests::look::shares_and_order_are_read_apart_from_the_proportions \
        optimize::tests::rows::only_a_keep_look_run_that_asks_for_it_reports_the_row_stage \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cli: the census, the export command"
    cargo test --release -p pleochroma-cli --lib --no-fail-fast -- \
        commands::census commands::export \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# tests_changes: the tests of the three changes of 2026-11-25 in pleochroma-cut-core, by module,
# in the release build: the cutting sheet and what calls it (CC-14), the refusals of an edit
# (CC-10), a custom material from a library row and from a design file (CD-14). The failing
# tests are listed by name at the end.
tests_changes() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cut-core: the library"
    cargo test --release -p pleochroma-cut-core --lib --no-fail-fast -- \
        cutting_sheet:: design::cut_meets::tests templates::tests::meets edit::tests \
        material::library_row:: material::custom_physics:: native:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut-core: frosting"
    cargo test --release -p pleochroma-cut-core --test frosting --no-fail-fast \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# timing_columns CSV: design, target, mode, status and the timing columns of every row of a
# census file made with --timings.
timing_columns() {
    python3 - "$1" <<'PY'
import csv
import sys

try:
    with open(sys.argv[1], encoding="utf-8", newline="") as handle:
        rows = list(csv.DictReader(line for line in handle if not line.startswith("#")))
except OSError as error:
    print(f"no census file to read: {error}")
    sys.exit(1)
if not rows:
    print("the census file has no row")
    sys.exit(1)
lead = [name for name in ("key", "target", "mode", "status", "strategy") if name in rows[0]]
times = [name for name in rows[0] if name.startswith("t_") or name in ("iterations", "rejected")]
print(" | ".join(lead + times))
for row in rows:
    print(" | ".join(row.get(name, "") for name in lead + times))
PY
}

# timing_tools: the timing tools of 2026-11-25, one after the other, each with the machine to
# itself, then the census's timing columns for the 103-tier design. Every MEASURE line is
# repeated at the end. What each tool measures: C:/temp/mcp2/impl_plan_2026-11-23/round2/MEASURE2.md.
timing_tools() {
    local status=0 log dir
    log=$(mktemp)
    dir="$REPO/owner-run-logs/timing-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    echo "--- Snap to Meets by stage, then the color fit with and without its warm start"
    cargo test --release -p pleochroma-cut-core --lib -- --ignored --exact --nocapture --test-threads=1 \
        design::cut_meets::timing_snap::timing_snap_stages \
        rough_plan::colour_fit::solve::tests::timing_cm13p::timing_cm13p_fit_colour_warm_start \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- one solve alone and under load, against a processor and an allocator control"
    cargo run --release -q -p pleochroma-cut-core --example solve_scaling 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- where a Retarget of the 103-tier design spends its time (census, Shift, with timings)"
    cargo run --release -q -p pleochroma-cli -- census \
        "$REPO/crates/pleochroma-cut-core/tests/data/optimize_cost_probe_crackotto_step.asc" \
        --modes shift --timings --out "$dir/retarget_103.csv" || status=1
    timing_columns "$dir/retarget_103.csv" || status=1
    echo "--- every MEASURE line of the step"
    grep -E "^(# |MEASURE )" "$log"
    rm -f "$log"
    return "$status"
}

# tests_fixes: the tests of this round: those of pleochroma-cut-core that go through the gate
# (meet_preservation and optimize) and the snap (design::cut_meets: the skipped solve), the
# Retarget tests of the editor (the start note's cost sentence), and the census, retarget and
# census-argument tests of the command-line tool; then the snap's timing tool, whose lines are
# a measurement, not a test. The failing tests are listed by name at the end.
tests_fixes() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cut-core: the gate and everything that projects through it"
    cargo test --release -p pleochroma-cut-core --lib --no-fail-fast -- \
        meet_preservation:: optimize:: design::cut_meets:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut-core: the zone suggestion on a prismatic rough (CN-4)"
    cargo test --release -p pleochroma-cut-core --test zoning_validation --no-fail-fast -- \
        suggestion:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-editor: Retarget"
    cargo test --release -p pleochroma-editor --lib --no-fail-fast -- \
        retarget:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cli: the census, the retarget command, the census arguments"
    cargo test --release -p pleochroma-cli --lib --no-fail-fast -- \
        commands::census commands::retarget args::tests::census \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the snap of the timing designs (before the skip: 103 tiers, pinned, 4,474 ms, of it 4,108 ms in 59 solves)"
    cargo test --release -p pleochroma-cut-core --lib -- --ignored --nocapture timing_snap_stages \
        2>&1 | grep -E '^MEASURE|^test result|panicked|FAILED' || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# solver_buffers: the meet solver's last phase refills three buffers (owner 2026-11-26: "Yes,
# build it"). Its results must be the same bit for bit: the solver's own tests and the golden
# masts say so (the masts are compared bit for bit on Linux x86-64). Then solve_scaling, whose
# MEASURE LOAD lines count the allocations of one solve; they are a measurement, not a test.
solver_buffers() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma: the meet solver's tests"
    cargo test -p pleochroma --lib --no-fail-fast -- geometry::meet_solver \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut-core: the golden masts, bit for bit"
    cargo test --release -p pleochroma-cut-core --test meet_masts_golden --no-fail-fast \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- one solve alone and under load (before: 103 tiers with meets, 16,376 allocations and 1.27 GB per solve, 857 ms alone, x 1.91 at 8 threads, x 4.49 at 16)"
    cargo run --release -q -p pleochroma-cut-core --example solve_scaling 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    echo "--- every MEASURE LOAD line of the step"
    grep -E "^MEASURE LOAD" "$log"
    rm -f "$log"
    return "$status"
}

# tests_targeted: the three tests of pleochroma-cut-core the run of 13:22 left red, and nothing
# else, in the harness profile (the one tutorials_debug builds in). They pinned a residual of
# 2 millionths for the meets of the RBC-445 fixture; at an identification radius of 300
# millionths the fixture has corners that are one meet, and the tests allow the design's own
# miss plus the bar. Each of the three must have run and passed.
tests_targeted() {
    local status=0 log failed name
    log=$(mktemp)
    echo "--- pleochroma-cut-core: an unchanged design and an applied candidate keep the design's meets"
    cargo test -p pleochroma-cut-core --profile harness --lib --no-fail-fast -- --exact \
        optimize::tests::preservation::an_unchanged_imported_pinned_design_validates_against_its_own_capture \
        optimize::tests::preservation::an_unchanged_meet_derived_design_validates_against_its_own_capture \
        optimize::tests::search_results::applied_candidates_keep_the_original_meets_within_the_policy \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    for name in \
        optimize::tests::preservation::an_unchanged_imported_pinned_design_validates_against_its_own_capture \
        optimize::tests::preservation::an_unchanged_meet_derived_design_validates_against_its_own_capture \
        optimize::tests::search_results::applied_candidates_keep_the_original_meets_within_the_policy; do
        if ! grep -q -F "test $name ... ok" "$log"; then
            echo "tests-targeted: $name did not run and pass"
            status=1
        fi
    done
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# tests_gate: the tests that go through the meet-preservation gate, crate by crate: the gate
# and Optimize in pleochroma-cut-core, Retarget, the Optimize view and the verdict's fixes in
# pleochroma-editor, the command-line tool's commands, the web solve; these in release, which
# the census builds in too. The app's retarget actions and optimize panel run in the harness
# profile with ui-harness, the build tutorials_debug makes. The failing tests are listed by
# name at the end.
tests_gate() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cut-core: the gate and everything that projects through it"
    cargo test --release -p pleochroma-cut-core --lib --no-fail-fast -- \
        meet_preservation:: optimize:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-editor: Retarget, the Optimize view, the verdict"
    cargo test --release -p pleochroma-editor --lib --no-fail-fast -- \
        retarget:: optimize_view:: verdict:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cli: the commands"
    cargo test --release -p pleochroma-cli --lib --no-fail-fast -- \
        commands:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-web-core: the solve"
    cargo test --release -p pleochroma-web-core --lib --no-fail-fast -- \
        solve:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: the retarget actions and the optimize panel"
    cargo test -p pleochroma-cut --features ui-harness --profile harness --lib --no-fail-fast -- \
        retarget_actions optimize_panel \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# tests_adopt: the tests the rule "Adopt leaves every block one fixed depth" goes through, crate
# by crate, in the harness profile (the one tutorials_debug builds in): the refusal in
# pleochroma-cut-core; the rule, the tier table's edits, the tier rows and every lesson in
# pleochroma-editor; the message after an Adopt in the app; the design's edits in
# pleochroma-mobile-core. The failing tests are listed by name at the end.
tests_adopt() {
    local status=0 log failed
    log=$(mktemp)
    echo "--- pleochroma-cut-core: the edits and their refusals"
    cargo test -p pleochroma-cut-core --profile harness --lib --no-fail-fast -- \
        edit:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-editor: adoption, the tier table's edits, the tier rows, the lessons"
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast -- \
        adoption:: session::tier_ops:: view_model:: guide:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: the message after an Adopt, the Adopt and Pin actions"
    cargo test -p pleochroma-cut --features ui-harness --profile harness --lib --no-fail-fast -- \
        adoption_notice tier_actions::adopt \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-mobile-core: the design's edits"
    cargo test -p pleochroma-mobile-core --profile harness --lib --no-fail-fast -- \
        design_state:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# tests_adoption: the adoption tests of pleochroma-editor alone (the rule and the report), in
# the harness profile. One of them changed its assert after the run of 17:17.
tests_adoption() {
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast -- adoption::
}

# ai_check: a lint of the AI crate, which no workspace command compiles (it has its own manifest
# and lock file). Only the library, with the crate's default features; --locked, so the step
# cannot rewrite that crate's Cargo.lock.
ai_check() {
    cargo clippy --locked --manifest-path "$REPO/crates/pleochroma-ai/Cargo.toml" --lib
}

# all_checks: the whole check round of the workspace (scripts/run_all_checks.sh with its default
# parts clippy, test, feature-off and ui). It gives changed sources the current time, so only
# on_request may follow it.
all_checks() {
    bash "$REPO/scripts/run_all_checks.sh" --repo "$REPO"
}

# on_request: the tests that are ignored in source for taking over a minute
# (scripts/run_tests_on_request.sh), on the test build of all_checks.
on_request() {
    bash "$REPO/scripts/run_tests_on_request.sh" --repo "$REPO"
}

# tests_all: every test of the workspace once, as the check round runs them
# (scripts/run_all_checks.sh --parts test: one test build with the main features, the lib, bin
# and test targets, then the doctests). The gate's identification radius changed, and tests of
# six crates go through the gate. The round shows its output here, writes one log per step
# under owner-run-logs/all-checks-<time>/ and ends with its summary and the failing tests by
# name. It gives changed sources the current time (scripts/fresh_sources.sh), so the step is
# the last of the run. Expected to fail until CN-4 is decided: the two suggestion:: tests on
# the prism (zoning_validation).
tests_all() {
    bash "$REPO/scripts/run_all_checks.sh" --repo "$REPO" --parts test
}

# census_library: Retarget (Shift) measured on the first designs of the library CENSUS_DB names.
# Without CENSUS_DB the step says so and passes.
census_library() {
    local dir
    if [ -z "${CENSUS_DB:-}" ]; then
        echo "no library measured: CENSUS_DB is not set"
        return 0
    fi
    dir="$REPO/owner-run-logs/census-look-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    census_run "library $CENSUS_DB, shift, the first ${CENSUS_LIMIT:-200} designs" \
        "$dir/library.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" --modes shift
}

# The parts of the Shift change census_shift_parts measures besides the whole of it (each more
# than 0 and less than 1, as --shift-part takes them).
SHIFT_PARTS="${SHIFT_PARTS:-0.25 0.5 0.75}"

# census_part_compare DIR NAME PART...: DIR/NAME.csv (the whole Shift) against DIR/NAME_PART.csv
# (the Shift at that part of its change): valid rows and the brilliance against the unchanged
# design for every part, the same by the size of the critical-angle change over the rows valid
# at every part, which part is the most brilliant stone of each row, the pavilion against the
# floor a search keeps for the rows that go down in index, what a search does from each part,
# and for a small file every design and target side by side.
census_part_compare() {
    python3 - "$@" <<'PY'
import csv
import math
import statistics
import sys


def read(path):
    try:
        with open(path, encoding="utf-8", newline="") as handle:
            return list(csv.DictReader(line for line in handle if not line.startswith("#")))
    except OSError as error:
        print(f"no census file to read: {error}")
        return None


def number(row, name):
    try:
        return float(row[name])
    except (KeyError, TypeError, ValueError):
        return None


def critical(index):
    return math.degrees(math.asin(1.0 / index))


def turn(row):
    n_from, n_to = number(row, "ri_from"), number(row, "ri_to")
    if n_from is None or n_to is None or n_from <= 1.0 or n_to <= 1.0:
        return None
    return critical(n_to) - critical(n_from)


def change(row):
    after, unchanged = number(row, "score_after"), number(row, "score_unchanged_in_target")
    if row.get("status") != "valid" or after is None or unchanged is None:
        return None
    return after - unchanged


def median(values):
    values = [value for value in values if value is not None]
    return f"{statistics.median(values):+.1f}" if values else "-"


def tally(changes):
    below = sum(value < -1e-6 for value in changes)
    above = sum(value > 1e-6 for value in changes)
    return f"{below} | {above} | {median(changes)}"


def under_floor(row, angle):
    # The floor a search keeps for a pavilion angle: the target's critical angle plus the
    # design's own margin over its critical angle, at most 2 degrees of it.
    n_from, n_to, own = number(row, "ri_from"), number(row, "ri_to"), number(row, "pavilion_deg")
    if None in (n_from, n_to, own, angle):
        return None
    margin = min(max(own - critical(n_from), 0.0), 2.0)
    return angle < critical(n_to) + margin - 1e-6


BANDS = (
    (None, -8.0, "-8 or more (far up in index)"),
    (-8.0, -2.0, "-8 to -2"),
    (-2.0, 2.0, "within 2"),
    (2.0, 5.0, "2 to 5"),
    (5.0, None, "5 or more (far down in index)"),
)

folder, name, parts = sys.argv[1], sys.argv[2], sys.argv[3:]
tables = {}
for part, path in [("1", f"{folder}/{name}.csv")] + [(part, f"{folder}/{name}_{part}.csv") for part in parts]:
    rows = read(path)
    if rows is not None:
        tables[part] = {
            (row.get("mode"), row.get("source"), row.get("key"), row.get("target")): row
            for row in rows
            if row.get("target")
        }
if "1" not in tables:
    print(f"{name}: the census of the whole Shift is missing, nothing to compare")
    sys.exit(1)
order = sorted(tables, key=float)
whole = tables["1"]

print(f"--- {name}: the Shift at parts of its change. Brilliance is one pose, table up; a change is the result minus the UNCHANGED design in the target material, in points")
print("mode | part | rows | valid | below unchanged | above | median change")
for mode in ("shift", "optimize"):
    for part in order:
        rows = [row for key, row in tables[part].items() if key[0] == mode]
        if not rows:
            continue
        changes = [value for value in map(change, rows) if value is not None]
        valid = sum(row.get("status") == "valid" for row in rows)
        print(f"{mode} | {part} | {len(rows)} | {valid} | {tally(changes)}")

paired = [
    key
    for key in whole
    if key[0] == "shift" and all(key in tables[part] and change(tables[part][key]) is not None for part in order)
]
print(f"--- {name}, shift: the {len(paired)} rows valid at every part, by the change of the critical angle (median change of each part)")
print("change of the critical angle, degrees | rows | " + " | ".join(f"part {part}" for part in order))
banded = []
for low, high, label in BANDS:
    members = []
    for key in paired:
        degrees = turn(whole[key])
        if degrees is not None and (low is None or degrees >= low) and (high is None or degrees < high):
            members.append(key)
    banded.append((label, members))
    cells = [median(change(tables[part][key]) for key in members) for part in order]
    print(f"{label} | {len(members)} | " + " | ".join(cells))

print(f"--- {name}, shift, the same rows: which part is the most brilliant stone of its row (part 0 is the unchanged design; the smaller part wins a tie)")
print("change of the critical angle, degrees | rows | " + " | ".join(f"part {part}" for part in ["0"] + order))
for label, members in banded:
    wins = {part: 0 for part in ["0"] + order}
    for key in members:
        scores = {"0": number(whole[key], "score_unchanged_in_target")}
        for part in order:
            scores[part] = number(tables[part][key], "score_after")
        best = max(scores, key=lambda part: (round(scores[part], 4), -float(part)))
        wins[best] += 1
    print(f"{label} | {len(members)} | " + " | ".join(str(wins[part]) for part in ["0"] + order))

down = [key for key in paired if (turn(whole[key]) or 0.0) > 0.5]
print(f"--- {name}, shift, the {len(down)} of those rows that go DOWN in index: a pavilion under the floor a search keeps (the target's critical angle plus the design's own margin, at most 2 degrees) can window when the stone is tilted, which this brilliance does not see")
print("part | rows read | shallowest moved pavilion angle under that floor | median change of those | median change of the others")
for part in ["0"] + order:
    under, over, unread = [], [], 0
    for key in down:
        row = whole[key] if part == "0" else tables[part][key]
        angle = number(row, "pavilion_deg") if part == "0" else number(row, "pavilion_after_deg")
        verdict = under_floor(row, angle)
        gain = None if part == "0" else change(row)
        if verdict is None:
            unread += 1
        elif verdict:
            under.append(gain)
        else:
            over.append(gain)
    print(f"{part} | {len(under) + len(over)} | {len(under)} | {median(under)} | {median(over)}" + (f" | not read: {unread}" if unread else ""))

print(f"--- {name}, shift: valid rows by part")
print("part | valid | valid here and not at the whole Shift | valid at the whole Shift and not here")
valid_whole = {key for key, row in whole.items() if key[0] == "shift" and row.get("status") == "valid"}
for part in order:
    valid = {key for key, row in tables[part].items() if key[0] == "shift" and row.get("status") == "valid"}
    print(f"{part} | {len(valid)} | {len(valid - valid_whole)} | {len(valid_whole - valid)}")

if any(key[0] == "optimize" for key in whole):
    print(f"--- {name}, search: by the part of the Shift change its plan is (a search starts from that stone, or from a part of it)")
    print("part | valid searches | first option is the Shift stone of that part | below unchanged | above | median change")
    for part in order:
        searches = [(key, row) for key, row in tables[part].items() if key[0] == "optimize" and change(row) is not None]
        same = 0
        for key, row in searches:
            start = tables[part].get(("shift",) + key[1:])
            if start is not None and change(start) is not None and abs(number(start, "score_after") - number(row, "score_after")) < 1e-4:
                same += 1
        print(f"{part} | {len(searches)} | {same} | {tally([change(row) for _, row in searches])}")

if len(whole) <= 400:
    def cell(table, key):
        row = table.get(key)
        if row is None:
            return "-"
        if change(row) is None:
            return (row.get("status") or "none")[:5]
        return f"{number(row, 'score_after'):.1f}"

    print(f"--- {name}: every design and target (brilliance; 'inval' is a refused row)")
    print("design | target | change of the critical angle | unchanged | shift at " + ", ".join(order) + " | search at " + ", ".join(order))
    for source, key, target in sorted({key[1:] for key in whole}):
        row = whole.get(("shift", source, key, target)) or whole.get(("optimize", source, key, target))
        degrees = turn(row)
        unchanged = number(row, "score_unchanged_in_target")
        shifts = " ".join(cell(tables[part], ("shift", source, key, target)) for part in order)
        searches = " ".join(cell(tables[part], ("optimize", source, key, target)) for part in order)
        print(
            f"{(row.get('title') or key)[:30]} | {target} | "
            f"{'-' if degrees is None else format(degrees, '+.1f')} | "
            f"{'-' if unchanged is None else format(unchanged, '.1f')} | {shifts} | {searches}"
        )
PY
}

# census_plain LABEL OUT ARGS...: one census of the release build into OUT. The tool's own
# summary goes to OUT's .summary.txt; the time is printed.
census_plain() {
    local label="$1" out="$2" status=0 started=$SECONDS
    shift 2
    echo "--- $label"
    echo "\$ pleochroma-cli census $* --out $out"
    cargo run --release -q -p pleochroma-cli -- census "$@" --out "$out" \
        > "${out%.csv}.summary.txt" || status=1
    echo "--- $label: exit $status, took $((SECONDS - started)) s; the rows are in $out"
    return "$status"
}

# census_shift_parts: how the verdicts and the brilliance of Retarget move with the size of the
# Shift (owner 2026-11-26: "Yes, build it"). The census's --shift-part runs the Shift at a part
# of its change: every angle the Shift moves goes that part of its way, which is the product's
# own reading of a part of the Shift (the start of a search whose whole Shift is not valid).
# Measured at the whole change and at SHIFT_PARTS: Shift and Search (300 steps) on the nine
# templates, the two fixtures and CENSUS_DESIGNS; with CENSUS_DB set, the Shift of the first
# CENSUS_LIMIT designs (default 200) of that library as well. Nothing in the product changes.
# Files: owner-run-logs/census-parts-<time>/.
census_shift_parts() {
    local status=0 dir design part files=()
    dir="$REPO/owner-run-logs/census-parts-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    for design in $CENSUS_DESIGNS; do
        if [ -f "$REPO/$design" ]; then
            files+=("$REPO/$design")
        else
            echo "census-shift-parts: $design is missing"
            status=1
        fi
    done
    census_plain "templates, fixtures and ${#files[@]} designs, shift and search (300 steps), the whole Shift" \
        "$dir/designs.csv" --templates --fixtures "${files[@]}" \
        --modes shift,optimize --budget 300 || status=1
    for part in $SHIFT_PARTS; do
        census_plain "the same designs, the Shift at $part of its change (experiment)" \
            "$dir/designs_$part.csv" --templates --fixtures "${files[@]}" \
            --modes shift,optimize --budget 300 --shift-part "$part" || status=1
    done
    census_part_compare "$dir" designs $SHIFT_PARTS || status=1
    if [ -z "${CENSUS_DB:-}" ]; then
        echo "--- no library measured (set CENSUS_DB=/path/to/facet_diagrams.sqlite to add one)"
        return "$status"
    fi
    census_plain "library $CENSUS_DB, shift, the first ${CENSUS_LIMIT:-200} designs, the whole Shift" \
        "$dir/library.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
        --modes shift || status=1
    for part in $SHIFT_PARTS; do
        census_plain "the same library designs, the Shift at $part of its change (experiment)" \
            "$dir/library_$part.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
            --modes shift --shift-part "$part" || status=1
    done
    census_part_compare "$dir" library $SHIFT_PARTS || status=1
    return "$status"
}

# tests_zones: the zone suggestion after the fix of its plane fit (the plane most boundary
# points agree on is tried when stray color steps pull the plane through all of them away): the
# unit tests of the zones in pleochroma-cut-core, then the zoning validation with the real tracer
# and solver, where the bicolour prism failed in the run of 2026-11-26 20:23. In the harness
# profile (the one tutorials_debug builds in). The test that failed, the test of the unzoned
# prism and the three unit tests of the plane must have run and passed. The failing tests are
# listed by name.
tests_zones() {
    local status=0 log failed name
    log=$(mktemp)
    echo "--- pleochroma-cut-core: the zones (unit tests)"
    cargo test -p pleochroma-cut-core --profile harness --lib --no-fail-fast -- \
        rough_plan::colour_fit::zones:: \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut-core: the zoning validation (the tracer and the solver)"
    cargo test -p pleochroma-cut-core --profile harness --test zoning_validation --no-fail-fast \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    for name in \
        rough_plan::colour_fit::zones::tests_pipeline::stray_points_do_not_hide_the_plane_most_points_agree_on \
        rough_plan::colour_fit::zones::tests_pipeline::a_plane_that_fits_its_points_keeps_all_of_them \
        rough_plan::colour_fit::zones::tests_pipeline::a_plane_with_more_points_loses_to_the_plane_that_divides_the_clusters \
        suggestion::a_bicolour_hexagonal_prism_gets_its_boundary_suggested_after_a_fit_of_one_colour \
        suggestion::an_unzoned_hexagonal_prism_gets_no_zone_suggestion_after_its_fit; do
        if ! grep -q -F "test $name ... ok" "$log"; then
            echo "tests-zones: $name did not run and pass"
            status=1
        fi
    done
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# clippy_round: every clippy configuration of the workspace (scripts/run_all_checks.sh --parts
# clippy), for the Android configuration, which no other step lints. It gives changed sources
# the current time, so it is the last step of a run.
clippy_round() {
    bash "$REPO/scripts/run_all_checks.sh" --repo "$REPO" --parts clippy
}

# tests_retarget: the tests the Shift's rule can reach. Every unit test of pleochroma-editor (the
# rule, the search, the templates, the lessons), pleochroma-web-core and pleochroma-mobile-core in
# the harness profile (the one tutorials_debug builds in), every unit test of pleochroma-cli in
# the release build the census uses, and of the desktop app its Retarget, template and New Design
# tests and its static test targets (the lessons' tables, highlights and navigation, the theme
# tokens; not ui_static, which reports findings of the UI kit that are not this step's). The new
# tests named below must have run and passed. The failing tests are listed by name.
tests_retarget() {
    local status=0 log failed name
    log=$(mktemp)
    echo "--- pleochroma-editor: every unit test"
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-web-core and pleochroma-mobile-core: every unit test"
    cargo test -p pleochroma-web-core -p pleochroma-mobile-core --profile harness --lib \
        --no-fail-fast 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cli: every unit test (release, the census's build)"
    cargo test --release -p pleochroma-cli --lib --no-fail-fast 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: the Retarget dialog, the templates, New Design (unit tests)"
    cargo test -p pleochroma-cut --features ui-harness --profile harness --lib --no-fail-fast -- \
        retarget templates new_design 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    echo "--- pleochroma-cut: the static test targets"
    cargo test -p pleochroma-cut --features ui-harness --profile harness \
        --test tutorial_videos_targets --test guide_highlights --test guide_highlights_solving \
        --test guide_navigation --test theme_tokens --no-fail-fast \
        2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    for name in \
        the_shift_moves_no_angle_when_the_critical_angle_gets_smaller \
        the_shift_stops_when_the_shallowest_pavilion_facet_is_two_degrees_over_the_new_critical_angle \
        a_facet_with_less_than_two_degrees_of_margin_asks_for_the_whole_change \
        the_shift_leaves_the_stone_it_made_alone \
        a_search_from_a_shift_that_moves_nothing_starts_from_the_design_as_it_is \
        the_retarget_shift_lesson_can_be_played \
        the_retarget_optimize_lesson_can_be_played \
        the_shift_lesson_states_the_margins_the_dialog_shows \
        a_retarget_to_a_higher_index_changes_the_material_and_no_angle \
        a_shift_that_has_nothing_to_move_answers_with_unchanged_rows_and_no_masts \
        a_facet_the_check_turned_under_its_floor_is_reported_only_for_a_shift_plan \
        the_rows_of_a_checked_plan_read_the_checked_stone \
        the_check_holds_the_floor_the_shift_plans; do
        if ! grep -q -E "^test .*::$name [.][.][.] ok\$" "$log"; then
            echo "tests-retarget: $name did not run and pass"
            status=1
        fi
    done
    echo "--- the failing tests of the step, by name"
    failed=$(grep -E '^test .* [.][.][.] FAILED$' "$log" | sort -u)
    if [ -n "$failed" ]; then
        printf '%s\n' "$failed"
    else
        echo "(none)"
    fi
    echo "--- tests that ran in the step: $(grep -c -E '^test .* [.][.][.] (ok|FAILED)$' "$log")"
    rm -f "$log"
    return "$status"
}

# census_rule_compare DIR NAME: DIR/NAME_rule.csv (the Shift by its rule: the pavilion moves only
# as far as safety asks) against DIR/NAME_whole.csv (the whole change of the critical angle, the
# Shift before 2026-11-27): the verdicts, how far the rule moves the pavilion, the brilliance
# against the unchanged design by the size of the critical-angle change, the rows valid one way
# and not the other, whether a checked stone ends under its floor or under its plan, what a
# search does from each, and for a small file every design and target side by side.
census_rule_compare() {
    python3 - "$@" <<'PY'
import collections
import csv
import math
import statistics
import sys


def read(path):
    try:
        with open(path, encoding="utf-8", newline="") as handle:
            return list(csv.DictReader(line for line in handle if not line.startswith("#")))
    except OSError as error:
        print(f"no census file to read: {error}")
        return None


def number(row, name):
    try:
        return float(row[name])
    except (KeyError, TypeError, ValueError):
        return None


def critical(index):
    return math.degrees(math.asin(1.0 / index))


def turn(row):
    n_from, n_to = number(row, "ri_from"), number(row, "ri_to")
    if n_from is None or n_to is None or n_from <= 1.0 or n_to <= 1.0:
        return None
    return critical(n_to) - critical(n_from)


def valid(row):
    return row is not None and row.get("status") == "valid"


def change(row):
    if not valid(row):
        return None
    after, unchanged = number(row, "score_after"), number(row, "score_unchanged_in_target")
    if after is None or unchanged is None:
        return None
    return after - unchanged


def median(values):
    values = [value for value in values if value is not None]
    return f"{statistics.median(values):+.1f}" if values else "-"


def tally(changes):
    changes = [value for value in changes if value is not None]
    below = sum(value < -1e-6 for value in changes)
    above = sum(value > 1e-6 for value in changes)
    return f"{below} | {above} | {median(changes)}"


def floor_of(row):
    # The floor of the shallowest moved pavilion facet, as the product has it: the target's
    # critical angle plus the design's own margin over its critical angle, at most 2 degrees.
    n_from, n_to, own = number(row, "ri_from"), number(row, "ri_to"), number(row, "pavilion_deg")
    if None in (n_from, n_to, own) or n_from <= 1.0 or n_to <= 1.0:
        return None
    return critical(n_to) + min(own - critical(n_from), 2.0)


def in_band(degrees, low, high):
    return degrees is not None and (low is None or degrees >= low) and (high is None or degrees < high)


def kept_as_it_is(row):
    return "nothing better than the design as it is" in (row.get("reasons") or "")


def cell(table, key):
    row = table.get(key)
    if row is None:
        return "-"
    if change(row) is None:
        return (row.get("status") or "none")[:5]
    return f"{number(row, 'score_after'):.1f}"


BANDS = (
    (None, -8.0, "-8 or more (far up in index)"),
    (-8.0, -2.0, "-8 to -2"),
    (-2.0, 2.0, "within 2"),
    (2.0, 5.0, "2 to 5"),
    (5.0, None, "5 or more (far down in index)"),
)
LABELS = ("rule", "whole")

folder, name = sys.argv[1], sys.argv[2]
tables = {}
for label in LABELS:
    rows = read(f"{folder}/{name}_{label}.csv")
    if rows is not None:
        tables[label] = {
            (row.get("mode") or "", row.get("source") or "", row.get("key") or "", row.get("target") or ""): row
            for row in rows
            if row.get("target")
        }
if len(tables) < 2:
    print(f"{name}: a census file is missing, nothing to compare")
    sys.exit(1)
rule, whole = tables["rule"], tables["whole"]

print(f"--- {name}: the Shift by its rule (the pavilion moves only as far as safety asks) against the whole change of the critical angle (the Shift before 2026-11-27). Brilliance is one pose, table up; a change is the result minus the UNCHANGED design in the target material, in points")
print("mode | shift | rows | valid | below unchanged | above | median change")
for mode in ("shift", "optimize"):
    for label in LABELS:
        rows = [row for key, row in tables[label].items() if key[0] == mode]
        if rows:
            print(f"{mode} | {label} | {len(rows)} | {sum(valid(row) for row in rows)} | {tally(change(row) for row in rows)}")

print(f"--- {name}: the verdicts")
print("mode | shift | verdict | rows")
for mode in ("shift", "optimize"):
    for label in LABELS:
        counts = collections.Counter(row.get("status") or "none" for key, row in tables[label].items() if key[0] == mode)
        for status, count in sorted(counts.items()):
            print(f"{mode} | {label} | {status} | {count}")

shifts = [(key, row, number(row, "shift_part")) for key, row in rule.items() if key[0] == "shift"]
none = [item for item in shifts if item[2] is not None and item[2] <= 0.0]
some = [item for item in shifts if item[2] is not None and 0.0 < item[2] < 1.0]
full = [item for item in shifts if item[2] is not None and item[2] >= 1.0]
print(f"--- {name}, the rule: how far the Shift moves the pavilion (the part of the whole change)")
print("part | rows | valid | median change")
for label, group in (
    ("0: no angle moves", none),
    ("between: the shallowest facet ends 2 degrees over the new critical angle", some),
    ("1: a facet with less than 2 degrees of margin keeps what it has", full),
):
    print(f"{label} | {len(group)} | {sum(valid(row) for _, row, _ in group)} | {median(change(row) for _, row, _ in group)}")
unread = len(shifts) - len(none) - len(some) - len(full)
if unread:
    print(f"rows without a part: {unread}")
odd = [(key, row) for key, row, _ in none if not valid(row)]
print(f"rows where no angle moves and the verdict is not valid (none is expected): {len(odd)}")
for key, row in odd[:10]:
    print(f"  {(row.get('title') or key[2])[:30]} | {key[3]} | {row.get('status')} | {(row.get('reasons') or '')[:120]}")

paired = [
    key
    for key, row, _ in shifts
    if change(row) is not None and change(whole.get(key)) is not None
]
print(f"--- {name}, shift: the {len(paired)} rows valid both ways, by the change of the critical angle")
print("change of the critical angle, degrees | rows | median change by the rule | by the whole change | rows where the rule's stone is the more brilliant | where the whole change's is")
for low, high, label in BANDS:
    members = [key for key in paired if in_band(turn(rule[key]), low, high)]
    better = sum(change(rule[key]) > change(whole[key]) + 1e-4 for key in members)
    worse = sum(change(rule[key]) < change(whole[key]) - 1e-4 for key in members)
    print(f"{label} | {len(members)} | {median(change(rule[key]) for key in members)} | {median(change(whole[key]) for key in members)} | {better} | {worse}")

valid_rule = {key for key, row, _ in shifts if valid(row)}
valid_whole = {key for key, row in whole.items() if key[0] == "shift" and valid(row)}
print(f"--- {name}, shift: valid by the rule {len(valid_rule)}, by the whole change {len(valid_whole)}; by the rule only {len(valid_rule - valid_whole)}, by the whole change only {len(valid_whole - valid_rule)}")
lost = sorted(valid_whole - valid_rule)
if lost:
    print("valid by the whole change only (the first 15): design | target | the rule's part | the rule's verdict and reasons")
    for key in lost[:15]:
        row = rule[key]
        part = number(row, "shift_part")
        print(f"  {(row.get('title') or key[2])[:30]} | {key[3]} | {'-' if part is None else format(part, '.3f')} | {row.get('status')} {(row.get('reasons') or '')[:120]}")

moved = [(key, row, part) for key, row, part in some + full if valid(row)]
shortfalls, marginal = [], 0
for key, row, part in moved:
    after, plan, floor, n_to = number(row, "pavilion_after_deg"), number(row, "pavilion_plan_deg"), floor_of(row), number(row, "ri_to")
    if None in (after, plan, floor, n_to):
        continue
    shortfalls.append((floor - after, key, row))
    if part < 1.0 and after - critical(n_to) < 2.0 - 1e-3:
        marginal += 1
print(f"--- {name}, the rule, the {len(shortfalls)} valid rows whose pavilion moves: the shallowest moved pavilion facet of the CHECKED stone against its floor. The plan puts that facet on its floor or over it; the check that follows may turn a facet back a little (in the census of 11-26 it ended under the plan's angle by more than 0.005 degrees in one valid row in six, by 0.015 degrees in the median)")
print("under its floor by more than, degrees | rows")
for limit in (0.001, 0.01, 0.05, 0.1, 0.5):
    print(f"{limit} | {sum(value > limit for value, _, _ in shortfalls)}")
print(f"rows whose plan reads Safe (a part under 1) and whose checked stone reads Marginal (a margin under 2 degrees by more than 0.001): {marginal}")
worst = sorted(shortfalls, key=lambda item: -item[0])[:8]
if worst and worst[0][0] > 0.001:
    print("the largest shortfalls: degrees under the floor | design | target | in the design | in the plan | in the checked stone | strategy")
    for value, key, row in worst:
        if value <= 0.001:
            break
        print(f"  {value:.3f} | {(row.get('title') or key[2])[:30]} | {key[3]} | {row.get('pavilion_deg')} | {row.get('pavilion_plan_deg')} | {row.get('pavilion_after_deg')} | {row.get('strategy')}")

if any(key[0] == "optimize" for key in rule):
    print(f"--- {name}, search (300 steps): from the rule's Shift and from the whole change")
    print("shift | searches | valid | the design is kept as it is (nothing better found) | the result is the Shift's stone | below unchanged | above | median change | median change against the Shift of the same row")
    for label in LABELS:
        table = tables[label]
        searches = [(key, row) for key, row in table.items() if key[0] == "optimize"]
        good = [(key, row) for key, row in searches if change(row) is not None]
        kept = sum(kept_as_it_is(row) for _, row in good)
        same, gains = 0, []
        for key, row in good:
            start = table.get(("shift",) + key[1:])
            if start is None or change(start) is None:
                continue
            gain = number(row, "score_after") - number(start, "score_after")
            gains.append(gain)
            if abs(gain) < 1e-4 and not kept_as_it_is(row):
                same += 1
        print(f"{label} | {len(searches)} | {len(good)} | {kept} | {same} | {tally(change(row) for _, row in good)} | {median(gains)}")

if len(rule) <= 400:
    print(f"--- {name}: every design and target (brilliance; 'inval' is a refused row)")
    print("design | target | change of the critical angle | the rule's part | unchanged | shift by the rule | by the whole change | search from the rule | from the whole change")
    for source, key, target in sorted({key[1:] for key in rule}):
        row = rule.get(("shift", source, key, target)) or rule.get(("optimize", source, key, target))
        degrees, part, unchanged = turn(row), number(row, "shift_part"), number(row, "score_unchanged_in_target")
        print(
            f"{(row.get('title') or key)[:30]} | {target} | "
            f"{'-' if degrees is None else format(degrees, '+.1f')} | "
            f"{'-' if part is None else format(part, '.2f')} | "
            f"{'-' if unchanged is None else format(unchanged, '.1f')} | "
            f"{cell(rule, ('shift', source, key, target))} | {cell(whole, ('shift', source, key, target))} | "
            f"{cell(rule, ('optimize', source, key, target))} | {cell(whole, ('optimize', source, key, target))}"
        )
PY
}

# census_rule: the Shift's rule measured against the whole change of the critical angle, which
# was the Shift until 2026-11-27 (owner: "Yes, build A"). The census without a flag runs the
# rule; --shift-part 1 runs the whole change. Shift and Search (300 steps) on the nine templates,
# the two fixtures and CENSUS_DESIGNS; with CENSUS_DB set, the Shift of the first CENSUS_LIMIT
# designs (default 200) of that library as well. Files: owner-run-logs/census-rule-<time>/.
census_rule() {
    local status=0 dir design files=()
    dir="$REPO/owner-run-logs/census-rule-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    for design in $CENSUS_DESIGNS; do
        if [ -f "$REPO/$design" ]; then
            files+=("$REPO/$design")
        else
            echo "census-rule: $design is missing"
            status=1
        fi
    done
    census_plain "templates, fixtures and ${#files[@]} designs, shift and search (300 steps), the Shift's rule" \
        "$dir/designs_rule.csv" --templates --fixtures "${files[@]}" \
        --modes shift,optimize --budget 300 || status=1
    census_plain "the same designs, the whole change of the critical angle (the Shift before 2026-11-27)" \
        "$dir/designs_whole.csv" --templates --fixtures "${files[@]}" \
        --modes shift,optimize --budget 300 --shift-part 1 || status=1
    census_rule_compare "$dir" designs || status=1
    if [ -z "${CENSUS_DB:-}" ]; then
        echo "--- no library measured (set CENSUS_DB=/path/to/facet_diagrams.sqlite to add one)"
        return "$status"
    fi
    census_plain "library $CENSUS_DB, shift, the first ${CENSUS_LIMIT:-200} designs, the Shift's rule" \
        "$dir/library_rule.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
        --modes shift || status=1
    census_plain "the same library designs, the whole change of the critical angle" \
        "$dir/library_whole.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}" \
        --modes shift --shift-part 1 || status=1
    census_rule_compare "$dir" library || status=1
    return "$status"
}

# checks_round: every clippy configuration of the workspace, then the UI harness
# (scripts/run_all_checks.sh --parts clippy,ui). The Retarget dialog's states changed with the
# Shift's rule, and no other step runs the harness. It gives changed sources the current time,
# so it is the last step of a run.
checks_round() {
    bash "$REPO/scripts/run_all_checks.sh" --repo "$REPO" --parts clippy,ui
}

# tests_edited: the two tests of crates/pleochroma-editor/src/retarget/tests_part3.rs that were
# edited for a lint after the run of 2026-11-27 01:28, by name, in the harness profile.
tests_edited() {
    local status=0 log name
    log=$(mktemp)
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast -- \
        the_shift_stops_when_the_shallowest_pavilion_facet_is_two_degrees_over_the_new_critical_angle \
        the_shift_leaves_the_stone_it_made_alone 2>&1 | tee -a "$log"
    [ "${PIPESTATUS[0]}" -eq 0 ] || status=1
    for name in \
        the_shift_stops_when_the_shallowest_pavilion_facet_is_two_degrees_over_the_new_critical_angle \
        the_shift_leaves_the_stone_it_made_alone; do
        if ! grep -q -E "^test .*::$name [.][.][.] ok\$" "$log"; then
            echo "tests-edited: $name did not run and pass"
            status=1
        fi
    done
    rm -f "$log"
    return "$status"
}

# tests_static: the static scan of the desktop app's Slint sources (`ui_static`, a target with
# `test = false` that only a named run reaches): callbacks handled, labels, spelling. Its
# callback scan now follows renamed exports and imports.
tests_static() {
    cargo test -p pleochroma-cut --test ui_static --no-fail-fast
}

# tests_floor: the tests of the Shift's floor and the Retarget lessons, in the harness profile,
# after FLOOR_PASSES went from four to eight.
tests_floor() {
    cargo test -p pleochroma-editor --profile harness --lib --no-fail-fast --         retarget:: guide::tutorials
}

# census_floor: the Shift's rule on the first CENSUS_LIMIT (default 200) library designs of
# CENSUS_DB, against the whole change, with the comparison (the floor table is what this round
# measures). Without CENSUS_DB it says so and passes.
census_floor() {
    local dir status=0
    if [ -z "${CENSUS_DB:-}" ]; then
        echo "no library measured: CENSUS_DB is not set"
        return 0
    fi
    dir="$REPO/owner-run-logs/census-floor-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$dir" || return 1
    cargo build --release -p pleochroma-cli || return 1
    census_plain "library $CENSUS_DB, shift, the first ${CENSUS_LIMIT:-200} designs, the Shift's rule"         "$dir/library_rule.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}"         --modes shift || status=1
    census_plain "the same library designs, the whole change of the critical angle"         "$dir/library_whole.csv" --db "$CENSUS_DB" --all --limit "${CENSUS_LIMIT:-200}"         --modes shift --shift-part 1 || status=1
    census_rule_compare "$dir" library || status=1
    return "$status"
}

step first-compile first_compile

# ---- end of the steps ----

say ""
say "===== summary ====="
say "step | exit | minutes"
printf '%s' "$SUMMARY" | tee -a "$OUT"
say "load after the run: $(cut -d' ' -f1-3 /proc/loadavg 2> /dev/null || echo unknown)"
echo "Output: $OUT"
