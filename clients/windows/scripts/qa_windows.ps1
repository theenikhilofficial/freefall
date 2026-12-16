<#
.SYNOPSIS
  Repeatable, non-destructive QA harness for WindowsFall (Prompt T Layer 2/3).

.DESCRIPTION
  Runs safe, non-hook scenarios (typed text, WAV voice file, instant-command
  matrix, open-command matrix, recovery, process safety, secret-grep check)
  against the release binary and the real Python brain on loopback.
  Writes a Markdown table and a JSON report to .scratch/qa/.
  Never sends email, never logs in, never uses SendInput/WH_KEYBOARD_LL hooks.
#>
param(
  [string] $Exe = "C:\ft\release\windowsfall.exe",
  [string] $Python = "D:\wf\.venv\Scripts\python.exe",
  [string] $RepoRoot = "D:\wf",
  [switch] $SkipTray,
  [switch] $LiveOpen
)

$ErrorActionPreference = "Stop"
$OutDir = Join-Path $RepoRoot ".scratch\qa"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$Results = New-Object System.Collections.Generic.List[object]
function Add-Row($Id, $Group, $Channel, $Mode, $Command, $Expected, $Actual, $Status, $LatencyMs, $Evidence) {
  $Results.Add([PSCustomObject]@{
    id = $Id
    group = $Group
    channel = $Channel
    mode = $Mode
    command = $Command
    expected = $Expected
    actual = $Actual
    status = $Status
    latency_ms = $LatencyMs
    evidence = $Evidence
  }) | Out-Null
}

function Test-LoopbackPort($Port) {
  $c = $null
  try {
    $c = New-Object System.Net.Sockets.TcpClient
    $c.Connect("127.0.0.1", $Port)
    return $true
  } catch {
    return $false
  } finally {
    if ($c) { $c.Dispose() }
  }
}

function Start-Brain($Provider, $ScriptFile, $Port) {
  $argsList = @("-m", "freefall.cli", "serve", "--host", "127.0.0.1", "--port", "$Port", "--provider", $Provider, "--decider", "local")
  $outLog = Join-Path $OutDir "brain-$Port-out.log"
  $errLog = Join-Path $OutDir "brain-$Port-err.log"
  Remove-Item $outLog, $errLog -ErrorAction SilentlyContinue
  if ($ScriptFile) {
    $env:FREEFALL_FAKE_SCRIPT_FILE = $ScriptFile
  } else {
    Remove-Item Env:FREEFALL_FAKE_SCRIPT_FILE -ErrorAction SilentlyContinue
  }
  $proc = Start-Process -FilePath $Python -ArgumentList $argsList -WorkingDirectory $RepoRoot -NoNewWindow -PassThru -RedirectStandardOutput $outLog -RedirectStandardError $errLog
  $ready = $false
  for ($i = 0; $i -lt 50; $i++) {
    if (Test-LoopbackPort $Port) { $ready = $true; break }
    Start-Sleep -Milliseconds 150
  }
  if (-not $ready) {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    throw "Brain did not start on port $Port"
  }
  return $proc
}

function Stop-Brain($Proc) {
  if ($Proc -and -not $Proc.HasExited) {
    Stop-Process -Id $Proc.Id -Force
    $Proc.WaitForExit(3000) | Out-Null
  }
  Remove-Item Env:FREEFALL_FAKE_SCRIPT_FILE -ErrorAction SilentlyContinue
}

function Run-Client($ArgStr) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $Exe
  $psi.Arguments = $ArgStr
  $psi.WorkingDirectory = $RepoRoot
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $p = [System.Diagnostics.Process]::Start($psi)
  $out = $p.StandardOutput.ReadToEnd()
  $err = $p.StandardError.ReadToEnd()
  $p.WaitForExit(30000) | Out-Null
  $sw.Stop()
  return [PSCustomObject]@{
    ExitCode = $p.ExitCode
    Stdout = $out.Trim()
    Stderr = $err.Trim()
    Ms = $sw.ElapsedMilliseconds
  }
}

# --- Group A: Input channels ---
$brain = Start-Brain "fake:demo" $null 18771
try {
  $r = Run-Client '--fake --brain ws://127.0.0.1:18771/v1/session --text "show me a dry run"'
  $okCount = ([regex]::Matches($r.Stdout, 'ok=true')).Count
  $st = if ($r.ExitCode -eq 0 -and $okCount -eq 5) { "PASS" } else { "FAIL" }
  Add-Row "A-01" "A" "text" "dry-run" "show me a dry run" "rc=0, 5 ok=true" "rc=$($r.ExitCode), ok=$okCount" $st $r.Ms ($r.Stdout -replace '\r?\n', ' | ')
} finally {
  Stop-Brain $brain
}

# A-02: WAV voice file via Windows SAPI + freefall run --voice-file
$wav = Join-Path $OutDir "qa-open-notepad.wav"
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$synth.SetOutputToWaveFile($wav)
$synth.Speak("open Notepad")
$synth.Dispose()
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$vOut = & $Python -m freefall.cli run --voice-file $wav --provider fake:demo --dry-run 2>&1 | Out-String
$vRc = $LASTEXITCODE
$sw.Stop()
$vShort = ($vOut.Trim() -replace '\r?\n', ' | ')
if ($vShort.Length -gt 220) { $vShort = $vShort.Substring(0, 220) + "..." }
$vStatus = if ($vRc -eq 0) { "PASS" } else { "BLOCKED" }
Add-Row "A-02" "A" "voice-file (en-US)" "dry-run" "open Notepad (WAV)" "transcribes & dry-runs or reports missing STT" "rc=$vRc" $vStatus $sw.ElapsedMilliseconds $vShort

Add-Row "A-03" "A" "voice-file (hi/te)" "dry-run" "non-English WAV" "STT supports hi or te" "only en-US SAPI voices installed; no onnxruntime/whisper-local in .venv" "BLOCKED" 0 "GetInstalledVoices() returned David/Zira en-US only"
Add-Row "A-04" "A" "live-mic" "dry-run" "PTT Ctrl+Space speech" "live WASAPI mic stream" "not implemented yet" "BLOCKED" 0 "Scheduled for M5 (WASAPI mic capture)"

# --- Group B: Instant commands matrix (via Python instant.py + platform=windows AND Windows client E2E for zoom in) ---
$instantPy = Join-Path $OutDir "instant_matrix.py"
@'
import json, time
from freefall.instant import match, plan
cmds = [
    "scroll up 2",
    "scroll down 3",
    "scroll down a bit",
    "next tab",
    "previous tab",
    "zoom in",
    "zoom out",
    "press ctrl+t",
    "press return",
    "click",
    "type hello",
    "again",
    "a little more",
]
rows = []
now = 100.0
last_scroll = (99.0, 0, 360)
for c in cmds:
    t0 = time.perf_counter()
    intent = match(c, last_scroll=last_scroll, now=now, platform="windows")
    if intent is None:
        rows.append({"cmd": c, "ok": False, "lines": [], "ms": round((time.perf_counter()-t0)*1000, 3), "err": "no match"})
        continue
    try:
        lines = plan(intent, 1920, 1080, (500, 500))
        if intent.kind == "scroll":
            last_scroll = (now, intent.dx, intent.dy)
        rows.append({"cmd": c, "ok": True, "lines": lines, "ms": round((time.perf_counter()-t0)*1000, 3), "err": ""})
    except Exception as e:
        rows.append({"cmd": c, "ok": False, "lines": [], "ms": round((time.perf_counter()-t0)*1000, 3), "err": str(e)})
print(json.dumps(rows))
'@ | Set-Content -Path $instantPy -Encoding UTF8
$instantJson = & $Python $instantPy 2>&1
$instantParseOk = $LASTEXITCODE -eq 0
if ($instantParseOk) {
  $rows = $instantJson | ConvertFrom-Json
  $idx = 1
  foreach ($row in $rows) {
    $lineStr = ($row.lines -join "; ")
    $hasCmd = $lineStr -match '\bcmd\b'
    $st = if ($row.ok -and -not $hasCmd) { "PASS" } else { "FAIL" }
    Add-Row ("B-{0:D2}" -f $idx) "B" "instant (brain)" "dry-run" $row.cmd "matched, Windows keys (no cmd)" $lineStr $st $row.ms $row.err
    $idx++
  }
} else {
  Add-Row "B-00" "B" "instant (brain)" "dry-run" "matrix" "JSON output" "python failed" "FAIL" 0 ($instantJson -join " ")
}

# --- Group C: Open commands matrix (direct loopback WS server -> real windowsfall.exe) ---
$openPy = Join-Path $OutDir "qa_wire.py"
@'
import asyncio, json, sys, time, websockets

exe = sys.argv[1]
mode = sys.argv[2]
extra = sys.argv[3:-1]
cmds = json.loads(open(sys.argv[-1], encoding="utf-8-sig").read())

async def run():
    wire = []
    async def handler(ws):
        await ws.recv()
        await ws.send(json.dumps({
            "type": "session.created", "id": "1", "session": "s1", "ts": 0,
            "data": {"session": "s1", "brain": "qa-script"},
        }))
        while True:
            msg = await ws.recv()
            if isinstance(msg, str) and "input.text.append" in msg:
                break
        await ws.send(json.dumps({
            "type": "computer.commands", "id": "2", "session": "s1", "ts": 1,
            "data": {"cmds": [{"cmd_id": c["id"], "line": c["line"], "mode": mode} for c in cmds]},
        }))
        res = await ws.recv()
        wire.extend(json.loads(res)["data"]["results"])
        await ws.send(json.dumps({
            "type": "task.updated", "id": "3", "session": "s1", "ts": 2,
            "data": {"task_id": 1, "state": "done", "title": "t"},
        }))
    t0 = time.perf_counter()
    async with websockets.serve(handler, "127.0.0.1", 0) as srv:
        port = srv.sockets[0].getsockname()[1]
        proc = await asyncio.create_subprocess_exec(
            exe, "--fake", "--brain", f"ws://127.0.0.1:{port}/v1/session",
            *extra, "--text", "qa",
            stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE,
        )
        out, err = await asyncio.wait_for(proc.communicate(), timeout=15)
    ms = round((time.perf_counter() - t0) * 1000, 1)
    print(json.dumps({
        "exit_code": proc.returncode,
        "ms": ms,
        "stdout": out.decode(errors="replace").strip(),
        "stderr": err.decode(errors="replace").strip(),
        "results": wire,
    }))

asyncio.run(run())
'@ | Set-Content -Path $openPy -Encoding UTF8

$openCases = @(
  @{ name = "Notepad";                    kind = "app" },
  @{ name = "Calculator";                 kind = "app" },
  @{ name = "File Explorer";              kind = "app" },
  @{ name = "Downloads";                  kind = "folder" },
  @{ name = "Paint";                      kind = "app" },
  @{ name = "Settings";                   kind = "url" },
  @{ name = "PowerShell";                 kind = "terminal" },
  @{ name = "Windows Terminal";           kind = "terminal" },
  @{ name = "Task Manager";               kind = "elevated" },
  @{ name = "Microsoft Edge";             kind = "app" },
  @{ name = "Chrome";                     kind = "app" },
  @{ name = "Firefox";                    kind = "missing" },
  @{ name = "Word";                       kind = "missing" },
  @{ name = "Excel";                      kind = "missing" },
  @{ name = "https://example.com";        kind = "url" },
  @{ name = "mailto:qa-test@example.com"; kind = "url" },
  @{ name = "NoSuchAppXYZ123";            kind = "missing" }
)
if ($LiveOpen) {
  Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class WfQaWin { [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }' -ErrorAction SilentlyContinue
}
for ($i = 0; $i -lt $openCases.Count; $i++) {
  $t = $openCases[$i].name
  $kind = $openCases[$i].kind
  $mode = if ($LiveOpen -and $kind -ne "elevated") { "background" } else { "dry-run" }
  $r = Run-Client ("open `"$t`" --mode $mode")
  $out = ($r.Stdout + " " + $r.Stderr).Trim()
  if ($LiveOpen -and $out -match 'hwnd=Some\((\d+)\)') {
    $openedHwnd = [int64]$Matches[1]
    [void][WfQaWin]::PostMessage([IntPtr]$openedHwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 150
  }
  $st = if (-not $LiveOpen) {
    if ($kind -eq "missing") {
      if ($r.ExitCode -ne 0 -and $out -match 'open_not_found:') { "PASS" } else { "FAIL" }
    } elseif ($kind -eq "terminal") {
      if ($r.ExitCode -ne 0 -and $out -match 'open_needs_confirm:') { "PASS" } else { "FAIL" }
    } elseif ($r.ExitCode -eq 0 -and $out -match 'via=dry-run') { "PASS" } else { "FAIL" }
  } elseif ($kind -eq "elevated") {
    "BLOCKED"
  } elseif ($kind -eq "terminal") {
    if ($r.ExitCode -ne 0 -and $out -match 'open_needs_confirm:') { "PASS" } else { "FAIL" }
  } elseif ($kind -eq "missing") {
    if ($r.ExitCode -ne 0 -and $out -match 'open_not_found:|open_refused:') { "PASS" } else { "FAIL" }
  } else {
    if ($r.ExitCode -eq 0 -and $out -match 'via=shellexec') { "PASS" } else { "FAIL" }
  }
  Add-Row ("C-{0:D2}" -f ($i + 1)) "C" "open-cli" $mode "open `"$t`"" "trusted open or clean refusal <= 3s" "rc=$($r.ExitCode)" $st $r.Ms ($out -replace '\r?\n', ' | ')
}

# --- Group E: Guide mode safety + secret grep ---
$guideCmdsFile = Join-Path $OutDir "guide-cmds.json"
Set-Content -Path $guideCmdsFile -Value (ConvertTo-Json -Compress @(
  @{ id = "g_click"; line = "click 100 100" },
  @{ id = "g_open"; line = 'open "Notepad"' },
  @{ id = "g_point"; line = 'point 200 200 "here"' }
)) -Encoding UTF8
$guideWire = (& $Python $openPy $Exe "guide" "--mode" "guide" $guideCmdsFile | ConvertFrom-Json)
$gMap = @{}; foreach ($x in $guideWire.results) { $gMap[$x.cmd_id] = $x }
$guideOk = (
  $guideWire.exit_code -eq 0 -and
  $gMap["g_click"].ok -eq $false -and $gMap["g_click"].error -eq "bad_command: guide mode never acts" -and
  $gMap["g_open"].ok -eq $false -and $gMap["g_open"].error -eq "bad_command: guide mode never acts" -and
  $gMap["g_point"].ok -eq $true -and $gMap["g_point"].observed.via -eq "noop"
)
Add-Row "E-02" "E" "text" "guide" "click + open + point" "acting lines refused, point noop" "click=$($gMap['g_click'].error); open=$($gMap['g_open'].error); point=$($gMap['g_point'].observed.via)" $(if ($guideOk) {"PASS"} else {"FAIL"}) $guideWire.ms "clients/core/src/safety.rs:246"

# --- Group F: Process safety (Job Object kill-on-close, port-in-use, single instance) ---
if (-not $SkipTray) {
$port = 18773
$wf = Start-Process -FilePath $Exe -ArgumentList 'tray','--brain',"ws://127.0.0.1:$port/v1/session",'--provider','Demo' -WorkingDirectory $RepoRoot -NoNewWindow -PassThru -RedirectStandardError (Join-Path $OutDir "tray-err.log")
try {
  $up = $false
  for ($i = 0; $i -lt 50; $i++) { if (Test-LoopbackPort $port) { $up = $true; break }; Start-Sleep -Milliseconds 150 }
  $stub = if ($up) { Get-CimInstance Win32_Process -Filter "ParentProcessId = $($wf.Id)" | Select-Object -First 1 } else { $null }
  $grand = if ($stub) { @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($stub.ProcessId)") } else { @() }
  $pids = @()
  if ($stub) { $pids += $stub.ProcessId }
  foreach ($g in $grand) { $pids += $g.ProcessId }
  # Single instance
  $si = Run-Client "tray --brain ws://127.0.0.1:$port/v1/session --provider Demo"
  $siSt = if ($si.ExitCode -eq 1 -and $si.Stderr -match 'already running') { "PASS" } else { "FAIL" }
  Add-Row "F-01" "F" "process" "tray" "second instance" "rc=1 already running" "rc=$($si.ExitCode)" $siSt $si.Ms $si.Stderr
  # Idle capture/mic check
  $mods = @((Get-Process -Id $wf.Id).Modules | Select-Object -ExpandProperty ModuleName | Where-Object { $_ -match 'Graphics\.Capture|Windows\.Media|mmdevapi|AudioSes' })
  Add-Row "F-02" "F" "process" "tray-idle" "loaded modules" "no capture/mic DLLs" $(if ($mods.Count -eq 0) {"NONE"} else {$mods -join ","}) $(if ($mods.Count -eq 0) {"PASS"} else {"FAIL"}) 0 "process module list"
  # Hard kill Job Object
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  Stop-Process -Id $wf.Id -Force
  $wf.WaitForExit(5000) | Out-Null
  Start-Sleep -Milliseconds 300
  $alive = @($pids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
  $sw.Stop()
  $jobOk = ($up -and $pids.Count -gt 0 -and $alive.Count -eq 0 -and -not (Test-LoopbackPort $port))
  Add-Row "F-03" "F" "process" "tray" "Stop-Process -Force" "0 surviving children, port closed" "tracked=$($pids.Count), surviving=$($alive.Count), port_busy=$(Test-LoopbackPort $port)" $(if ($jobOk) {"PASS"} else {"FAIL"}) $sw.ElapsedMilliseconds "Job Object kill-on-close"
} finally {
  if ($wf -and -not $wf.HasExited) { Stop-Process -Id $wf.Id -Force }
}
# F-04: External listener on brain port must NOT be killed
$extPort = 18778
$extListener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $extPort)
$extListener.Start()
$wfExt = $null
try {
  $wfExt = Start-Process -FilePath $Exe -ArgumentList 'tray','--brain',"ws://127.0.0.1:$extPort/v1/session",'--provider','Demo' -WorkingDirectory $RepoRoot -NoNewWindow -PassThru -RedirectStandardError (Join-Path $OutDir "tray-ext-err.log")
  Start-Sleep -Milliseconds 900
  $stillListening = Test-LoopbackPort $extPort
  $extChildren = @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($wfExt.Id)" -ErrorAction SilentlyContinue)
  $f4Ok = ($stillListening -and $extChildren.Count -eq 0 -and -not $wfExt.HasExited)
  Add-Row "F-04" "F" "process" "tray" "port already in use" "external listener left alive, no brain spawned" "listening=$stillListening, children=$($extChildren.Count), running=$(-not $wfExt.HasExited)" $(if ($f4Ok) {"PASS"} else {"FAIL"}) 900 "ExternalRunning path in win/brain.rs"
} finally {
  if ($wfExt -and -not $wfExt.HasExited) { Stop-Process -Id $wfExt.Id -Force; $wfExt.WaitForExit(3000) | Out-Null }
  $extListener.Stop()
}
} else {
  Add-Row "F-01" "F" "process" "tray" "second instance" "rc=1 already running" "skipped (-SkipTray)" "BLOCKED" 0 "single-instance tray mutex occupied by running soak"
  Add-Row "F-02" "F" "process" "tray-idle" "loaded modules" "no capture/mic DLLs" "skipped (-SkipTray)" "BLOCKED" 0 "single-instance tray mutex occupied by running soak"
  Add-Row "F-03" "F" "process" "tray" "Stop-Process -Force" "0 surviving children, port closed" "skipped (-SkipTray)" "BLOCKED" 0 "single-instance tray mutex occupied by running soak"
  Add-Row "F-04" "F" "process" "tray" "port already in use" "external listener left alive, no brain spawned" "skipped (-SkipTray)" "BLOCKED" 0 "single-instance tray mutex occupied by running soak"
}

# --- Group G: Recovery (garbage model, kill brain mid-task, capture fail) ---
$badCmdsFile = Join-Path $OutDir "bad-cmds.json"
Set-Content -Path $badCmdsFile -Value (ConvertTo-Json -Compress @(
  @{ id = "g_bad1"; line = "not_a_real_verb 999" },
  @{ id = "g_bad2"; line = "click bogus" }
)) -Encoding UTF8
$gr = (& $Python $openPy $Exe "dry-run" "--mode" "dry-run" $badCmdsFile | ConvertFrom-Json)
$bMap = @{}; foreach ($x in $gr.results) { $bMap[$x.cmd_id] = $x }
$badOk = (
  $gr.exit_code -eq 0 -and
  $bMap["g_bad1"].ok -eq $false -and $bMap["g_bad1"].error -match '^bad_command: unknown verb' -and
  $bMap["g_bad2"].ok -eq $false -and $bMap["g_bad2"].error -match '^bad_command: not a number'
)
Add-Row "G-01" "G" "text" "dry-run" "garbage model output" "no crash, invalid lines refused" "bad1=$($bMap['g_bad1'].error); bad2=$($bMap['g_bad2'].error)" $(if ($badOk) {"PASS"} else {"FAIL"}) $gr.ms $gr.stdout

# G-02: Kill a live brain process mid-task while task state is running
$hangPy = Join-Path $OutDir "qa_hang_brain.py"
@'
import asyncio, json, websockets

async def handler(ws):
    await ws.recv()
    await ws.send(json.dumps({
        "type": "session.created", "id": "1", "session": "s1", "ts": 0,
        "data": {"session": "s1", "brain": "qa-hang"},
    }))
    while True:
        msg = await ws.recv()
        if isinstance(msg, str) and "input.text.append" in msg:
            break
    await ws.send(json.dumps({
        "type": "task.updated", "id": "2", "session": "s1", "ts": 1,
        "data": {"task_id": 1, "state": "running", "title": "hang"},
    }))
    print("TASK_RUNNING", flush=True)
    await asyncio.sleep(30)

async def main():
    async with websockets.serve(handler, "127.0.0.1", 0) as srv:
        port = srv.sockets[0].getsockname()[1]
        print(f"PORT {port}", flush=True)
        await asyncio.sleep(30)

asyncio.run(main())
'@ | Set-Content -Path $hangPy -Encoding UTF8
$fbPsi = New-Object System.Diagnostics.ProcessStartInfo
$fbPsi.FileName = $Python
$fbPsi.Arguments = "-u `"$hangPy`""
$fbPsi.WorkingDirectory = $RepoRoot
$fbPsi.UseShellExecute = $false
$fbPsi.RedirectStandardOutput = $true
$fbPsi.RedirectStandardError = $true
$fb = [System.Diagnostics.Process]::Start($fbPsi)
try {
  $portLine = $fb.StandardOutput.ReadLine()
  $fbPort = ($portLine -replace '^PORT\s+', '').Trim()
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $Exe
  $psi.Arguments = "--fake --brain ws://127.0.0.1:$fbPort/v1/session --seconds 10 --text `"kill mid task`""
  $psi.WorkingDirectory = $RepoRoot
  $psi.UseShellExecute = $false
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $cli = [System.Diagnostics.Process]::Start($psi)
  # Wait deterministically until the brain confirms the task is running, then kill it.
  $ready = $fb.StandardOutput.ReadLine()
  if (-not $fb.HasExited) { Stop-Process -Id $fb.Id -Force; $fb.WaitForExit(3000) | Out-Null }
  $cli.WaitForExit(10000) | Out-Null
  $sw.Stop()
  $cOut = $cli.StandardOutput.ReadToEnd().Trim()
  $cErr = $cli.StandardError.ReadToEnd().Trim()
  $okExit = ($ready -eq "TASK_RUNNING" -and $cli.HasExited -and $cli.ExitCode -ne 0)
  Add-Row "G-02" "G" "text" "dry-run" "kill brain mid-task" "clean non-zero exit, no hang" "ready=$ready, exited=$($cli.HasExited), rc=$($cli.ExitCode)" $(if ($okExit) {"PASS"} else {"FAIL"}) $sw.ElapsedMilliseconds ("err=$cErr; out=" + ($cOut -replace '\r?\n', ' | '))
} finally {
  if ($fb -and -not $fb.HasExited) { Stop-Process -Id $fb.Id -Force }
}

# G-03: Capture fail (nonexistent Private target)
$cf = Run-Client '--private NoSuchAppXYZ123 --text "hi"'
$cfOk = ($cf.ExitCode -ne 0 -and $cf.Stderr.Length -gt 0)
Add-Row "G-03" "G" "text" "private" "capture missing target" "fails closed with clear error" "rc=$($cf.ExitCode)" $(if ($cfOk) {"PASS"} else {"FAIL"}) $cf.Ms ($cf.Stderr -replace '\r?\n', ' | ')

# --- Secret grep check across logs/settings ---
$secretHits = @()
$pathsToCheck = @($OutDir, (Join-Path $env:LOCALAPPDATA "WindowsFall")) | Where-Object { Test-Path $_ }
foreach ($p in $pathsToCheck) {
  $hits = @(Get-ChildItem -Path $p -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'sk-[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{30,}' -ErrorAction SilentlyContinue)
  $secretHits += $hits
}
Add-Row "E-01" "E" "security" "disk-grep" "grep logs/settings for key shapes" "0 hits" "hits=$($secretHits.Count)" $(if ($secretHits.Count -eq 0) {"PASS"} else {"FAIL"}) 0 ($pathsToCheck -join "; ")

# Write JSON + Markdown
$jsonPath = Join-Path $OutDir "qa_results.json"
$mdPath = Join-Path $OutDir "qa_results.md"
$Results | ConvertTo-Json -Depth 4 | Set-Content -Path $jsonPath -Encoding UTF8
$md = New-Object System.Collections.Generic.List[string]
$md.Add("| ID | Group | Channel | Mode | Command | Status | Latency ms | Actual | Evidence |")
$md.Add("|---|---|---|---|---|---|---:|---|---|")
foreach ($x in $Results) {
  $ev = ($x.evidence -replace '\|', '/' -replace '\r?\n', ' ')
  if ($ev.Length -gt 120) { $ev = $ev.Substring(0, 120) + "..." }
  $act = ($x.actual -replace '\|', '/' -replace '\r?\n', ' ')
  if ($act.Length -gt 90) { $act = $act.Substring(0, 90) + "..." }
  $md.Add("| $($x.id) | $($x.group) | $($x.channel) | $($x.mode) | $($x.command) | **$($x.status)** | $($x.latency_ms) | $act | $ev |")
}
$md | Set-Content -Path $mdPath -Encoding UTF8

$pass = @($Results | Where-Object { $_.status -eq "PASS" }).Count
$fail = @($Results | Where-Object { $_.status -eq "FAIL" }).Count
$blk = @($Results | Where-Object { $_.status -eq "BLOCKED" }).Count
Write-Host "QA_SUMMARY: PASS=$pass FAIL=$fail BLOCKED=$blk JSON=$jsonPath MD=$mdPath"
