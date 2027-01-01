#Requires -Version 7
<#
.SYNOPSIS
  Decodes a PNG file before a screenshot driver records it.

.DESCRIPTION
  Dot-source this file to get Read-PngInfo. Run with -CheckPng <file> it prints
  "<Ok>|<Width>x<Height>|<Reason>" and exits 0 for a decodable picture and 1 for anything else
  (the Rust test of the screenshot workspace drives it this way).

.PARAMETER CheckPng
  A file to decode. Empty when the file is dot-sourced.
#>
param(
    [string]$CheckPng = ''
)

# Big-endian 32-bit value of four bytes, as Int64 (a length or dimension can exceed Int32).
function Get-BigEndian([byte[]]$bytes, [int]$at) {
    return ([int64]$bytes[$at] -shl 24) -bor ([int64]$bytes[$at + 1] -shl 16) -bor ([int64]$bytes[$at + 2] -shl 8) -bor [int64]$bytes[$at + 3]
}

# Decodes a screenshot before it is recorded: the signature, every chunk inside the file,
# a 13-byte IHDR first, IDAT chunks and a closing IEND, and the zlib stream of the pixels
# inflating to exactly the bytes the header promises (non-interlaced). Returns Ok, Width, Height
# and Reason; a short file or arbitrary header bytes are not a picture.
function Read-PngInfo([string]$path) {
    $bad = { param($why) [pscustomobject]@{ Ok = $false; Width = 0; Height = 0; Reason = $why } }
    $b = [System.IO.File]::ReadAllBytes($path)
    $signature = [byte[]](137, 80, 78, 71, 13, 10, 26, 10)
    if ($b.Length -lt 57) { return (& $bad "only $($b.Length) bytes") }
    for ($i = 0; $i -lt 8; $i++) {
        if ($b[$i] -ne $signature[$i]) { return (& $bad 'no PNG signature') }
    }
    $pos = 8
    $first = $true
    $ended = $false
    $width = [int64]0; $height = [int64]0; $depth = 0; $color = 0; $interlace = 0
    $pixels = New-Object System.IO.MemoryStream
    while ($pos + 12 -le $b.Length) {
        $length = Get-BigEndian $b $pos
        $type = [System.Text.Encoding]::ASCII.GetString($b, $pos + 4, 4)
        if ($pos + 12 + $length -gt $b.Length) { return (& $bad "chunk $type is cut off") }
        if ($first) {
            if ($type -ne 'IHDR' -or $length -ne 13) { return (& $bad 'the first chunk is not a 13-byte IHDR') }
            $width = Get-BigEndian $b ($pos + 8)
            $height = Get-BigEndian $b ($pos + 12)
            $depth = [int]$b[$pos + 16]
            $color = [int]$b[$pos + 17]
            $interlace = [int]$b[$pos + 20]
            $first = $false
        }
        elseif ($type -eq 'IDAT') {
            $pixels.Write($b, $pos + 8, [int]$length)
        }
        $pos += 12 + [int]$length
        if ($type -eq 'IEND') { $ended = $true; break }
    }
    if ($first) { return (& $bad 'no IHDR chunk') }
    if (-not $ended) { return (& $bad 'no closing IEND chunk (truncated)') }
    if ($width -lt 1 -or $height -lt 1) { return (& $bad "dimensions ${width}x${height}") }
    $channels = switch ($color) { 0 { 1 } 2 { 3 } 3 { 1 } 4 { 2 } 6 { 4 } default { 0 } }
    if ($channels -eq 0 -or $depth -lt 1) { return (& $bad "unknown color type $color or depth $depth") }
    if ($pixels.Length -eq 0) { return (& $bad 'no IDAT pixel data') }
    $pixels.Position = 0
    $inflated = [int64]0
    try {
        $zlib = [System.IO.Compression.ZLibStream]::new($pixels, [System.IO.Compression.CompressionMode]::Decompress)
        $buffer = New-Object byte[] 65536
        while (($n = $zlib.Read($buffer, 0, $buffer.Length)) -gt 0) { $inflated += $n }
        $zlib.Dispose()
    }
    catch { return (& $bad "the pixel data does not inflate: $($_.Exception.Message)") }
    if ($interlace -eq 0) {
        $rowBytes = [int64][Math]::Ceiling([double]($width * $channels * $depth) / 8.0)
        $expected = $height * ($rowBytes + 1)
        if ($inflated -ne $expected) { return (& $bad "pixel data is $inflated bytes, the header needs $expected") }
    }
    return [pscustomobject]@{ Ok = $true; Width = [int]$width; Height = [int]$height; Reason = '' }
}

if ($CheckPng) {
    $info = Read-PngInfo $CheckPng
    Write-Output "$($info.Ok)|$($info.Width)x$($info.Height)|$($info.Reason)"
    if ($info.Ok) { exit 0 } else { exit 1 }
}
