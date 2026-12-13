# Builds the Microsoft Store package for mimizan.
#
# Result (always under dist/, not committed):
#   dist/mimizan-<version>-x64.msix
#   dist/mimizan-<version>-x64.msixupload
# The upload file is what Partner Center takes. The Store signs it again.
# The certificate made here signs the package. On CI the script installs
# the package to check it and then puts the machine back. Off CI it does
# not install, does not remove an installed copy, and does not change the
# policy.
# mimizan.exe sits next to the window. It is not its own app: an individual
# Store account cannot submit an app without a window. mimizan-compare
# stays in the download zip and is not copied into this package.
#
# The two programs are built for this package, without the demosaics of
# others: AMaZE, RCD, LMMSE, DCB, DHT and Markesteijn are the `ports`
# feature, which the download has and this build leaves out. The
# download's programs are not this package's, and check_ports.ps1 refuses
# them. -SkipBuild takes what an earlier run of this script built.
#
# Usage:  pwsh -STA -File dist/make_msix.ps1 [-SkipBuild]

param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$ProjectDir = Split-Path -Parent $PSScriptRoot
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $ProjectDir "target" }
$Cli = Join-Path $TargetDir "dist\mimizan.exe"
$Gui = Join-Path $TargetDir "dist\mimizan-gui.exe"
$Publisher = "CN=0C88F7B4-325D-4257-BFCA-6F64B313E1BC"
$IdentityName = "DraganBojovic.MimizanLab"

if (-not $IsWindows) { throw "ERROR: make_msix.ps1 runs on Windows" }
if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne [System.Threading.ApartmentState]::STA) {
    throw "ERROR: make_msix.ps1 needs pwsh -STA"
}

function Find-SdkTool([string]$Name) {
    $root = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (-not (Test-Path -LiteralPath $root)) { throw "ERROR: Windows SDK not found at $root" }
    $kits = Get-ChildItem -LiteralPath $root -Directory | Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' }
    foreach ($kit in ($kits | Sort-Object { [version]$_.Name } -Descending)) {
        $path = Join-Path $kit.FullName "x64\$Name"
        if (Test-Path -LiteralPath $path) { return $path }
    }
    throw "ERROR: $Name not found under $root"
}

function Save-Tile([string]$Source, [string]$Dest, [int]$Width, [int]$Height) {
    $src = New-Object System.Windows.Media.Imaging.BitmapImage
    $src.BeginInit()
    $src.UriSource = [System.Uri]::new((Resolve-Path -LiteralPath $Source).ProviderPath)
    $src.CacheOption = [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad
    $src.EndInit()
    $src.Freeze()

    $visual = New-Object System.Windows.Media.DrawingVisual
    [System.Windows.Media.RenderOptions]::SetBitmapScalingMode(
        $visual, [System.Windows.Media.BitmapScalingMode]::HighQuality)
    $dc = $visual.RenderOpen()
    $dc.DrawRectangle(
        [System.Windows.Media.Brushes]::Black, $null,
        (New-Object System.Windows.Rect 0, 0, $Width, $Height))
    $scale = [Math]::Min($Width / $src.PixelWidth, $Height / $src.PixelHeight)
    $dw = $src.PixelWidth * $scale
    $dh = $src.PixelHeight * $scale
    $dc.DrawImage($src, (New-Object System.Windows.Rect (($Width - $dw) / 2), (($Height - $dh) / 2), $dw, $dh))
    $dc.Close()

    $rtb = New-Object System.Windows.Media.Imaging.RenderTargetBitmap(
        $Width, $Height, 96, 96, [System.Windows.Media.PixelFormats]::Pbgra32)
    $rtb.Render($visual)
    $flat = New-Object System.Windows.Media.Imaging.FormatConvertedBitmap
    $flat.BeginInit()
    $flat.Source = $rtb
    $flat.DestinationFormat = [System.Windows.Media.PixelFormats]::Bgr24
    $flat.EndInit()
    if ($flat.CanFreeze) { $flat.Freeze() }
    $encoder = New-Object System.Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($flat))
    $stream = [System.IO.File]::Open($Dest, [System.IO.FileMode]::Create)
    try { $encoder.Save($stream) } finally { $stream.Close() }

    $bytes = [System.IO.File]::ReadAllBytes($Dest)
    if ($bytes.Length -lt 26 -or $bytes[0] -ne 0x89) { throw "ERROR: $Dest is not a PNG" }
    $gotW = ([int]$bytes[16] * 16777216) + ([int]$bytes[17] * 65536) + ([int]$bytes[18] * 256) + [int]$bytes[19]
    $gotH = ([int]$bytes[20] * 16777216) + ([int]$bytes[21] * 65536) + ([int]$bytes[22] * 256) + [int]$bytes[23]
    if ($gotW -ne $Width -or $gotH -ne $Height) {
        throw "ERROR: $Dest is ${gotW}x${gotH}, expected ${Width}x${Height}"
    }
    # PNG color type 2 is RGB. Anything else still has a transparent channel or a palette.
    if ($bytes[25] -ne 2) { throw "ERROR: $Dest color type is $($bytes[25]), expected opaque RGB" }
}

if (-not $SkipBuild) {
    # Without the default features: the demosaics of others (`ports`) are
    # in the download and not in this package. The two programs replace
    # the download's in target\dist, so the zip is made before this runs.
    Write-Host "==> cargo build --profile dist, the Store programs"
    Push-Location $ProjectDir
    try {
        cargo build --profile dist -p mimizan-cli -p mimizan-gui --no-default-features
        if ($LASTEXITCODE -ne 0) { throw "ERROR: cargo build failed" }
    } finally {
        Pop-Location
    }
}

foreach ($binary in @($Cli, $Gui)) {
    if (-not (Test-Path -LiteralPath $binary)) { throw "ERROR: $binary missing" }
    Write-Host "==> binary: $binary"
}
& "$PSScriptRoot\check_windows_exe.ps1" -Path $Cli -Kind console
& "$PSScriptRoot\check_windows_exe.ps1" -Path $Gui -Kind gui
# The programs are looked at, so -SkipBuild on the download's programs is
# refused here and not packed.
& "$PSScriptRoot\check_ports.ps1" -Path $Cli -Ports without
& "$PSScriptRoot\check_ports.ps1" -Path $Gui -Ports without

$versionLine = (& $Cli --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0) { throw "ERROR: mimizan --version failed" }
$Version = ($versionLine -split "\s+", 2)[1]
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "ERROR: MSIX version needs major.minor.patch, got: $Version"
}
$PackageVersion = "$Version.0"
Write-Host "==> version $PackageVersion"

# Smoke test: the synthetic bench must run without any input files and
# report finite numbers (512 is the smallest size the wedge insets allow).
$Smoke = & $Cli measure synth --scene wedge --size 512 --json | Out-String
if ($LASTEXITCODE -ne 0) { throw "ERROR: measure synth failed" }
if ($Smoke -match '"rmse[a-z_]*":\s*(null|"?NaN"?)') { throw "ERROR: measure synth reported NaN" }

$MakeAppx = Find-SdkTool "makeappx.exe"
$SignTool = Find-SdkTool "signtool.exe"
Write-Host "==> $MakeAppx"

Add-Type -AssemblyName PresentationCore

$Stage = Join-Path ([System.IO.Path]::GetTempPath()) ("mimizan-msix-" + [guid]::NewGuid().ToString("n"))
$Layout = Join-Path $Stage "layout"
$Assets = Join-Path $Layout "Assets"
New-Item -ItemType Directory -Path $Assets -Force | Out-Null
$Thumb = $null
$PackageFullName = $null
$AllowKey = $null
$CreatedAllowKey = $false
$HadAllowAllTrustedApps = $false
$OldAllowAllTrustedApps = $null

try {
    Copy-Item -LiteralPath $Cli, $Gui -Destination $Layout
    # The loupe is in the download zip. A Store package is the window and
    # the command beside it, and nothing else.
    if (Test-Path -LiteralPath (Join-Path $Layout "mimizan-compare.exe")) {
        throw "ERROR: the Store package must not carry mimizan-compare"
    }
    Copy-Item -LiteralPath (Join-Path $ProjectDir "cameras") -Destination $Layout -Recurse
    Copy-Item -LiteralPath (Join-Path $ProjectDir "look") -Destination $Layout -Recurse
    # The libraries of others the programs link, and the license text one
    # of them asks to travel with every copy. No other license text ships.
    Copy-Item -LiteralPath (Join-Path $ProjectDir "dist\third-party") -Destination $Layout -Recurse
    foreach ($rel in @("cameras\nikon_z_f.json", "look\neutral.json", "third-party\THIRD-PARTY.txt", "third-party\LGPL-2.1.txt")) {
        if (-not (Test-Path -LiteralPath (Join-Path $Layout $rel))) {
            throw "ERROR: layout is missing $rel"
        }
    }

    $Icon = Join-Path $ProjectDir "dist\icons\mimizan-256.png"
    if (-not (Test-Path -LiteralPath $Icon)) { throw "ERROR: $Icon missing" }
    Save-Tile $Icon (Join-Path $Assets "Square44x44Logo.png") 44 44
    Save-Tile $Icon (Join-Path $Assets "StoreLogo.png") 50 50
    Save-Tile $Icon (Join-Path $Assets "Square150x150Logo.png") 150 150
    Save-Tile $Icon (Join-Path $Assets "Wide310x150Logo.png") 310 150

    $manifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="rescap">
  <Identity
    Name="$IdentityName"
    Publisher="$Publisher"
    Version="$PackageVersion"
    ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>Mimizan Lab</DisplayName>
    <PublisherDisplayName>Dragan Bojovic</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Resources>
    <Resource Language="en-us" />
  </Resources>
  <Applications>
    <Application Id="Lab" Executable="mimizan-gui.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements
        DisplayName="Mimizan Lab"
        Description="A darkroom for the digital negative. A Bayer file can be written out as a linear DNG."
        BackgroundColor="#000000"
        Square150x150Logo="Assets\Square150x150Logo.png"
        Square44x44Logo="Assets\Square44x44Logo.png">
        <uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png" />
      </uap:VisualElements>
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
    $utf8 = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText((Join-Path $Layout "AppxManifest.xml"), $manifest.TrimStart(), $utf8)

    $Dist = Join-Path $ProjectDir "dist"
    New-Item -ItemType Directory -Path $Dist -Force | Out-Null
    Get-ChildItem -LiteralPath $Dist -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -like "mimizan-*-x64.msix" -or $_.Name -like "mimizan-*-x64.msixupload" } |
        Remove-Item -Force
    $Msix = Join-Path $Dist "mimizan-$Version-x64.msix"
    $Upload = Join-Path $Dist "mimizan-$Version-x64.msixupload"

    & $MakeAppx pack /d $Layout /p $Msix /h SHA256 /o
    if ($LASTEXITCODE -ne 0) { throw "ERROR: makeappx failed" }

    $cert = New-SelfSignedCertificate `
        -Type Custom `
        -Subject $Publisher `
        -CertStoreLocation "Cert:\CurrentUser\My" `
        -KeyAlgorithm RSA `
        -KeyLength 2048 `
        -KeyExportPolicy Exportable `
        -KeyUsage DigitalSignature `
        -NotAfter (Get-Date).AddYears(1) `
        -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3")
    $Thumb = $cert.Thumbprint
    if ($cert.Subject -ne $Publisher) {
        throw "ERROR: certificate subject is $($cert.Subject), expected $Publisher"
    }
    $pfxPassword = [guid]::NewGuid().ToString("n")
    $secure = ConvertTo-SecureString -String $pfxPassword -Force -AsPlainText
    $pfx = Join-Path $Stage "mimizan.pfx"
    $cer = Join-Path $Stage "mimizan.cer"
    Export-PfxCertificate -Cert $cert -FilePath $pfx -Password $secure | Out-Null
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null

    Write-Host "==> sign"
    & $SignTool sign /fd SHA256 /f $pfx /p $pfxPassword $Msix
    if ($LASTEXITCODE -ne 0) { throw "ERROR: signtool failed" }

    # A CI runner is discarded, so the check may remove a package of this
    # name and turn side-loading on. The finally restores the policy and
    # removes the package this run installed.
    if ($env:CI) {
        $unlock = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock"
        $CreatedAllowKey = -not (Test-Path -LiteralPath $unlock)
        if ($CreatedAllowKey) {
            New-Item -Path $unlock -Force | Out-Null
        } else {
            $key = Get-Item -LiteralPath $unlock
            $names = $key.GetValueNames()
            if ($null -ne $names -and @($names) -contains "AllowAllTrustedApps") {
                $HadAllowAllTrustedApps = $true
                $OldAllowAllTrustedApps = $key.GetValue("AllowAllTrustedApps")
            }
        }
        $AllowKey = $unlock
        New-ItemProperty -Path $unlock -Name AllowAllTrustedApps -Value 1 -PropertyType DWord -Force | Out-Null
        Import-Certificate -FilePath $cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null

        Get-AppxPackage -Name $IdentityName | Remove-AppxPackage -ErrorAction SilentlyContinue
        Add-AppxPackage -Path $Msix
        $installed = Get-AppxPackage -Name $IdentityName
        if (-not $installed) { throw "ERROR: $IdentityName did not install" }
        $PackageFullName = $installed.PackageFullName
        foreach ($rel in @("mimizan-gui.exe", "mimizan.exe", "cameras\nikon_z_f.json", "look\neutral.json", "third-party\THIRD-PARTY.txt", "third-party\LGPL-2.1.txt")) {
            if (-not (Test-Path -LiteralPath (Join-Path $installed.InstallLocation $rel))) {
                throw "ERROR: installed package is missing $rel"
            }
        }
        Write-Host "==> installed $($installed.PackageFullName)"
    }

    # -a picks the format from the extension. .msixupload is not a name it
    # knows, so the archive has to be born as a .zip and renamed after.
    $UploadDir = Join-Path $Stage "upload"
    $UploadZip = Join-Path $Stage "upload.zip"
    New-Item -ItemType Directory -Path $UploadDir -Force | Out-Null
    Copy-Item -LiteralPath $Msix -Destination $UploadDir
    tar.exe -C $UploadDir -a -c -f $UploadZip (Split-Path -Leaf $Msix)
    if ($LASTEXITCODE -ne 0) { throw "ERROR: msixupload failed" }
    Move-Item -LiteralPath $UploadZip -Destination $Upload -Force
    $listed = @(& tar.exe -tf $Upload | ForEach-Object { $_.Trim() })
    if ($LASTEXITCODE -ne 0) { throw "ERROR: could not list msixupload" }
    if ($listed -notcontains (Split-Path -Leaf $Msix)) {
        throw "ERROR: msixupload does not contain $(Split-Path -Leaf $Msix)"
    }
    $magic = [System.IO.File]::ReadAllBytes($Upload)[0..1]
    if ($magic[0] -ne 0x50 -or $magic[1] -ne 0x4B) { throw "ERROR: msixupload is not a zip" }
    Write-Host "==> $Upload"
    Get-Item -LiteralPath $Msix, $Upload | Select-Object FullName, Length
} finally {
    try {
        if ($PackageFullName) {
            Remove-AppxPackage -Package $PackageFullName -ErrorAction SilentlyContinue
        }
        if ($Thumb) {
            $stores = @("Cert:\CurrentUser\My")
            if ($AllowKey) { $stores = @("Cert:\LocalMachine\TrustedPeople", "Cert:\CurrentUser\My") }
            Get-ChildItem -Path $stores -ErrorAction SilentlyContinue |
                Where-Object { $_.Thumbprint -eq $Thumb } |
                Remove-Item -Confirm:$false -ErrorAction SilentlyContinue
        }
        if ($AllowKey) {
            if ($HadAllowAllTrustedApps) {
                New-ItemProperty -Path $AllowKey -Name AllowAllTrustedApps -Value $OldAllowAllTrustedApps -PropertyType DWord -Force | Out-Null
            } else {
                Remove-ItemProperty -LiteralPath $AllowKey -Name AllowAllTrustedApps -ErrorAction SilentlyContinue
            }
            if ($CreatedAllowKey) {
                $left = Get-Item -LiteralPath $AllowKey -ErrorAction SilentlyContinue
                if ($left) {
                    $names = $left.GetValueNames()
                    $subs = $left.GetSubKeyNames()
                    $nameCount = if ($null -eq $names) { 0 } else { @($names).Count }
                    $subCount = if ($null -eq $subs) { 0 } else { @($subs).Count }
                    if ($nameCount -eq 0 -and $subCount -eq 0) {
                        Remove-Item -LiteralPath $AllowKey -Force -ErrorAction SilentlyContinue
                    }
                }
            }
        }
        if (Test-Path -LiteralPath $Stage) {
            Remove-Item -LiteralPath $Stage -Recurse -Force -ErrorAction SilentlyContinue
        }
    } catch {
        Write-Host "==> cleanup: $($_.Exception.Message)"
        if (Test-Path -LiteralPath $Stage) {
            Remove-Item -LiteralPath $Stage -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
