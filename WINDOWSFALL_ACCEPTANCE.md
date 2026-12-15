# WindowsFall Acceptance Checklist

> Every scenario is marked `PASS`, `FAIL`, or `NOT RUN`. A scenario is **never**
> marked `PASS` unless the full scenario was actually run on this real Windows
> PC with recorded evidence (command output or log line). Partial evidence from
> earlier headless tests is noted for traceability only.

- **Repo / branch:** `D:\wf` (`windowsfall`)
- **Last updated:** 2026-12-16 (Milestone 2 — Credential Manager + `settings.json`/config)

| # | Scenario | Status | Target Milestone | Evidence / Notes |
|---|---|---|---|---|
| 1 | Hold `Ctrl+Space`, say `"open Notepad and type hello"`: Notepad opens, `"hello"` is typed. | **NOT RUN** | M4, M5, M9, M14 | Requires global PTT hook (M4), WASAPI mic capture (M5), and GUI/voice flow (M9). |
| 2 | Instant commands with no model call and no key (`"scroll down"`, `"next tab"`, `"press ctrl+t"`, `"type hello"`, `"open Notepad"`, `"again"`): run through the same safety gate and mode, mapping to Windows keys (`ctrl`, not `cmd`). | **NOT RUN** | M1–M14 | Partial only: `tests/brain_platform.rs` verifies `"zoom in"` plans `ctrl` (not `cmd`) for `platform: "windows"` with `dry-run` posting nothing. Full 6-command matrix and `open Notepad` execution not yet run. |
| 3 | Background mode types into another app without moving pointer; Dry-run injects nothing; Guide mode explains, points and draws, and refuses every acting command. | **NOT RUN** | M7, M8, M14 | Partial only: Step 2 verified full-screen dry-run and real Win11 Notepad background mode (`ax-press`/`ax-value`, cursor `(686, 366)` unchanged) under original `freefall-windows` name. Guide mode pointing/drawing and re-verification after GUI exist in M7–M8/M14. |
| 4 | Risky actions (`send`, `delete`, `pay`, `password`) show the confirmation pill with a countdown; timeout means deny (e.g. `"email Ravi that I will be late"` in Drive mode stops before sending). | **NOT RUN** | M10 | Requires Drive mode consent flow and confirmation pill UI. Run in Windows Sandbox or a VM first. |
| 5 | Companion cursor flies to the target; draw overlay shows box/circle/arrow/step/label/card; neither appears in the app's own screen captures. | **NOT RUN** | M7, M8 | Requires per-monitor transparent click-through Direct2D/DirectComposition overlays with `WDA_EXCLUDEFROMCAPTURE`. |
| 6 | Esc twice and the tray Stop work within 1 second, even while capture or the network is busy. Touching mouse or keyboard pauses Drive mode. | **NOT RUN** | M3, M10, M14 | Partial only: `e2e_windows::the_hooks_see_the_users_escape_twice_and_ignore_the_agents` verifies hook-thread `StopEvent` on untagged Esc twice (ignoring tagged agent Esc). Tray Stop (M3), loaded timing (< 1 s), and Drive-mode takeover pause (M10) not yet implemented/run. |
| 7 | Spoken replies are off by default; when on, PTT or Esc stops them immediately. | **NOT RUN** | M6 | Requires WinRT `SpeechSynthesizer` / optional OpenAI voice playback with instant flush. |
| 8 | Keys live only in Credential Manager (`WindowsFall/<ENV_NAME>`) and never appear in files, logs, env dumps, or crash dumps (grep proof). | **NOT RUN** | M2, M3, M14 | Partial only (M2 verified on real Windows 11): `CredentialStore` round-trips/deletes throwaway `WindowsFall/TEST_*` via CredMan (`real_credential_manager_round_trips_throwaway_target_and_deletes_it`), `ensure_private_dir` sets protected current-user-only DACL (`D:P`, no `WD`/`BU`), `windowsfall.exe keys` reads stdin without echo, refuses argv (`rc=2`), prints `saved`/`present`/`absent`/`deleted` (`LEAK_DETECTED=FALSE`), `settings::tests::sample_secret_never_appears_in_debug_or_saved_file` + `session_log_redacts_secret_shapes_in_brain_errors_and_confirms` pass. Brain child-process env wiring (M3) and full log/crash-dump grep audit with a real key (M14) remain. |
| 9 | Closing or killing WindowsFall leaves no orphan brain process (Job Object kill-on-close). | **NOT RUN** | M3 | Requires brain process manager with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. |
| 10 | Fresh MSI install, first-run onboarding with the `"what leaves your computer"` disclosure, dry-run first, then uninstall leaves nothing behind. | **NOT RUN** | M9, M13 | Requires onboarding UI (M9) and extended `build-msi.ps1` / `WindowsFall.wxs` built and tested on a clean VM/Sandbox (M13). |
