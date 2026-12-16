# WindowsFall Quickstart (Windows 10 21H2+ & Windows 11)

> WindowsFall is an **unofficial** Windows edition of [Freefall](https://github.com/walidboulanouar/freefall) by `walidboulanouar` (MIT licensed). Original `LICENSE` is kept verbatim. Never imply WindowsFall is official or endorsed by upstream.

This guide is written in plain words for non-programmers. Every command below was run on this Windows 11 PC unless marked **(not verified)**.

---

## 1. What works today — and what does not yet

**Works today:**
- **Tray icon** (`windowsfall tray`): blue falling-cursor icon in the taskbar notification area with 5 states (Idle, Listening, Thinking, Acting, Paused), right-click menu (`Stop`, `Quit`), single-instance lock.
- **Start and stop the local brain automatically**: uses a Windows Job Object so closing or killing `windowsfall.exe` also closes its Python brain process with no leftovers.
- **Demo mode dry-run**: `windowsfall.exe --fake --text "show me a dry run"` (no API key, no internet, injects nothing).
- **Safe `open` command**: `windowsfall.exe open "Notepad"` (or Calculator, Paint, Settings, Downloads, Edge, Chrome, `https://...`, `mailto:...`). Terminals/shells are blocked until the confirmation popup is built (M10).
- **API key storage**: `windowsfall.exe keys set|status|delete NAME` (stored in Windows Credential Manager, never in plain files).
- **Consent gate & audio core**: `windowsfall.exe consent show|accept|revoke`, `windowsfall.exe audio devices`, and `windowsfall.exe audio send-wav ...` (using a WAV file as a fake microphone).
- **Global push-to-talk key detection & Esc-twice kill switch**: default `Ctrl+Space` (fallback `Ctrl+Shift+Space` if a conflict is detected).

**Does not exist yet (coming in later milestones):**
- Live microphone streaming over WebSocket inside the tray app (consent + WASAPI capture exist; full voice loop arrives with the popover in M9, and local `whisper:small` download awaits approval).
- Spoken replies (M6).
- Floating companion cursor and draw overlay (M7–M8).
- Popover window, onboarding screens, and Settings window (M9).
- Drive mode consent and confirmation pill (M10).
- History, task book, launch at login, and updater (M11–M12).
- Signed MSI installer with bundled Python (M13).
- No `--version` flag yet, and `windowsfall.exe` is still a **console** program (double-clicking it flashes a black window).

---

## 2. Prerequisites (versions verified on this PC)

| Tool | Version found on this PC | How to check |
|---|---|---|
| Git | `2.56.1.windows.2` | `git --version` |
| Rust (`rustc` / `cargo`) | `1.100.1` (needs `>= 1.85`) | `rustc --version` and `cargo --version` |
| `cargo-deny` (optional, for license/security check) | `0.22.3` | `cargo deny --version` |
| Visual Studio 2022 Build Tools (C++ workload + Windows 11 SDK) | VS 2022 `17.14.37906.3`, MSVC `14.44.35207`, SDK `10.0.26100.0` | Visual Studio Installer |
| Python | `3.12.10` (`D:\wf\.venv\Scripts\python.exe`) | `D:\wf\.venv\Scripts\python.exe --version` |

---

## 3. Build the EXE from a fresh clone

Use a **short folder path** (like `D:\wf`) and a **short build folder** (like `C:\ft`) so Windows does not hit its 260-character path limit.

```powershell
# 1. Clone your fork to a short path and enter it (example — not verified on a fresh folder)
git clone https://github.com/theenikhilofficial/freefall.git D:\wf
cd D:\wf
git checkout windowsfall

# 2. Set up Python virtual environment for the brain (not verified from scratch here; D:\wf\.venv already exists)
python -m venv D:\wf\.venv
D:\wf\.venv\Scripts\python.exe -m pip install -e ".[dev]"

# 3. Build the release EXE (locked dependencies)
$env:CARGO_TARGET_DIR = "C:\ft"
cargo build --locked --release --manifest-path D:\wf\clients\Cargo.toml -p windowsfall
```

What you should see:
- `C:\ft\release\windowsfall.exe` (~1.62 MB)
- `C:\ft\release\windowsfall-fixture.exe` (~126 KB, used only for automated tests)

> **Privacy note if you ever share the EXE:** a plain `cargo build --release` embeds your Cargo registry path (`C:\Users\<your-username>\.cargo\registry\...`) inside panic messages (28 hits found on this PC). Use `clients\windows\packaging\build-msi.ps1` (which passes `--remap-path-prefix`) before sharing any build with anyone else.

---

## 4. First run (Demo mode — no API key, no internet)

The easiest and safest way is the launcher script. It does not need administrator rights and never changes system settings.

```powershell
cd D:\wf
powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1
```

**What you should see on screen:**
1. The script prints `Started WindowsFall`, the `PID`, `Brain: Demo mode`, `Python: D:\wf\.venv\Scripts\python.exe`, and `Ready: True`.
2. Look at the **bottom-right corner of the taskbar**. If you do not see the blue falling-cursor icon, click the small **`^` arrow** (Show hidden icons).
3. Right-click the icon to see the status, **Stop**, and **Quit**.

**To stop WindowsFall cleanly (any of these works):**
- Run: `powershell -ExecutionPolicy Bypass -File scripts\run-windowsfall.ps1 -Stop`
- Or right-click the tray icon → **Quit**
- Or press **Esc twice within 1 second** to stop the brain (then right-click → **Quit** to close the tray icon)

**How to confirm nothing is left running:**
```powershell
Get-Process -Name windowsfall -ErrorAction SilentlyContinue
Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like "*freefall.cli serve*" }
```
Both commands should print nothing.

**Quick dry-run test without the tray (also Demo mode):**
```powershell
C:\ft\release\windowsfall.exe --fake --text "show me a dry run"
```
This prints what the brain planned and injects zero mouse or keyboard actions (needs a running brain on `ws://127.0.0.1:8765/v1/session`).

---

## 5. Saving an API key safely

API keys are **never** stored in `settings.json`, logs, or scripts. They live only in **Windows Credential Manager** under the prefix `WindowsFall/`.

```powershell
# Save a key (hidden input — characters do not show as you type)
C:\ft\release\windowsfall.exe keys set OPENAI_API_KEY

# Check whether keys are present (prints only "present" or "absent", never the key)
C:\ft\release\windowsfall.exe keys status

# Delete a key
C:\ft\release\windowsfall.exe keys delete OPENAI_API_KEY
```

*(Never pass the key itself on the command line — `windowsfall keys` refuses it to keep it out of shell history.)*

---

## 6. Safety notes

- Always try **dry-run** and **Demo** first.
- Keep private apps, passwords, banking pages, and email drafts closed during testing.
- **Esc twice within 1 second** stops everything (note: while an Administrator/UAC window has focus, Windows blocks non-admin hooks — click another window first or use the launcher `-Stop`).
- Do **not** run risky tests (Drive mode, bulk actions, stress tests) on your main account or real files.

---

## 7. Windows SmartScreen and antivirus

Because this local build is **unsigned**, Windows SmartScreen or Defender may show a warning if you copy or download it.

- **Check the file fingerprint (SHA-256)** before running a build you did not just compile:
  ```powershell
  Get-FileHash C:\ft\release\windowsfall.exe -Algorithm SHA256
  ```
  Compare the result with the hash printed when you built it.
- **Never turn off Microsoft Defender.**
- **Do not add antivirus exclusions** unless you built the EXE yourself from this repo and understand exactly what that exclusion allows.

---

## 8. Uninstall and clean-up today

There is no MSI installed yet, so uninstalling is simple:

```powershell
# 1. Stop WindowsFall if running
powershell -ExecutionPolicy Bypass -File D:\wf\scripts\run-windowsfall.ps1 -Stop

# 2. Delete any saved API keys (optional)
C:\ft\release\windowsfall.exe keys delete OPENAI_API_KEY

# 3. Remove WindowsFall local data (logs, settings)
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\WindowsFall" -ErrorAction SilentlyContinue

# 4. Remove build output and (if you want) the repo folder
Remove-Item -Recurse -Force "C:\ft" -ErrorAction SilentlyContinue
# Check Run key (today WindowsFall writes nothing here; verified 0 matches on this PC)
Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue
```

---

## 9. Troubleshooting

| Problem | Likely cause | Fix |
|---|---|---|
| **Tray icon not visible** | Windows 11 tucked it into the hidden icons flyout | Click the small **`^` arrow** near the clock on the taskbar. |
| **Brain not found** (`could not find its bundled Python brain or a .venv checkout`) | `windowsfall.exe` was started from a folder without `.venv` (for example `C:\`) | Start it with `scripts\run-windowsfall.ps1`, or set the shortcut's **Start in** folder to `D:\wf`. |
| **Port in use** | Another program already listens on that loopback port | Omit `-Port` so `run-windowsfall.ps1` picks a free port automatically. WindowsFall never kills another program on a busy port. |
| **Access denied** (e.g. microphone) | Windows microphone privacy toggle is off | Open Windows **Settings → Privacy & security → Microphone** (`ms-settings:privacy-microphone`). |
| **Nothing happens on Esc** | An elevated (Administrator/UAC) window currently has focus, or a single Esc was pressed | Press **Esc twice within 1 second**. If an Admin window has focus, click a normal window first, or run `run-windowsfall.ps1 -Stop`. |
| **Antivirus blocked it** | Unsigned app that uses keyboard hooks / `SendInput` (common false positive) | Do **not** disable Defender. Check the SHA-256 hash matches your own build; rebuild from source if unsure. |
