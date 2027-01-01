"""Provenance and result accounting for the standalone verification driver."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import tomllib

SOURCE_DIRS = ("src", "tests", "benches", "examples", "ui", "scripts", "docs")
SOURCE_EXTENSIONS = {
    ".rs", ".slint", ".wgsl", ".cu", ".cuh", ".h", ".hpp", ".cpp", ".py", ".md", ".psdd",
}
SOURCE_FILES = ("Cargo.toml", "Cargo.lock", "build.rs", "numerical-lock-packages.txt")
EXCLUDED_DIRS = {"target", "__pycache__", "cache", ".cache"}
RESULT_FIELDS = ("passed", "failed", "ignored", "measured", "filtered_out")
RESULT = re.compile(
    r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; "
    r"(\d+) measured; (\d+) filtered out(?:;|$)"
)
SKIP = re.compile(r"\b(?:SKIP(?:PED)?:|skipping .*(?:unavailable|missing|no library))", re.I)


def emit(event, **details):
    print("verify " + json.dumps({"event": event, **details}, sort_keys=True), flush=True)


def source_paths(workspace):
    for path in workspace.iterdir():
        if (path.name in SOURCE_FILES or path.suffix == ".md") and not path.is_symlink() and path.is_file():
            yield path
    for name in SOURCE_DIRS:
        root = workspace / name
        if root.is_symlink() or not root.is_dir():
            continue
        for directory, dirs, files in os.walk(root):
            dirs[:] = [item for item in dirs if not item.startswith(".") and item not in EXCLUDED_DIRS]
            for filename in files:
                path = Path(directory) / filename
                if path.suffix in SOURCE_EXTENSIONS and not path.is_symlink() and path.is_file():
                    yield path


def source_fingerprint(workspace):
    """Hash source paths and original bytes with a versioned, unambiguous layout."""
    digest = hashlib.sha256(b"pleochroma-standalone-source-v1\0")
    count = 0
    for path in sorted(source_paths(workspace), key=lambda path: path.relative_to(workspace).as_posix()):
        relative = path.relative_to(workspace).as_posix().encode("utf-8")
        with path.open("rb") as source:
            file_hash = hashlib.file_digest(source, "sha256").digest()
        digest.update(len(relative).to_bytes(4, "big"))
        digest.update(relative)
        digest.update(file_hash)
        count += 1
    return {"schema": 1, "sha256": digest.hexdigest(), "files": count}


def lints_for(manifest):
    lints = manifest.get("lints", {})
    if lints.get("workspace"):
        lints = manifest.get("workspace", {}).get("lints", {})
    clippy = lints.get("clippy", {})
    group = {"level": "warn", "priority": -1}
    if any(clippy.get(name) != group for name in ("pedantic", "nursery")):
        raise ValueError("Both Clippy groups must be enabled in the effective package lint policy.")
    return lints


def workspace_package(metadata, workspace):
    manifest_path = workspace / "Cargo.toml"
    members = metadata["workspace_members"]
    packages = [package for package in metadata["packages"] if package["id"] in members]
    if Path(metadata["workspace_root"]).resolve() != workspace.resolve() or len(members) != 1:
        raise ValueError(f"{workspace.name} must be a standalone Cargo workspace.")
    if len(packages) != 1:
        raise ValueError(f"No metadata for the sole {workspace.name} workspace member.")
    package = packages[0]
    if package["name"] != workspace.name or Path(package["manifest_path"]).resolve() != manifest_path:
        raise ValueError(f"Cargo selected an unexpected manifest for {workspace.name}.")
    with manifest_path.open("rb") as file:
        manifest = tomllib.load(file)
    if manifest["package"]["version"] != package["version"]:
        raise ValueError(f"Cargo version disagrees with {workspace.name}'s manifest.")
    return package, lints_for(manifest)


class TestOutput:
    def __init__(self, name=None, *, doc=False):
        self.name = name
        self.doc = doc
        self.named_lines = 0
        self.suites = []
        self.skip_diagnostics = []
        self.device_evidence = []
        self.target = None

    def observe(self, line):
        text = line.rstrip("\r\n")
        if text.lstrip().startswith(("Running ", "Doc-tests ")):
            self.target = text.strip()
        match = RESULT.match(text)
        if match:
            counts = dict(zip(RESULT_FIELDS, map(int, match.groups()[1:])))
            self.suites.append({"target": self.target, **counts})
        if self.name and text.startswith("test "):
            if self.doc:
                self.named_lines += bool(re.search(rf" - {re.escape(self.name)} \(line \d+\) \.\.\. ", text))
            else:
                self.named_lines += text.startswith(f"test {self.name} ...")
        if SKIP.search(text):
            self.skip_diagnostics.append(text)
        if "wgpu_recovery_device " in text or "wgpu_recovery_drm " in text:
            self.device_evidence.append(text)

    def report(self, status):
        totals = {field: sum(row[field] for row in self.suites) for field in RESULT_FIELDS}
        emit(
            "rust_test_counts", exit_code=status, test=self.name, matching_test_lines=self.named_lines,
            suites=self.suites, explicit_skip_diagnostics=self.skip_diagnostics,
            device_evidence=self.device_evidence, **totals,
        )
        return totals

    def validate(self, status):
        counts = self.report(status)
        if status:
            return status
        if not self.suites or not (counts["passed"] or counts["failed"]):
            raise ValueError("No Rust test harness reported an executed test.")
        if self.name and (
            self.named_lines != 1 or counts["passed"] != 1 or counts["failed"]
            or counts["ignored"] or counts["measured"] or self.skip_diagnostics
        ):
            raise ValueError(f"Expected exactly one completed, passing test named {self.name}.")
        return 0


def command_run(command, workspace, observe, *, env=None, measure_process=False):
    """Drain merged logs before reading the completed child's Linux peak RSS."""
    emit("command", argv=command, cwd=str(workspace))
    start = time.monotonic()
    with subprocess.Popen(
        command, cwd=workspace, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, encoding="utf-8", errors="replace",
    ) as process:
        for line in process.stdout:
            observe(line)
        peak = None
        if measure_process and sys.platform == "linux" and hasattr(os, "wait4"):
            _, status, usage = os.wait4(process.pid, 0)
            process.returncode = os.waitstatus_to_exitcode(status)
            peak = usage.ru_maxrss * 1024
        status = process.wait()
    if measure_process:
        emit(
            "test_process", exit_code=status, wall_seconds=time.monotonic() - start,
            peak_rss_bytes=peak, peak_rss_source="wait4" if peak is not None else "unavailable",
        )
    return status


class CargoOutput:
    def __init__(self, package, target_dir, repository, tests=None):
        self.package_id = package["id"]
        self.target_dir = target_dir.resolve()
        if not self.target_dir.is_relative_to(repository):
            raise ValueError("Cargo target directory is outside this checkout.")
        self.tests = tests
        self.executables = {}

    def observe(self, line):
        message = None
        if line.startswith("{"):
            try:
                message = json.loads(line)
            except ValueError:
                pass
        if isinstance(message, dict) and message.get("reason") == "compiler-message":
            rendered = message["message"].get("rendered")
            if rendered:
                print(rendered, end="", flush=True)
            else:
                print(line, end="", flush=True)
        elif isinstance(message, dict) and message.get("reason") == "compiler-artifact":
            if message["package_id"] == self.package_id and message.get("executable"):
                self.executables[Path(message["executable"]).resolve()] = message
        elif not isinstance(message, dict) or message.get("reason") not in {"build-script-executed", "build-finished"}:
            print(line, end="", flush=True)
            if self.tests is not None:
                self.tests.observe(line)

    def fingerprint(self, path, artifact):
        if not path.is_relative_to(self.target_dir) or not path.is_file():
            raise ValueError("Cargo executable is outside the verified target directory or missing.")
        before = path.stat()
        with path.open("rb") as executable:
            digest = hashlib.file_digest(executable, "sha256").hexdigest()
        after = path.stat()
        if (before.st_ino, before.st_size, before.st_mtime_ns) != (
            after.st_ino, after.st_size, after.st_mtime_ns
        ):
            raise ValueError(f"Cargo executable changed while hashing {path}.")
        return {
            "path": str(path), "sha256": digest, "bytes": before.st_size,
            "target": artifact["target"]["name"], "kind": artifact["target"]["kind"],
            "features": artifact["features"], "profile": artifact["profile"],
        }

    def report(self):
        products = [self.fingerprint(path, artifact) for path, artifact in sorted(self.executables.items())]
        emit("cargo_executables", products=products)
        return products

    def named_executable(self, target):
        matching = [
            (path, artifact) for path, artifact in self.executables.items()
            if artifact["profile"]["test"] and self.matches_target(artifact["target"], target)
        ]
        if len(matching) != 1:
            raise ValueError(f"Expected one executable from Cargo for test target {target}.")
        path, artifact = matching[0]
        emit("named_test_executable", product=self.fingerprint(path, artifact))

    @staticmethod
    def matches_target(metadata, target):
        kinds = metadata["kind"]
        if target == "lib":
            return "lib" in kinds
        return kinds == ["test"] and metadata["name"] == target
