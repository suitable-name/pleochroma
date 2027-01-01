#Requires -Version 7
<#
.SYNOPSIS
  Headless visual check of the pleochroma-cut desktop UI with slint-viewer.

.DESCRIPTION
  Finds every `export component X inherits Window` under ui/ and its sub-folders, reads its
  declared min-width/min-height, runs `slint-viewer --check`, then renders each window at its
  declared minimum plus 1366x768, 1920x1080 and 2560x1440 (MainWindow also 900x900 and
  1024x640). A PNG larger than the requested size means the content tree enforces a minimum
  above the declared one (a finding). The Rough Planner scenarios (`SCENARIOS` in
  scripts/ui_fixtures/rough_planner.py) are rendered from patched ui/ copies at the declared
  minimum, 1366x768 and 1920x1080.

  Writes summary.md into a new output folder. Fixture copies go into an exclusive folder under
  <repo>/target/ui-screens/work/ and are removed when the capture exits.

  Exit code 0: every check passed and every window fits. 1: a check, a render or a size failed.
  2: the script could not start (a program, the UI kit or the window name is missing, or the
  output folder exists).

.PARAMETER Only
  Render only this window (component name, e.g. RoughPlannerWindow). Rough Planner scenarios
  run only when this is empty or RoughPlannerWindow.

.PARAMETER OutDir
  New output folder, separate from the work tree. Default: <repo>/target/ui-screens/<timestamp>-<run-id>.
#>
[CmdletBinding()]
param(
    [string]$Only = '',
    [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$app = Split-Path -Parent $PSScriptRoot
$repo = Split-Path -Parent (Split-Path -Parent $app)
$uiSrc = Join-Path $app 'ui'
$kit = Join-Path $repo 'crates/pleochroma-ui-kit/ui'
$fixtureScript = Join-Path $PSScriptRoot 'ui_fixtures/rough_planner.py'
$screensRoot = Join-Path $repo 'target/ui-screens'
$workRoot = Join-Path $screensRoot 'work'
if (-not $OutDir) {
    $runId = [guid]::NewGuid().ToString('N')
    $OutDir = Join-Path $screensRoot "$(Get-Date -Format 'yyyyMMdd-HHmmss')-$runId"
}

# Ends the script before anything is rendered. The text goes straight to standard error, because
# an error record would end the script with code 1 under 'Stop'.
function Stop-Setup([string]$message) {
    [Console]::Error.WriteLine($message)
    exit 2
}

$style = 'fluent-dark'
$commonSizes = @('1366x768', '1920x1080', '2560x1440')
$mainExtra = @('900x900', '1024x640')
$plannerSizes = @('1366x768', '1920x1080')

# Get-DeclaredLength reads the minimum sizes, Get-ViewerArguments builds each slint-viewer call and
# Get-PlannerScenarios asks the fixture script for the scenario names.
. (Join-Path $PSScriptRoot 'slint_viewer.ps1')

# Window discovery: component name, file (relative to ui/) and declared min size, from the .slint sources.
$windows = @()
$slintFiles = @(Get-ChildItem -Path $uiSrc -Filter '*.slint' -File -Recurse | Sort-Object FullName)
$uiFiles = @($slintFiles | ForEach-Object FullName)
foreach ($f in $slintFiles) {
    $lines = Get-Content -LiteralPath $f.FullName
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '^\s*export component (\w+) inherits Window\b') {
            $name = $Matches[1]
            $minW = $null; $minH = $null
            $end = [Math]::Min($lines.Count - 1, $i + 80)
            for ($j = $i + 1; $j -le $end; $j++) {
                # Direct children of the window sit one indent level (4 spaces) deep.
                if ($lines[$j] -match '^ {4}min-(width|height):\s*([^;]+);') {
                    $axis = $Matches[1]
                    $length = Get-DeclaredLength $Matches[2] $uiFiles
                    if ($null -eq $length) { continue }
                    if ($axis -eq 'width') { $minW = [int][Math]::Ceiling($length) }
                    else { $minH = [int][Math]::Ceiling($length) }
                }
            }
            $rel = $f.FullName.Substring($uiSrc.Length).TrimStart('\', '/')
            $windows += [pscustomobject]@{ Name = $name; Rel = $rel; MinW = $minW; MinH = $minH }
        }
    }
}
if ($windows.Count -eq 0) { Stop-Setup "No 'inherits Window' components found under $uiSrc" }
if ($Only) {
    $windows = @($windows | Where-Object { $_.Name -eq $Only })
    if ($windows.Count -eq 0) { Stop-Setup "No window named '$Only'." }
}

# The tools are asked for after the window name, so a typing error is reported without them.
if (-not (Get-Command slint-viewer -ErrorAction SilentlyContinue)) {
    Stop-Setup 'slint-viewer is not on PATH (cargo install slint-viewer).'
}
if (-not (Get-Command python -ErrorAction SilentlyContinue)) {
    Stop-Setup 'python is not on PATH (Python 3.10 or later is needed).'
}
if (-not (Test-Path -LiteralPath (Join-Path $kit 'theme.slint') -PathType Leaf)) {
    Stop-Setup "The UI kit was not found at $kit."
}

$checks = New-Object System.Collections.Generic.List[object]
$findings = New-Object System.Collections.Generic.List[string]
$failures = New-Object System.Collections.Generic.List[string]
$pngs = New-Object System.Collections.Generic.List[string]

# Read-PngInfo (and Get-BigEndian) decode a screenshot before it is recorded; they live in
# png_info.ps1 so a test can run them on hand-built files.
. (Join-Path $PSScriptRoot 'png_info.ps1')

function Invoke-Check([string]$label, [string]$component, [string]$file) {
    $arguments = Get-ViewerArguments $kit $style $component $file @('--check')
    $out = & slint-viewer @arguments 2>&1
    $ok = ($LASTEXITCODE -eq 0) -and (-not $out)
    $text = ($out | Select-Object -First 30 | ForEach-Object { "$_" }) -join "`n"
    $checks.Add([pscustomobject]@{ Label = $label; Ok = $ok; Text = $text })
    if (-not $ok) { Write-Host "CHECK FAILED: $label" -ForegroundColor Red }
    return $ok
}

function Invoke-Render([string]$label, [string]$component, [string]$file, [string]$size, [string]$png) {
    if (Get-Item -LiteralPath $png -Force -ErrorAction SilentlyContinue) {
        $failures.Add("render destination already exists: $label at $size")
        return
    }
    $arguments = Get-ViewerArguments $kit $style $component $file @('--size', $size, '--screenshot', $png)
    $out = & slint-viewer @arguments 2>&1
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $png -PathType Leaf)) {
        $failures.Add("render failed: $label at $size " + (($out | Select-Object -First 3 | ForEach-Object { "$_" }) -join ' '))
        Write-Host "RENDER FAILED: $label $size" -ForegroundColor Red
        return
    }
    # The picture is decoded before it counts; the destination did not exist before this
    # render, so a valid file here is this run's own and never a stale one.
    $info = Read-PngInfo $png
    if (-not $info.Ok) {
        $failures.Add("render produced an invalid PNG: $label at $size ($($info.Reason))")
        Write-Host "INVALID PNG: $label $size" -ForegroundColor Red
        return
    }
    $pngs.Add((Split-Path -Leaf $png))
    $req = $size -split 'x'
    if ($info.Width -gt [int]$req[0] -or $info.Height -gt [int]$req[1]) {
        $findings.Add("$label at ${size}: rendered $($info.Width)x$($info.Height) > requested; content minimum exceeds declared minimum")
    }
}

$reservation = & python -I $fixtureScript --reserve-screens $workRoot $OutDir
if ($LASTEXITCODE -ne 0) { Stop-Setup 'Could not reserve screenshot output and work directories.' }
$paths = $reservation | ConvertFrom-Json
$work = $paths.work
$OutDir = $paths.output

try {
    foreach ($w in $windows) {
        $sizes = @()
        if ($w.MinW -and $w.MinH) { $sizes += "$($w.MinW)x$($w.MinH)" }
        else { $findings.Add("$($w.Name): no min-width/min-height found on the window; declared minimum not rendered") }
        if ($w.Name -eq 'MainWindow') { $sizes += $mainExtra }
        $sizes += $commonSizes
        $sizes = @($sizes | Select-Object -Unique)
        $label = $w.Name
        $file = Join-Path $uiSrc $w.Rel
        if (-not (Invoke-Check $label $w.Name $file)) { continue }
        foreach ($size in $sizes) {
            Invoke-Render $label $w.Name $file $size (Join-Path $OutDir "${label}_$size.png")
        }
    }

    # Rough Planner scenarios from the fixture generator.
    $planner = $windows | Where-Object { $_.Name -eq 'RoughPlannerWindow' }
    if ($planner -and (-not $Only -or $Only -eq 'RoughPlannerWindow')) {
        & python -I $fixtureScript --screens-fixtures $app $work $paths.token
        if ($LASTEXITCODE -ne 0) {
            $failures.Add('fixture generator failed (rough_planner.py); Rough Planner scenarios not rendered')
        }
        else {
            $psizes = @()
            if ($planner.MinW -and $planner.MinH) { $psizes += "$($planner.MinW)x$($planner.MinH)" }
            $psizes += $plannerSizes
            $psizes = @($psizes | Select-Object -Unique)
            $scenarios = Get-PlannerScenarios $fixtureScript
            if ($null -eq $scenarios) {
                $failures.Add('the fixture script names no scenarios (rough_planner.py); Rough Planner scenarios not rendered')
            }
            foreach ($sc in $scenarios) {
                $label = "RoughPlanner_$sc"
                $file = Join-Path $work "$sc/ui/$($planner.Rel)"
                if (-not (Invoke-Check $label 'RoughPlannerWindow' $file)) { continue }
                foreach ($size in $psizes) {
                    Invoke-Render $label 'RoughPlannerWindow' $file $size (Join-Path $OutDir "${label}_$size.png")
                }
            }
        }
    }
}
finally {
    & python -I $fixtureScript --clean-screens $work $paths.token
    if ($LASTEXITCODE -ne 0) { throw 'Could not clean the screenshot work directory.' }
}

# summary.md
$failedChecks = @($checks | Where-Object { -not $_.Ok })
$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine('# UI screens summary')
[void]$sb.AppendLine()
[void]$sb.AppendLine("Style: $style. Output: $OutDir")
[void]$sb.AppendLine()
[void]$sb.AppendLine("## Checks ($($checks.Count) run, $($failedChecks.Count) failed)")
foreach ($c in $checks) {
    [void]$sb.AppendLine("- $(if ($c.Ok) { 'OK  ' } else { 'FAIL' }) $($c.Label)")
    if (-not $c.Ok -and $c.Text) {
        foreach ($l in ($c.Text -split "`n")) { [void]$sb.AppendLine("    $l") }
    }
}
[void]$sb.AppendLine()
[void]$sb.AppendLine("## Render failures ($($failures.Count))")
foreach ($f in $failures) { [void]$sb.AppendLine("- $f") }
[void]$sb.AppendLine()
[void]$sb.AppendLine("## Size findings ($($findings.Count))")
foreach ($f in $findings) { [void]$sb.AppendLine("- $f") }
[void]$sb.AppendLine()
[void]$sb.AppendLine("## PNGs ($($pngs.Count))")
foreach ($p in ($pngs | Sort-Object)) { [void]$sb.AppendLine("- $p") }
$summary = Join-Path $OutDir 'summary.md'
$summaryFile = [System.IO.File]::Open($summary, [System.IO.FileMode]::CreateNew)
try {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($sb.ToString())
    $summaryFile.Write($bytes, 0, $bytes.Length)
}
finally {
    $summaryFile.Dispose()
}

Write-Host "Checks: $($checks.Count) run, $($failedChecks.Count) failed. Render failures: $($failures.Count). Size findings: $($findings.Count). PNGs: $($pngs.Count)."
Write-Host "Summary: $(Join-Path $OutDir 'summary.md')"
if ($failedChecks.Count -gt 0 -or $failures.Count -gt 0 -or $findings.Count -gt 0) { exit 1 }
exit 0
