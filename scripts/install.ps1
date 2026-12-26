# Dendra one-line installer for Windows.
#
#   irm https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.ps1 | iex
#
# What it does: downloads dendra-windows-x86_64.zip and SHA256SUMS from GitHub Releases into a new temporary
# folder, unpacks the zip only if its SHA-256 matches, and runs `dndr.exe setup install`. That copies Dendra to
# %LOCALAPPDATA%\Programs\Dendra, creates Start Menu and Desktop shortcuts and an "Apps & features" uninstall
# entry. No administrator rights, PATH is left untouched. The temporary folder is removed at the end.
#
# Safe for `irm | iex`:
# - Everything runs inside one script block `& { ... }`. A truncated download does not parse, so nothing runs.
# - Strict mode and $ErrorActionPreference = 'Stop'. No `exit` (it would close the user's window).
# - This file is pure ASCII. Windows PowerShell 5.1 decodes downloads and BOM-less files with a legacy code page,
#   which can garble non-ASCII text (even comments). Localized messages come from dndr.exe itself.
#
# The checksum file comes from the same release. It catches corrupted or altered downloads, not a replaced
# release; that needs code signing.
#
# Advanced environment variables:
#   DENDRA_VERSION       release version (for example 0.1.0). Default: latest.
#   DENDRA_INSTALL_BASE  where to download from: an https:// URL or a local folder (tests, mirrors).
& {
    Set-StrictMode -Version 3.0
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    # The public GitHub repository that publishes the releases.
    $Repo = 'FraxGen-Dev/dendra'

    $Asset = 'dendra-windows-x86_64.zip'
    $Sums = 'SHA256SUMS'

    function Get-Base {
        if ($env:DENDRA_INSTALL_BASE) { return $env:DENDRA_INSTALL_BASE.TrimEnd('/', '\') }
        if ($env:DENDRA_VERSION) {
            return "https://github.com/$Repo/releases/download/v$($env:DENDRA_VERSION)"
        }
        return "https://github.com/$Repo/releases/latest/download"
    }

    # https:// is downloaded, a local folder is copied, anything else (plain http) is refused.
    function Get-File([string]$Base, [string]$Name, [string]$To) {
        if ($Base -match '^https://') {
            Invoke-WebRequest -UseBasicParsing -Uri "$Base/$Name" -OutFile $To
        } elseif ($Base -match '^[a-zA-Z][a-zA-Z0-9+.-]*://') {
            throw "Only https:// download locations are allowed: $Base"
        } else {
            Copy-Item -LiteralPath (Join-Path $Base $Name) -Destination $To
        }
    }

    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Dendra needs 64-bit Windows.'
    }
    # Windows PowerShell 5.1 may not enable TLS 1.2 by default.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $base = Get-Base
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('dendra-install-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host "Downloading Dendra from $base ..."
        $zip = Join-Path $tmp $Asset
        $sumsFile = Join-Path $tmp $Sums
        Get-File $base $Asset $zip
        Get-File $base $Sums $sumsFile

        $expected = $null
        foreach ($line in [IO.File]::ReadAllLines($sumsFile)) {
            $parts = $line.Trim() -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $Asset) { $expected = $parts[0].ToLowerInvariant() }
        }
        if (-not $expected) { throw "$Sums has no line for $Asset." }
        $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "SHA-256 mismatch for $Asset (expected $expected, got $actual). Nothing was installed."
        }
        Write-Host "SHA-256 OK: $actual"

        $unpacked = Join-Path $tmp 'unpacked'
        # .NET's ZipFile, not Expand-Archive: the Microsoft.PowerShell.Archive module does not load when Windows has
        # no resources for the UI language (seen in Windows Sandbox on a Korean Windows: en-US UI, ko-KR files).
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $unpacked)
        $dndr = Join-Path $unpacked 'dndr.exe'
        if (-not (Test-Path -LiteralPath $dndr -PathType Leaf)) { throw "dndr.exe is missing in $Asset." }
        & $dndr setup install
        if ($LASTEXITCODE -ne 0) { throw "dndr setup install failed (exit code $LASTEXITCODE)." }
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
