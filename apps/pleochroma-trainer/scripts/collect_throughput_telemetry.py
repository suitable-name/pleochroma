"""Host and device sampling for collect_throughput.py."""

import csv
import datetime as dt
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import time


CPU_STATUS_FIELDS = ("VmRSS", "VmHWM", "VmSize", "Threads")
GPU_FIELDS = ("timestamp", "index", "name", "uuid", "driver_version", "utilization.gpu",
              "utilization.memory", "memory.used", "memory.total", "power.draw",
              "temperature.gpu", "clocks.sm", "pstate")


def now():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def text_file(path):
    try:
        return Path(path).read_text(encoding="utf-8").strip()
    except (OSError, UnicodeError):
        return None


def proc_supported():
    return sys.platform.startswith("linux") and text_file("/proc/self/stat") is not None


def process_sample(pid):
    """Linux CPU seconds and /proc status fields of a live process."""
    content = text_file(f"/proc/{pid}/stat")
    status = text_file(f"/proc/{pid}/status")
    if content is None:
        return None
    try:
        # Everything after the last ')' is state or numeric, even with parentheses in comm.
        fields = content[content.rindex(")") + 2:].split()
        if fields[0] in ("Z", "X"):
            return None
        ticks = int(fields[11]) + int(fields[12])  # Original fields 14 and 15.
        clock_ticks = os.sysconf("SC_CLK_TCK")
        if ticks < 0 or clock_ticks <= 0:
            return None
        selected = {}
        for line in (status or "").splitlines():
            name, _, value = line.partition(":")
            if name in CPU_STATUS_FIELDS:
                selected[name] = value.strip()
        return {"cpu_seconds": ticks / clock_ticks, "status": selected}
    except (ValueError, IndexError, OSError):
        return None


def gpu_sample(nvidia_smi):
    try:
        result = subprocess.run(
            [nvidia_smi, f"--query-gpu={','.join(GPU_FIELDS)}", "--format=csv,noheader,nounits"],
            capture_output=True, encoding="utf-8", timeout=4, check=False,
        )
        return {"fields": list(GPU_FIELDS), "csv": result.stdout.strip(),
                "exit_code": result.returncode, "error": result.stderr.strip() or None}
    except (OSError, subprocess.TimeoutExpired, UnicodeError) as error:
        return {"error": str(error)}


def gpu_row_complete(row):
    absent = {"", "n/a", "[n/a]", "not supported", "[not supported]", "[unknown error]"}
    if any(cell.casefold() in absent for cell in row):
        return False
    try:
        dt.datetime.strptime(row[0], "%Y/%m/%d %H:%M:%S.%f")
        utilization, memory_utilization, used, total, power, temperature, clock = map(float, row[5:12])
    except ValueError:
        return False
    return (all(math.isfinite(value) for value in (utilization, memory_utilization, used, total,
                                                   power, temperature, clock))
            and 0 <= utilization <= 100 and 0 <= memory_utilization <= 100
            and 0 <= used <= total and total > 0 and power >= 0 and clock >= 0
            and re.fullmatch(r"P(?:[0-9]|1[0-5])", row[12]) is not None)


def gpu_quality(sample):
    """Classify a CSV sample across all GPU rows returned by nvidia-smi."""
    if any((sample.get(key) or "").strip().casefold().rstrip(".") == "no devices were found"
           for key in ("csv", "error")):
        return "unsupported"
    if sample.get("exit_code") != 0:
        return "missing"
    try:
        rows = [[cell.strip() for cell in row]
                for row in csv.reader(sample["csv"].splitlines(), skipinitialspace=True, strict=True)]
    except csv.Error:
        return "missing"
    uuid = r"GPU-[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}"
    identifiable = [row for row in rows if len(row) == len(GPU_FIELDS)
                    and re.fullmatch(r"[0-9]+", row[1]) and re.fullmatch(uuid, row[3])]
    if not identifiable:
        return "missing"
    if (len(identifiable) != len(rows)
            or len({int(row[1]) for row in identifiable}) != len(rows)
            or len({row[3].casefold() for row in identifiable}) != len(rows)
            or not all(gpu_row_complete(row) for row in identifiable)):
        return "partial"
    return "full"

class Source:
    def __init__(self, mode):
        self.mode = mode
        self.attempts = 0
        self.usable_samples = 0
        self.full_samples = 0
        self.unsupported_samples = 0

    def record(self, quality):
        self.attempts += 1
        self.usable_samples += quality in ("full", "partial")
        self.full_samples += quality == "full"
        self.unsupported_samples += quality == "unsupported"

    def report(self, ready, errors):
        if self.mode != "enabled":
            status = self.mode
        elif self.attempts and self.unsupported_samples == self.attempts and not errors:
            status = "unsupported"
        elif not self.usable_samples:
            status = "failed"
        elif not ready or errors or self.attempts != self.full_samples:
            status = "partial"
        else:
            status = "complete"
        return {"status": status, "attempts": self.attempts,
                "usable_samples": self.usable_samples, "full_samples": self.full_samples,
                "unsupported_samples": self.unsupported_samples}


class Samples:
    def __init__(self, gpu_mode, nvidia_smi):
        self.process = Source("enabled" if proc_supported() else "unsupported")
        self.gpu = Source(gpu_mode)
        self.nvidia_smi = nvidia_smi
        self.rows = 0
        self.rate_samples = 0
        self.errors = []

    def report(self):
        cpu = self.process.report(self.rate_samples > 0, self.errors)
        cpu["rate_samples"] = self.rate_samples
        gpu = self.gpu.report(self.gpu.full_samples > 0, self.errors)
        requested = cpu["status"] == "complete" and gpu["status"] in (
            "complete", "disabled", "not_applicable")
        return {"process": cpu, "gpu": gpu, "rows": self.rows, "errors": self.errors,
                "requested_complete": requested,
                "full_device_complete": requested and gpu["status"] != "disabled"}

    def record(self, cpu, gpu):
        self.rows += 1
        if self.process.mode == "enabled":
            quality = "missing"
            if cpu is not None:
                quality = ("full" if all(cpu["status"].get(key) for key in CPU_STATUS_FIELDS)
                           else "partial")
                self.rate_samples += cpu["percent_one_core"] is not None
            self.process.record(quality)
        if self.gpu.mode == "enabled":
            self.gpu.record(gpu_quality(gpu))


def monitor(process, destination, stop, origin, interval, samples):
    previous = None
    with destination.open("x", encoding="utf-8") as output:
        while not stop.is_set():
            observed = time.monotonic()
            cpu = process_sample(process.pid) if samples.process.mode == "enabled" else None
            if cpu is not None:
                cpu["percent_one_core"] = None
                if previous is not None and observed > previous[0] and cpu["cpu_seconds"] >= previous[1]:
                    cpu["percent_one_core"] = (
                        100 * (cpu["cpu_seconds"] - previous[1]) / (observed - previous[0]))
                previous = (observed, cpu["cpu_seconds"])
            gpu = gpu_sample(samples.nvidia_smi) if samples.gpu.mode == "enabled" else None
            if cpu is None and stop.is_set():
                break  # The child exited while we were trying to read its process files.
            row = {"observed_at": now(), "elapsed_seconds": observed - origin,
                   "pid": process.pid, "process": cpu, "gpu": gpu}
            output.write(json.dumps(row, allow_nan=False) + "\n")
            output.flush()
            samples.record(cpu, gpu)
            stop.wait(max(0.0, interval - (time.monotonic() - observed)))


def observe(process, destination, stop, origin, interval, samples):
    try:
        monitor(process, destination, stop, origin, interval, samples)
    except Exception as error:  # Telemetry failure must not strand the benchmark child.
        samples.errors.append(f"{type(error).__name__}: {error}")
