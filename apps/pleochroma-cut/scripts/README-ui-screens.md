# ui-screens

Headless visual check of the desktop UI with `slint-viewer` (style `fluent-dark`). PowerShell 7
and Python 3.10 or later are required. Put `slint-viewer` and `python` on PATH.

```
pwsh apps/pleochroma-cut/scripts/ui-screens.ps1 [-Only RoughPlannerWindow] [-OutDir <dir>]
```

- Windows and their declared minimum sizes are read from `ui/**/*.slint` (`inherits Window`, `min-width`/`min-height`). A minimum is a plain length or a sum of the lengths of a global.
- Each window is checked first (a failed check skips its renders), then rendered at its declared minimum, 1366x768, 1920x1080 and 2560x1440. `MainWindow` is also rendered at 900x900 and 1024x640.
- Each Rough Planner scenario is rendered at the minimum of the window, 1366x768 and 1920x1080.
- The Rough Planner scenarios (`SCENARIOS` in `scripts/ui_fixtures/rough_planner.py`) are made by that file, which patches `RoughPlanModel` defaults in copies of `ui/` and fails when a patched property no longer exists.
- A PNG larger than the requested size is a finding: the content minimum exceeds the declared minimum.
- Output goes to a new `target/ui-screens/<timestamp>-<run-id>/` with PNGs and `summary.md`. `-OutDir` names a new folder. It must not exist yet and must not overlap `target/ui-screens/work/`. Each run uses its own folder under `target/ui-screens/work/` and removes its fixture copies when the capture exits.
- Exit code 0: every check passed and every window fits. 1: a check, a render or a size failed. 2: the script could not start (a program, the UI kit or the window name is missing, or the output folder exists).

Run the fixture workspace regression tests with this command.

```
python -m unittest discover -s apps/pleochroma-cut/scripts/ui_fixtures -p test_rough_planner.py
```
