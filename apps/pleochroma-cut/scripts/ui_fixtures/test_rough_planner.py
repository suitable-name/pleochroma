"""Regression tests for the workspace used by ui-screens and the standalone fixtures."""

import io
import json
import shutil
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import rough_planner as planner

APP = Path(__file__).resolve().parents[2]
MODEL = "ui/models/rough_plan.slint"


class ScenarioModelTests(unittest.TestCase):
    def copy_model(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        dest = Path(temporary.name)
        (dest / MODEL).parent.mkdir(parents=True)
        shutil.copyfile(APP / MODEL, dest / MODEL)
        return dest

    def test_every_scenario_patches_the_real_model(self):
        self.assertEqual(len(planner.SCENARIOS), 8)
        for name, values in planner.SCENARIOS.items():
            with self.subTest(name):
                dest = self.copy_model()
                planner.patch_model(dest, name, values)
                text = (dest / MODEL).read_text(encoding="utf-8")
                for prop, value in values.items():
                    self.assertIn(f"{prop}: {value};", text)

    def test_a_scenario_opens_the_part_it_fills(self):
        scenarios = planner.SCENARIOS
        for name, values in scenarios.items():
            with self.subTest(name):
                self.assertNotIn("saved_open", values)
                if "losses_open" in values or "excluded_open" in values:
                    self.assertEqual(values.get("open_step"), "3")
        self.assertEqual(scenarios["cuts_mesh"].get("open_step"), "2")
        self.assertEqual(scenarios["saved_plans"].get("results_tab"), "1")
        self.assertIn("saved_plans", scenarios["saved_plans"])
        self.assertNotIn("results_tab", scenarios["results"])
        for name in ("inclusions_ellipsoid", "inclusions_sphere"):
            self.assertNotIn("open_step", scenarios[name])

    def test_the_scenario_list_is_printed_in_order(self):
        with redirect_stdout(io.StringIO()) as out:
            planner.main(["--list-scenarios"])
        self.assertEqual(out.getvalue().splitlines(), list(planner.SCENARIOS))
        with self.assertRaisesRegex(ValueError, "^usage: "):
            planner.main(["--list"])

    def test_a_renamed_property_is_named_with_its_scenario(self):
        dest = self.copy_model()
        with self.assertRaises(ValueError) as raised:
            planner.patch_model(dest, "results", {"no_such_property": "1"})
        self.assertEqual(
            str(raised.exception),
            f"results: property no_such_property not found in {Path(MODEL)}",
        )


class CaptureWorkspaceTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.work = self.root / "work"
        self.work.mkdir()
        self.app = self.make_app("app")

    def make_app(self, name):
        app = self.root / name
        model = app / "ui" / "models" / "rough_plan.slint"
        model.parent.mkdir(parents=True)
        properties = sorted({prop for values in planner.SCENARIOS.values() for prop in values})
        model.write_text("".join(f"property <string> {prop};\n" for prop in properties), encoding="utf-8")
        (app / "assets").mkdir()
        (app / "assets" / "icon.png").write_bytes(b"fixture icon")
        return app

    def test_standalone_creates_all_scenarios_and_refuses_existing_results(self):
        output = self.root / "standalone"
        source = self.app / "ui" / "models" / "rough_plan.slint"
        original = source.read_bytes()
        planner.write_standalone(self.app, output)
        for scenario in planner.SCENARIOS:
            self.assertEqual((output / scenario / "assets" / "icon.png").read_bytes(), b"fixture icon")
        model = output / "results" / "ui" / "models" / "rough_plan.slint"
        self.assertIn("The rough changed since this plan", model.read_text(encoding="utf-8"))
        self.assertEqual(source.read_bytes(), original)
        sentinel = output / "results" / "keep.txt"
        sentinel.write_bytes(b"preexisting results")
        with self.assertRaises(FileExistsError):
            planner.write_standalone(self.app, output)
        self.assertEqual(sentinel.read_bytes(), b"preexisting results")

    def test_same_label_survives_interrupted_fixture_setup(self):
        interrupted_app = self.make_app("interrupted-app")
        legacy = self.work / "results"
        legacy.mkdir()
        sentinel = legacy / "keep.txt"
        sentinel.write_bytes(b"previous run")
        ready = threading.Barrier(2, timeout=10)
        interrupted = threading.Event()
        real_copy = shutil.copyfileobj

        def stop_during_copy(source, destination):
            if Path(source.name).is_relative_to(interrupted_app):
                destination.write(b"partial fixture")
                raise KeyboardInterrupt("fixture setup interrupted")
            real_copy(source, destination)

        def capture(app, parent):
            root, output, token = planner.reserve_screens(self.work, self.root / parent / "same")
            ready.wait()
            try:
                if app == interrupted_app:
                    unknown = root / "keep.txt"
                    unknown.write_bytes(b"unmanaged")
                    with self.assertRaises(KeyboardInterrupt):
                        planner.write_scenarios(app, root, token)
                else:
                    planner.write_scenarios(app, root, token)
                    self.assertTrue(interrupted.wait(timeout=10))
                    for scenario in planner.SCENARIOS:
                        self.assertTrue((root / scenario / "assets" / "icon.png").is_file())
                    (output / "summary.md").write_bytes(b"completed capture")
            finally:
                planner.clean_workspace(root, token)
                if app == interrupted_app:
                    interrupted.set()
            return root, output

        with patch.object(planner.shutil, "copyfileobj", side_effect=stop_during_copy):
            with ThreadPoolExecutor(max_workers=2) as pool:
                failed = pool.submit(capture, interrupted_app, "interrupted")
                completed = pool.submit(capture, self.app, "complete")
                failed_root, failed_output = failed.result(timeout=15)
                completed_root, completed_output = completed.result(timeout=15)

        self.assertNotEqual(failed_root, completed_root)
        self.assertEqual(list(failed_root.iterdir()), [failed_root / "keep.txt"])
        self.assertEqual((failed_root / "keep.txt").read_bytes(), b"unmanaged")
        self.assertFalse(completed_root.exists())
        self.assertEqual(list(failed_output.iterdir()), [])
        self.assertEqual((completed_output / "summary.md").read_bytes(), b"completed capture")
        self.assertEqual(sentinel.read_bytes(), b"previous run")

    def test_output_collision_cannot_touch_active_run(self):
        root, output, token = planner.reserve_screens(self.work, self.root / "same")
        try:
            sentinel = output / "keep.txt"
            sentinel.write_bytes(b"existing output")
            with self.assertRaises(FileExistsError):
                planner.reserve_screens(self.work, output)
            self.assertEqual(sentinel.read_bytes(), b"existing output")
            self.assertEqual(list(self.work.iterdir()), [root])
        finally:
            planner.clean_workspace(root, token)

    def test_overlap_refuses_work_tree_and_resolved_aliases(self):
        with self.assertRaisesRegex(ValueError, "must be separate"):
            planner.reserve_screens(self.work, self.work / "new")
        with self.assertRaisesRegex(ValueError, "must be separate"):
            planner.reserve_screens(self.root / "ancestor" / "work", self.root / "ancestor")
        with self.assertRaisesRegex(ValueError, "must be separate"):
            planner.write_standalone(self.app, self.app / "ui" / "nested")
        self.assertFalse((self.work / "new").exists())
        self.assertFalse((self.root / "ancestor").exists())

    def test_directory_aliases_are_resolved_before_reservation(self):
        work_alias = self.root / "work-alias"
        ui_alias = self.root / "ui-alias"
        try:
            work_alias.symlink_to(self.work, target_is_directory=True)
            ui_alias.symlink_to(self.app / "ui", target_is_directory=True)
        except OSError as error:
            self.skipTest(f"directory symlinks are unavailable: {error}")
        with self.assertRaisesRegex(ValueError, "must be separate"):
            planner.reserve_screens(self.work, work_alias / "new")
        with self.assertRaisesRegex(ValueError, "must be separate"):
            planner.write_standalone(self.app, ui_alias / "nested")
        self.assertFalse((self.app / "ui" / "nested").exists())

    def test_unmanaged_and_invalid_manifests_are_refused(self):
        unmanaged = self.work / "unmanaged"
        unmanaged.mkdir()
        with self.assertRaisesRegex(ValueError, "manifest is missing"):
            planner.clean_workspace(unmanaged, "unknown")
        with self.assertRaisesRegex(ValueError, "manifest is missing"):
            planner.write_scenarios(self.app, unmanaged, "unknown")
        self.assertEqual(list(unmanaged.iterdir()), [])
        root, _, token = planner.reserve_screens(self.work, self.root / "output")
        try:
            manifest = root / planner.MANIFEST
            original = manifest.read_bytes()
            with self.assertRaisesRegex(ValueError, "does not match"):
                planner.clean_workspace(root, "other-run")
            with self.assertRaisesRegex(ValueError, "does not match"):
                planner.write_scenarios(self.app, root, "other-run")
            self.assertEqual(manifest.read_bytes(), original)
            sentinel = root.parent / "keep.txt"
            sentinel.write_bytes(b"do not delete")
            with manifest.open("a", encoding="utf-8") as journal:
                journal.write(json.dumps(["../keep.txt", "file", planner.identity(sentinel)]) + "\n")
            with self.assertRaisesRegex(ValueError, "invalid workspace manifest path"):
                planner.clean_workspace(root, token)
            self.assertEqual(sentinel.read_bytes(), b"do not delete")
            manifest.write_bytes(original)
        finally:
            planner.clean_workspace(root, token)


if __name__ == "__main__":
    unittest.main()
