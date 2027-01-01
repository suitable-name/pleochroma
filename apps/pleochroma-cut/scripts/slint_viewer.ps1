#Requires -Version 7
<#
.SYNOPSIS
  Helpers of ui-screens.ps1 that a test can run on their own.
#>

# The arguments of one slint-viewer call, with the same plain tier delegate as the app.
function Get-ViewerArguments([string]$kit, [string]$style, [string]$component, [string]$file, [string[]]$extra) {
    $delegate = Join-Path $PSScriptRoot '../ui/components/editor_tier_table/delegate.slint'
    return @('-L', "pleochroma-kit=$kit", '-L', "tier-delegate=$delegate", '--style', $style, '--component', $component) + $extra + @($file)
}

# The expression bound to `length` property $name of the global $owner in one of $files; $null when
# no file holds it.
function Get-GlobalLength([string[]]$files, [string]$owner, [string]$name) {
    foreach ($file in $files) {
        $inside = $false
        foreach ($line in Get-Content -LiteralPath $file) {
            if ($line -match '^(?:export )?(global|component) (\w+)') {
                $inside = $Matches[1] -eq 'global' -and $Matches[2] -eq $owner
            }
            elseif ($inside -and $line -match "property <length> $name\s*:\s*([^;]+);") {
                return $Matches[1]
            }
        }
    }
    return $null
}

# The pixels of a declared length: a plain `340px`, or a sum of lengths that globals in $files hold,
# each with an optional whole factor (`PathsMetrics.card_min + 2 * PathsMetrics.gap`). `root` is
# the global $current whose property is being counted. $null for anything else.
function Get-DeclaredLength([string]$value, [string[]]$files, [string]$current = '') {
    $total = 0.0
    foreach ($part in $value -split '\+') {
        $term = $part.Trim()
        if ($term -match '^(\d+(?:\.\d+)?)px$') {
            $total += [double]$Matches[1]
            continue
        }
        if (-not ($term -match '^(?:(\d+) \* )?(\w+)\.(\w+)$')) { return $null }
        $factor = if ($Matches[1]) { [int]$Matches[1] } else { 1 }
        $owner = if ($Matches[2] -eq 'root') { $current } else { $Matches[2] }
        $name = $Matches[3]
        if (-not $owner) { return $null }
        $bound = Get-GlobalLength $files $owner $name
        if (-not $bound) { return $null }
        $length = Get-DeclaredLength $bound $files $owner
        if ($null -eq $length) { return $null }
        $total += $factor * $length
    }
    return $total
}

# The names of the Rough Planner scenarios, in order; $null when the fixture script cannot name them.
function Get-PlannerScenarios([string]$fixtureScript) {
    $names = @(& python -I $fixtureScript --list-scenarios 2>$null)
    if ($LASTEXITCODE -ne 0 -or $names.Count -eq 0) { return $null }
    return , $names
}
