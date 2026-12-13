# The demosaics of others are in the downloads and in no store package:
# AMaZE, RCD, LMMSE, DCB and DHT for a Bayer file, Markesteijn for X-Trans.
# They are the `ports` feature (crates/mimizan-cli/Cargo.toml). This looks
# at the built programs, whatever the build was asked for.
#
#   -Ports without   fails when the program holds a checkbox or a status
#                    line of one of the six. The Store package is made of
#                    programs that pass this.
#   -Ports with      fails when the window lacks one of the six
#                    checkboxes. The download is made of a window that
#                    passes this, and it shows that the words can be found
#                    in a program at all.
#
# The names alone are not looked for. The settings file keeps its keys,
# and the tag of a DNG another build wrote is still read.
param(
    [Parameter(Mandatory = $true)][string]$Path,
    [Parameter(Mandatory = $true)][ValidateSet("with", "without")][string]$Ports
)

$ErrorActionPreference = "Stop"
if (-not (Test-Path -LiteralPath $Path)) { throw "ERROR: $Path missing" }

# The checkbox of each, as the window draws it.
$Boxes = @(
    "AMaZE demosaic",
    "RCD demosaic",
    "LMMSE demosaic",
    "DCB demosaic",
    "DHT demosaic",
    "Markesteijn demosaic"
)
# What the toolbar says while one of them works.
$Working = @(
    "demosaicing with AMaZE",
    "demosaicing with RCD",
    "demosaicing with LMMSE",
    "demosaicing with DCB",
    "demosaicing with DHT",
    "demosaicing with Markesteijn"
)

# One character a byte, so the words are found where they lie in the file.
$bytes = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Path).ProviderPath)
$text = [System.Text.Encoding]::GetEncoding(28591).GetString($bytes)

if ($Ports -eq "without") {
    $found = @(($Boxes + $Working) | Where-Object { $text.Contains($_) })
    if ($found.Count -gt 0) {
        throw "ERROR: $Path holds `"$($found -join '", "')`"; the Store package is built with --no-default-features"
    }
    Write-Host "==> $Path holds none of the demosaics of others"
} else {
    $missing = @($Boxes | Where-Object { -not $text.Contains($_) })
    if ($missing.Count -gt 0) {
        throw "ERROR: $Path lacks `"$($missing -join '", "')`"; the download is built with the default features"
    }
    Write-Host "==> $Path holds the demosaics of others"
}
