# Windows Sandbox logon script for the Dendra hand test. Runs INSIDE the sandbox only.
#
# prepare.ps1 copies this file into the read-only bundle folder and the .wsb runs it at logon:
#   powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\DendraTest\bundle\logon.ps1 [-AutoCheck]
#
# Every run:
#   1. If winget is missing (Windows Sandbox has no App Installer), installs it the way Microsoft documents for
#      Windows Sandbox (WinGet PowerShell module + Repair-WinGetPackageManager). An ordinary PC already has winget,
#      and Dendra's setup screen installs git with it. This runs in its own PowerShell process: the
#      modules it loads must not leak into the Dendra install.
#   2. Installs Dendra like a person pasting the one-line command into a new PowerShell window: a fresh process
#      at the sandbox's default execution policy runs the text of install.ps1 through Invoke-Expression, with
#      DENDRA_INSTALL_BASE pointing at the bundle folder instead of a release download.
#   3. Writes what it saw to C:\DendraTest\results\<time>\ (summary.txt, install.log, ...): installed files,
#      shortcuts, the uninstall entry, how long it took, errors.
#   4. Shows a message box that the PC is ready (not with -AutoCheck).
# -AutoCheck (developer check, no person needed) additionally starts Dendra without a browser
# (DENDRA_BROWSER=none), reads the web screen and its setup list, installs git and Claude Code through Dendra's own
# setup API (no login), makes a knowledge repository and a first card through the web screen's requests (no model
# call), uninstalls Dendra and checks nothing is left. prepare.ps1 -AutoCheck reads the results and closes the sandbox.
#
# Saved as UTF-8 with BOM: the message box text is Korean and Windows PowerShell 5.1 reads BOM-less files with
# the legacy code page.
[CmdletBinding()]
param(
    [string]$Bundle = 'C:\DendraTest\bundle',
    [string]$Results = 'C:\DendraTest\results',
    [switch]$AutoCheck
)

Set-StrictMode -Version 3.0
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$clock = [Diagnostics.Stopwatch]::StartNew()
$run = Join-Path $Results (Get-Date -Format 'yyyyMMdd-HHmmss')
New-Item -ItemType Directory -Force -Path $run | Out-Null
$summary = Join-Path $run 'summary.txt'
$problems = New-Object Collections.Generic.List[string]

function Write-Line([string]$Text) {
    $line = ('[{0,6:N1}s] {1}' -f $clock.Elapsed.TotalSeconds, $Text)
    [IO.File]::AppendAllText($summary, $line + "`n", (New-Object Text.UTF8Encoding($false)))
}

function Add-Problem([string]$Text) {
    $problems.Add($Text)
    Write-Line "PROBLEM: $Text"
}

function Save-Text([string]$Name, [string]$Text) {
    [IO.File]::WriteAllText((Join-Path $run $Name), $Text, (New-Object Text.UTF8Encoding($false)))
}

function Find-Winget {
    $alias = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\winget.exe'
    if (Test-Path -LiteralPath $alias) { return $alias }
    $c = Get-Command winget.exe -ErrorAction SilentlyContinue
    if ($c) { return $c.Source }
    return $null
}

# Raw HTTP to the local web screen (127.0.0.1 only). Invoke-WebRequest in 5.1 does not let us set Cookie freely.
function Invoke-Raw([int]$Port, [string]$Method, [string]$Path, [string[]]$Headers, [string]$Body) {
    $client = New-Object Net.Sockets.TcpClient('127.0.0.1', $Port)
    try {
        $stream = $client.GetStream()
        $stream.ReadTimeout = 30000
        $bodyBytes = [byte[]]@()
        if ($Body) { $bodyBytes = [Text.Encoding]::UTF8.GetBytes($Body) }
        $head = "$Method $Path HTTP/1.1`r`nHost: 127.0.0.1:$Port`r`nConnection: close`r`n"
        foreach ($h in $Headers) { if ($h) { $head += "$h`r`n" } }
        if ($Method -ne 'GET') { $head += "Content-Type: application/json`r`nContent-Length: $($bodyBytes.Length)`r`n" }
        $head += "`r`n"
        $hb = [Text.Encoding]::ASCII.GetBytes($head)
        $stream.Write($hb, 0, $hb.Length)
        if ($bodyBytes.Length -gt 0) { $stream.Write($bodyBytes, 0, $bodyBytes.Length) }
        $ms = New-Object IO.MemoryStream
        $stream.CopyTo($ms)
        $all = [Text.Encoding]::UTF8.GetString($ms.ToArray())
    } finally {
        $client.Close()
    }
    $i = $all.IndexOf("`r`n`r`n")
    if ($i -lt 0) { throw "bad HTTP answer for $Path" }
    $headText = $all.Substring(0, $i)
    [pscustomobject]@{
        Status = [int]($headText.Split(' ')[1])
        Head   = $headText
        Body   = $all.Substring($i + 4)
    }
}

# Runs a script block's text in a new Windows PowerShell process and returns its exit code; output goes to $Log.
function Invoke-Child([string]$Code, [string]$Log, [switch]$Bypass) {
    $pre = '[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false); $ProgressPreference = ''SilentlyContinue''; '
    $enc = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($pre + $Code))
    $argv = @('-NoProfile', '-NonInteractive')
    if ($Bypass) { $argv += @('-ExecutionPolicy', 'Bypass') }
    $argv += @('-EncodedCommand', $enc)
    $exe = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $ErrorActionPreference = 'Continue'
    # This process was started with -ExecutionPolicy Bypass, which children inherit through this variable.
    # Without -Bypass the child should see the sandbox's own default, like a new PowerShell window.
    $inherited = $env:PSExecutionPolicyPreference
    if (-not $Bypass) { Remove-Item Env:\PSExecutionPolicyPreference -ErrorAction SilentlyContinue }
    try {
        $out = & $exe @argv 2>&1 | Out-String
        $code = $LASTEXITCODE
    } finally {
        if ($inherited) { $env:PSExecutionPolicyPreference = $inherited }
    }
    Save-Text $Log $out
    return $code
}

function Install-Winget {
    $w = Find-Winget
    if ($w) {
        Write-Line "winget: already there ($w)"
        return
    }
    Write-Line 'winget: missing, installing it (Microsoft.WinGet.Client + Repair-WinGetPackageManager)'
    $t = [Diagnostics.Stopwatch]::StartNew()
    $code = @'
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
for ($try = 1; $try -le 3; $try++) {
    try {
        Install-PackageProvider -Name NuGet -MinimumVersion 2.8.5.201 -Force -Scope CurrentUser | Out-Null
        Install-Module -Name Microsoft.WinGet.Client -Force -Scope CurrentUser -Repository PSGallery -AllowClobber | Out-Null
        Import-Module Microsoft.WinGet.Client
        Repair-WinGetPackageManager -Latest -Force | Out-Null
        exit 0
    } catch {
        Write-Output "try ${try}: $($_.Exception.Message)"
        Start-Sleep -Seconds 10
    }
}
exit 1
'@
    Invoke-Child $code 'winget.log' -Bypass | Out-Null
    $w = Find-Winget
    if ($w) {
        $ver = (& $w --version) 2>&1 | Out-String
        Write-Line ("winget: installed in {0:N0}s, {1} ({2})" -f $t.Elapsed.TotalSeconds, $ver.Trim(), $w)
    } else {
        Add-Problem ("winget could not be installed ({0:N0}s). Dendra's git install button will fail. See winget.log" -f $t.Elapsed.TotalSeconds)
    }
}

function Install-Dendra {
    $t = [Diagnostics.Stopwatch]::StartNew()
    $file = Join-Path $Bundle 'install.ps1'
    $code = "Write-Output ('execution policy: ' + (Get-ExecutionPolicy)); `$env:DENDRA_INSTALL_BASE = '$Bundle'; [IO.File]::ReadAllText('$file') | Invoke-Expression"
    $exit = Invoke-Child $code 'install.log'
    Write-Line ([IO.File]::ReadAllLines((Join-Path $run 'install.log')) | Select-Object -First 1)
    if ($exit -eq 0) {
        Write-Line ("install.ps1 (irm | iex style): done in {0:N1}s" -f $t.Elapsed.TotalSeconds)
    } else {
        Add-Problem ("install.ps1 (irm | iex style) failed with exit code {0} after {1:N1}s, see install.log" -f $exit, $t.Elapsed.TotalSeconds)
        try {
            Import-Module Microsoft.PowerShell.Archive -ErrorAction Stop
            Write-Line 'diagnosis: Microsoft.PowerShell.Archive loads in the logon process'
        } catch {
            Save-Text 'archive-module.log' ($_.Exception.ToString())
            Write-Line "diagnosis: Microsoft.PowerShell.Archive does not load here either: $($_.Exception.Message)"
        }
    }
}

function Get-Installed {
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Dendra'
    $r = [ordered]@{ Dir = $dir }
    if (Test-Path -LiteralPath $dir) {
        $r.Files = @(Get-ChildItem -LiteralPath $dir -Force | ForEach-Object { '{0} ({1:N0} bytes)' -f $_.Name, $_.Length })
    } else {
        $r.Files = @()
    }
    $shell = New-Object -ComObject WScript.Shell
    $r.Shortcuts = @()
    foreach ($lnk in @(
            (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Dendra.lnk'),
            (Join-Path ([Environment]::GetFolderPath('Programs')) 'Dendra.lnk'))) {
        if (Test-Path -LiteralPath $lnk) {
            $s = $shell.CreateShortcut($lnk)
            $r.Shortcuts += "$lnk -> $($s.TargetPath) $($s.Arguments) (icon $($s.IconLocation), start in $($s.WorkingDirectory))"
        }
    }
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Dendra'
    $r.Uninstall = @()
    if (Test-Path $key) {
        $p = Get-ItemProperty $key
        foreach ($n in 'DisplayName', 'DisplayVersion', 'Publisher', 'DisplayIcon', 'InstallLocation', 'UninstallString', 'QuietUninstallString', 'EstimatedSize') {
            if ($p.PSObject.Properties[$n]) { $r.Uninstall += "$n = $($p.$n)" }
        }
    }
    [pscustomobject]$r
}

function Write-Installed($i) {
    Write-Line "install folder: $($i.Dir)"
    foreach ($f in $i.Files) { Write-Line "  file: $f" }
    foreach ($s in $i.Shortcuts) { Write-Line "  shortcut: $s" }
    foreach ($u in $i.Uninstall) { Write-Line "  uninstall entry: $u" }
    if ($i.Files.Count -lt 3) { Add-Problem 'install folder does not have dndr.exe, dendra.exe and LICENSE' }
    if ($i.Shortcuts.Count -ne 2) { Add-Problem "expected 2 shortcuts (Desktop, Start Menu), found $($i.Shortcuts.Count)" }
    if ($i.Uninstall.Count -eq 0) { Add-Problem 'no uninstall entry (Apps & features)' }
}

# ---- auto check only -------------------------------------------------------------------------------------------

function Get-Session([string]$Dndr) {
    $ErrorActionPreference = 'Continue'  # dndr may write notes to stderr; only its stdout (the address) is used
    $env:DENDRA_BROWSER = 'none'
    try {
        $url = [string](& $Dndr 2>$null | Where-Object { $_ -match '^http' } | Select-Object -Last 1)
    } finally {
        Remove-Item Env:\DENDRA_BROWSER -ErrorAction SilentlyContinue
    }
    if ($url -notmatch '^http://127\.0\.0\.1:(\d+)/\?t=(\S+)$') { throw "dndr did not print a web address: $url" }
    $port = [int]$Matches[1]
    $page = Invoke-Raw $port 'GET' "/?t=$($Matches[2])" @('Sec-Fetch-Site: none') $null
    if ($page.Status -ne 200) { throw "web page answered $($page.Status)" }
    $cookie = ($page.Head -split "`r`n" | Where-Object { $_ -like 'Set-Cookie: *' } | Select-Object -First 1)
    if (-not $cookie) { throw 'web page set no cookie' }
    $cookie = $cookie.Substring(12).Split(';')[0]
    if ($page.Body -notmatch '<meta name="dndr-key" content="([0-9a-f]{64})"') { throw 'web page has no window key' }
    [pscustomobject]@{
        Port    = $port
        Shown   = $url.Split('?')[0]
        Bytes   = $page.Body.Length
        Headers = @("Cookie: $cookie", "X-Dendra-Key: $($Matches[1])")
    }
}

# The setup list is checked in the background; ask again until `checking` is false (at most 2 minutes).
function Get-Setup($S, [string]$Name) {
    $path = '/api/setup?fresh=1'
    for ($i = 0; $i -lt 60; $i++) {
        $r = Invoke-Raw $S.Port 'GET' $path $S.Headers $null
        if ($r.Status -ne 200) { Add-Problem "GET /api/setup answered $($r.Status)"; return $null }
        $v = $r.Body | ConvertFrom-Json
        if (-not $v.checking) { Save-Text $Name $r.Body; return $v }
        $path = '/api/setup'
        Start-Sleep -Seconds 2
    }
    Save-Text $Name $r.Body
    Add-Problem 'setup list still checking after 2 minutes'
    $v
}

function Write-SetupList($Setup, [string]$When) {
    if (-not $Setup) { return }
    foreach ($it in @($Setup.items)) {
        $ver = if ($it.version) { " ($($it.version))" } else { '' }
        Write-Line "  setup list ($When): $($it.id) = $($it.state)$ver"
    }
}

function Invoke-SetupInstall($S, [string]$Tool, [int]$LimitSeconds) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    $origin = "Origin: http://127.0.0.1:$($S.Port)"
    $r = Invoke-Raw $S.Port 'POST' '/api/setup/run' ($S.Headers + $origin + 'Sec-Fetch-Site: same-origin') ('{"tool":"' + $Tool + '","action":"install"}')
    if ($r.Status -lt 200 -or $r.Status -ge 300) { Add-Problem "install $Tool through Dendra: POST answered $($r.Status) $($r.Body)"; return }
    while ($t.Elapsed.TotalSeconds -lt $LimitSeconds) {
        Start-Sleep -Seconds 3
        $setup = (Invoke-Raw $S.Port 'GET' '/api/setup' $S.Headers $null).Body | ConvertFrom-Json
        $job = $setup.job
        if ($job -and $job.tool -eq $Tool -and $job.state -ne 'running') {
            Write-Line ("install $Tool through Dendra: {0} in {1:N0}s: {2}" -f $job.state, $t.Elapsed.TotalSeconds, $job.message)
            if ($job.state -ne 'done') { Add-Problem "install $Tool through Dendra: $($job.state): $($job.message)" }
            return
        }
    }
    Add-Problem "install $Tool through Dendra: still running after $LimitSeconds s"
}

# The first-setup form and a first card, sent the way the web screen sends them (no model is called).
# The folder name has Korean and a space on purpose.
function Invoke-FirstCard($S) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    $write = $S.Headers + "Origin: http://127.0.0.1:$($S.Port)" + 'Sec-Fetch-Site: same-origin'
    $v = (Invoke-Raw $S.Port 'GET' '/api/onboard' $S.Headers $null).Body | ConvertFrom-Json
    if ($v.stage -ne 'start' -or -not $v.PSObject.Properties['first']) { Add-Problem "onboarding: stage $($v.stage), no first form"; return }
    $f = $v.first
    $path = Join-Path ([Environment]::GetFolderPath('MyDocuments')) '시험 회사 지식'
    $body = [ordered]@{ op = 'first'; rev = $v.rev; company = '시험 회사'; line = ''; people_mode = @($f.people_mode)[0].id; person = '시험 대표'; kinds = @(); path = $path }
    if ($f.need_identity) { $body.name = 'Sandbox Test'; $body.email = 'sandbox@example.invalid' }
    $r = Invoke-Raw $S.Port 'POST' '/api/onboard' $write ($body | ConvertTo-Json -Compress)
    Save-Text 'onboard-first.json' $r.Body
    $done = $null
    if ($r.Status -eq 200) { $done = $r.Body | ConvertFrom-Json }
    if (-not $done -or $done.stage -notin @('done', 'connected')) { Add-Problem "onboarding first form: $($r.Status) $($r.Body)"; return }
    Write-Line ("onboarding first form: stage {0} in {1:N1}s, need_identity {2}, folder {3} exists {4}" -f $done.stage, $t.Elapsed.TotalSeconds, $f.need_identity, $path, (Test-Path -LiteralPath (Join-Path $path '.git')))
    $t = [Diagnostics.Stopwatch]::StartNew()
    $card = [ordered]@{ title = '첫 카드 시험'; conditions = @('화면에 보인다') }
    $r = Invoke-Raw $S.Port 'POST' '/api/card/new' $write ($card | ConvertTo-Json -Compress)
    Save-Text 'card-new.json' $r.Body
    if ($r.Status -ne 200) { Add-Problem "first card: $($r.Status) $($r.Body)"; return }
    $cards = Invoke-Raw $S.Port 'GET' '/api/cards' $S.Headers $null
    Save-Text 'cards.json' $cards.Body
    Write-Line ("first card: made in {0:N1}s, card list answered {1}, mentions title: {2}" -f $t.Elapsed.TotalSeconds, $cards.Status, $cards.Body.Contains('첫 카드 시험'))
}

function Invoke-AutoCheck {
    $ErrorActionPreference = 'Continue'  # native commands below write to stderr; failures are checked explicitly
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\Dendra'
    $dendra = Join-Path $dir 'dendra.exe'
    $dndr = Join-Path $dir 'dndr.exe'
    if (-not (Test-Path -LiteralPath $dendra)) { Add-Problem 'no dendra.exe, skipping the start check'; return }

    # The shortcut runs dendra.exe with no arguments. With DENDRA_BROWSER=none it starts the daemon and opens nothing.
    # WaitForExit, not Start-Process -Wait: in Windows PowerShell 5.1 -Wait also waits for every child process,
    # and the daemon keeps running.
    $t = [Diagnostics.Stopwatch]::StartNew()
    $env:DENDRA_BROWSER = 'none'
    try {
        $p = Start-Process -FilePath $dendra -PassThru
        $p.WaitForExit()
    } finally {
        Remove-Item Env:\DENDRA_BROWSER -ErrorAction SilentlyContinue
    }
    Write-Line ("dendra.exe (shortcut target) exit code {0} after {1:N1}s" -f $p.ExitCode, $t.Elapsed.TotalSeconds)
    if ($p.ExitCode -ne 0) { Add-Problem "dendra.exe exit code $($p.ExitCode)" }
    & $dndr --no-start status *> $null
    if ($LASTEXITCODE -eq 0) { Write-Line 'daemon: running after dendra.exe' } else { Add-Problem "daemon not running after dendra.exe (dndr status exit $LASTEXITCODE)" }

    $s = Get-Session $dndr
    Write-Line "web screen: $($s.Shown) answered 200 ($($s.Bytes) chars)"
    $lang = Invoke-Raw $s.Port 'GET' '/api/lang' $s.Headers $null
    Write-Line "web screen language: $($lang.Body)"
    $onb = Invoke-Raw $s.Port 'GET' '/api/onboard' $s.Headers $null
    Save-Text 'onboard.json' $onb.Body
    Write-Line "onboarding (GET /api/onboard): $($onb.Status)"
    Write-SetupList (Get-Setup $s 'setup-before.json') 'before'

    Invoke-SetupInstall $s 'git' 900
    Write-SetupList (Get-Setup $s 'setup-after-git.json') 'after git'
    Invoke-FirstCard $s
    Invoke-SetupInstall $s 'claude' 900
    Write-SetupList (Get-Setup $s 'setup-after-claude.json') 'after claude'

    # Uninstall the way "Apps & features" does (quiet: keeps the data folder), then look for leftovers.
    $t = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $dendra -ArgumentList 'uninstall', '--quiet' -PassThru
    $p.WaitForExit()
    Write-Line ("uninstall --quiet: exit code {0} after {1:N1}s" -f $p.ExitCode, $t.Elapsed.TotalSeconds)
    $left = $null
    for ($i = 0; $i -lt 60; $i++) {
        $left = Get-Installed
        if (-not (Test-Path -LiteralPath $dir) -and $left.Shortcuts.Count -eq 0 -and $left.Uninstall.Count -eq 0) { break }
        Start-Sleep -Seconds 1
    }
    if ((Test-Path -LiteralPath $dir) -or $left.Shortcuts.Count -gt 0 -or $left.Uninstall.Count -gt 0) {
        Add-Problem "left after uninstall: folder=$(Test-Path -LiteralPath $dir) shortcuts=$($left.Shortcuts.Count) entry=$($left.Uninstall.Count)"
    } else {
        Write-Line ("uninstall: install folder, shortcuts and entry gone after {0:N1}s" -f $t.Elapsed.TotalSeconds)
    }
    $data = Join-Path $env:LOCALAPPDATA 'Dendra'
    Write-Line "data folder kept: $(Test-Path -LiteralPath $data) ($data)"
}

# ---- main ------------------------------------------------------------------------------------------------------

try {
    $os = Get-CimInstance Win32_OperatingSystem
    Write-Line "sandbox: $($os.Caption) $($os.Version), user $env:USERNAME, UI language $((Get-UICulture).Name), memory $([math]::Round($os.TotalVisibleMemorySize / 1MB, 1)) GB"
    $edge = Test-Path -LiteralPath "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
    Write-Line "edge: $edge, git: $([bool](Get-Command git.exe -ErrorAction SilentlyContinue)), claude: $([bool](Get-Command claude -ErrorAction SilentlyContinue))"
    Install-Winget
    Install-Dendra
    Write-Installed (Get-Installed)
    if ($AutoCheck) { Invoke-AutoCheck }
} catch {
    Add-Problem "unexpected: $($_.Exception.Message) at $($_.InvocationInfo.PositionMessage)"
}

Write-Line ("total: {0:N1}s, problems: {1}" -f $clock.Elapsed.TotalSeconds, $problems.Count)
Save-Text 'done' ''

if ($AutoCheck) {
    # prepare.ps1 -AutoCheck reads the results and closes the sandbox.
} elseif ($problems.Count -eq 0) {
    (New-Object -ComObject WScript.Shell).Popup("준비됐습니다.`n`n바탕 화면의 Dendra를 두 번 누르고 시간 재기를 시작하세요.", 0, 'Dendra 손시험', 64) | Out-Null
} else {
    (New-Object -ComObject WScript.Shell).Popup("준비하다 막혔습니다.`n`n" + ($problems -join "`n") + "`n`n이 창을 사진으로 찍어 보내 주세요.", 0, 'Dendra 손시험', 48) | Out-Null
}
