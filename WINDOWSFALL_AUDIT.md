# WindowsFall Static Performance, Stability & Safety Audit (Step 4, Item 1)

> **Scope:** Every `.rs` source file under `clients/windows/` and `clients/core/` (plus `clients/windows/packaging/build-msi.ps1`) was read end-to-end.
>
> **Status:** Static review (Item 1) complete. **Items 2–7 (implementing protections, real measurements, 8 h / 2 h soak tests, failure injection, live safety checks, README measured results, CI checks & commit) are NOT started/completed** because `git`, `rustup`, `rustc`, and `cargo` are not installed on this machine, and Milestones 2–9 (GUI, brain manager, audio, overlays, history) do not exist yet. **Zero numbers are fabricated.**

---

## 1. Line-by-Line Findings (Existing Code)

### A. Capture Loop, Frame Gate & GPU/Pixel Work

| File & Line(s) | Behavior / Unbounded Risk | Severity | Fix |
|---|---|---|---|
| `clients/windows/src/win/capture.rs:88-124` | `D3d::read` calls `CreateTexture2D` for a full CPU-readable staging texture (~8 MB at 1080p) on **every single frame**, even when `(Width, Height, Format)` has not changed. Causes GPU/driver allocator churn. | High | Cache `(D3D11_TEXTURE2D_DESC, ID3D11Texture2D)` on `D3d` and recreate only on size/format change. |
| `clients/windows/src/win/capture.rs:117` | `let len = pitch * (h as usize - 1) + row;` uses unchecked arithmetic on driver-returned `RowPitch`. | Low | Use `checked_mul` / `checked_add` and fail closed on overflow. |
| `clients/windows/src/win/capture.rs:137-149, 271-297` | `Stream` keeps `GraphicsCaptureSession` + `Direct3D11CaptureFramePool` open indefinitely inside `self.streams` until `WinCapture` drops. No `stop_all()` for idle/pause/consent-revoke. | High | Add explicit `stop_all()` (clearing `self.streams`) triggered on task end, pause, Esc-twice, or consent loss. |
| `clients/windows/src/win/capture.rs:154-193` | `Stream::latest` busy-polls with `std::thread::sleep(Duration::from_millis(10))` up to `FIRST_FRAME_WAIT = 2 s` per window. With *N* Private-mode windows, first grab blocks up to `2 s × N` sequentially on the session thread, delaying `poll_user()`. | High | Replace sleep loop with WinRT `FrameArrived` event + Win32 `HANDLE` waited via `WaitForMultipleObjects([frame_evt, stop_evt], ...)`. |
| `clients/windows/src/win/capture.rs:163-167` | `while let Ok(f) = self.pool.TryGetNextFrame()` has no explicit drain cap. | Low | Bound drain count (e.g. max 16 iterations) and return newest frame. |
| `clients/windows/src/win/capture.rs:254` | `self.monitors` is captured once at `WinCapture::new`; display hotplug, resolution, or DPI changes leave `monitors`/`display_bounds` stale. | Medium | Refresh on `WM_DISPLAYCHANGE` (and drop invalidated monitor streams). |
| `clients/windows/src/win/capture.rs:258-265` | No `FrameGate` change-gating or FPS cap in `WinCapture`; caller cadence alone controls capture rate. `D3D_DRIVER_TYPE_HARDWARE` has no `WARP` fallback for headless/VM setups. | Medium | Integrate 256×160 luma `FrameGate` + configurable FPS cap (lowered under battery saver / thermal guard) + `WARP` fallback. |
| `clients/windows/src/win/capture.rs:381` | `self.window_image(hwnd)?.clone()` deep-copies each window's full `Bgra` `Vec<u8>` (~8 MB each at 1080p) into a temporary `Vec` before compositing. | Medium | Composite directly without cloning (or hold owned refs safely after owner re-check). |
| `clients/windows/src/frame.rs:16` | `MAX_WIDTH = 1920` (vs macOS `1280`). Larger encode/CPU/upload cost per frame. | Low | Benchmark `1280` vs `1920` once running on real Windows. |
| `clients/windows/src/frame.rs:82-106` | `composite` computes `w * h` from `region` with **no maximum pixel cap** — a corrupt/huge `region` causes huge allocation/OOM. | Medium | Reject regions exceeding a max pixel bound (e.g. `16_000_000`, matching brain limit). |
| `clients/windows/src/frame.rs:109-143` | Scalar 4-nested box-filter `downscale` runs synchronously on the session thread with no cancellation check. | Medium | Move capture/downscale/JPEG off UI thread; allow cancellation between row bands. |
| `clients/windows/src/win/jpeg.rs:38, 86, 89` | Allocates fresh `bgr24` buffer + fresh `out` JPEG buffer on every frame; `len as u32` unchecked cast on `stream.Read`. COM/VARIANT release itself is clean (`VT_R4` scalar, static `w!("ImageQuality")` literal). | Low | Reuse scratch buffers in worker; use `u32::try_from(len)`. |

### B. Hooks Thread & Stop Path (`Esc twice` Guarantee)

| File & Line(s) | Behavior / Unbounded Risk | Severity | Fix |
|---|---|---|---|
| `clients/windows/src/win/monitor.rs:68, 31-38` | Uses an **unbounded** `std::sync::mpsc::channel()`! Every mouse move, key, click, and scroll allocates into `rx` until `drain()` is called. If the session thread stalls (or during idle if not drained), memory grows without bound. | **Critical** | Replace with a fixed-capacity ring (`VecDeque<UserEvent>`, cap e.g. `256`, dropping oldest) protected by a mutex. |
| `clients/windows/src/win/monitor.rs:40-58, 124-130` | `KillSwitch` (Esc-twice) is evaluated only when the session thread calls `Monitor::drain()`. Under a blocked `capture.grab()`, slow UIA walk, or `wait 10000`, Esc-twice misses the 1 s response budget. | **Critical** | Evaluate Esc-twice **inside the hook callback** using lock-free atomics (`AtomicU64` timestamp + `AtomicBool` `STOP_REQUESTED`) and signal a Win32 manual-reset stop event handle (`SetEvent`). Never wait for session/UI thread. |
| `clients/windows/src/win/monitor.rs:22-24, 69-70, 133-145` | `SINK` is a `OnceLock` and `LOST` is a global `AtomicBool` (never reset on restart). `Drop` posts `WM_QUIT` without joining the hook thread, so restarting `Monitor` can race with `UnhookWindowsHookEx`. | Medium | Store `Option<JoinHandle<()>>` and join on drop; reset `LOST = false` on `start()`; avoid global singleton assumptions in GUI lifecycle. |
| `clients/windows/src/win/input.rs:140, 252` | `std::thread::sleep(Duration::from_millis(ms))` blocks up to `MAX_WAIT_MS = 10_000 ms` uninterruptibly during `wait` commands, ignoring Esc-twice and takeover. | High | Wait on the stop event (`WaitForSingleObject(stop_event, ms)`) so stop wakes immediately. |
| `clients/windows/src/keys.rs:421-432` | `Unicode` typing generates up to `MAX_TYPE_CHARS * 2 = 4,000` (surrogate pairs: up to `8,000`) `INPUT` structs in a single `SendInput` batch, ignoring stop mid-string. | Medium | Send in small chunks (e.g. `64`–`128` records) checking `STOP_REQUESTED` between chunks and releasing held keys on abort. |

### C. UIA Tree Walk & Window Enumeration

| File & Line(s) | Behavior / Unbounded Risk | Severity | Fix |
|---|---|---|---|
| `clients/windows/src/win/ax.rs:48-49, 87-135, 174-200` | Node limit (`MAX_NODES = 3000`) and depth limit (`MAX_DEPTH = 40`) exist, **but NO wall-clock deadline or cancellation check**. Also never sets `IUIAutomation2::SetTransactionTimeout` / `SetConnectionTimeout` — a hung target app stalls `ElementFromHandleBuildCache` or live `CurrentValue()` (`lines 112-117`) indefinitely. | **Critical** | Add `IUIAutomation2` transaction/connection timeouts, pass `deadline: Instant` (e.g. `1500 ms`) + `stop_flag` checked per node and per window, run off UI thread. |
| `clients/windows/src/win/ax.rs:112-117` | Calls 2 live cross-process COM methods (`GetCurrentPatternAs` + `CurrentValue`) on every plain `EDIT`/`COMBO_BOX` node inside the walk (up to `2 × 3000` RPCs worst case). | High | Skip once `deadline` or `stop_flag` trips; consider capping live value reads (e.g. max `MAX_ELEMENTS = 150` visible fields). |
| `clients/windows/src/win/ax.rs:96-98` | Reads `CachedName`, `CachedAutomationId`, `CachedHelpText` even when `is_password == true` (later discarded by `to_ax` + `element_table`, never leaves client). | Low (hardening) | Skip reading name/id/help strings when `is_password == true` for defense-in-depth. |
| `clients/windows/src/win/probe.rs:122-133` | `EnumChildWindows` collects ALL children of an `ApplicationFrameWindow` into an unbounded `Vec`, even when unused in full-screen mode. | Low | Stop enumeration early (`return BOOL(0)`) once `CoreWindow` child is found; skip `hosted()` when caller only needs full-screen window count/bounds. |
| `clients/windows/src/win/probe.rs:193-195` | `probe::windows()` calls `start_time(pid)` (which calls `OpenProcess` + `WaitForSingleObject` + `GetProcessTimes`) without memoizing per PID. | Low | Use `memo_start_time()` inside `windows()` too. |
| `clients/windows/src/win/probe.rs:24-31` | `Process(HANDLE)` correctly calls `CloseHandle` on `Drop`. | OK | Keep. |

### D. Session, Transport, Logging & Watchdogs (`clients/core`)

| File & Line(s) | Behavior / Unbounded Risk | Severity | Fix |
|---|---|---|---|
| `clients/core/src/session.rs:76-79, 188, 281, 303` | `log: Vec<String>`, `said: Vec<String>`, `labels: Vec<String>`, and `results: Vec<CommandResult>` grow **without bound** over long sessions. | **Critical** | Convert to bounded `VecDeque` rings (e.g. cap `log`/`said`/`labels` at `256`, `results` at `512`), dropping oldest. |
| `clients/core/src/transport.rs:83-97` | `WsTransport::recv` loops forever on Ping/Pong/other frames with no overall wall-clock deadline (a misbehaving server sending continuous Ping frames starves `wait_for_task` and `poll_user()`). Also uses tungstenite default `64 MiB` max message size. | Medium | Track `let deadline = Instant::now() + timeout;` and update remaining timeout per iteration (return `Ok(None)` when expired); configure `WebSocketConfig` `max_message_size` to `16 MiB` (matching macOS). |
| `clients/core/src/runner.rs:218-255` | `wait_for_task` enforces `--seconds` max task time, **but no watchdogs** for max actions/minute, max consecutive failures, or repeated identical action without screen change. Polls every `100 ms` during an active task (acceptable while active; GUI idle must use wait handles / timers `≥1 s`). | High | Add OS-neutral `Watchdog` struct in `clients/core/src/safety.rs` (unit-tested with fakes) enforced on every command batch in `session.rs`. |
| `clients/core/src/session.rs:158` | `deadline - Instant::now()` is safe under `while Instant::now() < deadline` except for extreme clock quirks; `saturating_duration_since` is cleaner. | Low | Use `deadline.saturating_duration_since(Instant::now())`. |
| `clients/core/src/session.rs:58-59` vs `plan.rs:230-232` | Good existing hygiene: `PlannedEvent::Display` prints only `unicode N chars` (never typed text). However, `session.rs:281` (`e.message`) and `308` (`r.summary`) store raw brain text in `self.log` — must be redacted before any disk log write. | Low | Apply secret redaction + never log frames/audio/keys when wiring disk logs. |
| `clients/core/src/privacy.rs:200-224` | Recursive `element_table` walks `roots` without a depth cap (bounded upstream by `win/ax.rs` `MAX_DEPTH = 40`, though other callers/fakes could pass deep trees). | Low | Guard recursion depth (e.g. `MAX_DEPTH = 64`). |

### E. COM / WinRT / D3D / HWND / GDI Handle Review

- `win/mod.rs:20-31`: `CoInitializeEx(None, COINIT_MULTITHREADED)` called once, never paired with `CoUninitialize` on worker teardown; also fails with `RPC_E_CHANGED_MODE` if invoked on an STA UI thread. **Fix:** Run COM-MTA capture/UIA/WIC strictly on a dedicated worker thread that balances `CoInitializeEx`/`CoUninitialize`.
- `win/capture.rs:196-201`: `Stream::drop` closes `session` and `pool`. Clean.
- `win/capture.rs:165, 175`: `Direct3D11CaptureFrame::Close()` is called on both dropped and consumed frames. Clean.
- `win/jpeg.rs:41-97`: All COM objects (`stream`, `encoder`, `frame`, `props`, `factory`) are owned `windows-rs` smart pointers and release on drop; `VARIANT` is scalar `VT_R4` (no `VariantClear` leak); `PROPBAG2.pstrName` points to static literal `w!("ImageQuality")`. Clean.
- `win/probe.rs:24-31`: `Process(HANDLE)` closes on drop. Clean.
- `win/input.rs`: stateless Win32 calls, no retained handles. Clean.
- `src/bin/fixture.rs:119, 165`: uses system brush `COLOR_WINDOW + 1` (no `DeleteObject` required); timer destroyed on `WM_TIMER` or HWND destruction. Clean.
- `clients/windows/packaging/build-msi.ps1:34, 48`: `$Stage` is recreated each build; `$Out\python.tar.gz` stays in `out/` (never staged into MSI). Good to note cleanup option.

### F. Areas Not Yet Implemented (Tracked for Step 3 Milestones 2–9)

These do not exist in `clients/windows/` yet and must satisfy `WINDOWSFALL_PLAN.md` §7 when built:
- Brain process launch & restart (Job Object `KILL_ON_JOB_CLOSE`, exponential backoff + jitter, max 5 restarts).
- WebSocket reconnect logic (current client connects once and exits on close).
- Audio capture/render buffers (bounded PCM rings, drop-oldest, idle shutdown).
- Overlay & draw overlay (dirty-only DirectComposition/D2D redraw, animations paused when hidden).
- Rotating disk logs (size + age cap, user-only NTFS DACL, secret redaction).
- History store (`200`-record cap, atomic temp-file replace + cleanup).
- Thermal CPU monitor (`>60%` for `>60 s` without heavy task → warn + lower FPS), battery-saver check (`GetSystemPowerStatus`), `cargo audit` CI job.

---

## 2. Step 4 Items 2–7 Status (Blocked — Do Not Fabricate)

| Item | Status | Reason |
|---|---|---|
| **2. Implement missing protections** | Blocked | `rustup`/`cargo`/`git` not installed; cannot compile, test, or commit changes (especially Job Object, watchdogs, bounded queues). Ready to apply immediately after toolchain install & Milestone 1 build. |
| **3. Real measurements** (`Get-Counter` / Task Manager / PerfMon / `typeperf`) | Not run | No compiled `windowsfall.exe` yet. Never claim unmeasured numbers. |
| **4. 8 h idle + 2 h repeated-task soak test** | Not run | Requires built GUI/client & brain + Windows Sandbox/VM for safe risky tests. |
| **5. Failure injection** | Not run | Requires built client & brain (kill brain, disconnect, garbage output, capture fail, mic unplug, elevated window, lock screen, display layout change). |
| **6. Live safety re-checks** | Not run | Requires built client (Esc-twice `<1 s` under load, password fields, visible border/indicator, log/dump grep). |
| **7. README "Performance and safety" section + off-Windows CI tests + commit** | Blocked | Must only publish **measured** results and commit verified tests after toolchain install. |
