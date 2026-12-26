# Builds the Dendra release bundle for Windows locally. It does not upload anything.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1 [-OutDir <folder>] [-Linux]
#
# Output (default <repo>\dist):
#   dendra-windows-x86_64.zip   dndr.exe, the windowless launcher dendra.exe, LICENSE, THIRD-PARTY-NOTICES.md
#   dendra-linux-x86_64.tar.gz  with -Linux: dndr, LICENSE, THIRD-PARTY-NOTICES.md, built in Docker (scripts/package-linux.sh)
#   install.ps1, install.sh     one-line installers (uploaded with the release)
#   SHA256SUMS                  SHA-256 of the files above, in `sha256sum -c` format (<hex>  <name>, LF)
#
# The Windows build folder is CARGO_TARGET_DIR if set, otherwise <repo>\target.
# The Windows executables link the C runtime statically (+crt-static). A clean Windows has no VCRUNTIME140.dll
# (Visual C++ Redistributable): with the default dynamic runtime dndr.exe did not start in Windows Sandbox
# (0xC0000135). The script fails if a packaged .exe still names vcruntime140.dll.
# -Linux needs Docker and the image -LinuxImage (default rust:1.100.1). The repository is mounted read-only and the
# Linux build folder stays inside the container (removed with it). The script prints which glibc the binary needs.
# Pure ASCII on purpose: Windows PowerShell 5.1 reads BOM-less files with the legacy code page.
[CmdletBinding()]
param(
    [string]$OutDir,
    [switch]$Linux,
    [string]$LinuxImage = 'rust:1.100.1'
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $repo 'dist' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
$asset = 'dendra-windows-x86_64.zip'
$linuxAsset = 'dendra-linux-x86_64.tar.gz'

# The bundle name says x86_64 MSVC; make sure that is what we build.
$hostLine = (& rustc -vV | Select-String '^host: ').Line
if ($hostLine -ne 'host: x86_64-pc-windows-msvc') {
    throw "unexpected rustc host: $hostLine (expected x86_64-pc-windows-msvc)"
}

if ($env:RUSTFLAGS -or $env:CARGO_ENCODED_RUSTFLAGS) {
    throw 'RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS is set; it would replace the static C runtime flag. Unset it first.'
}
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
Push-Location $repo
try {
    & cargo build --release --locked -p dndr --bins
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$release = Join-Path $target 'release'
$files = @(
    @{ From = (Join-Path $release 'dndr.exe'); Name = 'dndr.exe' },
    @{ From = (Join-Path $release 'dendra.exe'); Name = 'dendra.exe' },
    @{ From = (Join-Path $repo 'LICENSE'); Name = 'LICENSE' },
    @{ From = (Join-Path $repo 'THIRD-PARTY-NOTICES.md'); Name = 'THIRD-PARTY-NOTICES.md' }
)

# No dependency on the Visual C++ Redistributable (see above).
foreach ($exe in 'dndr.exe', 'dendra.exe') {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $release $exe))
    if ([Text.Encoding]::ASCII.GetString($bytes).ToLowerInvariant().Contains('vcruntime140')) {
        throw "$exe still imports VCRUNTIME140.dll (static C runtime flag not applied)"
    }
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$stage = Join-Path $OutDir 'dendra-windows-x86_64'
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null
foreach ($f in $files) {
    Copy-Item -LiteralPath $f.From -Destination (Join-Path $stage $f.Name)
}

$zip = Join-Path $OutDir $asset
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
# Files sit at the top of the zip (no folder).
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal
Remove-Item -LiteralPath $stage -Recurse -Force

$linuxTar = Join-Path $OutDir $linuxAsset
if (Test-Path -LiteralPath $linuxTar) { Remove-Item -LiteralPath $linuxTar -Force }
if ($Linux) {
    # The binary tarball never passes through a PowerShell pipe (Windows PowerShell 5.1 would treat it as text);
    # the container writes it straight into the mounted output folder.
    $outFull = (Resolve-Path -LiteralPath $OutDir).Path
    & docker run --rm --init -e CARGO_BUILD_JOBS -v "${repo}:/src:ro" -v "${outFull}:/out" $LinuxImage sh /src/scripts/package-linux.sh
    if ($LASTEXITCODE -ne 0) { throw "Linux build in Docker failed ($LASTEXITCODE)" }
    if (-not (Test-Path -LiteralPath $linuxTar -PathType Leaf)) { throw "missing $linuxTar" }
}

foreach ($s in 'install.ps1', 'install.sh') {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $s) -Destination (Join-Path $OutDir $s) -Force
}

# SHA256SUMS: lowercase hex, two spaces, name, LF. UTF-8 without BOM.
$names = @($asset)
if ($Linux) { $names += $linuxAsset }
$names += @('install.ps1', 'install.sh')
$lines = foreach ($n in $names) {
    $h = (Get-FileHash -LiteralPath (Join-Path $OutDir $n) -Algorithm SHA256).Hash.ToLowerInvariant()
    "$h  $n"
}
$sums = Join-Path $OutDir 'SHA256SUMS'
[IO.File]::WriteAllText($sums, (($lines -join "`n") + "`n"), (New-Object Text.UTF8Encoding($false)))

# Read it back and verify.
foreach ($line in [IO.File]::ReadAllLines($sums)) {
    $hash, $name = $line -split '  ', 2
    $actual = (Get-FileHash -LiteralPath (Join-Path $OutDir $name) -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $hash) { throw "checksum mismatch: $name" }
}

Write-Host "Packaged into $OutDir"
foreach ($f in $files) {
    $p = Join-Path $release $f.Name
    if ($f.Name -like '*.exe') {
        Write-Host ("  {0,-12} {1,10:N0} bytes" -f $f.Name, (Get-Item -LiteralPath $p).Length)
    }
}
Write-Host ("  {0,-12} {1,10:N0} bytes" -f $asset, (Get-Item -LiteralPath $zip).Length)
if ($Linux) { Write-Host ("  {0,-12} {1,10:N0} bytes" -f $linuxAsset, (Get-Item -LiteralPath $linuxTar).Length) }
Get-Content -LiteralPath $sums | ForEach-Object { Write-Host "  $_" }
