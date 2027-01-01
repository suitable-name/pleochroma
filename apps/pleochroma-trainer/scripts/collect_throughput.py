#!/usr/bin/env python3
"""Run isolated throughput diagnostics and collect host/GPU telemetry.

Run only one workload on the selected GPU. This script uses built executables and
never modifies training checkpoints. Validate the entire option plan before starting
the first workload.
"""

import argparse
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import struct
import subprocess
import sys
import threading
import time
import zipfile

from collect_throughput_telemetry import Samples, now, observe, text_file


MAX_WORKLOAD_SECONDS = 86_400
SHUTDOWN_ALLOWANCE_SECONDS = 30
MAX_HARD_SECONDS = MAX_WORKLOAD_SECONDS + SHUTDOWN_ALLOWANCE_SECONDS
MAX_PROBE_WORKERS = 1024  # throughput_args.rs and runner::MAX_WORKERS
USIZE_MAX = (1 << (8 * struct.calcsize("P"))) - 1
OPTICS_IN_FLIGHT = (1, 8, 32, 128)
OPTICS_REPEATS = 2


HELP = f"""Budget and evidence
  The hard deadline covers each whole process from launch through exit, including
  initialization and finalization. Each plan reserves at least {SHUTDOWN_ALLOWANCE_SECONDS}
  seconds beyond one soft interval. Use --timeout-seconds {MAX_HARD_SECONDS} for a full
  {MAX_WORKLOAD_SECONDS}-second soft interval. The probe checks its soft budget between
  operations. Optics starts a fresh soft interval for each cold, first-wave, warmed
  or identity case (14 in this plan). The outer deadline can expire before a later
  soft interval. Neither child soft limit can interrupt an active native call.
  Process-group cleanup (POSIX with waitid) and observer shutdown follow the wait.
  Elsewhere the collector stops and reaps the direct child.

  Schema 2 host.json lists the planned argv and budgets. Each result.json records
  process_status, output_status, case status, and telemetry, with the same rows in
  collection.json. process_status is exited_zero, exited_nonzero, timeout,
  interrupted, launch_failed, or wait_failed. output_status is complete, failed,
  incomplete, or soft_timeout. The case status combines process and output:
  completed, failed, timeout, soft_timeout, interrupted, or incomplete_output.
  process_elapsed_seconds measures launch through exit or the stop decision;
  elapsed_seconds also includes cleanup, observer shutdown, and output inspection.
  A hard deadline is timeout; a child soft deadline is soft_timeout. A successful
  exit with a missing or invalid completion record is incomplete_output. The probe
  must publish a complete summary (metadata schema 3) and its final run_complete
  stdout record with timing and summary I/O fields. Optics must publish a schema 1
  run header and a final complete/passed JSONL record. New schema 3 probe failure
  summaries report failure_reason, including soft_timeout or heartbeat_logging_failed
  when that cause is observed.
  Process telemetry requires two fully populated Linux /proc observations and a
  CPU rate interval. GPU cases require at least one usable nvidia-smi observation
  with every queried field present. Missing or degraded observations invalidate a
  complete designation. Per-source statuses are complete, failed, partial,
  unsupported, disabled, or not_applicable. attempts counts observations, and
  usable_samples/full_samples track usable and fully populated observations.
  CPU-only cases do not require GPU data.

  Exit 0 means every planned case exited successfully, finalized its output and
  supplied all requested evidence. Exit 1 means at least one of those conditions
  failed. Exit 2 means invalid invocation or failure to write the bundle.
  --skip-nvidia-smi permits host-only evidence for GPU cases.
  collection.json exposes both requested_evidence_complete and
  full_device_evidence_complete, which also requires GPU evidence on GPU cases.
  Child reports and timing fields are retained in their original files.
"""


@dataclass
class Case:
    name: str
    argv: list
    child: str
    needs_gpu: bool
    hard_seconds: int
    workload_seconds: int
    workload_scope: str
    workload_intervals: int

    def budgets(self):
        return {"hard_seconds": self.hard_seconds, "hard_scope": "whole_process",
                "workload_seconds": self.workload_seconds, "workload_scope": self.workload_scope,
                "workload_intervals": self.workload_intervals,
                "allowance_beyond_one_interval_seconds": self.hard_seconds - self.workload_seconds}


def positive_int(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be a positive integer")
    return value


def arguments(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, epilog=HELP,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--probe", required=True, type=Path,
                        help="built pleochroma-throughput-probe executable")
    parser.add_argument("--optics", required=True, type=Path,
                        help="built optical_throughput example executable")
    parser.add_argument("--database", type=Path,
                        default=Path(os.environ.get("DIAGRAM_DB_PATH", "/notebooks/facet_diagrams.sqlite")))
    parser.add_argument("--output", required=True, type=Path,
                        help="new output directory; existing directories are refused")
    parser.add_argument("--entries", default="69,215,283",
                        help="distinct unsigned loaded corpus indices for the projection probe")
    parser.add_argument("--workers", type=positive_int, help="override probe slots (1..1024)")
    parser.add_argument("--iterations", type=positive_int, default=2)
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--include-cpu", action="store_true",
                        help="also run the complete CPU training pipeline (potentially slow)")
    parser.add_argument("--timeout-seconds", type=positive_int, default=1800,
                        help=f"hard seconds per process, 31..{MAX_HARD_SECONDS} (default 1800)")
    parser.add_argument("--workload-seconds", type=positive_int,
                        help=f"soft seconds per probe run or optics inner case, 1..{MAX_WORKLOAD_SECONDS}; "
                             f"defaults to hard seconds minus {SHUTDOWN_ALLOWANCE_SECONDS}")
    parser.add_argument("--sample-seconds", type=positive_int, default=1)
    parser.add_argument("--skip-nvidia-smi", action="store_true",
                        help="request host-only evidence for GPU cases")
    return parser.parse_args(argv)


def validate_limits(args):
    minimum = SHUTDOWN_ALLOWANCE_SECONDS + 1
    if not minimum <= args.timeout_seconds <= MAX_HARD_SECONDS:
        raise ValueError(f"--timeout-seconds must be in {minimum}..{MAX_HARD_SECONDS}")
    if args.workload_seconds is None:
        args.workload_seconds = args.timeout_seconds - SHUTDOWN_ALLOWANCE_SECONDS
    if not 1 <= args.workload_seconds <= MAX_WORKLOAD_SECONDS:
        raise ValueError(f"--workload-seconds must be in 1..{MAX_WORKLOAD_SECONDS}")
    if args.timeout_seconds - args.workload_seconds < SHUTDOWN_ALLOWANCE_SECONDS:
        raise ValueError("hard timeout must exceed the soft budget by at least "
                         f"{SHUTDOWN_ALLOWANCE_SECONDS} seconds")
    if args.workers is not None and not 1 <= args.workers <= MAX_PROBE_WORKERS:
        raise ValueError(f"--workers must be in 1..{MAX_PROBE_WORKERS}")
    if args.warmup < 0 or args.iterations < 1 or args.warmup + args.iterations > USIZE_MAX:
        raise ValueError("--warmup and --iterations must sum to a positive probe-sized integer")
    if not 1 <= args.sample_seconds <= int(threading.TIMEOUT_MAX):
        raise ValueError("--sample-seconds is outside the collector timer range")
    entries = args.entries.split(",")
    if not all(re.fullmatch(r"\+?[0-9]+", entry) for entry in entries):
        raise ValueError("--entries must contain distinct unsigned corpus indices")
    values = [int(entry) for entry in entries]
    if max(values) > USIZE_MAX or len(values) != len(set(values)):
        raise ValueError("--entries must contain distinct probe-sized corpus indices")


def write_json(path, value):
    with path.open("x", encoding="utf-8") as output:
        json.dump(value, output, indent=2, allow_nan=False)
        output.write("\n")


def executable_info(path):
    digest = hashlib.sha256()
    with path.open("rb") as binary:
        for chunk in iter(lambda: binary.read(1024 * 1024), b""):
            digest.update(chunk)
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": digest.hexdigest()}


def host_metadata(args, plan):
    cpu_model = None
    for line in (text_file("/proc/cpuinfo") or "").splitlines():
        if line.startswith("model name"):
            cpu_model = line.partition(":")[2].strip()
            break
    return {
        "schema": 2,
        "started_at": now(),
        "system": platform.system(),
        "release": platform.release(),
        "machine": platform.machine(),
        "python": platform.python_version(),
        "cpu_model": cpu_model,
        "logical_cpus": os.cpu_count(),
        "cpu_affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
        "cgroup_cpu_max": text_file("/sys/fs/cgroup/cpu.max"),
        "environment": {key: os.environ.get(key) for key in
                        ("CUDA_VISIBLE_DEVICES", "RAYON_NUM_THREADS", "OMP_NUM_THREADS")},
        "executables": {"probe": executable_info(args.probe), "optics": executable_info(args.optics)},
        "database": {"path": str(args.database), "bytes": args.database.stat().st_size},
        "configuration": {key: str(value) if isinstance(value, Path) else value
                          for key, value in vars(args).items()},
        "plan": [{"case": case.name, "argv": case.argv, "budgets": case.budgets(),
                  "child": case.child, "needs_gpu": case.needs_gpu} for case in plan],
        "interpretation": [
            "GPU telemetry is device-wide, not attributable exclusively to the benchmark.",
            "CPU percent is measured for the child process; 100 percent means one logical CPU.",
            "Production service timers overlap and are not GPU kernel timings.",
            "Completed warmup iterations still teach the model; cases record their own config.",
            "Targeted projection cases begin at imported geometry, not a saved episode's later state.",
        ],
    }


def cases(args):
    base = [str(args.probe), "--database", str(args.database),
            "--batch-size", "256", "--mini-batch", "128", "--updates-per-round", "16",
            "--label-every", "2", "--seed", "42", "--max-seconds", str(args.workload_seconds)]
    if args.workers is not None:
        base.extend(["--workers", str(args.workers)])
    for device in (["cuda", "cpu"] if args.include_cpu else ["cuda"]):
        name = f"pipeline-{device}"
        command = base + ["--scenario", "pipeline", "--device", device,
                          "--warmup", str(args.warmup), "--iterations", str(args.iterations),
                          "--sync-every-iteration", "--output", str(args.output / name / "report")]
        yield Case(name, command, "probe", device == "cuda", args.timeout_seconds,
                   args.workload_seconds, "probe_run_between_operations", 1)
    name = "projection-cuda"
    command = base + ["--scenario", "projection", "--device", "cuda",
                      "--entries", args.entries, "--repeats", "2", "--max-step-deg", "0.5",
                      "--output", str(args.output / name / "report")]
    yield Case(name, command, "probe", True, args.timeout_seconds,
               args.workload_seconds, "probe_run_between_operations", 1)
    name = "optics-cuda"
    command = [str(args.optics), "--output", str(args.output / name / "optics.jsonl"),
               "--requests", "4096", "--repeats", str(OPTICS_REPEATS),
               "--in-flight", ",".join(map(str, OPTICS_IN_FLIGHT)),
               "--max-seconds", str(args.workload_seconds), "--heartbeat-seconds", "2"]
    intervals = len(OPTICS_IN_FLIGHT) * (1 + OPTICS_REPEATS) + 2
    yield Case(name, command, "optics", True, args.timeout_seconds,
               args.workload_seconds, "each_optics_inner_case", intervals)


def preflight(args):
    validate_limits(args)
    for name in ("probe", "optics", "database"):
        path = getattr(args, name).expanduser().resolve(strict=True)
        if not path.is_file():
            raise ValueError(f"--{name} must name a regular file")
        if not os.access(path, os.R_OK):
            raise ValueError(f"--{name} must be readable")
        if name != "database" and not os.access(path, os.X_OK):
            raise ValueError(f"--{name} must be executable")
        setattr(args, name, path)
    args.output = args.output.expanduser().resolve()
    if args.output.exists() or args.output.with_name(args.output.name + ".zip").exists():
        raise ValueError("choose a new --output directory (and matching .zip name)")
    plan = list(cases(args))
    for case in plan:
        for argument in case.argv:
            argument.encode("utf-8")  # The probe reads UTF-8 argv.
            if "\x00" in argument:
                raise ValueError(f"{case.name} has an argument containing NUL")
    return plan


def load_record(text):
    record = json.loads(text)
    if not isinstance(record, dict):
        raise ValueError("expected a JSON object")
    return record


def records(path):
    with path.open(encoding="utf-8") as source:
        for line in source:
            if not line.endswith("\n"):
                raise ValueError(f"unterminated record in {path.name}")
            yield load_record(line)


def valid_elapsed(value):
    return type(value) in (float, int) and 0 <= value < float("inf")


def probe_output(case_dir):
    report = case_dir / "report"
    summary = load_record((report / "summary.json").read_text(encoding="utf-8"))
    status = summary.get("status")
    if status == "failed":
        reason = summary.get("failure_reason")
        legacy_deadline = ("failure_reason" not in summary
                           and summary.get("error") == "soft time budget exhausted between operations")
        if reason == "soft_timeout" or legacy_deadline:
            return "soft_timeout"
    if status in ("failed", "partial_failure"):
        return "failed"
    if status != "complete":
        return "incomplete"
    metadata = load_record((report / "metadata.json").read_text(encoding="utf-8"))
    if metadata.get("schema_version") != 3:
        raise ValueError("expected throughput probe metadata schema 3")
    marker = None
    for marker in records(case_dir / "stdout.log"):
        pass
    if not marker or marker.get("event") != "run_complete" or marker.get("status") != "complete":
        return "incomplete"
    total = marker.get("total_wall_secs")
    pre_summary = summary.get("pre_summary_wall_secs")
    summary_io = marker.get("summary_io")
    phases = ("formatting", "queue_wait", "write", "flush", "sync")
    if (not valid_elapsed(total) or not valid_elapsed(pre_summary) or total < pre_summary
            or not isinstance(summary_io, dict) or summary_io.get("records") != 1
            or not all(valid_elapsed(summary_io.get(f"{phase}_wall_secs")) for phase in phases)):
        raise ValueError("invalid probe finalization timing fields")
    return "complete"


def optics_output(case_dir):
    marker = None
    deadline = False
    header = None
    try:
        for marker in records(case_dir / "optics.jsonl"):
            if header is None:
                header = marker
            deadline |= marker.get("event") == "deadline"
    except (OSError, ValueError):
        if not deadline:
            raise
    if deadline:
        return "soft_timeout"
    if marker and marker.get("event") == "error":
        return "failed"
    if marker and marker.get("event") == "complete" and marker.get("status") == "passed":
        if header.get("event") != "run" or header.get("schema_version") != 1:
            raise ValueError("expected an optics schema 1 run header")
        return "complete"
    return "incomplete"


class Interruption:
    requested = False

    def request(self, _signum=None, _frame=None):
        self.requested = True


@contextmanager
def install_interrupt_handlers(interruption):
    previous = {}
    try:
        for signum in (signal.SIGINT, signal.SIGTERM):
            previous[signum] = signal.signal(signum, interruption.request)
        yield
    finally:
        for signum, handler in previous.items():
            signal.signal(signum, handler)


def owned_group_supported():
    return os.name == "posix" and hasattr(os, "waitid") and hasattr(os, "WNOWAIT")


def exit_observed(process, group):
    if group:
        # Keep the leader unreaped so its PID cannot be reused before group cleanup.
        return os.waitid(os.P_PID, process.pid, os.WEXITED | os.WNOHANG | os.WNOWAIT) is not None
    return process.poll() is not None


def wait_for_child(process, case, origin, group, interruption):
    deadline = origin + case.hard_seconds
    next_notice = origin + 30
    while True:
        observed = time.monotonic()
        if interruption.requested:
            return "interrupted"
        if observed >= deadline:
            return "timeout"
        if exit_observed(process, group):
            return "exited"
        if observed >= next_notice:
            print(f"{case.name}: still running after {observed - origin:.0f}s; "
                  "see the case report and hardware.jsonl", flush=True)
            next_notice = observed + 30
        time.sleep(min(0.02, deadline - observed))


def signal_group(process, signum):
    try:
        os.killpg(process.pid, signum)
    except ProcessLookupError:
        pass


def stop_child(process, group, graceful=False):
    """Stop the owned group, including descendants left behind by a finished leader."""
    if group:
        if graceful:
            signal_group(process, signal.SIGTERM)
            until = time.monotonic() + 1
            while not exit_observed(process, group) and time.monotonic() < until:
                time.sleep(0.02)
        signal_group(process, signal.SIGKILL)
    elif process.poll() is None:
        try:
            process.kill()
        except ProcessLookupError:
            pass
    return process.wait()


def execute_case(case, case_dir, interval, samples, interruption):
    stop = threading.Event()
    with (case_dir / "stdout.log").open("x", encoding="utf-8") as stdout, \
            (case_dir / "stderr.log").open("x", encoding="utf-8") as stderr:
        group = owned_group_supported()
        origin = time.monotonic()
        try:
            process = subprocess.Popen(case.argv, stdout=stdout, stderr=stderr,
                                       start_new_session=group)
        except OSError as error:
            return "launch_failed", None, time.monotonic() - origin, str(error)
        observer = None
        status = "wait_failed"
        process_error = None
        try:
            try:
                observer = threading.Thread(target=observe, name="throughput-telemetry",
                                            args=(process, case_dir / "hardware.jsonl", stop,
                                                  origin, interval, samples))
                observer.start()
            except Exception as error:
                samples.errors.append(f"cannot start observer: {error}")
            status = wait_for_child(process, case, origin, group, interruption)
        except KeyboardInterrupt:
            status = "interrupted"
        except Exception as error:
            process_error = str(error)
        finally:
            process_seconds = time.monotonic() - origin
            stop.set()
            try:
                code = stop_child(process, group, graceful=status == "interrupted")
            finally:
                if observer is not None and observer.ident is not None:
                    observer.join()  # Each nvidia-smi query has its own four-second timeout.
    if status == "exited":
        status = "exited_zero" if code == 0 else "exited_nonzero"
    return status, code, process_seconds, process_error


def case_status(process_status, output_status):
    if process_status in ("timeout", "interrupted"):
        return process_status
    if output_status == "soft_timeout":
        return "soft_timeout"
    if process_status != "exited_zero" or output_status == "failed":
        return "failed"
    return "completed" if output_status == "complete" else "incomplete_output"


def run_case(case, root, interval, nvidia_smi, skip_gpu, interruption):
    case_dir = root / case.name
    case_dir.mkdir()
    started_at = now()
    origin = time.monotonic()
    budgets = case.budgets()
    write_json(case_dir / "command.json", {"argv": case.argv, "started_at": started_at,
                                          "budgets": budgets})
    print(f"Starting {case.name}; log: {case_dir / 'stderr.log'}", flush=True)

    gpu_mode = "not_applicable"
    if case.needs_gpu:
        gpu_mode = "disabled" if skip_gpu else ("enabled" if nvidia_smi else "unsupported")
    samples = Samples(gpu_mode, nvidia_smi)
    process_status, code, process_seconds, process_error = execute_case(
        case, case_dir, interval, samples, interruption)
    output_error = None
    try:
        read_output = optics_output if case.child == "optics" else probe_output
        output_status = read_output(case_dir)
        if output_status == "incomplete":
            output_error = "child completion record missing or invalid"
    except (OSError, ValueError) as error:
        output_status, output_error = "incomplete", str(error)

    result = {"case": case.name, "command": case.argv, "budgets": budgets,
              "started_at": started_at, "ended_at": now(),
              "elapsed_seconds": time.monotonic() - origin,
              "process_elapsed_seconds": process_seconds,
              "status": case_status(process_status, output_status),
              "process_status": process_status, "exit_code": code, "process_error": process_error,
              "output_status": output_status, "output_error": output_error,
              "telemetry": samples.report(), "telemetry_errors": samples.errors}
    write_json(case_dir / "result.json", result)
    telemetry = result["telemetry"]
    print(f"{case.name}: {result['status']} after {result['process_elapsed_seconds']:.1f}s; "
          f"process={process_status}, output={output_status}, "
          f"host={telemetry['process']['status']}, GPU={telemetry['gpu']['status']}", flush=True)
    return result


def archive(root):
    destination = root.with_name(root.name + ".zip")
    with zipfile.ZipFile(destination, "x", compression=zipfile.ZIP_DEFLATED) as output:
        for path in sorted(root.rglob("*")):
            if path.is_file():
                output.write(path, Path(root.name) / path.relative_to(root))
    return destination


def collection_report(plan, results, failure, nvidia_smi, skip_gpu):
    all_attempted = len(plan) == len(results)
    processes = all_attempted and all(row["process_status"] == "exited_zero" for row in results)
    output = all_attempted and all(row["output_status"] == "complete" for row in results)
    requested = all_attempted and all(row["telemetry"]["requested_complete"] for row in results)
    full_device = all_attempted and all(row["telemetry"]["full_device_complete"] for row in results)
    return {"schema": 2, "completed_at": now(), "failure": failure,
            "nvidia_smi_available": nvidia_smi is not None,
            "gpu_sampling": "disabled" if skip_gpu else ("enabled" if nvidia_smi else "unsupported"),
            "planned_cases": [case.name for case in plan], "cases": results,
            "processes_complete": processes, "outputs_complete": output,
            "requested_telemetry_complete": requested, "full_device_telemetry_complete": full_device,
            "requested_evidence_complete": failure is None and processes and output and requested,
            "full_device_evidence_complete": failure is None and processes and output and full_device}


def main(argv=None, interruption=None):
    args = arguments(argv)
    plan = preflight(args)
    metadata = host_metadata(args, plan)
    args.output.mkdir(parents=True)
    write_json(args.output / "host.json", metadata)
    nvidia_smi = None if args.skip_nvidia_smi else shutil.which("nvidia-smi")
    interruption = interruption if interruption is not None else Interruption()
    results = []
    failure = None
    try:
        for case in plan:
            if interruption.requested:
                break
            result = run_case(case, args.output, args.sample_seconds, nvidia_smi,
                              args.skip_nvidia_smi, interruption)
            results.append(result)
            if result["process_status"] == "interrupted":
                interruption.request()
        if interruption.requested:
            failure = "interrupted; partial files retained"
    except KeyboardInterrupt:
        failure = "interrupted; partial files retained"
    except Exception as error:
        failure = f"{type(error).__name__}: {error}"
    report = collection_report(plan, results, failure, nvidia_smi, args.skip_nvidia_smi)
    write_json(args.output / "collection.json", report)
    package = archive(args.output)
    print(f"Bundle: {package}", flush=True)
    print(f"Collection: processes={report['processes_complete']}, "
          f"outputs={report['outputs_complete']}, "
          f"requested telemetry={report['requested_telemetry_complete']}, "
          f"full-device telemetry={report['full_device_telemetry_complete']}, "
          f"requested evidence={report['requested_evidence_complete']}, "
          f"full-device evidence={report['full_device_evidence_complete']}", flush=True)
    if failure:
        print(failure, file=sys.stderr)
    return 0 if report["requested_evidence_complete"] else 1


if __name__ == "__main__":
    try:
        interruption = Interruption()
        with install_interrupt_handlers(interruption):
            sys.exit(main(interruption=interruption))
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(2)
