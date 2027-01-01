#!/usr/bin/env python3
"""Verify the standalone packages, tests and numerical dependencies."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

from standalone_evidence import CargoOutput, TestOutput, command_run, emit, source_fingerprint, workspace_package

TRAINER = Path(__file__).resolve().parents[1]
AI = TRAINER.parents[1] / "crates" / "pleochroma-ai"
CRATES = {"ai": AI, "trainer": TRAINER}
LOCK_PATTERNS = (TRAINER / "numerical-lock-packages.txt").read_text(
    encoding="utf-8"
).splitlines()
MODES = ("default", "headless", "cuda", "gui-cuda")
CARGO_OPERATIONS = ("fmt", "check", "clippy", "build", "test", "named-test")
TEST_TARGETS = {
    "lib": None, "ai_env_training_tests": "ai", "ai_pipeline_tests": "ai",
    "cli_acceptance": "trainer",
}
PPO = "training::burn_ppo::burn_ppo_tests::bucket_tests::measurement::measure_ppo_bucket_"
IMITATION = "training::imitation::train::stream_tests::measure::imitation_memory_measurement"
DRAW = "training::imitation::train::stream_tests::replay_tests::trusted_fixed_draw_population_measurement"
REPLAY = "runner::update::tests::measure::replay_churn_measurement"
WGPU_RECOVERY = "training::burn_recovery::tests::explicitly_selected_wgpu_restores_adam_and_performs_real_update"
DOC_TEST = "env::LegacyScaleSearchCompatibility"
COLLECTOR = "test_collect_throughput"
MEASUREMENTS = {
    ("ai", PPO + "cpu"): {
        "ppo_tiers": ("PLEOCHROMA_PPO_MEASURE_TIERS", 32),
        "ppo_layout": ("PLEOCHROMA_PPO_MEASURE_LAYOUT", "bucket"),
    },
    ("ai", PPO + "wgpu"): {
        "ppo_tiers": ("PLEOCHROMA_PPO_MEASURE_TIERS", 32),
        "ppo_layout": ("PLEOCHROMA_PPO_MEASURE_LAYOUT", "bucket"),
    },
    ("ai", IMITATION): {
        "imitation_device": ("PLEOCHROMA_IMITATION_MEASURE_DEVICE", "cpu"),
        "imitation_rows": ("PLEOCHROMA_IMITATION_MEASURE_ROWS", 256),
        "imitation_rounds": ("PLEOCHROMA_IMITATION_MEASURE_ROUNDS", 3),
        "imitation_case": ("PLEOCHROMA_IMITATION_MEASURE_CASE", "bounded"),
    },
    ("trainer", REPLAY): {
        "replay_mib": ("PLEOCHROMA_REPLAY_MEASURE_MIB", 4),
        "replay_rounds": ("PLEOCHROMA_REPLAY_MEASURE_ROUNDS", None),
    },
    ("ai", DRAW): {"draw_rows": ("PLEOCHROMA_REPLAY_DRAW_MEASURE_ROWS", 8192)},
}
MEMORY_TELEMETRY = "PLEOCHROMA_IMITATION_MEASURE_MEMORY"
MEASUREMENT_KEYS = {
    key for settings in MEASUREMENTS.values() for key, _ in settings.values()
} | {"PLEOCHROMA_REPLAY_MEASURE_ROWS", MEMORY_TELEMETRY}
# Feature-gated optional dependencies whose presence differs only because the
# Trainer GUI enables an ahash feature (via Slint's winit backend) that the
# headless AI crate never resolves. ahash 0.8.15 and serde 1.0.229 are
# byte-identical in both locks; only this optional edge differs. Intentional
# GUI difference (DEP-01); feature resolution is reported by `audit_features`.
GUI_ONLY_OPTIONAL_EDGES = frozenset({("ahash", "serde")})


def is_numerical(name):
    return any(
        name.startswith(pattern[:-1]) if pattern.endswith("*") else name == pattern
        for pattern in LOCK_PATTERNS
    )


def read_packages(workspace):
    with (workspace / "Cargo.lock").open("rb") as lockfile:
        return tomllib.load(lockfile)["package"]


def numerical_graph(packages):
    by_name = {}
    for package in packages:
        by_name.setdefault(package["name"], []).append(package["version"])

    graph = {}
    for package in packages:
        name = package["name"]
        if not is_numerical(name):
            continue
        version = package["version"]
        source = package["source"]
        dependencies = []
        for dependency in package.get("dependencies", ()):
            dep_name, _, qualified = dependency.partition(" ")
            if not is_numerical(dep_name):
                continue
            if qualified:
                dep_version = qualified.split(" ", 1)[0]
            else:
                (dep_version,) = by_name[dep_name]
            dependencies.append((dep_name, dep_version))
        graph[name, version, source] = package["checksum"], tuple(sorted(dependencies))
    return graph


def numerical_entry(name, entry):
    if entry is None:
        return None
    checksum, edges = entry
    return checksum, tuple(
        edge for edge in edges if (name, edge[0]) not in GUI_ONLY_OPTIONAL_EDGES
    )


def drift_differences(ai, trainer):
    differences = []
    for package in sorted(ai.keys() | trainer.keys()):
        name, version, _ = package
        if numerical_entry(name, ai.get(package)) == numerical_entry(name, trainer.get(package)):
            continue
        if package not in ai:
            detail = "missing from AI"
        elif package not in trainer:
            detail = "missing from Trainer"
        else:
            detail = "checksum or numerical dependency edges differ"
        differences.append(f"{name} {version}: {detail}")
    return differences


def drift_check(self_test):
    ai = read_packages(AI)
    trainer = numerical_graph(read_packages(TRAINER))
    differences = drift_differences(numerical_graph(ai), trainer)
    for difference in differences:
        print(difference, file=sys.stderr)
    if differences:
        return 1
    print(f"Matched {len(trainer)} numerical package versions, checksums and edges.")
    if self_test:
        # Change only a backend version in the parsed AI lock, leaving both files intact.
        for package in ai:
            if package["name"] == "wgpu":
                package["version"] = "0.0.0"
                break
        differences = drift_differences(numerical_graph(ai), trainer)
        if not any(row.startswith("wgpu ") for row in differences):
            print("The drift check accepted a deliberate WGPU mismatch.", file=sys.stderr)
            return 1
        print("The drift check rejected a deliberate WGPU mismatch.")
        # The allow-list drops only the recorded GUI-only edge, never identity or checksum.
        for package in ai:
            if package["name"] == "ahash":
                package["checksum"] = "0" * len(package["checksum"])
                break
        differences = drift_differences(numerical_graph(ai), trainer)
        if not any(row.startswith("ahash ") for row in differences):
            print("The drift check accepted a deliberate ahash checksum mismatch.", file=sys.stderr)
            return 1
        print("The drift check rejected a deliberate ahash checksum mismatch.")
    return 0


def feature_args(crate, mode):
    if mode == "default":
        return []
    if mode == "headless":
        return ["--no-default-features"]
    if mode == "cuda":
        return ["--no-default-features", "--features", "cuda"]
    if crate == "ai":
        raise ValueError("AI has no GUI feature")
    return ["--features", "gui,cuda"]


def cargo_command(crate, operation, args):
    workspace = CRATES[crate]
    return ["cargo", operation, "--manifest-path", str(workspace / "Cargo.toml"), *args]


def cargo(crate, operation, args, *, capture=False):
    command = cargo_command(crate, operation, args)
    if not capture:
        return subprocess.run(command, cwd=CRATES[crate])
    emit("command", argv=command, cwd=str(CRATES[crate]))
    result = subprocess.run(command, cwd=CRATES[crate], capture_output=True, text=True)
    sys.stderr.write(result.stderr)
    return result


def metadata_for(crate, options):
    result = cargo(crate, "metadata", ["--locked", "--format-version", "1", *options], capture=True)
    if result.returncode:
        raise ValueError(f"{crate} Cargo metadata failed with status {result.returncode}.")
    metadata = json.loads(result.stdout)
    workspace_package(metadata, CRATES[crate])
    return metadata


def rustc_version(workspace):
    command = ["rustc", "-vV"]
    emit("command", argv=command, cwd=str(workspace))
    result = subprocess.run(command, cwd=workspace, capture_output=True, text=True, check=True)
    sys.stderr.write(result.stderr)
    return result.stdout.strip()


def workspace_evidence(crate, mode):
    workspace = CRATES[crate]
    metadata = metadata_for(crate, ["--no-deps", *feature_args(crate, mode)])
    package, lints = workspace_package(metadata, workspace)
    command = ["cargo", "-vV"]
    emit("command", argv=command, cwd=str(workspace))
    result = subprocess.run(command, cwd=workspace, capture_output=True, text=True, check=True)
    sys.stderr.write(result.stderr)
    emit(
        "workspace", package=package["name"], version=package["version"], mode=mode,
        manifest=package["manifest_path"], workspace_members=metadata["workspace_members"],
        target_directory=metadata["target_directory"], effective_lints=lints,
        cargo=result.stdout.strip(), rustc=rustc_version(workspace),
        targets=[{"name": target["name"], "kind": target["kind"], "required_features":
                  target.get("required-features", [])} for target in package["targets"]],
    )
    return package, Path(metadata["target_directory"])


def measurement_env(args):
    settings = MEASUREMENTS.get((args.crate, args.name), {})
    choices = {
        key: str(default if getattr(args, flag) is None else getattr(args, flag))
        for flag, (key, default) in settings.items() if flag != "replay_rounds"
    }
    if "replay_rounds" in settings:
        default = 3 if choices["PLEOCHROMA_REPLAY_MEASURE_MIB"] == "4096" else 10
        choices["PLEOCHROMA_REPLAY_MEASURE_ROUNDS"] = str(args.replay_rounds or default)
    if args.imitation_memory:
        choices[MEMORY_TELEMETRY] = "1"
    if args.name in (WGPU_RECOVERY, PPO + "wgpu") or args.imitation_device == "wgpu":
        emit(
            "wgpu_environment", aco_debug=os.environ.get("ACO_DEBUG"),
            mesa_shader_cache_dir_configured=bool(os.environ.get("MESA_SHADER_CACHE_DIR")),
        )
    emit("test_controls", values=choices)
    return {key: value for key, value in os.environ.items() if key not in MEASUREMENT_KEYS} | choices


def rust_operation(args, options):
    if args.operation == "named-test":
        target = ["--lib"] if args.test_target == "lib" else ["--test", args.test_target]
        flags = ["--exact"]
        if args.ignored:
            flags.append("--ignored")
        if args.nocapture or args.ignored:
            flags.append("--nocapture")
        if args.test_threads is not None or args.ignored:
            flags.append("--test-threads=1")
        return "test", [*options, *target, args.name, "--", *flags], TestOutput(args.name)
    if args.operation == "doc-test":
        return "test", [*options, "--doc", args.name], TestOutput(args.name, doc=True)
    if args.operation == "observation-bench":
        return "bench", [*options, "--profile", "test", "--bench", "observation_packing"], None
    if args.operation in ("check", "clippy"):
        options.append("--all-targets")
    if args.operation == "clippy":
        options.extend(("--no-deps", "--", "-D", "warnings"))
    if args.operation == "test":
        return "test", [*options, "--no-fail-fast", "--", "--show-output"], TestOutput()
    return args.operation, options, None


def verify(args):
    workspace = CRATES[args.crate]
    if args.operation == "fmt":
        options = ["-p", workspace.name]
        if args.check:
            options.append("--check")
        emit("command", argv=cargo_command(args.crate, "fmt", options), cwd=str(workspace))
        return cargo(args.crate, "fmt", options).returncode
    package, target_dir = workspace_evidence(args.crate, args.mode)
    scope = ("ai", "trainer") if args.crate == "trainer" else ("ai",)
    before = {crate: source_fingerprint(CRATES[crate]) for crate in scope}
    emit("source_fingerprints", packages=before)
    if args.operation == "workspace":
        return 0
    options = [
        "--locked", "-p", workspace.name, "--message-format=json",
        *feature_args(args.crate, args.mode),
    ]
    command, options, tests = rust_operation(args, options)
    output = CargoOutput(package, target_dir, TRAINER.parents[1].resolve(), tests)
    env = measurement_env(args) if args.operation == "named-test" else None
    status = command_run(cargo_command(args.crate, command, options), workspace, output.observe, env=env)
    test_status = tests.validate(status) if tests is not None else status
    if test_status:
        output.report()
        return test_status
    if args.operation == "named-test":
        output.named_executable(args.test_target)
    else:
        products = output.report()
        if args.operation == "build" and not products and args.crate == "trainer":
            raise ValueError("Cargo did not report an executable for the build.")
        if args.operation == "observation-bench" and not any(
            row["target"] == "observation_packing" and row["kind"] == ["bench"] for row in products
        ):
            raise ValueError("Cargo did not report the observation_packing benchmark executable.")
    after = {crate: source_fingerprint(CRATES[crate]) for crate in scope}
    if after != before:
        emit("changed_source_fingerprints", packages=after)
        raise ValueError("Scoped sources changed during this verification run.")
    return 0


def collector_counts(summary):
    counters = {}
    if summary:
        for field in summary.split(", "):
            match = re.fullmatch(r"(failures|errors|skipped|expected failures|unexpected successes)=(\d+)", field)
            if not match or match[1] in counters:
                return None
            counters[match[1]] = int(match[2])
    return counters


def collector_test(name):
    target = COLLECTOR if name is None else f"{COLLECTOR}.{name}"
    command = [sys.executable, "-B", "-m", "unittest", "-v", target]
    ran = None
    outcome = None
    passed = 0
    matched = 0

    def observe(line):
        nonlocal ran, outcome, passed, matched
        print(line, end="", flush=True)
        summary = re.match(r"^Ran (\d+) tests? in ", line)
        if summary:
            ran = int(summary[1])
        summary = re.fullmatch(r"(?:OK|FAILED)(?: \(([^)]+)\))?\s*", line)
        if summary:
            outcome = collector_counts(summary[1])
        case = re.match(
            r"^test_\w+ \((test_collect_throughput\.(?:CollectorTests|SubprocessTests)\.test_\w+)\) \.\.\. (.*)$",
            line,
        )
        if case:
            passed += case[2] == "ok"
            matched += case[1] == target

    status = command_run(command, TRAINER / "scripts", observe, measure_process=True)
    if ran is None or outcome is None or passed > ran:
        emit("python_test_counts", exit_code=status, test=target, ran=ran, counts_available=False)
        raise ValueError("unittest did not report recognizable, consistent collector counts.")
    emit(
        "python_test_counts", exit_code=status, test=target, ran=ran, passed=passed,
        failure_events=outcome.get("failures", 0), error_events=outcome.get("errors", 0),
        skipped=outcome.get("skipped", 0), expected_failures=outcome.get("expected failures", 0),
        unexpected_successes=outcome.get("unexpected successes", 0), matching_test_lines=matched,
    )
    if status:
        return status
    if passed == 0 or (name and (ran != 1 or passed != 1 or matched != 1)):
        raise ValueError(f"{target} did not run the expected passing collector tests.")
    return 0


def resolved_features(crate, mode, host):
    metadata = metadata_for(crate, ["--filter-platform", host, *feature_args(crate, mode)])
    workspace_root = metadata["resolve"]["root"]
    packages = {
        pkg["id"]: f'{pkg["name"]} {pkg["version"]}'
        for pkg in metadata["packages"]
        if pkg["id"] == workspace_root or is_numerical(pkg["name"])
    }
    return {
        packages[node["id"]]: node["features"]
        for node in metadata["resolve"]["nodes"]
        if node["id"] in packages
    }


def audit_features(mode):
    host = next(
        (line.removeprefix("host: ") for line in rustc_version(TRAINER).splitlines()
         if line.startswith("host: ")),
        None,
    )
    if host is None:
        raise ValueError("rustc did not report a host triple.")
    ai_mode = "cuda" if mode == "gui-cuda" else mode
    ai = resolved_features("ai", ai_mode, host)
    trainer = resolved_features("trainer", mode, host)
    print(json.dumps({
        "cargo_metadata_target": host,
        "ai_mode": ai_mode,
        "trainer_mode": mode,
        "feature_differences": {
            package: {"ai": ai.get(package), "trainer": trainer.get(package)}
            for package in sorted(ai.keys() | trainer.keys())
            if ai.get(package) != trainer.get(package)
        },
    }, indent=2))
    return 0


def named_arguments(parser):
    parser.add_argument("name", help="Complete test name, including any module paths")
    parser.add_argument("--test-target", choices=TEST_TARGETS, default="lib")
    parser.add_argument("--ignored", action="store_true", help="Run an explicitly named ignored test")
    parser.add_argument("--nocapture", action="store_true")
    parser.add_argument("--test-threads", type=int, choices=(1,))
    parser.add_argument("--ppo-tiers", type=int, choices=(1, 8, 16, 32, 64, 128))
    parser.add_argument("--ppo-layout", choices=("bucket", "cap"))
    parser.add_argument("--imitation-device", choices=("cpu", "wgpu"))
    parser.add_argument("--imitation-rows", type=int, metavar="1..1024")
    parser.add_argument("--imitation-rounds", type=int, metavar="1..3")
    parser.add_argument("--imitation-case", choices=("bounded", "unsplit"))
    parser.add_argument("--imitation-memory", action="store_true")
    parser.add_argument("--replay-mib", type=int, choices=(4, 32, 4096))
    parser.add_argument("--replay-rounds", type=int, metavar="1..10")
    parser.add_argument("--draw-rows", type=int, choices=(8192,))


def validate_named(parser, args):
    if not re.fullmatch(r"[a-zA-Z_]\w*(?:::[a-zA-Z_]\w*)*", args.name, flags=re.ASCII):
        parser.error("test name must be a complete Rust test path")
    target_crate = TEST_TARGETS[args.test_target]
    if target_crate is not None and target_crate != args.crate:
        parser.error(f"{args.test_target} belongs to the {target_crate} crate")
    settings = MEASUREMENTS.get((args.crate, args.name), {})
    flags = {flag for measurement in MEASUREMENTS.values() for flag in measurement}
    for flag in sorted(flags - settings.keys()):
        if getattr(args, flag) is not None:
            parser.error(f"--{flag.replace('_', '-')} does not apply to this test")
    if settings and (not args.ignored or args.test_target != "lib" or args.mode in ("cuda", "gui-cuda")):
        parser.error("measurements require --ignored, the library test target and a non-CUDA build")
    for flag, limit in (
        ("imitation_rows", 1024), ("imitation_rounds", 3),
        ("replay_rounds", 3 if args.replay_mib == 4096 else 10),
    ):
        value = getattr(args, flag)
        if value is not None and not 1 <= value <= limit:
            parser.error(f"--{flag.replace('_', '-')} must be between 1 and {limit}")


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    commands = parser.add_subparsers(dest="operation", required=True)
    for operation in (*CARGO_OPERATIONS, "workspace"):
        sub = commands.add_parser(operation, allow_abbrev=False)
        sub.add_argument("crate", choices=CRATES)
        if operation == "fmt":
            sub.add_argument("--check", action="store_true")
        else:
            sub.add_argument("--mode", choices=MODES, default="default")
        if operation == "named-test":
            named_arguments(sub)
    drift = commands.add_parser("drift", allow_abbrev=False)
    drift.add_argument("--self-test", action="store_true", help="Also reject an in-memory mismatch")
    feature_audit = commands.add_parser(
        "features", help="Report host-filtered Cargo feature resolution, including dev dependencies",
        allow_abbrev=False,
    )
    feature_audit.add_argument("--mode", choices=MODES, default="headless")
    commands.add_parser("update-ai-burn", help="Update the AI Burn package to the selected patch")
    doc = commands.add_parser("doc-test", allow_abbrev=False)
    doc.add_argument("crate", choices=("ai",))
    doc.add_argument("name", choices=(DOC_TEST,))
    doc.add_argument("--mode", choices=("default", "headless"), default="default")
    bench = commands.add_parser("observation-bench", allow_abbrev=False)
    bench.add_argument("crate", choices=("ai",))
    bench.add_argument("--mode", choices=("default", "headless"), default="default")
    collector = commands.add_parser("collector-test", allow_abbrev=False)
    collector.add_argument("name", nargs="?", help="An optional fixture Class.test_method")
    args = parser.parse_args()
    if args.operation == "named-test":
        validate_named(parser, args)
    if args.operation == "collector-test" and args.name and not re.fullmatch(
        r"(?:CollectorTests|SubprocessTests)\.test_[a-zA-Z0-9_]+", args.name
    ):
        parser.error("collector test name must be an exact CollectorTests or SubprocessTests method")
    return args


def main():
    args = arguments()
    try:
        if args.operation == "drift":
            return drift_check(args.self_test)
        if args.operation == "features":
            return audit_features(args.mode)
        if args.operation == "update-ai-burn":
            return cargo("ai", "update", ["-p", "burn", "--precise", "0.22.1"]).returncode
        if args.operation == "collector-test":
            return collector_test(args.name)
        return verify(args)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
