# Prepares the Windows Sandbox hand test for Dendra. It does not upload or install anything on this PC.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\sandbox\prepare.ps1 [-OutDir <folder>] [-Rebuild] [-AutoCheck]
#
# 1. Uses the release bundle in <repo>\dist (dendra-windows-x86_64.zip, SHA256SUMS, install.ps1). If it is missing
#    (or with -Rebuild) it runs scripts\package.ps1 first. The zip is checked against SHA256SUMS.
# 2. Fills <OutDir> (default <repo>\dist\sandbox):
#      bundle\     zip, SHA256SUMS, install.ps1 and logon.ps1. Mapped READ-ONLY into the sandbox at C:\DendraTest\bundle
#      results\    the only folder the sandbox can write (C:\DendraTest\results); each run adds a <time>\ folder
#      Dendra-hand-test.wsb     double-click this: 4096 MB memory, no vGPU, network on (Claude Code install and
#                               login need it), the two folders above, and a logon command that installs Dendra so
#                               a Dendra shortcut is on the sandbox desktop
#    With -AutoCheck it writes Dendra-auto-check.wsb instead and runs it: the same sandbox, but logon.ps1 -AutoCheck
#    checks the install, starts Dendra without a browser, reads the web screen, installs git and Claude Code through
#    Dendra (no login), makes a knowledge repository and a first card (no model call), uninstalls and looks for
#    leftovers. This script waits for the results (at most -TimeoutMinutes), prints them, closes the sandbox and
#    fails if a problem was found. Only one Windows Sandbox can run at a time; it refuses to start if one is open.
# Old results\ folders are left alone. Everything in Windows Sandbox is thrown away when its window is closed.
#
# Pure ASCII on purpose (Windows PowerShell 5.1 reads BOM-less files with the legacy code page). The .wsb file is
# written as ASCII, or UTF-8 with BOM when a path has non-ASCII characters.
[CmdletBinding()]
param(
    [string]$OutDir,
    [switch]$Rebuild,
    [switch]$AutoCheck,
    [int]$TimeoutMinutes = 30
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$dist = Join-Path $repo 'dist'
if (-not $OutDir) { $OutDir = Join-Path $dist 'sandbox' }
$asset = 'dendra-windows-x86_64.zip'
$need = @($asset, 'SHA256SUMS', 'install.ps1')

if (-not (Test-Path -LiteralPath (Join-Path $env:SystemRoot 'System32\WindowsSandbox.exe'))) {
    throw 'Windows Sandbox is not turned on on this PC (Windows features: "Windows Sandbox", then restart).'
}

$missing = @($need | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dist $_) -PathType Leaf) })
if ($Rebuild -or $missing.Count -gt 0) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $repo 'scripts\package.ps1') -OutDir $dist
    if ($LASTEXITCODE -ne 0) { throw "package.ps1 failed ($LASTEXITCODE)" }
} else {
    Write-Host "Reusing the bundle in $dist (use -Rebuild to build it again)."
}

# The zip must match SHA256SUMS before it goes into the sandbox (install.ps1 checks it again inside).
$expected = $null
foreach ($line in [IO.File]::ReadAllLines((Join-Path $dist 'SHA256SUMS'))) {
    $parts = $line.Trim() -split '\s+', 2
    if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $asset) { $expected = $parts[0].ToLowerInvariant() }
}
$actual = (Get-FileHash -LiteralPath (Join-Path $dist $asset) -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $expected) { throw "SHA-256 mismatch for $asset in $dist. Run with -Rebuild." }

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$bundle = Join-Path $OutDir 'bundle'
$results = Join-Path $OutDir 'results'
if (Test-Path -LiteralPath $bundle) { Remove-Item -LiteralPath $bundle -Recurse -Force }
New-Item -ItemType Directory -Path $bundle | Out-Null
New-Item -ItemType Directory -Force -Path $results | Out-Null
foreach ($n in $need) { Copy-Item -LiteralPath (Join-Path $dist $n) -Destination (Join-Path $bundle $n) }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'logon.ps1') -Destination (Join-Path $bundle 'logon.ps1')

$esc = { param($s) [Security.SecurityElement]::Escape($s) }
$command = 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\DendraTest\bundle\logon.ps1'
$name = 'Dendra-hand-test.wsb'
if ($AutoCheck) {
    $command += ' -AutoCheck'
    $name = 'Dendra-auto-check.wsb'
}
$wsb = @"
<Configuration>
  <MemoryInMB>4096</MemoryInMB>
  <VGpu>Disable</VGpu>
  <Networking>Enable</Networking>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <PrinterRedirection>Disable</PrinterRedirection>
  <MappedFolders>
    <MappedFolder>
      <HostFolder>$(& $esc $bundle)</HostFolder>
      <SandboxFolder>C:\DendraTest\bundle</SandboxFolder>
      <ReadOnly>true</ReadOnly>
    </MappedFolder>
    <MappedFolder>
      <HostFolder>$(& $esc $results)</HostFolder>
      <SandboxFolder>C:\DendraTest\results</SandboxFolder>
      <ReadOnly>false</ReadOnly>
    </MappedFolder>
  </MappedFolders>
  <LogonCommand>
    <Command>$command</Command>
  </LogonCommand>
</Configuration>
"@
$wsb = $wsb -replace "`r`n", "`n"
$ascii = -not ($wsb -match '[^\x00-\x7F]')
$enc = if ($ascii) { New-Object Text.ASCIIEncoding } else { New-Object Text.UTF8Encoding($true) }
$wsbPath = Join-Path $OutDir $name
[IO.File]::WriteAllText($wsbPath, $wsb, $enc)

Write-Host "Ready: $wsbPath"
Write-Host "  bundle (read-only in the sandbox): $bundle"
Write-Host "  results (written by the sandbox):  $results"
if (-not $AutoCheck) { return }

function Get-Sandbox { @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'WindowsSandbox*' }) }
if (@(Get-Sandbox).Count -gt 0) { throw 'A Windows Sandbox is already open (only one can run at a time). Close it first.' }
$before = @(Get-ChildItem -LiteralPath $results -Directory | ForEach-Object { $_.Name })
$clock = [Diagnostics.Stopwatch]::StartNew()
Start-Process -FilePath $wsbPath
$run = $null
try {
    while ($clock.Elapsed.TotalMinutes -lt $TimeoutMinutes) {
        Start-Sleep -Seconds 5
        $run = Get-ChildItem -LiteralPath $results -Directory |
            Where-Object { $before -notcontains $_.Name -and (Test-Path -LiteralPath (Join-Path $_.FullName 'done')) } |
            Select-Object -First 1
        if ($run) { break }
    }
} finally {
    # This script opened the sandbox (none was open before), so it closes it. Everything inside is thrown away.
    Get-Sandbox | Stop-Process -Force -ErrorAction SilentlyContinue
}
if (-not $run) { throw ("No result after {0} minutes. Look in {1}" -f $TimeoutMinutes, $results) }
Write-Host ("Sandbox finished in {0:N0}s (start to results). Results: {1}" -f $clock.Elapsed.TotalSeconds, $run.FullName)
$summary = [IO.File]::ReadAllLines((Join-Path $run.FullName 'summary.txt'), [Text.Encoding]::UTF8)
$summary | ForEach-Object { Write-Host $_ }
if ($summary | Where-Object { $_ -match 'PROBLEM:' }) { throw 'The auto check found problems (see above).' }
