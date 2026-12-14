# Builds the Windows release archive for mimizan.
#
# Result (always under dist/, not committed):
#   dist/mimizan-<version>-x86_64-windows.zip
#     mimizan.exe, mimizan-gui.exe, mimizan-compare.exe, cameras/, look/, README, license,
#     third-party/
#   dist/mimizan-<version>-x64.msixupload
#     the Store package (make_msix.ps1), which does not carry the loupe
#     and is built again without the demosaics of others
# The programs carry the Visual C++ runtime. mimizan-gui.exe opens no console.
#
# Usage:  dist/make_release.ps1 [-SkipBuild]

param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$ProjectDir = Split-Path -Parent $PSScriptRoot
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $ProjectDir "target" }
$Cli = Join-Path $TargetDir "dist\mimizan.exe"
$Gui = Join-Path $TargetDir "dist\mimizan-gui.exe"
$Compare = Join-Path $TargetDir "dist\mimizan-compare.exe"

if (-not $SkipBuild) {
    Write-Host "==> cargo build --profile dist"
    Push-Location $ProjectDir
    try {
        cargo build --profile dist -p mimizan-cli -p mimizan-gui -p mimizan-compare
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally {
        Pop-Location
    }
}

foreach ($binary in @($Cli, $Gui, $Compare)) {
    if (-not (Test-Path -LiteralPath $binary)) {
        throw "ERROR: $binary missing"
    }
    Write-Host "==> binary: $binary"
}
& "$PSScriptRoot\check_windows_exe.ps1" -Path $Cli -Kind console
& "$PSScriptRoot\check_windows_exe.ps1" -Path $Gui -Kind gui
& "$PSScriptRoot\check_windows_exe.ps1" -Path $Compare -Kind gui
# The download carries the demosaics of others. A window built for the
# Store package does not, and is not packed here.
& "$PSScriptRoot\check_ports.ps1" -Path $Gui -Ports with

$versionLine = (& $Cli --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$Version = ($versionLine -split "\s+", 2)[1]
if (-not $Version) { throw "ERROR: could not read version from: $versionLine" }
Write-Host "==> version $Version"

# Smoke test: the synthetic bench must run without any input files and
# report finite numbers (512 is the smallest size the wedge insets allow).
$Smoke = & $Cli measure synth --scene wedge --size 512 --json | Out-String
if ($LASTEXITCODE -ne 0) { throw "ERROR: measure synth failed" }
if ($Smoke -match '"rmse[a-z_]*":\s*(null|"?NaN"?)') { throw "ERROR: measure synth reported NaN" }

$Name = "mimizan-$Version-x86_64-windows"
$Stage = Join-Path ([System.IO.Path]::GetTempPath()) ("mimizan-" + [guid]::NewGuid().ToString("n"))
$Root = Join-Path $Stage $Name
New-Item -ItemType Directory -Path $Root -Force | Out-Null
Copy-Item -LiteralPath $Cli, $Gui, $Compare -Destination $Root
Copy-Item -LiteralPath (Join-Path $ProjectDir "cameras") -Destination $Root -Recurse
Copy-Item -LiteralPath (Join-Path $ProjectDir "look") -Destination $Root -Recurse
foreach ($doc in @("README.md", "LICENSE")) {
    Copy-Item -LiteralPath (Join-Path $ProjectDir $doc) -Destination $Root
}
# The libraries of others the programs link, and the license text one of
# them asks to travel with them.
Copy-Item -LiteralPath (Join-Path $ProjectDir "dist\third-party") -Destination $Root -Recurse
foreach ($rel in @("third-party\THIRD-PARTY.txt", "third-party\LGPL-2.1.txt", "LICENSE")) {
    if (-not (Test-Path -LiteralPath (Join-Path $Root $rel))) { throw "ERROR: $rel missing in the archive" }
}

$Dist = Join-Path $ProjectDir "dist"
New-Item -ItemType Directory -Path $Dist -Force | Out-Null
Get-ChildItem -LiteralPath $Dist -Filter "mimizan-*-x86_64-windows.zip" -ErrorAction SilentlyContinue |
    Remove-Item -Force
$Zip = Join-Path $Dist "$Name.zip"
tar.exe -C $Stage -a -c -f $Zip $Name
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Remove-Item -LiteralPath $Stage -Recurse -Force
Write-Host "==> $Zip"
Get-Item -LiteralPath $Zip | Select-Object FullName, Length

# The Store package has programs of its own, built without the demosaics
# of others. It is made after the zip: its build replaces mimizan.exe and
# mimizan-gui.exe in target\dist.
& pwsh -NoProfile -STA -ExecutionPolicy Bypass -File "$PSScriptRoot\make_msix.ps1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
