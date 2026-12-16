<#
.SYNOPSIS
  Build a self-contained portable WindowsFall folder (dist\WindowsFall\) and zip
  (dist\WindowsFall-portable-x64.zip) with bundled CPython and the brain.

.DESCRIPTION
  Runs without administrator rights. Builds GUI-subsystem windowsfall.exe and
  console windowsfall-cli.exe with --remap-path-prefix so no build-machine
  checkout or cargo-home paths leak into our binaries. Respects CARGO_TARGET_DIR.
#>
param(
  [string] $BasePythonDir = "",
  [string] $OutDir = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
if (-not $OutDir) { $OutDir = Join-Path $Root "dist" }
$Stage = Join-Path $OutDir "WindowsFall"
$Zip = Join-Path $OutDir "WindowsFall-portable-x64.zip"
$VenvPy = Join-Path $Root ".venv\Scripts\python.exe"
if (-not (Test-Path $VenvPy)) { throw "Missing $VenvPy" }

if (-not $BasePythonDir) {
  $BasePythonDir = (& $VenvPy -c "import sys; print(sys.base_prefix)").Trim()
}
if (-not (Test-Path (Join-Path $BasePythonDir "python.exe"))) {
  throw "Invalid BasePythonDir (no python.exe): $BasePythonDir"
}

$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "clients\target" }
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }

if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
if (Test-Path $Zip) { Remove-Item -Force $Zip }
$PyDest = Join-Path $Stage "brain\python"
New-Item -ItemType Directory -Force -Path $Stage, $PyDest | Out-Null

Write-Host "1/4 Building windowsfall.exe (GUI) and windowsfall-cli.exe (console) with --remap-path-prefix"
$env:RUSTFLAGS = "--remap-path-prefix=$Root=windowsfall --remap-path-prefix=$CargoHome=cargo"
try {
  cargo build --locked --release --manifest-path (Join-Path $Root "clients\Cargo.toml") -p windowsfall --bin windowsfall --bin windowsfall-cli
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
  Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
}
Copy-Item (Join-Path $TargetDir "release\windowsfall.exe") $Stage
Copy-Item (Join-Path $TargetDir "release\windowsfall-cli.exe") $Stage

Write-Host "2/4 Bundling standalone CPython runtime from $BasePythonDir"
Copy-Item (Join-Path $BasePythonDir "python.exe") $PyDest
Copy-Item (Join-Path $BasePythonDir "python*.dll") $PyDest
Get-ChildItem -Path $BasePythonDir -Filter "vcruntime*.dll" -File | Copy-Item -Destination $PyDest
Copy-Item (Join-Path $BasePythonDir "DLLs") (Join-Path $PyDest "DLLs") -Recurse
$LibDest = Join-Path $PyDest "Lib"
New-Item -ItemType Directory -Force -Path $LibDest | Out-Null
$SkipLib = @("site-packages", "test", "idlelib", "tkinter", "turtledemo", "venv", "ensurepip", "__pycache__")
Get-ChildItem -Path (Join-Path $BasePythonDir "Lib") -Force | ForEach-Object {
  if ($SkipLib -notcontains $_.Name) {
    Copy-Item $_.FullName (Join-Path $LibDest $_.Name) -Recurse
  }
}

Write-Host "3/4 Copying pinned brain dependencies and installing freefall package (non-editable)"
$SiteDest = Join-Path $LibDest "site-packages"
New-Item -ItemType Directory -Force -Path $SiteDest | Out-Null
$VenvSite = Join-Path $Root ".venv\Lib\site-packages"
$SkipPkg = '^(pip|pytest|_pytest|pluggy|iniconfig|pygments|coverage|git_filter_repo|freefall|__editable__|\.|__pycache__)'
Get-ChildItem -Path $VenvSite -Force | ForEach-Object {
  if ($_.Name -notmatch $SkipPkg -and $_.Name -notlike "*.pth") {
    Copy-Item $_.FullName (Join-Path $SiteDest $_.Name) -Recurse
  }
}
# Copy pure freefall source directly (zero editable .pth or direct_url.json referencing D:\wf)
Copy-Item (Join-Path $Root "src\freefall") (Join-Path $SiteDest "freefall") -Recurse

# Write clean isolated python312._pth so python.exe ignores host site-packages and user env
$PthFile = Get-ChildItem -Path $PyDest -Filter "python3*.dll" | Where-Object { $_.Name -match '^python3\d+\.dll$' } | Select-Object -First 1
if ($PthFile) {
  $Base = [System.IO.Path]::GetFileNameWithoutExtension($PthFile.Name)
  [System.IO.File]::WriteAllText((Join-Path $PyDest "$Base._pth"), "DLLs`r`nLib`r`nLib\site-packages`r`n", [System.Text.UTF8Encoding]::new($false))
}

# Remove __pycache__ and direct_url.json, then precompile with neutral prefix
Get-ChildItem -Path $PyDest -Recurse -Filter "direct_url.json" -ErrorAction SilentlyContinue | Remove-Item -Force
Get-ChildItem -Path $PyDest -Recurse -Directory -Filter "__pycache__" -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force
$BundledPy = Join-Path $PyDest "python.exe"
& $BundledPy -I -B -m compileall -f -q -j 0 --invalidation-mode unchecked-hash -s $PyDest -p "brain\python" $LibDest
if ($LASTEXITCODE -ne 0) { throw "compileall failed" }
& $BundledPy -I -B -c "import freefall, websockets, httpx, jsonschema, PIL; print('bundled brain ok:', freefall.__name__)"
if ($LASTEXITCODE -ne 0) { throw "bundled brain import check failed" }

Copy-Item (Join-Path $PSScriptRoot "windowsfall-brain.cmd") $Stage
Copy-Item (Join-Path $Root "LICENSE") (Join-Path $Stage "LICENSE.txt")

# Third-party notices: CPython license + every bundled package license/metadata
$Notices = New-Object System.Text.StringBuilder
[void]$Notices.AppendLine("WindowsFall Third-Party Notices")
[void]$Notices.AppendLine("================================")
[void]$Notices.AppendLine("WindowsFall is an unofficial Windows edition of Freefall (MIT, walidboulanouar/freefall).")
[void]$Notices.AppendLine("Below are licenses for the bundled CPython runtime and Python packages.")
[void]$Notices.AppendLine("")
$PyLic = Join-Path $BasePythonDir "LICENSE.txt"
if (Test-Path $PyLic) {
  [void]$Notices.AppendLine("--- CPython Runtime ---")
  [void]$Notices.AppendLine((Get-Content $PyLic -Raw))
}
Get-ChildItem -Path $SiteDest -Directory -Filter "*.dist-info" | Sort-Object Name | ForEach-Object {
  $pkg = $_.Name -replace '\.dist-info$', ''
  [void]$Notices.AppendLine("--- $pkg ---")
  $lics = @(Get-ChildItem -Path $_.FullName -Recurse -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|AUTHOR)' })
  if ($lics.Count -gt 0) {
    foreach ($lf in $lics) {
      [void]$Notices.AppendLine((Get-Content $lf.FullName -Raw))
    }
  } else {
    $meta = Join-Path $_.FullName "METADATA"
    if (Test-Path $meta) {
      Get-Content $meta | Where-Object { $_ -match '^(Name|Version|License|License-Expression|Classifier: License)' } | ForEach-Object {
        [void]$Notices.AppendLine($_)
      }
    }
  }
  [void]$Notices.AppendLine("")
}
[System.IO.File]::WriteAllText((Join-Path $Stage "THIRD-PARTY-NOTICES.txt"), $Notices.ToString(), [System.Text.UTF8Encoding]::new($false))

$Readme = @"
WindowsFall (Portable x64)
==========================
WindowsFall is an unofficial Windows edition of Freefall by walidboulanouar (MIT).
Original LICENSE is included in LICENSE.txt.

Run: double-click windowsfall.exe (blue tray icon appears in taskbar, or under ^).
CLI: run windowsfall-cli.exe (keys, consent, audio, open, --fake).
Stop: right-click tray icon -> Quit, or press Esc twice within 1 second.
Default mode: Dry-run (Demo provider, no key, no network, injects nothing).
"@
[System.IO.File]::WriteAllText((Join-Path $Stage "README-PORTABLE.txt"), $Readme, [System.Text.UTF8Encoding]::new($false))

Write-Host "4/4 Scanning whole bundle for username/profile/build paths and creating zip"
$AllNeedles = @(
  $Root, $Root.Replace('\', '/'),
  $CargoHome, $CargoHome.Replace('\', '/'),
  $BasePythonDir, $BasePythonDir.Replace('\', '/'),
  $env:USERNAME,
  $HOME, $HOME.Replace('\', '/'),
  $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/')
) | Where-Object { $_ } | Select-Object -Unique
$AllFiles = @(Get-ChildItem -Path $Stage -Recurse -File)
$Hits = @($AllFiles | Select-String -SimpleMatch -Pattern $AllNeedles -List)
if ($Hits) {
  $Hits | ForEach-Object { Write-Host "LEAK: $($_.Path)" }
  throw "user/build-machine paths leaked into shipped bundle"
}
Write-Host "leak scan clean: $($AllFiles.Count) files scanned, 0 hits"
Compress-Archive -Path $Stage -DestinationPath $Zip -CompressionLevel Optimal
$Hash = (Get-FileHash -Algorithm SHA256 $Zip).Hash
$ZipBytes = (Get-Item $Zip).Length
Write-Host "BUILT=$Stage"
Write-Host "ZIP=$Zip ($ZipBytes bytes)"
Write-Host "SHA256=$Hash"
