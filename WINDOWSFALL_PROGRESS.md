# WindowsFall Progress Handoff

> Read this file first before continuing work. Update it at the end of every task.

- **Last updated:** 2026-12-16
- **Repo root:** `D:\wf` (fork `https://github.com/theenikhilofficial/freefall.git`, upstream `https://github.com/walidboulanouar/freefall.git`)
- **Active branch:** `windowsfall` (branched from `main` at `7709dd5`)
- **Current milestone:** Step 2 (real build, tests, `--fake` dry-run, `e2e_windows`, Notepad — using **original** names `freefall-windows` and `freefall-fixture`)
- **Toolchain verified on this PC (Windows 11 Home Single Language `10.0.26300`, x64):**
  - `git version 2.56.1.windows.2` (`C:\Program Files\Git\cmd\git.exe`)
  - `rustup 1.29.3`, `rustc 1.100.1`, `cargo 1.100.1`, `clippy 0.1.100`, `rustfmt 1.11.0-stable` (`stable-x86_64-pc-windows-msvc`; no `rust-toolchain` file in repo, satisfies `>= 1.85`)
  - Visual Studio Community 2022 `17.14.37906.3` (`Workload.NativeDesktop`, `VC.Tools.x86.x64` MSVC `14.44.35207`, `Windows11SDK.26100` `10.0.26100.0`, `cl.exe` `19.44.35230`)
  - `Python 3.12.10` (`venv` available)
  - Displays (unaware WinForms query): `\\.\DISPLAY1` primary `(0,0)` `1536×864` (physical `1920×1080` at **125%**) + `\\.\DISPLAY5` `(1920,0)` `1366×768` (**100%**) — mixed-DPI multi-monitor
  - Win11 packaged Notepad `Microsoft.WindowsNotepad 11.2609.11.0`; `Ollama` on `PATH`; `LongPathsEnabled = 1`; `C:` `188.0 GB` free, `D:` `488.1 GB` free
  - Build output dir: `CARGO_TARGET_DIR=C:\ft`

## Decisions locked
- **GUI stack (final):** **(b) Pure native Rust** (`windows = "=0.62.2"` + Win32 + Direct2D / DirectWrite / DirectComposition, native Win32 `EDIT` controls with `ES_PASSWORD` for text/key inputs, small widget layer mirroring `Theme.swift`/`Components.swift`, `--shot` verification). Built in stages: **tray + simple settings first → overlay → full onboarding**. Do not start GUI work yet.
- **License & branding:** Keep `LICENSE` verbatim (`Copyright (c) 2026 Freefall contributors`). Credit upstream `walidboulanouar/freefall` in README, About box, and installer; unofficial fork. Never use "Skydive" or OpenAI branding.
- **Shared contracts preserved:** Do not rename Python package `freefall`, `protocol/freefall-protocol.v1.json`, `/v1/session`, brain env vars, `freefall-client-core`, `clients/linux/`, or `app/`.
- **`platform_of`:** in Milestone 1, must map both `"freefall-windows"` and `"windowsfall"` to `Some("windows")`, with tests for both.
- **`freefall-brain.cmd`:** confirmed zero references in `src/freefall/`, `app/`, `tests/`, `clients/core/`, `clients/linux/`, `protocol/`, or `.github/`; rename to `windowsfall-brain.cmd` in Milestone 1.
- **`input.audio.end` `pointer` mismatch:** treat `protocol/freefall-protocol.v1.json` and the Python brain as source of truth; do not edit `protocol/`. Upstream issue drafted.
- **Performance, resource & stability budget:** hard requirement (`WINDOWSFALL_PLAN.md` §7).

## Approved order of work
1. **Step 2** — original names (`freefall-windows`, `freefall-fixture`):
   - `a.` `cargo test --locked --manifest-path clients/Cargo.toml`
   - `b.` release build of `freefall-windows`
   - `c.` start brain (PowerShell, `.venv`) and run `--fake --text "show me a dry run"`
   - `d.` `e2e_windows` with `FREEFALL_WINDOWS_E2E=1` against fixture app
   - `e.` dry-run on Notepad, then background mode on Notepad
   - Commit Step 2.
2. **4 critical findings from `WINDOWSFALL_AUDIT.md`**, one commit each with regression test (+ whole workspace tests after `clients/core` changes because `freefall-linux` shares it):
   1. Bounded hook queue (`win/monitor.rs:68`)
   2. Esc-twice detected inside hook thread with atomics + stop event (`win/monitor.rs:40-58`)
   3. UIA walk wall-clock deadline + cancellation + `IUIAutomation2` timeouts (`win/ax.rs`)
   4. Bounded session `log`/`said`/`labels`/`results` (`clients/core/src/session.rs:76-79`)
3. **Step 3, Milestone 1** — rename Windows product to WindowsFall (`windowsfall`, `windowsfall-fixture`, dual `platform_of`, `WindowsFall.wxs` with fresh `UpgradeCode`, `windowsfall-brain.cmd`), then Milestones 2–10 one at a time.

## What is done
- **Step 1:** Full audit & plan written (`WINDOWSFALL_PLAN.md`).
- **Step 4, Item 1:** Full line-by-line static audit of `clients/windows/` and `clients/core/` written (`WINDOWSFALL_AUDIT.md`).
- **Prerequisites:** Git `2.56.1.windows.2` and Rustup `1.29.3` (`stable` `1.100.1`, `clippy`, `rustfmt`) installed and verified; VS 2022 + Win11 SDK and Python `3.12.10` verified.
- **Docs committed to `D:\wf`:** `WINDOWSFALL_PLAN.md`, `WINDOWSFALL_AUDIT.md`, `WINDOWSFALL_PROGRESS.md`.

## What was verified on real Windows
- Hardware/OS/toolchain scan only so far. Step 2a–2e starting now.

## Next step
Execute Step 2a (`cargo test --locked --manifest-path clients/Cargo.toml` with `CARGO_TARGET_DIR=C:\ft`).
