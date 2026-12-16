<#
.SYNOPSIS
  Safely start or stop the WindowsFall tray + local Demo brain (no admin needed).

.DESCRIPTION
  Checks prerequisites, finds windowsfall.exe, picks a free loopback port, and
  starts `windowsfall.exe tray` with the Demo provider (no API key, no network).
  Never modifies system settings, never requires administrator rights, and with
  -Stop only stops the exact WindowsFall process this script started.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1
  powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1 -Stop
#>
param(
  [switch] $Stop,
  [string] $ExePath = "",
  [int] $Port = 0
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$StateDir = Join-Path $env:LOCALAPPDATA "WindowsFall"
$StateFile = Join-Path $StateDir "launcher.json"

function Test-LoopbackPort([int]$p) {
  if ($p -le 0) { return $false }
  $tcp = New-Object System.Net.Sockets.TcpClient
  try {
    $ar = $tcp.BeginConnect("127.0.0.1", $p, $null, $null)
    if ($ar.AsyncWaitHandle.WaitOne(150)) {
      $tcp.EndConnect($ar)
      return $true
    }
    return $false
  } catch {
    return $false
  } finally {
    $tcp.Close()
  }
}

function Get-FreeLoopbackPort {
  $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $listener.Start()
  try {
    return ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
  } finally {
    $listener.Stop()
  }
}

if ($Stop) {
  if (-not (Test-Path $StateFile)) {
    Write-Host "Nothing recorded to stop (no launcher.json found in $StateDir)."
    exit 0
  }
  $state = Get-Content $StateFile -Raw | ConvertFrom-Json
  $targetPid = [int]$state.pid
  $targetPort = [int]$state.port
  $targetStart = [string]$state.start_utc

  $proc = Get-Process -Id $targetPid -ErrorAction SilentlyContinue
  if ($null -eq $proc) {
    Write-Host "WindowsFall (PID $targetPid) is already stopped."
  } elseif ($proc.ProcessName -ne "windowsfall") {
    Write-Host "Safety check: PID $targetPid is '$($proc.ProcessName)', not 'windowsfall'. Did not stop it."
    Remove-Item $StateFile -Force -ErrorAction SilentlyContinue
    exit 1
  } else {
    $actualStart = $proc.StartTime.ToUniversalTime().ToString("o")
    if ($targetStart -and $actualStart -ne $targetStart) {
      Write-Host "Safety check: PID $targetPid was reused by a newer process. Did not stop it."
      Remove-Item $StateFile -Force -ErrorAction SilentlyContinue
      exit 1
    }
    Stop-Process -Id $targetPid -Force
    Write-Host "Stopped WindowsFall (PID $targetPid) and its child brain process tree."
  }
  Remove-Item $StateFile -Force -ErrorAction SilentlyContinue
  for ($i = 0; $i -lt 20; $i++) {
    if (-not (Test-LoopbackPort $targetPort)) { break }
    Start-Sleep -Milliseconds 150
  }
  $busy = Test-LoopbackPort $targetPort
  Write-Host "Port $targetPort free: $(-not $busy)"
  if ($busy) { exit 1 }
  exit 0
}

# Check prerequisites
$VenvPython = Join-Path $RepoRoot ".venv\Scripts\python.exe"
if (-not (Test-Path $VenvPython)) {
  Write-Host "Missing Python brain environment: $VenvPython"
  Write-Host "Fix: follow docs\WINDOWSFALL_QUICKSTART.md section 3 to create .venv."
  exit 1
}

$Candidates = @()
if ($ExePath) {
  $Candidates += $ExePath
} else {
  $Candidates += "C:\ft\release\windowsfall.exe"
  $Candidates += (Join-Path $RepoRoot "clients\target\release\windowsfall.exe")
}
$FoundExe = $null
foreach ($c in $Candidates) {
  if ($c -and (Test-Path $c)) {
    $FoundExe = (Resolve-Path $c).Path
    break
  }
}
if (-not $FoundExe) {
  Write-Host "Could not find windowsfall.exe. Checked: $($Candidates -join ', ')"
  Write-Host "Fix: build it using docs\WINDOWSFALL_QUICKSTART.md section 3."
  exit 1
}

$Existing = Get-Process -Name "windowsfall" -ErrorAction SilentlyContinue
if ($Existing) {
  Write-Host "WindowsFall is already running (PID: $(($Existing | Select-Object -ExpandProperty Id) -join ', '))."
  Write-Host "Run with -Stop if this launcher started it, or right-click the tray icon -> Quit."
  exit 1
}

if ($Port -le 0) {
  $Port = Get-FreeLoopbackPort
} elseif (Test-LoopbackPort $Port) {
  Write-Host "Port $Port is already used by another program. Choose another -Port or omit -Port."
  exit 1
}

New-Item -ItemType Directory -Path $StateDir -Force | Out-Null
$BrainUrl = "ws://127.0.0.1:$Port/v1/session"
$LogFile = Join-Path $StateDir "logs\brain.log"

$proc = Start-Process `
  -FilePath $FoundExe `
  -ArgumentList "tray --brain $BrainUrl --provider Demo" `
  -WorkingDirectory $RepoRoot `
  -WindowStyle Hidden `
  -PassThru

$ready = $false
for ($i = 0; $i -lt 100; $i++) {
  if ($proc.HasExited) { break }
  if (Test-LoopbackPort $Port) {
    $ready = $true
    break
  }
  Start-Sleep -Milliseconds 150
}

if ($proc.HasExited) {
  Write-Host "WindowsFall exited right away (code $($proc.ExitCode)). Check $LogFile."
  exit 1
}

$state = @{
  pid       = $proc.Id
  port      = $Port
  exe       = $FoundExe
  start_utc = $proc.StartTime.ToUniversalTime().ToString("o")
} | ConvertTo-Json
Set-Content -Path $StateFile -Value $state -Encoding UTF8

Write-Host ""
Write-Host "Started WindowsFall (unofficial Windows edition of Freefall)."
Write-Host "  App EXE : $FoundExe"
Write-Host "  PID     : $($proc.Id)"
Write-Host "  Brain   : Demo mode (no API key, no internet) at $BrainUrl"
Write-Host "  Python  : $VenvPython"
Write-Host "  Ready   : $ready"
Write-Host "  Logs    : $LogFile"
Write-Host ""
Write-Host "Where to look:"
Write-Host "  Check the taskbar notification area (bottom-right). If you do not see"
Write-Host "  the blue falling-cursor icon, click the small ^ arrow (hidden icons)."
Write-Host ""
Write-Host "How to stop:"
Write-Host "  - Press Esc twice within 1 second, OR"
Write-Host "  - Right-click the tray icon -> Stop or Quit, OR"
Write-Host "  - Run: powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1 -Stop"
Write-Host ""
if (-not $ready) {
  Write-Host "Note: the brain port did not answer within 15 seconds. Check $LogFile."
  exit 1
}
