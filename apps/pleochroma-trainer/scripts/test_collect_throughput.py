"""Collector regressions using temporary artifacts and Python subprocesses."""

import json
import os
from pathlib import Path
import signal
import sys
import tempfile
import textwrap
import time
import unittest
from unittest.mock import Mock, patch
import zipfile

import collect_throughput as collector
import collect_throughput_telemetry as telemetry


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def option(argv, flag):
    return argv[argv.index(flag) + 1]


def fixture_case(name, program, target, timeout=3, child="probe", needs_gpu=True):
    return collector.Case(
        name, [sys.executable, "-c", textwrap.dedent(program), str(target)],
        child, needs_gpu, timeout, 1, "test", 1)


def cpu_row(_pid):
    fields = {"VmRSS": "1024 kB", "VmHWM": "2048 kB", "VmSize": "8192 kB", "Threads": "1"}
    return {"cpu_seconds": 0.1, "status": fields}


def gpu_row(_executable):
    return {"exit_code": 0, "csv": "2026/12/15 10:11:12.123,0,\"Fixture, GPU ä\","
            "GPU-12345678-9abc-def0-1234-56789abcdef0,1.2.3,25,5,243,8192,42,33,900,P2"}


PROBE_SUCCESS = """
    import json
    from pathlib import Path
    import sys
    import time

    report = Path(sys.argv[1]) / "report"
    report.mkdir()
    time.sleep(0.15)
    (report / "metadata.json").write_text(json.dumps({"schema_version": 3}), encoding="utf-8")
    (report / "summary.json").write_text(json.dumps({
        "status": "complete", "pre_summary_wall_secs": 0.150, "measured_window_wall_secs": 0.125,
        "measured_window": {"steps_per_second": 64.0},
    }), encoding="utf-8")
    io = {f"{phase}_wall_secs": 0.001 for phase in ("formatting", "queue_wait", "write", "flush", "sync")}
    io["records"] = 1
    print(json.dumps({"event": "run_complete", "status": "complete", "total_wall_secs": 0.175,
                      "summary_io": io}))
"""

OPTICS_SUCCESS = """
    from pathlib import Path
    import sys
    import time

    report = Path(sys.argv[1]) / "optics.jsonl"
    with report.open("x", encoding="utf-8") as out:
        print('{"event":"run","schema_version":1}', file=out, flush=True)
        time.sleep(0.15)
        print('{"event":"case","wall_seconds":0.1}', file=out, flush=True)
        print('{"event":"complete","status":"passed"}', file=out)
"""


class CollectorFixture(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.database = self.root / "designs.sqlite"
        self.database.touch()
        self.output = self.root / "result"

    def cli(self, *extra):
        return ["--probe", sys.executable, "--optics", sys.executable,
                "--database", str(self.database), "--output", str(self.output), *extra]


class CollectorTests(CollectorFixture):
    def test_cases_are_sequential_and_keep_the_workload_fixed(self):
        args = collector.arguments(self.cli("--include-cpu", "--workers", "9"))
        cases = collector.preflight(args)
        self.assertEqual([case.name for case in cases],
                         ["pipeline-cuda", "pipeline-cpu", "projection-cuda", "optics-cuda"])
        cuda, cpu, projection, optics = cases
        for flag in ("--batch-size", "--mini-batch", "--updates-per-round", "--seed", "--workers"):
            self.assertEqual(option(cuda.argv, flag), option(cpu.argv, flag))
        self.assertIn("--sync-every-iteration", cuda.argv)
        self.assertEqual(option(cuda.argv, "--output"), str(args.output / cuda.name / "report"))
        self.assertEqual(option(projection.argv, "--entries"), "69,215,283")
        self.assertEqual(option(optics.argv, "--in-flight"), "1,8,32,128")
        self.assertFalse(cpu.needs_gpu)
        for case in cases:
            self.assertEqual(option(case.argv, "--max-seconds"), "1770")
            self.assertEqual(case.hard_seconds, 1800)
            self.assertEqual(case.budgets()["allowance_beyond_one_interval_seconds"], 30)
        self.assertEqual(cuda.budgets()["workload_scope"], "probe_run_between_operations")
        self.assertEqual(optics.budgets()["workload_scope"], "each_optics_inner_case")
        self.assertEqual(optics.budgets()["workload_intervals"], 14)

    def test_budget_boundaries_and_cpu_opt_in(self):
        for hard, soft in [(31, 1), (86_400, 86_370), (86_430, 86_400)]:
            with self.subTest(hard=hard):
                args = collector.arguments(self.cli("--timeout-seconds", str(hard), "--warmup", "0"))
                plan = collector.preflight(args)
                self.assertNotIn("pipeline-cpu", [case.name for case in plan])
                self.assertEqual({case.workload_seconds for case in plan}, {soft})
        args = collector.arguments(self.cli("--timeout-seconds", "86430", "--workload-seconds", "86400"))
        self.assertEqual(collector.preflight(args)[-1].workload_seconds, 86_400)

    def test_invalid_plans_start_no_process_and_make_no_bundle(self):
        invalid = [
            ("--timeout-seconds", "0"), ("--timeout-seconds", "30"),
            ("--timeout-seconds", "86431"), ("--timeout-seconds", "9" * 100),
            ("--workload-seconds", "0"), ("--workload-seconds", "86401"),
            ("--workload-seconds", "9" * 100),
            ("--timeout-seconds", "86400", "--workload-seconds", "86400"),
            ("--timeout-seconds", "31", "--workload-seconds", "2"),
            ("--workers", "1025"), ("--warmup", "-1"),
            ("--warmup", str(collector.USIZE_MAX), "--iterations", "1"),
            ("--iterations", "9" * 100), ("--sample-seconds", "9" * 100),
            ("--entries", "3,+03"), ("--entries", "1, 2"), ("--entries", "3,"),
            ("--entries", str(collector.USIZE_MAX + 1)),
            ("--optics", str(self.root / "missing")),
        ]
        for argv in invalid:
            with self.subTest(argv=argv), \
                    patch.object(collector.subprocess, "Popen") as start, \
                    patch.object(collector.sys.stderr, "write"):
                with self.assertRaises((OSError, ValueError, SystemExit)):
                    collector.main(self.cli(*argv))
                start.assert_not_called()
                self.assertFalse(self.output.exists())

    def test_linux_process_sample_handles_parentheses_in_comm(self):
        fields = ["S"] + ["0"] * 20
        fields[11], fields[12] = "123", "45"
        contents = {
            "/proc/42/stat": "42 (worker (CUDA) example) " + " ".join(fields),
            "/proc/42/status": "Name:\tworker\nVmRSS:\t1234 kB\nThreads:\t9\n",
        }
        with patch.object(telemetry, "text_file", side_effect=contents.get), \
                patch.object(telemetry.os, "sysconf", return_value=100, create=True):
            result = telemetry.process_sample(42)
        self.assertAlmostEqual(result["cpu_seconds"], 1.68)
        self.assertEqual(result["status"], {"VmRSS": "1234 kB", "Threads": "9"})

    def test_gpu_quality_distinguishes_absent_invalid_and_partial_fields(self):
        full = gpu_row("fixture")
        self.assertEqual(telemetry.gpu_quality(full), "full")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": ""}), "missing")
        self.assertEqual(telemetry.gpu_quality({"exit_code": 6, "csv": "No devices were found"}),
                         "unsupported")
        self.assertEqual(telemetry.gpu_quality({**full, "exit_code": 2}), "missing")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"].replace("42", "[N/A]")}),
                         "partial")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"] + "\nerror"}), "partial")
        second = full["csv"].replace(",0,", ",1,").replace("GPU-12345678", "GPU-22345678")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"] + "\n" + second}), "full")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"] + "\n" + full["csv"]}),
                         "partial")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"].replace(",42,", ",error,")}),
                         "partial")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": full["csv"].replace(",25,", ",NaN,")}),
                         "partial")
        malformed = full["csv"].replace("GPU-12345678-9abc-def0-1234-56789abcdef0", "GPU-")
        self.assertEqual(telemetry.gpu_quality({**full, "csv": malformed}), "missing")

    def test_probe_soft_deadline_and_optics_truncated_output_are_distinct(self):
        case = self.root / "example"
        (case / "report").mkdir(parents=True)
        collector.write_json(case / "report" / "summary.json",
                             {"status": "failed", "error": "soft time budget exhausted between operations"})
        self.assertEqual(collector.probe_output(case), "soft_timeout")
        optics = case / "optics.jsonl"
        optics.write_text('{"event":"run","schema_version":1}\n{"event":"deadline"}\n{"error":',
                          encoding="utf-8")
        self.assertEqual(collector.optics_output(case), "soft_timeout")
        optics.write_text('{"event":"complete","status":"passed"}', encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "unterminated"):
            collector.optics_output(case)

    def test_structured_probe_cause_takes_priority_over_historical_error_wording(self):
        for reason, message, expected in [
            ("soft_timeout", "new explanation", "soft_timeout"),
            ("heartbeat_logging_failed", "soft time budget exhausted between operations", "failed"),
            ("execution_failed", "soft time budget exhausted between operations", "failed"),
            (None, "rollout interrupted by logging failure or soft time limit", "failed"),
        ]:
            with self.subTest(reason=reason, message=message):
                with tempfile.TemporaryDirectory(dir=self.root) as directory:
                    case = Path(directory)
                    (case / "report").mkdir()
                    summary = {"status": "failed", "error": message}
                    if reason is not None:
                        summary["failure_reason"] = reason
                    collector.write_json(case / "report" / "summary.json", summary)
                    self.assertEqual(collector.probe_output(case), expected)

    def test_optics_terminal_event_must_be_last(self):
        optics = self.root / "optics.jsonl"
        optics.write_text('{"event":"run","schema_version":1}\n{"event":"complete","status":"passed"}\n'
                          '{"event":"heartbeat"}\n', encoding="utf-8")
        self.assertEqual(collector.optics_output(self.root), "incomplete")

    def test_direct_and_group_cleanup_choose_only_owned_targets(self):
        child = Mock(pid=12456)
        child.poll.return_value = 0
        with patch.object(collector.os, "killpg", create=True) as kill_group, \
                patch.object(collector.signal, "SIGKILL", 9, create=True):
            collector.stop_child(child, group=False)
            kill_group.assert_not_called()
            child.kill.assert_not_called()
            collector.stop_child(child, group=True)
            kill_group.assert_called_once_with(child.pid, collector.signal.SIGKILL)
            child.kill.assert_not_called()


class SubprocessTests(CollectorFixture):
    def run_fixture(self, case, gpu="nvidia-smi", skip_gpu=False):
        return collector.run_case(case, self.root, 0.025, gpu, skip_gpu, collector.Interruption())

    def test_clean_collection_keeps_child_schema_and_timings_in_archive(self):
        plan = [
            fixture_case("pipeline-cuda", PROBE_SUCCESS, self.output / "pipeline-cuda"),
            fixture_case("optics-cuda", OPTICS_SUCCESS, self.output / "optics-cuda", child="optics"),
        ]
        run_case = collector.run_case

        def fast_sample(case, root, _interval, nvidia_smi, skip, interruption):
            return run_case(case, root, 0.025, nvidia_smi, skip, interruption)

        with patch.object(collector, "cases", return_value=iter(plan)), \
                patch.object(collector, "run_case", side_effect=fast_sample), \
                patch.object(collector.shutil, "which", return_value="/fake/nvidia-smi"), \
                patch.object(telemetry, "proc_supported", return_value=True), \
                patch.object(telemetry, "process_sample", side_effect=cpu_row), \
                patch.object(telemetry, "gpu_sample", side_effect=gpu_row):
            self.assertEqual(collector.main(self.cli()), 0)
        collection = read_json(self.output / "collection.json")
        self.assertEqual(collection["schema"], 2)
        self.assertTrue(collection["processes_complete"])
        self.assertTrue(collection["outputs_complete"])
        self.assertTrue(collection["full_device_evidence_complete"])
        self.assertEqual(collection["planned_cases"], [case.name for case in plan])
        with zipfile.ZipFile(self.output.with_suffix(".zip")) as bundle:
            summary = json.loads(bundle.read("result/pipeline-cuda/report/summary.json"))
            final = json.loads(bundle.read("result/pipeline-cuda/stdout.log"))
            finished = bundle.read("result/optics-cuda/optics.jsonl").splitlines()
            self.assertEqual(summary["measured_window_wall_secs"], 0.125)
            self.assertEqual(final["total_wall_secs"], 0.175)
            self.assertEqual(json.loads(finished[-2])["wall_seconds"], 0.1)
            capability = json.loads(bundle.read("result/pipeline-cuda/result.json"))["telemetry"]
            self.assertEqual(capability["process"]["status"], "complete")
            self.assertEqual(capability["gpu"]["status"], "complete")

    def test_missing_and_disabled_gpu_sampling_differ_at_collection(self):
        for name, skip in [("missing-gpu", False), ("disabled-gpu", True)]:
            with self.subTest(skip=skip), \
                    patch.object(telemetry, "proc_supported", return_value=True), \
                    patch.object(telemetry, "process_sample", side_effect=cpu_row):
                case = fixture_case(name, PROBE_SUCCESS, self.root / name)
                row = self.run_fixture(case, gpu=None, skip_gpu=skip)
            report = collector.collection_report([case], [row], None, None, skip)
            self.assertEqual(row["process_status"], "exited_zero")
            self.assertEqual(row["output_status"], "complete")
            self.assertEqual(row["telemetry"]["gpu"]["status"], "disabled" if skip else "unsupported")
            self.assertEqual(report["requested_evidence_complete"], skip)
            self.assertFalse(report["full_device_evidence_complete"])

    def test_collection_exit_status_reports_absent_required_gpu_telemetry(self):
        plan = [fixture_case("pipeline-cuda", PROBE_SUCCESS, self.output / "pipeline-cuda")]
        run_case = collector.run_case

        def fast_sample(case, root, _interval, nvidia_smi, skip, interruption):
            return run_case(case, root, 0.025, nvidia_smi, skip, interruption)

        with patch.object(collector, "cases", return_value=iter(plan)), \
                patch.object(collector, "run_case", side_effect=fast_sample), \
                patch.object(collector.shutil, "which", return_value="/fake/nvidia-smi"), \
                patch.object(telemetry, "proc_supported", return_value=True), \
                patch.object(telemetry, "process_sample", side_effect=cpu_row), \
                patch.object(telemetry, "gpu_sample",
                             return_value={"exit_code": 6, "csv": "No devices were found"}):
            self.assertEqual(collector.main(self.cli()), 1)
        report = read_json(self.output / "collection.json")
        self.assertTrue(report["processes_complete"])
        self.assertTrue(report["outputs_complete"])
        self.assertFalse(report["requested_telemetry_complete"])
        self.assertEqual(report["cases"][0]["telemetry"]["gpu"]["status"], "unsupported")

    def test_observer_failure_and_zero_samples_preserve_successful_child(self):
        for name, problem in [("observer-failure", OSError("observer unavailable")), ("empty", None)]:
            with self.subTest(problem=problem), \
                    patch.object(telemetry, "proc_supported", return_value=True), \
                    patch.object(telemetry, "monitor", side_effect=problem):
                case = fixture_case(name, PROBE_SUCCESS, self.root / name)
                row = self.run_fixture(case)
            self.assertEqual(row["process_status"], "exited_zero")
            self.assertEqual(row["output_status"], "complete")
            self.assertEqual(row["telemetry"]["rows"], 0)
            self.assertEqual(row["telemetry"]["process"]["status"], "failed")
            self.assertEqual(row["telemetry"]["gpu"]["status"], "failed")
            self.assertEqual(bool(row["telemetry_errors"]), problem is not None)
            self.assertFalse(collector.collection_report([case], [row], None, "/fake", False)
                             ["requested_evidence_complete"])

    def test_observer_failure_after_valid_samples_retains_partial_evidence(self):
        def monitor_then_fail(process, destination, stop, origin, interval, samples):
            def sample(pid):
                if samples.rows >= 2:
                    raise OSError("sampler lost")
                return cpu_row(pid)

            with patch.object(telemetry, "process_sample", side_effect=sample):
                original(process, destination, stop, origin, interval, samples)

        original = telemetry.monitor
        case = fixture_case("partial", PROBE_SUCCESS, self.root / "partial")
        with patch.object(telemetry, "proc_supported", return_value=True), \
                patch.object(telemetry, "gpu_sample", side_effect=gpu_row), \
                patch.object(telemetry, "monitor", side_effect=monitor_then_fail):
            row = self.run_fixture(case)
        self.assertEqual(row["output_status"], "complete")
        self.assertEqual(row["telemetry"]["process"]["full_samples"], 2)
        self.assertEqual(row["telemetry"]["process"]["rate_samples"], 1)
        self.assertEqual(row["telemetry"]["process"]["status"], "partial")
        self.assertEqual(row["telemetry"]["gpu"]["status"], "partial")
        self.assertFalse(row["telemetry"]["requested_complete"])
        hardware = (self.root / "partial" / "hardware.jsonl").read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(hardware), 2)
        self.assertEqual(json.loads(hardware[1])["process"]["percent_one_core"], 0.0)

    def test_cpu_case_has_no_gpu_requirement(self):
        case = fixture_case("pipeline-cpu", PROBE_SUCCESS, self.root / "pipeline-cpu", needs_gpu=False)
        with patch.object(telemetry, "proc_supported", return_value=True), \
                patch.object(telemetry, "process_sample", side_effect=cpu_row), \
                patch.object(telemetry, "gpu_sample") as gpu:
            row = self.run_fixture(case)
        gpu.assert_not_called()
        self.assertEqual(row["telemetry"]["gpu"]["status"], "not_applicable")
        self.assertTrue(row["telemetry"]["requested_complete"])
        self.assertTrue(row["telemetry"]["full_device_complete"])

    def test_exit_zero_without_confirmed_output_is_incomplete(self):
        for program, child in [
            ("pass", "probe"),
            (PROBE_SUCCESS[:PROBE_SUCCESS.index("    print(")], "probe"),
            (PROBE_SUCCESS.replace('"total_wall_secs": 0.175', '"total_wall_secs": -1'), "probe"),
            (OPTICS_SUCCESS[:OPTICS_SUCCESS.index("        print('{\"event\":\"complete\"")], "optics"),
        ]:
            with self.subTest(program=program):
                with tempfile.TemporaryDirectory(dir=self.root) as directory:
                    root = Path(directory)
                    case = fixture_case("unfinished", program, root / "unfinished", child=child)
                    row = collector.run_case(case, root, 0.025, None, True, collector.Interruption())
                    self.assertEqual(row["process_status"], "exited_zero", row)
                    self.assertEqual(row["status"], "incomplete_output")

    def test_delayed_startup_and_shutdown_hit_the_whole_process_deadline(self):
        for name, program, output in (
            ("startup", "import time; print('initializing', flush=True); time.sleep(30)", "incomplete"),
            ("shutdown", OPTICS_SUCCESS + "    time.sleep(30)\n", "complete"),
        ):
            with self.subTest(name=name):
                case = fixture_case(name, program, self.root / name, timeout=1.0, child="optics")
                row = self.run_fixture(case, gpu=None, skip_gpu=True)
                self.assertEqual(row["process_status"], "timeout")
                self.assertEqual(row["output_status"], output)
                self.assertEqual(row["status"], "timeout")
                self.assertIsNotNone(row["exit_code"])
                self.assertGreaterEqual(row["process_elapsed_seconds"], 1.0)
                self.assertLess(row["elapsed_seconds"], 4.0)
                if name == "startup":
                    self.assertIn("initializing",
                                  (self.root / name / "stdout.log").read_text(encoding="utf-8"))

    @unittest.skipUnless(sys.platform.startswith("linux") and collector.owned_group_supported(),
                         "requires Linux process group and /proc observation")
    def test_timeout_and_clean_exit_stop_descendants_of_the_group_leader(self):
        program = """
            import os
            from pathlib import Path
            import subprocess
            import sys
            import time

            root = Path(sys.argv[1])
            (root / "leader").write_text(str(os.getpid()), encoding="utf-8")
            grandchild = (
                "import os, signal, sys, time; from pathlib import Path; "
                "signal.signal(signal.SIGTERM, signal.SIG_IGN); "
                "Path(sys.argv[1]).write_text(str(os.getpid()), encoding='utf-8'); time.sleep(30)")
            subprocess.Popen([sys.executable, "-c", grandchild, str(root / "descendant")])
            for _ in range(150):
                if (root / "descendant").exists() and (root / "descendant").stat().st_size:
                    break
                time.sleep(0.01)
        """
        for name, duration, status in [("timeout-tree", 1.8, "timeout"), ("clean-tree", 0, "exited_zero")]:
            with self.subTest(name=name):
                case = fixture_case(name, program.rstrip() + f"\n            time.sleep({30 if duration else 0})\n",
                                    self.root / name, timeout=duration or 3)
                row = self.run_fixture(case, gpu=None, skip_gpu=True)
                self.assertEqual(row["process_status"], status)
                leader = int((self.root / name / "leader").read_text(encoding="utf-8"))
                descendant = int((self.root / name / "descendant").read_text(encoding="utf-8"))
                with self.assertRaises(ChildProcessError):
                    os.waitpid(leader, os.WNOHANG)
                deadline = time.monotonic() + 2
                while telemetry.process_sample(descendant) is not None and time.monotonic() < deadline:
                    time.sleep(0.02)
                self.assertIsNone(telemetry.process_sample(descendant))

    @unittest.skipUnless(os.name == "posix", "requires POSIX SIGINT delivery")
    def test_interruption_preserves_attempted_case_and_stops_collection(self):
        program = """
            import os
            import signal
            import time

            print("partial evidence", flush=True)
            os.kill(os.getppid(), signal.SIGINT)
            time.sleep(30)
        """
        first = fixture_case("first", program, self.output / "first")
        later = fixture_case("later", "raise RuntimeError('must never run')", self.output / "later")
        interruption = collector.Interruption()
        with patch.object(collector, "cases", return_value=iter([first, later])), \
                collector.install_interrupt_handlers(interruption):
            self.assertEqual(collector.main(self.cli("--skip-nvidia-smi"), interruption), 1)
        collection = read_json(self.output / "collection.json")
        self.assertEqual(collection["planned_cases"], ["first", "later"])
        self.assertEqual(len(collection["cases"]), 1)
        row = collection["cases"][0]
        self.assertEqual(row["process_status"], "interrupted")
        self.assertIsNotNone(row["exit_code"])
        self.assertEqual(row, read_json(self.output / "first" / "result.json"))
        self.assertFalse(collection["requested_evidence_complete"])
        self.assertIn("interrupted", collection["failure"])
        self.assertFalse((self.output / "later").exists())
        with zipfile.ZipFile(self.output.with_suffix(".zip")) as bundle:
            self.assertIn(b"partial evidence", bundle.read("result/first/stdout.log"))


if __name__ == "__main__":
    unittest.main()
