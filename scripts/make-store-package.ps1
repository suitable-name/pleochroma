# Builds the Microsoft Store package (MSIX) from the newest GitHub release.
#
# It downloads the scalar (x86-64-v2) GPU builds of Pleochroma Cut and the Pleochroma Worker
# from the latest published release, stages them with the manifest and its logos, and packs
# pleochroma-cut.msix. The manifest (msix\AppxManifest.xml) lists both programs as separate
# Start Menu entries; Cut is listed first, so the Store's "Open" button starts Cut.
#
# Run it from the repository root:  .\scripts\make-store-package.ps1
# Bump the Version in msix\AppxManifest.xml for every Store submission; the script refuses a
# manifest whose version does not match the latest release's tag (pass -SkipVersionCheck to
# pack anyway).

param(
    [switch]$SkipVersionCheck
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Invoke-WebRequest is many times faster without the bar

$repo = 'suitable-name/pleochroma'
# Release asset name -> the name inside the package (the names the manifest launches).
$programs = [ordered]@{
    'pleochroma-cut-windows-scalar-gpu.exe'    = 'pleochroma-cut.exe'
    'pleochroma-worker-windows-scalar-gpu.exe' = 'pleochroma-worker.exe'
}
# makeappx.exe comes with the Windows SDK: the newest installed SDK version that has it is used.
$sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeappx = $null
if (Test-Path $sdkBin) {
    $makeappx = Get-ChildItem -Path $sdkBin -Directory |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64\makeappx.exe' } |
        Where-Object { Test-Path $_ } |
        Select-Object -First 1
}
if (-not $makeappx) {
    throw "makeappx.exe was not found under '$sdkBin\<version>\x64'. Install the Windows 10/11 " +
        'SDK (its Signing Tools for Desktop Apps include makeappx.exe) and run the script again.'
}

# 1. Check that the manifest's version is the latest release's version (tag v0.12.2 is
#    manifest version 0.12.2.0).
$manifestXml = [xml](Get-Content -Raw .\msix\AppxManifest.xml)
$manifestVersion = $manifestXml.Package.Identity.Version
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" `
    -Headers @{ 'User-Agent' = 'pleochroma-store-package' }
$releaseVersion = $release.tag_name.TrimStart('v')
Write-Host "Latest release: $($release.tag_name); manifest version: $manifestVersion"
if (-not $SkipVersionCheck -and $manifestVersion -ne "$releaseVersion.0") {
    throw "msix\AppxManifest.xml has Version $manifestVersion, but the latest release is " +
        "$($release.tag_name). Set the manifest to $releaseVersion.0 (or pass -SkipVersionCheck)."
}
foreach ($asset in $programs.Keys) {
    if (-not ($release.assets | Where-Object { $_.name -eq $asset })) {
        throw "The latest release $($release.tag_name) has no $asset yet (the worker build " +
            'workflow attaches the worker after the release is published; wait for it).'
    }
}

# 2. Create a clean staging folder and download both programs into it. Each one comes from the
#    asset's own browser_download_url in the release that was just checked (not from the
#    "latest" redirect, which could move to a newer release in between), and is checked against
#    the asset's sha256 digest when the API gives one.
if (Test-Path .\msix_build) { Remove-Item -Recurse -Force .\msix_build }
New-Item -ItemType Directory -Force -Path .\msix_build\assets | Out-Null
foreach ($asset in $programs.Keys) {
    $info = $release.assets | Where-Object { $_.name -eq $asset } | Select-Object -First 1
    $target = Join-Path .\msix_build $programs[$asset]
    Write-Host "Downloading $asset -> $target"
    Invoke-WebRequest -Uri $info.browser_download_url -OutFile $target
    if ((Get-Item $target).Length -lt 1MB) {
        throw "$asset downloaded as only $((Get-Item $target).Length) bytes; is it a real program?"
    }
    if ($info.digest -match '^sha256:(?<hash>[0-9a-fA-F]{64})$') {
        $actual = (Get-FileHash -Algorithm SHA256 -Path $target).Hash
        if ($actual -ne $Matches['hash']) {
            throw "$asset does not match the sha256 digest the release lists (expected " +
                "$($Matches['hash']), got $actual); the download is not the published file."
        }
        Write-Host "  sha256 verified ($actual)"
    } else {
        Write-Warning "The release API gives no sha256 digest for $asset; its checksum was not verified."
    }
}

# 3. Copy the package manifest and the logos it references.
Copy-Item .\msix\AppxManifest.xml .\msix_build\
# Cut's tiles are blue, the worker's green (scripts/make-store-icons.py writes both).
Copy-Item .\msix\assets\StoreLogo.png, `
    .\msix\assets\Square44x44Logo.png, .\msix\assets\Square71x71Logo.png, .\msix\assets\Square150x150Logo.png, `
    .\msix\assets\WorkerSquare44x44Logo.png, .\msix\assets\WorkerSquare71x71Logo.png, `
    .\msix\assets\WorkerSquare150x150Logo.png .\msix_build\assets\

# 4. Pack the MSIX with makeappx from the newest Windows SDK installed.
& $makeappx pack /d .\msix_build /p .\pleochroma-cut.msix /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed with exit code $LASTEXITCODE." }
Write-Host "Packed pleochroma-cut.msix ($($release.tag_name): Cut and Worker)."
